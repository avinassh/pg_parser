//! M3's statement classes, and the class of a statement.
//!
//! Milestone M3 ports gram.y's actions one statement class at a time, in
//! AGENT.md's order, and a class merges only at 100% equality. That needs
//! every statement in exactly one class, decided by something our parser
//! cannot move: the oracle's tree.
//!
//! | Class | AGENT.md | Statement nodes |
//! |---|---|---|
//! | `select` | expressions and SELECT | `SelectStmt`, `PLAssignStmt`, and a bare type name (the type-name mode) |
//! | `dml` | DML | `InsertStmt`, `UpdateStmt`, `DeleteStmt` |
//! | `merge_with` | MERGE and WITH | `MergeStmt` |
//! | `table_ddl` | table DDL | `CreateStmt`, `CreateForeignTableStmt`, `AlterTableStmt`, `AlterTableMoveAllStmt`, `CreateTableAsStmt`, `IndexStmt` |
//! | `other_ddl` | other DDL | every other statement that defines objects, including the generic `DropStmt`, `RenameStmt`, `AlterObjectSchemaStmt`, `AlterOwnerStmt`, `CommentStmt` whatever their object |
//! | `utility` | utility statements including GRANT and COPY | transactions, `SET`/`SHOW`, `EXPLAIN`, `COPY`, `GRANT`/`REVOKE`, cursors, `PREPARE`/`EXECUTE`, `VACUUM`, `LOCK`, `TRUNCATE`, `CALL`, `DO`, ... |
//! | `json_xml` | JSON and XML | none: a feature only |
//!
//! [`role`] says it for every node type, without a wildcard, so a node
//! type that a new PostgreSQL version adds does not compile until it is
//! placed.
//!
//! ## The rule
//!
//! A statement's class is the latest, in M3's order, of
//!
//! 1. the class of its statement node: the node under `RawStmt`, or the
//!    result node itself in the type-name mode;
//! 2. the class of each *feature* anywhere in its tree: WITH
//!    (`WithClause`, `CommonTableExpr`, `CTESearchClause`,
//!    `CTECycleClause`) and MERGE's `merge_action()` (`MergeSupportFunc`)
//!    make it at least `merge_with`; a JSON or XML construct makes it
//!    `json_xml`. Those are the `Json*` and `Xml*` nodes, `XMLTABLE`
//!    (`RangeTableFunc`, `RangeTableFuncCol`), and the two function calls
//!    gram.y makes for SQL/XML and SQL/JSON syntax: `XMLEXISTS(...)` and
//!    the legacy `JSON_OBJECT(args)`, a `FuncCall` named
//!    `pg_catalog.xmlexists` or `pg_catalog.json_object` (gram.y
//!    L16060-L16067, L16107-L16112).
//!
//! Everything else (expressions, clauses, names, types, options) is a part
//! that every class uses and does not move a statement. So does a
//! statement nested in another: the SELECT of `CREATE VIEW`, the INSERT of
//! `CREATE RULE`, the GRANT of `CREATE SCHEMA` and the `SET` clause of
//! `ALTER ROLE ... SET` (a `VariableSetStmt`) are parts of their statement.
//! The type names `json`, `jsonb` and `xml` are ordinary type names.
//!
//! A list of several statements (`SELECT 1; GRANT ...`, which psql sends
//! as one) takes the latest class among them; an empty one (`;`, or only a
//! comment) is `select`.
//!
//! For example, `WITH ... INSERT` is `merge_with`, `CREATE TABLE ... AS
//! SELECT json_object(...)` is `json_xml` and `EXPLAIN MERGE ...` is
//! `utility`. Every statement has exactly one class, so "class X is at
//! 100%" is well defined: `check --class X` passes, which means that our
//! parser panics on no statement of class X and that every one compares
//! equal at the failing levels, or is not comparable, or is explained by
//! `known-differences/<major>.tsv`.
//!
//! ## Which tree
//!
//! The oracle's, when it accepts the input and prints its tree. When it
//! cannot (it rejects the input, its process died, or its tree was too deep
//! to print, 54001), ours, if we accept the input. Otherwise the leading
//! keywords decide ([`of_keywords`]): neither side has a tree. Since the
//! oracle's tree decides whenever it has one, our parser cannot move a
//! statement the oracle prints to another class.

use pg_ast::walk;
use pg_ast::{Ast, FuncCall, ListId, NodeId, NodeTag, PgString, RawStmt};
use pg_lexer::{LexConfig, Lexer, Sink, TokenValue};

use crate::sentences::Mode;

/// M3's statement classes, in the order M3 works through them (AGENT.md,
/// "Milestone dependencies"); `Ord` is that order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    Select,
    Dml,
    MergeWith,
    TableDdl,
    OtherDdl,
    Utility,
    JsonXml,
}

impl Class {
    pub const ALL: [Class; 7] = [
        Class::Select,
        Class::Dml,
        Class::MergeWith,
        Class::TableDdl,
        Class::OtherDdl,
        Class::Utility,
        Class::JsonXml,
    ];

    /// The name `--class` takes and reports print.
    pub fn name(self) -> &'static str {
        match self {
            Class::Select => "select",
            Class::Dml => "dml",
            Class::MergeWith => "merge_with",
            Class::TableDdl => "table_ddl",
            Class::OtherDdl => "other_ddl",
            Class::Utility => "utility",
            Class::JsonXml => "json_xml",
        }
    }

    pub fn from_name(name: &str) -> Option<Class> {
        Class::ALL.into_iter().find(|c| c.name() == name)
    }
}

/// Where a statement's class came from (module docs, "Which tree").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Oracle,
    Ours,
    Keywords,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Oracle => "oracle",
            Source::Ours => "ours",
            Source::Keywords => "keywords",
        }
    }
}

/// What a node type says about the class of the statement it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A statement node: the class of a statement whose statement node it
    /// is. Nested in another statement, it is a part.
    Statement(Class),
    /// A feature: a statement that contains it anywhere is of this class or
    /// a later one.
    Feature(Class),
    /// Anything else.
    Part,
}

/// The role of every node type of a raw parse tree (module docs).
pub fn role(tag: NodeTag) -> Role {
    use Class::*;
    use NodeTag as T;
    use Role::*;
    match tag {
        // Expressions and SELECT. `PLAssignStmt` is PL/pgSQL's `x := expr`,
        // which the SELECT grammar builds.
        T::SelectStmt | T::PlassignStmt => Statement(Select),

        // DML.
        T::InsertStmt | T::UpdateStmt | T::DeleteStmt => Statement(Dml),

        // MERGE and WITH.
        T::MergeStmt => Statement(MergeWith),
        T::WithClause
        | T::CommonTableExpr
        | T::CtesearchClause
        | T::CtecycleClause
        | T::MergeSupportFunc => Feature(MergeWith),

        // Table DDL: the statements that carry a table's definition.
        // `AlterTableStmt` also serves ALTER INDEX, SEQUENCE, VIEW,
        // MATERIALIZED VIEW, FOREIGN TABLE and TYPE (its `objtype`), with
        // the same `alter_table_cmd` actions.
        T::CreateStmt
        | T::CreateForeignTableStmt
        | T::AlterTableStmt
        | T::AlterTableMoveAllStmt
        | T::CreateTableAsStmt
        | T::IndexStmt => Statement(TableDdl),

        // Other DDL.
        T::CreateSchemaStmt
        | T::AlterCollationStmt
        | T::AlterDomainStmt
        | T::CreateTableSpaceStmt
        | T::DropTableSpaceStmt
        | T::AlterTableSpaceOptionsStmt
        | T::CreateExtensionStmt
        | T::AlterExtensionStmt
        | T::AlterExtensionContentsStmt
        | T::CreateFdwStmt
        | T::AlterFdwStmt
        | T::CreateForeignServerStmt
        | T::AlterForeignServerStmt
        | T::CreateUserMappingStmt
        | T::AlterUserMappingStmt
        | T::DropUserMappingStmt
        | T::ImportForeignSchemaStmt
        | T::CreatePolicyStmt
        | T::AlterPolicyStmt
        | T::CreateAmStmt
        | T::CreateTrigStmt
        | T::CreateEventTrigStmt
        | T::AlterEventTrigStmt
        | T::CreatePlangStmt
        | T::CreateRoleStmt
        | T::AlterRoleStmt
        | T::AlterRoleSetStmt
        | T::DropRoleStmt
        | T::CreateSeqStmt
        | T::AlterSeqStmt
        | T::DefineStmt
        | T::CreateDomainStmt
        | T::CreateOpClassStmt
        | T::CreateOpFamilyStmt
        | T::AlterOpFamilyStmt
        | T::DropStmt
        | T::CommentStmt
        | T::SecLabelStmt
        | T::CreateStatsStmt
        | T::AlterStatsStmt
        | T::CreateFunctionStmt
        | T::AlterFunctionStmt
        | T::RenameStmt
        | T::AlterObjectDependsStmt
        | T::AlterObjectSchemaStmt
        | T::AlterOwnerStmt
        | T::AlterOperatorStmt
        | T::AlterTypeStmt
        | T::RuleStmt
        | T::CompositeTypeStmt
        | T::CreateEnumStmt
        | T::CreateRangeStmt
        | T::AlterEnumStmt
        | T::ViewStmt
        | T::CreatedbStmt
        | T::AlterDatabaseStmt
        | T::AlterDatabaseRefreshCollStmt
        | T::AlterDatabaseSetStmt
        | T::DropdbStmt
        | T::CreateConversionStmt
        | T::CreateCastStmt
        | T::CreateTransformStmt
        | T::AlterTsdictionaryStmt
        | T::AlterTsconfigurationStmt
        | T::CreatePublicationStmt
        | T::AlterPublicationStmt
        | T::CreateSubscriptionStmt
        | T::AlterSubscriptionStmt
        | T::DropSubscriptionStmt => Statement(OtherDdl),

        // Utility statements, GRANT and COPY included.
        T::GrantStmt
        | T::GrantRoleStmt
        | T::AlterDefaultPrivilegesStmt
        | T::DropOwnedStmt
        | T::ReassignOwnedStmt
        | T::CopyStmt
        | T::VariableSetStmt
        | T::VariableShowStmt
        | T::AlterSystemStmt
        | T::TransactionStmt
        | T::ExplainStmt
        | T::PrepareStmt
        | T::ExecuteStmt
        | T::DeallocateStmt
        | T::DeclareCursorStmt
        | T::FetchStmt
        | T::ClosePortalStmt
        | T::CallStmt
        | T::DoStmt
        | T::TruncateStmt
        | T::LockStmt
        | T::VacuumStmt
        | T::ReindexStmt
        | T::RefreshMatViewStmt
        | T::CheckPointStmt
        | T::DiscardStmt
        | T::ConstraintsSetStmt
        | T::LoadStmt
        | T::ListenStmt
        | T::NotifyStmt
        | T::UnlistenStmt => Statement(Utility),
        // PostgreSQL 18's CLUSTER; PostgreSQL 19's CLUSTER and REPACK give a
        // RepackStmt, and its WAIT FOR LSN a WaitStmt.
        #[cfg(feature = "pg18")]
        T::ClusterStmt => Statement(Utility),
        #[cfg(not(feature = "pg18"))]
        T::RepackStmt | T::WaitStmt => Statement(Utility),
        // PostgreSQL 19's `FOR ALL TABLES` or `ALL SEQUENCES` of a
        // publication.
        #[cfg(not(feature = "pg18"))]
        T::PublicationAllObjSpec => Part,

        // JSON and XML. `FuncCall` is a part, but for the two calls the
        // module docs name ([`json_or_xml_call`]).
        T::XmlExpr
        | T::XmlSerialize
        | T::RangeTableFunc
        | T::RangeTableFuncCol
        | T::JsonFormat
        | T::JsonReturning
        | T::JsonValueExpr
        | T::JsonIsPredicate
        | T::JsonBehavior
        | T::JsonOutput
        | T::JsonArgument
        | T::JsonFuncExpr
        | T::JsonTablePathSpec
        | T::JsonTable
        | T::JsonTableColumn
        | T::JsonKeyValue
        | T::JsonParseExpr
        | T::JsonScalarExpr
        | T::JsonSerializeExpr
        | T::JsonObjectConstructor
        | T::JsonArrayConstructor
        | T::JsonArrayQueryConstructor
        | T::JsonAggConstructor
        | T::JsonObjectAgg
        | T::JsonArrayAgg => Feature(JsonXml),

        // Parts. `RawStmt` is the wrapper the rule looks through;
        // `ReturnStmt` (a SQL function body), `ReplicaIdentityStmt` (an
        // ALTER TABLE command) and `MergeWhenClause` only occur inside
        // their statements; `FuncExpr`, `FromExpr`, `OnConflictExpr` and
        // `Query` never occur in raw trees.
        T::RawStmt
        | T::ReturnStmt
        | T::ReplicaIdentityStmt
        | T::List
        | T::Alias
        | T::RangeVar
        | T::IntoClause
        | T::GroupingFunc
        | T::FuncExpr
        | T::NamedArgExpr
        | T::BoolExpr
        | T::SubLink
        | T::CaseExpr
        | T::CaseWhen
        | T::RowExpr
        | T::CoalesceExpr
        | T::MinMaxExpr
        | T::SqlvalueFunction
        | T::NullTest
        | T::BooleanTest
        | T::SetToDefault
        | T::CurrentOfExpr
        | T::JoinExpr
        | T::FromExpr
        | T::OnConflictExpr
        | T::Query
        | T::TypeName
        | T::ColumnRef
        | T::ParamRef
        | T::AExpr
        | T::AConst
        | T::TypeCast
        | T::CollateClause
        | T::RoleSpec
        | T::FuncCall
        | T::AStar
        | T::AIndices
        | T::AIndirection
        | T::AArrayExpr
        | T::ResTarget
        | T::MultiAssignRef
        | T::SortBy
        | T::WindowDef
        | T::RangeSubselect
        | T::RangeFunction
        | T::RangeTableSample
        | T::ColumnDef
        | T::TableLikeClause
        | T::IndexElem
        | T::DefElem
        | T::LockingClause
        | T::PartitionElem
        | T::PartitionSpec
        | T::PartitionBoundSpec
        | T::PartitionCmd
        | T::GroupingSet
        | T::InferClause
        | T::OnConflictClause
        | T::MergeWhenClause
        | T::ReturningOption
        | T::ReturningClause
        | T::TriggerTransition
        | T::AlterTableCmd
        | T::AtalterConstraint
        | T::ObjectWithArgs
        | T::AccessPriv
        | T::Constraint
        | T::CreateOpClassItem
        | T::StatsElem
        | T::FunctionParameter
        | T::VacuumRelation
        | T::PublicationTable
        | T::PublicationObjSpec
        | T::Integer
        | T::Float
        | T::Boolean
        | T::String
        | T::BitString => Part,
    }
}

/// The class of the statements in `list`, the result of a parse (module
/// docs, "The rule").
pub fn of_tree(ast: &Ast, list: ListId) -> Class {
    let mut class = Class::Select;
    for &item in ast.lists().items(list).iter().flatten() {
        let statement = match ast.try_get::<RawStmt>(item) {
            Some(raw) => raw.stmt,
            None => Some(item),
        };
        if let Some(statement) = statement {
            class = class.max(of_statement(ast, statement));
        }
    }
    class
}

/// The class of the statements in a node text: the oracle's tree, read
/// back with `pg_node_text::read_list`. `None` if it cannot be read.
pub fn of_node_text(text: &str) -> Option<Class> {
    let mut ast = Ast::new("");
    let list = pg_node_text::read_list(&mut ast, text).ok()?;
    Some(of_tree(&ast, list))
}

/// The class of one statement node and everything under it.
fn of_statement(ast: &Ast, statement: NodeId) -> Class {
    let mut class = match role(ast.tag(statement)) {
        Role::Statement(c) | Role::Feature(c) => c,
        Role::Part => Class::Select,
    };
    walk::preorder(ast, statement, &mut |id| {
        if let Role::Feature(c) = role(ast.tag(id)) {
            class = class.max(c);
        } else if json_or_xml_call(ast, id) {
            class = Class::JsonXml;
        }
    });
    class
}

/// Whether `id` is a `FuncCall` gram.y makes for SQL/XML or SQL/JSON syntax:
/// `pg_catalog.xmlexists` (`XMLEXISTS(x PASSING y)`) or
/// `pg_catalog.json_object` (the legacy `JSON_OBJECT(args)`).
fn json_or_xml_call(ast: &Ast, id: NodeId) -> bool {
    let Some(call) = ast.try_get::<FuncCall>(id) else {
        return false;
    };
    let name: Vec<&str> = ast
        .lists()
        .items(call.funcname)
        .iter()
        .map(|item| {
            item.and_then(|n| ast.try_get::<PgString>(n))
                .map_or("", |s| ast.strs().get(s.sval))
        })
        .collect();
    matches!(name.as_slice(), ["pg_catalog", "xmlexists" | "json_object"])
}

/// How many leading keywords [`of_keywords`] reads.
const KEYWORDS: usize = 8;

/// The class the leading keywords suggest, for a statement neither side
/// has a tree for (module docs, "Which tree"). Opening parentheses are
/// skipped; reading stops at the first token that is not a keyword.
///
/// | Leading keywords | Class |
/// |---|---|
/// | `SELECT`, `VALUES`, `TABLE` | `select` |
/// | `INSERT`, `UPDATE`, `DELETE` | `dml` |
/// | `MERGE`, `WITH` | `merge_with` |
/// | `CREATE`, any of `OR REPLACE`, `GLOBAL`, `LOCAL`, `TEMP`, `TEMPORARY`, `UNLOGGED` and `UNIQUE`, then `TABLE`, `INDEX`, `FOREIGN TABLE` or `MATERIALIZED`; `ALTER` then one of those four | `table_ddl` |
/// | `ALTER SYSTEM`, `ALTER DEFAULT`, `DROP OWNED`, and the keywords of [`UTILITY`] (and of [`UTILITY_SINCE_19`] in PostgreSQL 19) | `utility` |
/// | other `CREATE`, `ALTER` and `DROP`; `COMMENT`, `SECURITY`, `IMPORT` | `other_ddl` |
/// | anything else, and every input in a mode other than the default | `select` |
///
/// It is a guess: `ALTER TABLE t RENAME TO u` is a `RenameStmt`, which
/// the tree would make `other_ddl`, and a JSON or XML construct needs the
/// tree.
pub fn of_keywords(sql: &str, config: LexConfig, mode: Mode) -> Class {
    if mode != Mode::Default {
        return Class::Select;
    }
    let words = leading_keywords(sql, config);
    let word = |i: usize| words.get(i).copied().unwrap_or("");
    match word(0) {
        "select" | "values" | "table" => Class::Select,
        "insert" | "update" | "delete" => Class::Dml,
        "merge" | "with" => Class::MergeWith,
        "create" => {
            let mut i = 1;
            if word(i) == "or" && word(i + 1) == "replace" {
                i += 2;
            }
            while matches!(
                word(i),
                "global" | "local" | "temp" | "temporary" | "unlogged" | "unique"
            ) {
                i += 1;
            }
            if names_a_table(word(i), word(i + 1)) {
                Class::TableDdl
            } else {
                Class::OtherDdl
            }
        }
        "alter" => match word(1) {
            "system" | "default" => Class::Utility,
            w if names_a_table(w, word(2)) => Class::TableDdl,
            _ => Class::OtherDdl,
        },
        "drop" if word(1) == "owned" => Class::Utility,
        "drop" | "comment" | "security" | "import" => Class::OtherDdl,
        w if UTILITY.contains(&w) => Class::Utility,
        w if cfg!(not(feature = "pg18")) && UTILITY_SINCE_19.contains(&w) => Class::Utility,
        _ => Class::Select,
    }
}

/// The first keywords of the utility statements that PostgreSQL 19 added
/// (`REPACK`, `WAIT FOR LSN`); a PostgreSQL 18 build has no such keywords.
pub const UTILITY_SINCE_19: [&str; 2] = ["repack", "wait"];

/// The first keywords of the utility statements (gram.y's `stmt`), as
/// kwlist.h spells them, in every major.
pub const UTILITY: [&str; 38] = [
    "abort",
    "analyse",
    "analyze",
    "begin",
    "call",
    "checkpoint",
    "close",
    "cluster",
    "commit",
    "copy",
    "deallocate",
    "declare",
    "discard",
    "do",
    "end",
    "execute",
    "explain",
    "fetch",
    "grant",
    "listen",
    "load",
    "lock",
    "move",
    "notify",
    "prepare",
    "reassign",
    "refresh",
    "reindex",
    "release",
    "reset",
    "revoke",
    "rollback",
    "savepoint",
    "set",
    "show",
    "start",
    "truncate",
    "unlisten",
];

/// After `CREATE ...` or `ALTER`: whether the object is a table, an index,
/// a foreign table or a materialized view.
fn names_a_table(word: &str, next: &str) -> bool {
    matches!(word, "table" | "index" | "materialized") || (word == "foreign" && next == "table")
}

/// Up to [`KEYWORDS`] keywords from the start of `sql`, after any opening
/// parentheses, by `core_yylex`.
fn leading_keywords(sql: &str, config: LexConfig) -> Vec<&'static str> {
    let mut lexer = Lexer::new(sql, config);
    let mut buf = Vec::new();
    let mut notices = Vec::new();
    let mut words = Vec::new();
    while words.len() < KEYWORDS {
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        match lexer.next_token(&mut sink) {
            Ok(token) if token.code == u16::from(b'(') && words.is_empty() => {}
            Ok(token) => match token.value {
                TokenValue::Keyword(id) => words.push(pg_lexer::keywords::keyword(id).name),
                _ => break,
            },
            Err(_) => break,
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use pg_ast::{
        CommonTableExpr, InsertStmt, JsonIsPredicate, Loc, SelectStmt, VariableSetStmt, ViewStmt,
        WithClause,
    };

    fn raw(ast: &mut Ast, stmt: NodeId) -> Option<NodeId> {
        Some(
            ast.alloc(RawStmt {
                stmt: Some(stmt),
                stmt_location: Loc(0),
                stmt_len: Loc(0),
            })
            .node(),
        )
    }

    fn string(ast: &mut Ast, s: &'static str) -> Option<NodeId> {
        let sval = ast.strs_mut().intern(s);
        Some(ast.alloc(PgString { sval }).node())
    }

    #[test]
    fn every_node_type_has_a_role_and_statements_end_in_stmt() {
        for meta in pg_ast::NODES.iter() {
            let role = role(meta.tag);
            if let Role::Statement(_) = role {
                assert!(meta.c_name.ends_with("Stmt"), "{}", meta.c_name);
            }
            if meta.c_name.starts_with("Json") || meta.c_name.starts_with("Xml") {
                assert_eq!(role, Role::Feature(Class::JsonXml), "{}", meta.c_name);
            }
        }
    }

    #[test]
    fn names_round_trip_and_follow_agent_md_order() {
        for (i, class) in Class::ALL.into_iter().enumerate() {
            assert_eq!(Class::from_name(class.name()), Some(class));
            assert_eq!(Class::ALL.iter().filter(|&&c| c < class).count(), i);
        }
        assert_eq!(Class::from_name("SELECT"), None);
    }

    #[test]
    fn the_statement_node_decides_and_features_raise_it() {
        let mut ast = Ast::new("");
        let select = ast.alloc(SelectStmt::default()).node();
        let insert = ast
            .alloc(InsertStmt {
                select_stmt: Some(select),
                ..InsertStmt::default()
            })
            .node();
        let list = [raw(&mut ast, insert)];
        let list = ast.lists_mut().list_make(&list);
        assert_eq!(of_tree(&ast, list), Class::Dml);

        // WITH ... INSERT.
        let cte = ast.alloc(CommonTableExpr::default()).node();
        let ctes = ast.lists_mut().list_make(&[Some(cte)]);
        let with = ast.alloc(WithClause {
            ctes,
            ..WithClause::default()
        });
        let insert = ast
            .alloc(InsertStmt {
                select_stmt: Some(select),
                with_clause: Some(with),
                ..InsertStmt::default()
            })
            .node();
        let list = [raw(&mut ast, insert)];
        let list = ast.lists_mut().list_make(&list);
        assert_eq!(of_tree(&ast, list), Class::MergeWith);

        // CREATE VIEW v AS SELECT ... IS JSON: the nested SELECT is a
        // part, the JSON predicate a feature.
        let is_json = ast.alloc(JsonIsPredicate::default()).node();
        let targets = ast.lists_mut().list_make(&[Some(is_json)]);
        let query = ast
            .alloc(SelectStmt {
                target_list: targets,
                ..SelectStmt::default()
            })
            .node();
        let view = ast
            .alloc(ViewStmt {
                query: Some(query),
                ..ViewStmt::default()
            })
            .node();
        let list = [raw(&mut ast, view)];
        let list = ast.lists_mut().list_make(&list);
        assert_eq!(of_tree(&ast, list), Class::JsonXml);
        let plain = [raw(&mut ast, select)];
        let plain = ast.lists_mut().list_make(&plain);
        assert_eq!(of_tree(&ast, plain), Class::Select);
    }

    #[test]
    fn several_statements_take_the_latest_class_and_none_is_select() {
        let mut ast = Ast::new("");
        let set = ast.alloc(VariableSetStmt::default()).node();
        let select = ast.alloc(SelectStmt::default()).node();
        let list = [raw(&mut ast, select), raw(&mut ast, set)];
        let list = ast.lists_mut().list_make(&list);
        assert_eq!(of_tree(&ast, list), Class::Utility);
        assert_eq!(of_tree(&ast, ListId::NIL), Class::Select);
        // The type-name mode returns a bare TypeName.
        let type_name = ast.alloc(pg_ast::TypeName::default()).node();
        let list = ast.lists_mut().list_make(&[Some(type_name)]);
        assert_eq!(of_tree(&ast, list), Class::Select);
    }

    #[test]
    fn xmlexists_and_the_legacy_json_object_are_json_or_xml() {
        for (schema, name, json_or_xml) in [
            ("pg_catalog", "xmlexists", true),
            ("pg_catalog", "json_object", true),
            ("pg_catalog", "substring", false),
            ("public", "xmlexists", false),
        ] {
            let mut ast = Ast::new("");
            let names = [string(&mut ast, schema), string(&mut ast, name)];
            let funcname = ast.lists_mut().list_make(&names);
            let call = ast
                .alloc(FuncCall {
                    funcname,
                    ..FuncCall::default()
                })
                .node();
            let targets = ast.lists_mut().list_make(&[Some(call)]);
            let select = ast
                .alloc(SelectStmt {
                    target_list: targets,
                    ..SelectStmt::default()
                })
                .node();
            let list = [raw(&mut ast, select)];
            let list = ast.lists_mut().list_make(&list);
            let expected = if json_or_xml {
                Class::JsonXml
            } else {
                Class::Select
            };
            assert_eq!(of_tree(&ast, list), expected, "{schema}.{name}");
        }
    }

    #[test]
    fn keywords_guess_the_class() {
        let cases = [
            ("SELECT 1", Class::Select),
            ("((VALUES (1)))", Class::Select),
            ("table t", Class::Select),
            ("DELETE FROM t", Class::Dml),
            ("(WITH x AS (SELECT 1) SELECT 2)", Class::MergeWith),
            ("MERGE INTO t", Class::MergeWith),
            ("CREATE TABLE t ()", Class::TableDdl),
            ("create or replace temp unlogged table", Class::TableDdl),
            ("CREATE GLOBAL TEMPORARY TABLE t ()", Class::TableDdl),
            ("CREATE UNIQUE INDEX i ON t (a)", Class::TableDdl),
            ("CREATE FOREIGN TABLE t () SERVER s", Class::TableDdl),
            ("CREATE MATERIALIZED VIEW v AS SELECT 1", Class::TableDdl),
            ("ALTER TABLE t ADD a int", Class::TableDdl),
            ("CREATE FOREIGN DATA WRAPPER w", Class::OtherDdl),
            ("CREATE OR REPLACE VIEW v AS SELECT 1", Class::OtherDdl),
            ("CREATE TEMP SEQUENCE s", Class::OtherDdl),
            ("DROP TABLE t", Class::OtherDdl),
            ("COMMENT ON TABLE t IS 'x'", Class::OtherDdl),
            ("DROP OWNED BY r", Class::Utility),
            ("ALTER SYSTEM SET x = 1", Class::Utility),
            ("ALTER DEFAULT PRIVILEGES GRANT", Class::Utility),
            ("GRANT SELECT ON t TO r", Class::Utility),
            ("COPY t FROM STDIN", Class::Utility),
            ("begin", Class::Utility),
            ("", Class::Select),
            ("x y z", Class::Select),
            ("'unterminated", Class::Select),
        ];
        for (sql, class) in cases {
            assert_eq!(
                of_keywords(sql, LexConfig::default(), Mode::Default),
                class,
                "{sql}"
            );
        }
        assert_eq!(
            of_keywords("GRANT", LexConfig::default(), Mode::TypeName),
            Class::Select
        );
    }

    #[test]
    fn utility_keywords_are_keywords() {
        let is_keyword = |word: &str| pg_lexer::keywords::all().iter().any(|k| k.name == word);
        for word in UTILITY {
            assert!(is_keyword(word), "{word}");
        }
        for word in UTILITY_SINCE_19 {
            assert_eq!(is_keyword(word), cfg!(not(feature = "pg18")), "{word}");
        }
    }
}
