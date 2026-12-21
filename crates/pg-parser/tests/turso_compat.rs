//! turso's use of pg_query.rs, read through pg-ast's view: every node type
//! turso matches on, every field it reads and every enum variant it names
//! (decision D55).
//!
//! The list is the inventory of turso at commit `fec4b648` (decision D20's
//! inventory), and it is the same at `1fcf62e9`, the head of 2026-12-20.
//! It was made by the compiler rather than by searching: a copy of
//! pg_query.rs 18.1.0 with `#[deprecated]` on every item (and on the enum
//! getters prost derives), patched into turso's workspace, and the
//! deprecation warnings of `cargo check --all-targets` for every turso
//! package that reaches pg_query, directly or through `turso_pg_parser`'s
//! re-exports. That found 4,693 uses: 97 `NodeEnum`/`NodeRef` variants (96
//! in the parser crate; `AlterDefaultPrivilegesStmt` only in the
//! dump-fuzzer), 380 fields of 105 node types (counting the enum getters
//! as the fields they read), 161 variants of 27 enums, and items that are
//! not the tree: `parse`, `scan`, `split_with_parser`, `deparse`, `nodes`,
//! tokens. The scanner's 21 `Token` and 2 `KeywordKind` variants are
//! pg-lexer's ([`TOKENS`], `the_scanner_names_turso_uses`; its `scan` sites
//! are ported in `tests/turso_scan.rs`). Left out here, because the view
//! has no counterpart: eight protobuf-only enum variants (the `Undefined`
//! of six enums, `CtematerializeUndefined` and libpg_query's
//! `LimitOption::Default`; `src/view.rs` in pg-ast, "Enums").
//!
//! What fails when the view changes:
//!
//! * a variant, accessor or enum variant renamed or removed: compilation;
//! * an accessor that returns another type: compilation, because every read
//!   below names the type turso's code will get;
//! * the statements in [`SQL`] no longer reaching a node type, or no longer
//!   giving a field a value other than its default: the test.
//!
//! turso's code is written against PostgreSQL 18's tree, so this test is
//! PostgreSQL 18's: a `pg19` build leaves it out (decision D75). PostgreSQL
//! 19's tree has no `ClusterStmt` (`CLUSTER` gives a `RepackStmt`), so
//! turso's code would not compile against it; moving turso to a later
//! major is a port of its own, and this test moves with it.

#![cfg(feature = "pg18")]

use std::collections::BTreeSet;

use pg_ast::view::{ListRef, NodeRef, View, a_const};
use pg_ast::*;
use pg_grammar_tables::TokenCode;
use pg_grammar_tables::active::tok;
use pg_lexer::dump::token_name;
use pg_lexer::{KeywordCategory, LexConfig};
use pg_parser::{ParseOptions, ParseOutput};

/// Which node types and fields the statements reached.
#[derive(Default)]
struct Seen {
    variants: BTreeSet<&'static str>,
    /// Fields that held something other than their default.
    fields: BTreeSet<(&'static str, &'static str)>,
}

/// A value other than the field's default (`makeNode`'s zero fill).
trait IsSet {
    fn is_set(&self) -> bool;
}

impl IsSet for bool {
    fn is_set(&self) -> bool {
        *self
    }
}

impl<T> IsSet for Option<T> {
    fn is_set(&self) -> bool {
        self.is_some()
    }
}

impl IsSet for ListRef<'_> {
    fn is_set(&self) -> bool {
        !self.is_empty()
    }
}

impl IsSet for &str {
    fn is_set(&self) -> bool {
        !self.is_empty()
    }
}

macro_rules! is_set_by_default {
    ($($t:ty),* $(,)?) => {$(
        impl IsSet for $t {
            fn is_set(&self) -> bool {
                *self != <$t>::default()
            }
        }
    )*};
}

is_set_by_default!(u8, i16, i32);

is_set_by_default!(
    AExprKind,
    AlterTableType,
    BoolExprType,
    BoolTestType,
    ConstrType,
    CteMaterialize,
    DiscardMode,
    DropBehavior,
    FunctionParameterMode,
    GrantTargetType,
    JoinType,
    LimitOption,
    MinMaxOp,
    NullTestType,
    ObjectType,
    OnCommitAction,
    OnConflictAction,
    OverridingKind,
    RoleSpecType,
    RoleStmtType,
    SetOperation,
    SortByDir,
    SortByNulls,
    SqlValueFunctionOp,
    SubLinkType,
    TransactionStmtKind,
    VariableSetKind,
);

/// `turso! { Variant { field: Type, ... }, ... }`: the node types turso
/// reads (by their `NodeRef` variant) and the fields it reads of each, with
/// the type it gets. It defines `TURSO`, the list, and `read`, which reads
/// those fields of one node and records which were set.
macro_rules! turso {
    ($($variant:ident { $($field:ident: $t:ty),* $(,)? }),* $(,)?) => {
        const TURSO: &[(&str, &[&str])] = &[$((stringify!($variant), &[$(stringify!($field)),*])),*];

        fn read(node: NodeRef<'_>, seen: &mut Seen) {
            read_a_const(node, seen);
            match node {
                $(NodeRef::$variant(_node) => {
                    seen.variants.insert(stringify!($variant));
                    $(
                        let value: $t = _node.$field();
                        if value.is_set() {
                            seen.fields.insert((stringify!($variant), stringify!($field)));
                        }
                    )*
                })*
                _ => {}
            }
        }
    };
}

/// turso reads `A_Const`'s value as the value node pg_query.rs puts in
/// it, `Some(Val::Bsval(b)) => b.bsval`, and never meets a `BitString`
/// anywhere else: gram.y makes one only inside an `A_Const`
/// (`makeBitStringConst`, gram.y L18832). Here the value is in the
/// variant, so an `A_Const` with a `Bsval` counts as a `BitString` read.
fn read_a_const(node: NodeRef<'_>, seen: &mut Seen) {
    if let NodeRef::AConst(c) = node {
        if let Some(a_const::Val::Bsval(bsval)) = c.val() {
            seen.variants.insert("BitString");
            if bsval.is_set() {
                seen.fields.insert(("BitString", "bsval"));
            }
        }
    }
}

/// `enums! { Enum: Variant ...; ... }`: the enum variants turso names. It
/// defines `enum_variants`, which gives each with its value here and
/// whether `from_c` gives it back.
macro_rules! enums {
    ($($enum:ident: $($variant:ident)*;)*) => {
        fn enum_variants() -> Vec<(&'static str, &'static str, i32, bool)> {
            vec![$($(
                (
                    stringify!($enum),
                    stringify!($variant),
                    $enum::$variant as i32,
                    $enum::from_c($enum::$variant as i32) == Some($enum::$variant),
                ),
            )*)*]
        }
    };
}

turso! {
    AArrayExpr {
        elements: ListRef<'_>,
    },
    AConst {
        isnull: bool,
        location: i32,
        val: Option<a_const::Val<'_>>,
    },
    AExpr {
        kind: AExprKind,
        lexpr: Option<NodeRef<'_>>,
        name: ListRef<'_>,
        rexpr: Option<NodeRef<'_>>,
    },
    AIndices {
        is_slice: bool,
        lidx: Option<NodeRef<'_>>,
        uidx: Option<NodeRef<'_>>,
    },
    AIndirection {
        arg: Option<NodeRef<'_>>,
        indirection: ListRef<'_>,
    },
    AStar {},
    AccessPriv {
        cols: ListRef<'_>,
        priv_name: Option<&str>,
    },
    Alias {
        aliasname: Option<&str>,
        colnames: ListRef<'_>,
    },
    AlterDefaultPrivilegesStmt {
        action: Option<View<'_, GrantStmt>>,
    },
    AlterDomainStmt {},
    AlterEnumStmt {
        new_val: Option<&str>,
        new_val_is_after: bool,
        new_val_neighbor: Option<&str>,
        old_val: Option<&str>,
        skip_if_new_val_exists: bool,
        type_name: ListRef<'_>,
    },
    AlterPolicyStmt {
        policy_name: Option<&str>,
        qual: Option<NodeRef<'_>>,
        table: Option<View<'_, RangeVar>>,
        with_check: Option<NodeRef<'_>>,
    },
    AlterRoleStmt {},
    AlterSeqStmt {
        missing_ok: bool,
        options: ListRef<'_>,
        sequence: Option<View<'_, RangeVar>>,
    },
    AlterTableCmd {
        behavior: DropBehavior,
        def: Option<NodeRef<'_>>,
        missing_ok: bool,
        name: Option<&str>,
        newowner: Option<View<'_, RoleSpec>>,
        subtype: AlterTableType,
    },
    AlterTableStmt {
        cmds: ListRef<'_>,
        missing_ok: bool,
        objtype: ObjectType,
        relation: Option<View<'_, RangeVar>>,
    },
    BitString {
        bsval: &str,
    },
    BoolExpr {
        args: ListRef<'_>,
        boolop: BoolExprType,
    },
    Boolean {
        boolval: bool,
    },
    BooleanTest {
        arg: Option<NodeRef<'_>>,
        booltesttype: BoolTestType,
    },
    CaseExpr {
        arg: Option<NodeRef<'_>>,
        args: ListRef<'_>,
        defresult: Option<NodeRef<'_>>,
    },
    CaseWhen {
        expr: Option<NodeRef<'_>>,
        result: Option<NodeRef<'_>>,
    },
    CheckPointStmt {},
    ClusterStmt {},
    CoalesceExpr {
        args: ListRef<'_>,
    },
    CollateClause {
        arg: Option<NodeRef<'_>>,
        collname: ListRef<'_>,
    },
    ColumnDef {
        coll_clause: Option<View<'_, CollateClause>>,
        colname: Option<&str>,
        constraints: ListRef<'_>,
        is_not_null: bool,
        raw_default: Option<NodeRef<'_>>,
        type_name: Option<View<'_, TypeName>>,
    },
    ColumnRef {
        fields: ListRef<'_>,
        location: i32,
    },
    CommentStmt {
        comment: Option<&str>,
        object: Option<NodeRef<'_>>,
        objtype: ObjectType,
    },
    CommonTableExpr {
        aliascolnames: ListRef<'_>,
        ctematerialized: CteMaterialize,
        ctename: Option<&str>,
        ctequery: Option<NodeRef<'_>>,
        cycle_clause: Option<View<'_, CteCycleClause>>,
        search_clause: Option<View<'_, CteSearchClause>>,
    },
    CompositeTypeStmt {},
    Constraint {
        conname: Option<&str>,
        contype: ConstrType,
        deferrable: bool,
        fk_attrs: ListRef<'_>,
        fk_del_action: u8,
        fk_del_set_cols: ListRef<'_>,
        fk_matchtype: u8,
        fk_upd_action: u8,
        fk_with_period: bool,
        generated_kind: u8,
        generated_when: u8,
        including: ListRef<'_>,
        indexname: Option<&str>,
        indexspace: Option<&str>,
        initdeferred: bool,
        is_enforced: bool,
        is_no_inherit: bool,
        keys: ListRef<'_>,
        location: i32,
        nulls_not_distinct: bool,
        options: ListRef<'_>,
        pk_attrs: ListRef<'_>,
        pk_with_period: bool,
        pktable: Option<View<'_, RangeVar>>,
        raw_expr: Option<NodeRef<'_>>,
        skip_validation: bool,
        without_overlaps: bool,
    },
    CopyStmt {
        attlist: ListRef<'_>,
        filename: Option<&str>,
        is_from: bool,
        is_program: bool,
        options: ListRef<'_>,
        query: Option<NodeRef<'_>>,
        relation: Option<View<'_, RangeVar>>,
        where_clause: Option<NodeRef<'_>>,
    },
    CreateDomainStmt {
        coll_clause: Option<View<'_, CollateClause>>,
        constraints: ListRef<'_>,
        domainname: ListRef<'_>,
        type_name: Option<View<'_, TypeName>>,
    },
    CreateEnumStmt {
        type_name: ListRef<'_>,
        vals: ListRef<'_>,
    },
    CreateExtensionStmt {},
    CreateFunctionStmt {
        funcname: ListRef<'_>,
        is_procedure: bool,
        options: ListRef<'_>,
        parameters: ListRef<'_>,
        replace: bool,
        return_type: Option<View<'_, TypeName>>,
        sql_body: Option<NodeRef<'_>>,
    },
    CreatePolicyStmt {
        cmd_name: Option<&str>,
        permissive: bool,
        policy_name: Option<&str>,
        qual: Option<NodeRef<'_>>,
        roles: ListRef<'_>,
        table: Option<View<'_, RangeVar>>,
        with_check: Option<NodeRef<'_>>,
    },
    CreateRoleStmt {
        options: ListRef<'_>,
        role: Option<&str>,
        stmt_type: RoleStmtType,
    },
    CreateSchemaStmt {
        authrole: Option<View<'_, RoleSpec>>,
        if_not_exists: bool,
        schema_elts: ListRef<'_>,
        schemaname: Option<&str>,
    },
    CreateSeqStmt {
        if_not_exists: bool,
        options: ListRef<'_>,
        sequence: Option<View<'_, RangeVar>>,
    },
    CreateStmt {
        access_method: Option<&str>,
        if_not_exists: bool,
        inh_relations: ListRef<'_>,
        of_typename: Option<View<'_, TypeName>>,
        oncommit: OnCommitAction,
        options: ListRef<'_>,
        partbound: Option<View<'_, PartitionBoundSpec>>,
        partspec: Option<View<'_, PartitionSpec>>,
        relation: Option<View<'_, RangeVar>>,
        table_elts: ListRef<'_>,
        tablespacename: Option<&str>,
    },
    CreateTableAsStmt {
        if_not_exists: bool,
        into: Option<View<'_, IntoClause>>,
        objtype: ObjectType,
        query: Option<NodeRef<'_>>,
    },
    CreateTrigStmt {
        args: ListRef<'_>,
        columns: ListRef<'_>,
        events: i16,
        funcname: ListRef<'_>,
        isconstraint: bool,
        relation: Option<View<'_, RangeVar>>,
        replace: bool,
        row: bool,
        timing: i16,
        transition_rels: ListRef<'_>,
        trigname: Option<&str>,
        when_clause: Option<NodeRef<'_>>,
    },
    DeallocateStmt {
        isall: bool,
        name: Option<&str>,
    },
    DefElem {
        arg: Option<NodeRef<'_>>,
        defname: Option<&str>,
    },
    DeleteStmt {
        relation: Option<View<'_, RangeVar>>,
        returning_clause: Option<View<'_, ReturningClause>>,
        using_clause: ListRef<'_>,
        where_clause: Option<NodeRef<'_>>,
        with_clause: Option<View<'_, WithClause>>,
    },
    DiscardStmt {
        target: DiscardMode,
    },
    DropRoleStmt {
        missing_ok: bool,
        roles: ListRef<'_>,
    },
    DropStmt {
        behavior: DropBehavior,
        missing_ok: bool,
        objects: ListRef<'_>,
        remove_type: ObjectType,
    },
    ExecuteStmt {
        name: Option<&str>,
        params: ListRef<'_>,
    },
    ExplainStmt {
        options: ListRef<'_>,
        query: Option<NodeRef<'_>>,
    },
    Float {
        fval: &str,
    },
    FuncCall {
        agg_distinct: bool,
        agg_filter: Option<NodeRef<'_>>,
        agg_order: ListRef<'_>,
        agg_star: bool,
        agg_within_group: bool,
        args: ListRef<'_>,
        func_variadic: bool,
        funcname: ListRef<'_>,
        over: Option<View<'_, WindowDef>>,
    },
    FunctionParameter {
        arg_type: Option<View<'_, TypeName>>,
        defexpr: Option<NodeRef<'_>>,
        mode: FunctionParameterMode,
        name: Option<&str>,
    },
    GrantRoleStmt {
        behavior: DropBehavior,
        granted_roles: ListRef<'_>,
        grantee_roles: ListRef<'_>,
        grantor: Option<View<'_, RoleSpec>>,
        is_grant: bool,
        opt: ListRef<'_>,
    },
    GrantStmt {
        grant_option: bool,
        grantees: ListRef<'_>,
        grantor: Option<View<'_, RoleSpec>>,
        is_grant: bool,
        objects: ListRef<'_>,
        objtype: ObjectType,
        privileges: ListRef<'_>,
        targtype: GrantTargetType,
    },
    IndexElem {
        collation: ListRef<'_>,
        expr: Option<NodeRef<'_>>,
        name: Option<&str>,
        nulls_ordering: SortByNulls,
        opclass: ListRef<'_>,
        opclassopts: ListRef<'_>,
        ordering: SortByDir,
    },
    IndexStmt {
        access_method: Option<&str>,
        idxname: Option<&str>,
        if_not_exists: bool,
        index_including_params: ListRef<'_>,
        index_params: ListRef<'_>,
        nulls_not_distinct: bool,
        options: ListRef<'_>,
        relation: Option<View<'_, RangeVar>>,
        table_space: Option<&str>,
        unique: bool,
        where_clause: Option<NodeRef<'_>>,
    },
    InferClause {
        conname: Option<&str>,
        index_elems: ListRef<'_>,
        where_clause: Option<NodeRef<'_>>,
    },
    InsertStmt {
        cols: ListRef<'_>,
        on_conflict_clause: Option<View<'_, OnConflictClause>>,
        r#override: OverridingKind,
        relation: Option<View<'_, RangeVar>>,
        returning_clause: Option<View<'_, ReturningClause>>,
        select_stmt: Option<NodeRef<'_>>,
        with_clause: Option<View<'_, WithClause>>,
    },
    Integer {
        ival: i32,
    },
    IntoClause {
        access_method: Option<&str>,
        col_names: ListRef<'_>,
        on_commit: OnCommitAction,
        options: ListRef<'_>,
        rel: Option<View<'_, RangeVar>>,
        skip_data: bool,
        table_space_name: Option<&str>,
    },
    JoinExpr {
        alias: Option<View<'_, Alias>>,
        is_natural: bool,
        join_using_alias: Option<View<'_, Alias>>,
        jointype: JoinType,
        larg: Option<NodeRef<'_>>,
        quals: Option<NodeRef<'_>>,
        rarg: Option<NodeRef<'_>>,
        using_clause: ListRef<'_>,
    },
    List {
        items: ListRef<'_>,
    },
    LockStmt {
        mode: i32,
        nowait: bool,
    },
    MergeStmt {
        returning_clause: Option<View<'_, ReturningClause>>,
    },
    MinMaxExpr {
        args: ListRef<'_>,
        op: MinMaxOp,
    },
    MultiAssignRef {
        colno: i32,
        source: Option<NodeRef<'_>>,
    },
    NamedArgExpr {
        arg: Option<NodeRef<'_>>,
    },
    NullTest {
        arg: Option<NodeRef<'_>>,
        nulltesttype: NullTestType,
    },
    ObjectWithArgs {
        args_unspecified: bool,
        objargs: ListRef<'_>,
        objname: ListRef<'_>,
    },
    OnConflictClause {
        action: OnConflictAction,
        infer: Option<View<'_, InferClause>>,
        target_list: ListRef<'_>,
        where_clause: Option<NodeRef<'_>>,
    },
    ParamRef {
        location: i32,
        number: i32,
    },
    PrepareStmt {
        argtypes: ListRef<'_>,
        name: Option<&str>,
        query: Option<NodeRef<'_>>,
    },
    RangeFunction {
        alias: Option<View<'_, Alias>>,
        coldeflist: ListRef<'_>,
        functions: ListRef<'_>,
        lateral: bool,
        ordinality: bool,
    },
    RangeSubselect {
        alias: Option<View<'_, Alias>>,
        lateral: bool,
        subquery: Option<NodeRef<'_>>,
    },
    RangeVar {
        alias: Option<View<'_, Alias>>,
        catalogname: Option<&str>,
        location: i32,
        relname: Option<&str>,
        relpersistence: u8,
        schemaname: Option<&str>,
    },
    RawStmt {
        stmt: Option<NodeRef<'_>>,
        stmt_location: i32,
    },
    RefreshMatViewStmt {
        relation: Option<View<'_, RangeVar>>,
        skip_data: bool,
    },
    ReindexStmt {},
    RenameStmt {
        missing_ok: bool,
        newname: Option<&str>,
        relation: Option<View<'_, RangeVar>>,
        relation_type: ObjectType,
        rename_type: ObjectType,
        subname: Option<&str>,
    },
    ResTarget {
        indirection: ListRef<'_>,
        name: Option<&str>,
        val: Option<NodeRef<'_>>,
    },
    ReturnStmt {},
    ReturningClause {
        exprs: ListRef<'_>,
        options: ListRef<'_>,
    },
    RoleSpec {
        rolename: Option<&str>,
        roletype: RoleSpecType,
    },
    RowExpr {
        args: ListRef<'_>,
    },
    SelectStmt {
        all: bool,
        distinct_clause: ListRef<'_>,
        from_clause: ListRef<'_>,
        group_clause: ListRef<'_>,
        having_clause: Option<NodeRef<'_>>,
        into_clause: Option<View<'_, IntoClause>>,
        larg: Option<View<'_, SelectStmt>>,
        limit_count: Option<NodeRef<'_>>,
        limit_offset: Option<NodeRef<'_>>,
        limit_option: LimitOption,
        locking_clause: ListRef<'_>,
        op: SetOperation,
        rarg: Option<View<'_, SelectStmt>>,
        sort_clause: ListRef<'_>,
        target_list: ListRef<'_>,
        values_lists: ListRef<'_>,
        where_clause: Option<NodeRef<'_>>,
        window_clause: ListRef<'_>,
        with_clause: Option<View<'_, WithClause>>,
    },
    SetToDefault {},
    SortBy {
        node: Option<NodeRef<'_>>,
        sortby_dir: SortByDir,
        sortby_nulls: SortByNulls,
        use_op: ListRef<'_>,
    },
    SqlvalueFunction {
        op: SqlValueFunctionOp,
        typmod: i32,
    },
    String {
        sval: &str,
    },
    SubLink {
        oper_name: ListRef<'_>,
        sub_link_type: SubLinkType,
        subselect: Option<NodeRef<'_>>,
        testexpr: Option<NodeRef<'_>>,
    },
    TableLikeClause {},
    TransactionStmt {
        chain: bool,
        kind: TransactionStmtKind,
        options: ListRef<'_>,
        savepoint_name: Option<&str>,
    },
    TruncateStmt {
        behavior: DropBehavior,
        relations: ListRef<'_>,
        restart_seqs: bool,
    },
    TypeCast {
        arg: Option<NodeRef<'_>>,
        location: i32,
        type_name: Option<View<'_, TypeName>>,
    },
    TypeName {
        array_bounds: ListRef<'_>,
        location: i32,
        names: ListRef<'_>,
        pct_type: bool,
        setof: bool,
        typemod: i32,
        typmods: ListRef<'_>,
    },
    UpdateStmt {
        from_clause: ListRef<'_>,
        relation: Option<View<'_, RangeVar>>,
        returning_clause: Option<View<'_, ReturningClause>>,
        target_list: ListRef<'_>,
        where_clause: Option<NodeRef<'_>>,
        with_clause: Option<View<'_, WithClause>>,
    },
    VacuumStmt {
        is_vacuumcmd: bool,
    },
    VariableSetStmt {
        args: ListRef<'_>,
        is_local: bool,
        kind: VariableSetKind,
        name: Option<&str>,
    },
    VariableShowStmt {
        name: Option<&str>,
    },
    ViewStmt {
        view: Option<View<'_, RangeVar>>,
    },
    WindowDef {
        end_offset: Option<NodeRef<'_>>,
        frame_options: i32,
        name: Option<&str>,
        order_clause: ListRef<'_>,
        partition_clause: ListRef<'_>,
        refname: Option<&str>,
        start_offset: Option<NodeRef<'_>>,
    },
    WithClause {
        ctes: ListRef<'_>,
        recursive: bool,
    },
}

enums! {
    AExprKind: AexprBetween AexprBetweenSym AexprDistinct AexprIlike AexprIn AexprLike
        AexprNotBetween AexprNotBetweenSym AexprNotDistinct AexprNullif AexprOp AexprOpAll
        AexprOpAny AexprSimilar;
    AlterTableType: AtAddColumn AtAddConstraint AtAlterColumnType AtChangeOwner AtClusterOn
        AtColumnDefault AtDisableRowSecurity AtDropCluster AtDropColumn AtDropNotNull
        AtEnableRowSecurity AtForceRowSecurity AtNoForceRowSecurity AtSetCompression
        AtSetNotNull AtSetStatistics AtSetStorage;
    BoolExprType: AndExpr NotExpr OrExpr;
    BoolTestType: IsFalse IsNotFalse IsNotTrue IsNotUnknown IsTrue IsUnknown;
    ConstrType: ConstrAttrDeferrable ConstrAttrDeferred ConstrAttrImmediate
        ConstrAttrNotDeferrable ConstrCheck ConstrDefault ConstrExclusion ConstrForeign
        ConstrGenerated ConstrIdentity ConstrNotnull ConstrNull ConstrPrimary ConstrUnique;
    CteMaterialize: Always Default Never;
    DiscardMode: DiscardAll DiscardPlans DiscardSequences DiscardTemp;
    DropBehavior: DropCascade;
    FunctionParameterMode: FuncParamDefault FuncParamIn FuncParamInout FuncParamOut
        FuncParamTable FuncParamVariadic Undefined;
    GrantTargetType: AclTargetAllInSchema AclTargetObject;
    JoinType: JoinFull JoinInner JoinLeft JoinRight;
    LimitOption: WithTies;
    MinMaxOp: IsGreatest IsLeast;
    NullTestType: IsNotNull IsNull;
    ObjectType: ObjectAttribute ObjectColumn ObjectDatabase ObjectDomain ObjectDomconstraint
        ObjectExtension ObjectFunction ObjectIndex ObjectMatview ObjectPolicy
        ObjectProcedure ObjectRole ObjectRoutine ObjectSchema ObjectSequence
        ObjectTabconstraint ObjectTable ObjectTrigger ObjectType ObjectView;
    OnCommitAction: OncommitDeleteRows OncommitDrop;
    OnConflictAction: OnconflictNothing OnconflictUpdate;
    OverridingKind: OverridingSystemValue OverridingUserValue;
    RoleSpecType: RolespecCstring RolespecCurrentRole RolespecCurrentUser RolespecPublic
        RolespecSessionUser;
    RoleStmtType: RolestmtGroup RolestmtRole RolestmtUser;
    SetOperation: SetopExcept SetopIntersect SetopNone SetopUnion;
    SortByDir: SortbyAsc SortbyDesc SortbyUsing;
    SortByNulls: SortbyNullsFirst SortbyNullsLast;
    SqlValueFunctionOp: SvfopCurrentCatalog SvfopCurrentDate SvfopCurrentRole
        SvfopCurrentSchema SvfopCurrentTime SvfopCurrentTimeN SvfopCurrentTimestamp
        SvfopCurrentTimestampN SvfopCurrentUser SvfopLocaltime SvfopLocaltimeN
        SvfopLocaltimestamp SvfopLocaltimestampN SvfopSessionUser SvfopUser;
    SubLinkType: AllSublink AnySublink ArraySublink ExistsSublink ExprSublink
        MultiexprSublink RowcompareSublink;
    TransactionStmtKind: TransStmtBegin TransStmtCommit TransStmtCommitPrepared
        TransStmtPrepare TransStmtRelease TransStmtRollback TransStmtRollbackPrepared
        TransStmtRollbackTo TransStmtSavepoint TransStmtStart;
    VariableSetKind: VarReset VarResetAll VarSetCurrent VarSetDefault VarSetMulti
        VarSetValue;
}

/// Fields that gram.y never sets in a raw parse tree, so no statement can
/// give them a value; turso reads them all the same.
const NEVER_SET: &[(&str, &str)] = &[
    // columnDef and the other ColumnDef makers set it to false (gram.y
    // L3824, L3846, L3865, L14119); only parse analysis sets it.
    ("ColumnDef", "is_not_null"),
];

/// Statements that reach every node type in `TURSO` and give every field
/// a value. A raw parse is all they need, so some are not valid for
/// PostgreSQL's parse analysis.
const SQL: &[&str] = &[
    // Expressions.
    "SELECT ARRAY[1, 2], a[1:2], b[3], (c).f, t.*, 'x' COLLATE \"C\", d::int[], \
     e::numeric(10, 2), $1, -1.5, true, B'101', X'1F', NULL FROM cat.s.t AS t (x, y)",
    "SELECT CASE a WHEN 1 THEN 'x' ELSE 'y' END, COALESCE(a, b), GREATEST(a, b), \
     LEAST(a, b), ROW(a, b), (a, b) = (SELECT 1, 2), a = ANY (SELECT 1), \
     a < ALL (SELECT 1), EXISTS (SELECT 1), ARRAY(SELECT 1), (SELECT 1), a IN (1, 2), \
     CURRENT_TIMESTAMP(3), CURRENT_DATE, a IS NOT TRUE, a IS UNKNOWN, \
     a IS NOT NULL AND NOT b OR c IS NULL FROM t",
    "SELECT count(DISTINCT a) FILTER (WHERE a > 0) OVER (w ORDER BY b), \
     string_agg(a, ',' ORDER BY b), percentile_cont(0.5) WITHIN GROUP (ORDER BY a), \
     f(VARIADIC ARRAY[1]), f(x => 1), count(*) FROM t",
    // SELECT.
    "SELECT * FROM t",
    "SELECT DISTINCT ON (a) a FROM t WHERE a > 1 GROUP BY a HAVING count(*) > 1 \
     WINDOW w AS (PARTITION BY a ORDER BY b ROWS BETWEEN 1 PRECEDING AND 2 FOLLOWING) \
     ORDER BY a DESC NULLS LAST, b USING < LIMIT 10 OFFSET 5 FOR UPDATE",
    "SELECT a FROM t1 UNION ALL SELECT b FROM t2",
    "SELECT a FROM t1 INTERSECT SELECT a FROM t2 EXCEPT SELECT 1",
    "WITH RECURSIVE c (n) AS MATERIALIZED (SELECT 1 UNION ALL SELECT n + 1 FROM c) \
     SEARCH DEPTH FIRST BY n SET ord CYCLE n SET is_cycle USING path SELECT * FROM c",
    "SELECT * FROM t1 NATURAL JOIN t2, t3 LEFT JOIN t4 USING (id) AS j, \
     (t5 FULL JOIN t6 ON t5.a = t6.a) AS jj (x), t7 RIGHT JOIN t8 ON true",
    "SELECT * FROM LATERAL generate_series(1, 2) WITH ORDINALITY AS g (n, o), \
     LATERAL (SELECT 1) AS sub, f(1) AS x (a int), ROWS FROM (f(1), g(2)) AS r",
    "SELECT a INTO TEMP t2 FROM t",
    "VALUES (1, 2), (3, 4)",
    "SELECT a FROM t ORDER BY a FETCH FIRST 3 ROWS WITH TIES",
    "SELECT 1; SELECT 2",
    // DML.
    "WITH w AS (SELECT 1) INSERT INTO s.t AS x (a, b[1], c.d) OVERRIDING SYSTEM VALUE \
     SELECT 1, 2, 3 ON CONFLICT (a COLLATE \"C\" text_pattern_ops) WHERE a > 0 \
     DO UPDATE SET b = excluded.b, (c, d) = (1, 2) WHERE x.b < 3 \
     RETURNING WITH (OLD AS o) *",
    "INSERT INTO t VALUES (1) ON CONFLICT ON CONSTRAINT c DO NOTHING",
    "WITH w AS (SELECT 1) UPDATE s.t SET a = DEFAULT, b[1] = 2 FROM u \
     WHERE t.id = u.id RETURNING *",
    "WITH w AS (SELECT 1) DELETE FROM t USING u WHERE t.a = u.a RETURNING t.a",
    "MERGE INTO t USING u ON t.a = u.a WHEN MATCHED THEN DELETE RETURNING *",
    // Tables.
    "CREATE UNLOGGED TABLE IF NOT EXISTS s.t (\
       a int COLLATE \"C\" NOT NULL DEFAULT 1 CHECK (a > 0) NO INHERIT, \
       b text GENERATED ALWAYS AS (a::text) STORED, \
       c int GENERATED BY DEFAULT AS IDENTITY (START 1), \
       d int REFERENCES p (x) MATCH FULL ON DELETE SET NULL (d) ON UPDATE CASCADE \
         DEFERRABLE INITIALLY DEFERRED, \
       CONSTRAINT pk PRIMARY KEY (a) INCLUDE (b) WITH (fillfactor = 70) \
         USING INDEX TABLESPACE ts, \
       CONSTRAINT fk FOREIGN KEY (d) REFERENCES p DEFERRABLE INITIALLY DEFERRED, \
       UNIQUE NULLS NOT DISTINCT (b), \
       EXCLUDE USING gist (c WITH =), \
       LIKE other INCLUDING ALL, \
       FOREIGN KEY (a, PERIOD b) REFERENCES p (x, PERIOD y), \
       UNIQUE (a, b WITHOUT OVERLAPS), \
       CHECK (a > 0) NOT ENFORCED) \
     INHERITS (p) PARTITION BY RANGE (a) USING heap WITH (fillfactor = 70) TABLESPACE ts",
    "CREATE TEMP TABLE tt (a int) ON COMMIT DROP",
    "CREATE TABLE t2 OF mytype",
    "CREATE TABLE p1 PARTITION OF p FOR VALUES FROM (1) TO (10)",
    "CREATE TEMP TABLE x (a) USING heap WITH (fillfactor = 70) ON COMMIT DELETE ROWS \
     TABLESPACE ts AS SELECT 1 WITH NO DATA",
    "CREATE TABLE IF NOT EXISTS y AS SELECT 1",
    "CREATE MATERIALIZED VIEW mv AS SELECT 1",
    "ALTER TABLE IF EXISTS s.t ADD COLUMN e int, DROP COLUMN IF EXISTS f CASCADE, \
     ALTER COLUMN a TYPE bigint USING a::bigint, ALTER COLUMN a SET DEFAULT 2, \
     ALTER COLUMN a DROP NOT NULL, ALTER COLUMN a SET NOT NULL, \
     ALTER COLUMN a SET STATISTICS 100, ALTER COLUMN a SET STORAGE PLAIN, \
     ALTER COLUMN a SET COMPRESSION pglz, ADD CONSTRAINT c CHECK (a > 0) NOT VALID, \
     OWNER TO CURRENT_USER, CLUSTER ON idx, SET WITHOUT CLUSTER, \
     ENABLE ROW LEVEL SECURITY, DISABLE ROW LEVEL SECURITY, \
     FORCE ROW LEVEL SECURITY, NO FORCE ROW LEVEL SECURITY",
    "ALTER TABLE t ADD CONSTRAINT u UNIQUE USING INDEX idx",
    "ALTER TABLE t OWNER TO SESSION_USER",
    "ALTER TABLE t OWNER TO CURRENT_ROLE",
    "ALTER TABLE IF EXISTS t RENAME COLUMN a TO b",
    "ALTER SEQUENCE IF EXISTS s INCREMENT BY 2",
    "CREATE UNIQUE INDEX IF NOT EXISTS i ON s.t USING btree ((a + 1), \
     b text_pattern_ops (siglen = 4) DESC NULLS LAST, c COLLATE \"C\") INCLUDE (d) \
     NULLS NOT DISTINCT WITH (fillfactor = 70) TABLESPACE ts WHERE a > 0",
    "CREATE VIEW v AS SELECT 1",
    "REFRESH MATERIALIZED VIEW mv WITH NO DATA",
    "TRUNCATE t, u RESTART IDENTITY CASCADE",
    "DROP TABLE IF EXISTS t CASCADE",
    "DROP FUNCTION f, g(int)",
    "COMMENT ON TABLE t IS 'c'",
    // Schemas, sequences, types, functions, triggers, policies.
    "CREATE SCHEMA IF NOT EXISTS s AUTHORIZATION u",
    "CREATE SCHEMA s CREATE TABLE t (a int) CREATE VIEW v AS SELECT 1 \
     CREATE INDEX i ON t (a) CREATE SEQUENCE q \
     CREATE TRIGGER tr AFTER INSERT ON t EXECUTE FUNCTION f() GRANT SELECT ON t TO u",
    "CREATE SEQUENCE IF NOT EXISTS s.q START 1 INCREMENT 1.5",
    "CREATE DOMAIN d AS int COLLATE \"C\" CHECK (VALUE > 0)",
    "ALTER DOMAIN d SET NOT NULL",
    "CREATE TYPE e AS ENUM ('a', 'b')",
    "ALTER TYPE e ADD VALUE IF NOT EXISTS 'x' AFTER 'y'",
    "ALTER TYPE e RENAME VALUE 'a' TO 'b'",
    "CREATE TYPE c AS (a int)",
    "CREATE EXTENSION e",
    "CREATE OR REPLACE FUNCTION f(a int, OUT b int, INOUT c int DEFAULT 1, \
     VARIADIC d int[]) RETURNS SETOF int LANGUAGE sql AS 'SELECT 1'",
    "CREATE FUNCTION g(x t.c%TYPE) RETURNS TABLE (y int) BEGIN ATOMIC SELECT 1; END",
    "CREATE FUNCTION h() RETURNS int RETURN 1",
    "CREATE PROCEDURE p() LANGUAGE sql AS ''",
    "CREATE OR REPLACE TRIGGER tg AFTER UPDATE OF a ON t \
     REFERENCING NEW TABLE AS nt FOR EACH ROW WHEN (true) EXECUTE FUNCTION f('x')",
    "CREATE CONSTRAINT TRIGGER ct AFTER INSERT ON t DEFERRABLE FOR EACH ROW \
     EXECUTE FUNCTION f()",
    "CREATE TRIGGER bt BEFORE DELETE ON t EXECUTE FUNCTION f()",
    "CREATE POLICY p ON t AS RESTRICTIVE FOR SELECT TO u USING (true) WITH CHECK (true)",
    "CREATE POLICY q ON t USING (true)",
    "ALTER POLICY p ON t USING (true) WITH CHECK (true)",
    // Roles and privileges.
    "CREATE ROLE r WITH LOGIN",
    "CREATE USER u",
    "CREATE GROUP g",
    "ALTER ROLE r WITH SUPERUSER",
    "DROP ROLE IF EXISTS r",
    "GRANT r TO u WITH ADMIN OPTION GRANTED BY g",
    "REVOKE ADMIN OPTION FOR r FROM u CASCADE",
    "GRANT SELECT (a) ON t TO u WITH GRANT OPTION GRANTED BY g",
    "GRANT ALL ON ALL TABLES IN SCHEMA s TO PUBLIC",
    "ALTER DEFAULT PRIVILEGES GRANT SELECT ON TABLES TO u",
    // Utility statements.
    "COPY s.t (a, b) FROM PROGRAM 'cat' WITH (FORMAT csv) WHERE a > 0",
    "COPY (SELECT 1) TO '/tmp/f'",
    "PREPARE p (int) AS SELECT $1",
    "EXECUTE p (1)",
    "DEALLOCATE ALL",
    "DEALLOCATE p",
    "DISCARD ALL",
    "DISCARD PLANS",
    "DISCARD SEQUENCES",
    "DISCARD TEMP",
    "EXPLAIN (ANALYZE) SELECT 1",
    "LOCK TABLE t IN SHARE MODE NOWAIT",
    "CHECKPOINT",
    "CLUSTER",
    "REINDEX TABLE t",
    "VACUUM t",
    "ANALYZE t",
    "BEGIN ISOLATION LEVEL SERIALIZABLE",
    "START TRANSACTION",
    "COMMIT AND CHAIN",
    "ROLLBACK",
    "SAVEPOINT s",
    "RELEASE s",
    "ROLLBACK TO s",
    "PREPARE TRANSACTION 'x'",
    "COMMIT PREPARED 'x'",
    "ROLLBACK PREPARED 'x'",
    "SET LOCAL a = 1",
    "SET a TO DEFAULT",
    "SET a FROM CURRENT",
    "SET TRANSACTION ISOLATION LEVEL SERIALIZABLE",
    "RESET a",
    "RESET ALL",
    "SHOW a",
];

fn parse(sql: &str) -> ParseOutput {
    pg_parser::parse(sql, &ParseOptions::default())
        .unwrap_or_else(|f| panic!("{sql}: {}", f.error.message))
}

/// The statements of a parse, as the view gives them; every element of
/// the list is one.
fn statements(out: &ParseOutput) -> Vec<View<'_, RawStmt>> {
    let statements: Vec<_> = out.statements().collect();
    assert_eq!(statements.len(), ListRef::new(&out.ast, out.stmts).len());
    statements
}

#[test]
fn the_statements_reach_every_node_type_and_field_turso_reads() {
    let mut seen = Seen::default();
    for sql in SQL {
        let out = parse(sql);
        for stmt in statements(&out) {
            for node in NodeRef::from(stmt).descendants() {
                read(node, &mut seen);
            }
        }
    }
    let mut missing = Vec::new();
    for &(variant, fields) in TURSO {
        if !seen.variants.contains(variant) {
            missing.push(variant.to_owned());
        }
        for &field in fields {
            let set = seen.fields.contains(&(variant, field));
            if NEVER_SET.contains(&(variant, field)) {
                assert!(!set, "{variant}.{field} is set after all");
            } else if !set {
                missing.push(format!("{variant}.{field}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "never reached, or never set: {missing:?}"
    );
    assert_eq!(TURSO.len(), 105);
    assert_eq!(TURSO.iter().map(|(_, f)| f.len()).sum::<usize>(), 380);
}

#[test]
fn every_enum_variant_turso_names_has_its_c_value() {
    let variants = enum_variants();
    for &(e, v, value, round_trip) in &variants {
        assert!(round_trip, "{e}::{v}: from_c");
        let meta = ENUMS.iter().find(|m| m.rust_name == e).unwrap();
        let enumerator = meta.enumerators.iter().find(|x| x.rust_name == v).unwrap();
        // tests/enum_values.rs in pg-ast compares these with cc.
        assert_eq!(enumerator.value, value, "{e}::{v}");
        // The one variant turso names that is not C's: C has no zero
        // enumerator for the parameter mode, so pg-ast's enum keeps 0 for
        // makeNode's fill, and turso's match lists it
        // (postgres/parser/create_function.rs L438).
        let synthetic = (e, v, value) == ("FunctionParameterMode", "Undefined", 0);
        assert!(
            enumerator.c_name.is_some() || synthetic,
            "{e}::{v} is a C enumerator"
        );
    }
    assert_eq!(variants.len(), 161);
}

/// The statement of a one-statement parse.
fn only_statement(out: &ParseOutput) -> NodeRef<'_> {
    let stmts = statements(out);
    assert_eq!(stmts.len(), 1);
    stmts[0].stmt().expect("a statement")
}

/// The names of a `ColumnRef`, or of a list of `String`s.
fn names(list: ListRef<'_>) -> Vec<&str> {
    list.iter()
        .map(|n| match n {
            Some(NodeRef::String(s)) => s.sval(),
            Some(NodeRef::AStar(_)) => "*",
            other => panic!("not a name: {other:?}"),
        })
        .collect()
}

/// The accessors read the fields turso expects, with the values PostgreSQL
/// gives them.
#[test]
fn accessors_give_what_turso_reads() {
    let sql = "SELECT a, t.b AS c FROM s.t WHERE a > 1 ORDER BY a DESC LIMIT 5";
    let out = parse(sql);
    let Some(stmt) = statements(&out).first().copied() else {
        panic!("no statement");
    };
    assert_eq!((stmt.stmt_location(), stmt.stmt_len()), (0, 0));
    let Some(NodeRef::SelectStmt(select)) = stmt.stmt() else {
        panic!("not a SELECT");
    };
    assert_eq!(select.op(), SetOperation::SetopNone);
    assert_eq!(select.limit_option(), LimitOption::Count);
    assert!(select.distinct_clause().is_empty());
    let targets: Vec<(Option<&str>, Vec<&str>)> = select
        .target_list()
        .iter()
        .map(|t| match t {
            Some(NodeRef::ResTarget(t)) => match t.val() {
                Some(NodeRef::ColumnRef(c)) => (t.name(), names(c.fields())),
                other => panic!("not a column: {other:?}"),
            },
            other => panic!("not a ResTarget: {other:?}"),
        })
        .collect();
    assert_eq!(targets, [(None, vec!["a"]), (Some("c"), vec!["t", "b"])]);
    let Some(Some(NodeRef::RangeVar(rel))) = select.from_clause().first() else {
        panic!("no table");
    };
    assert_eq!(
        (rel.catalogname(), rel.schemaname(), rel.relname()),
        (None, Some("s"), Some("t"))
    );
    assert_eq!(
        (rel.location(), rel.relpersistence(), rel.inh()),
        (24, b'p', true)
    );
    let Some(NodeRef::AExpr(cmp)) = select.where_clause() else {
        panic!("no WHERE");
    };
    assert_eq!(cmp.kind(), AExprKind::AexprOp);
    assert_eq!(names(cmp.name()), [">"]);
    let Some(NodeRef::AConst(one)) = cmp.rexpr() else {
        panic!("no constant");
    };
    assert_eq!(
        (one.val(), one.location()),
        (Some(a_const::Val::Ival(1)), 38)
    );
    let Some(Some(NodeRef::SortBy(order))) = select.sort_clause().first() else {
        panic!("no ORDER BY");
    };
    assert_eq!(order.sortby_dir(), SortByDir::SortbyDesc);
    assert_eq!(order.sortby_nulls(), SortByNulls::SortbyNullsDefault);
    let Some(NodeRef::AConst(limit)) = select.limit_count() else {
        panic!("no LIMIT");
    };
    assert_eq!(limit.val(), Some(a_const::Val::Ival(5)));

    // `SELECT DISTINCT`'s list holds one NULL (decision D33); pg_query.rs
    // has `[Node { node: None }]` there.
    let out = parse("SELECT DISTINCT a FROM t");
    let NodeRef::SelectStmt(select) = only_statement(&out) else {
        panic!("not a SELECT");
    };
    let distinct = select.distinct_clause();
    assert_eq!(distinct.len(), 1);
    assert!(matches!(distinct.first(), Some(None)));
    assert_eq!(distinct.iter().flatten().count(), 0);

    // C's values: SETOP_UNION is 1 and LIMIT_OPTION_WITH_TIES 1, where the
    // protobuf numbers are 2 and 3.
    let out = parse("SELECT 1 UNION ALL SELECT 2");
    let NodeRef::SelectStmt(select) = only_statement(&out) else {
        panic!("not a SELECT");
    };
    assert_eq!(
        (select.op(), select.op() as i32, select.all()),
        (SetOperation::SetopUnion, 1, true)
    );
    assert!(select.larg().is_some() && select.rarg().is_some());
    let out = parse("SELECT a FROM t ORDER BY a FETCH FIRST 1 ROW WITH TIES");
    let NodeRef::SelectStmt(select) = only_statement(&out) else {
        panic!("not a SELECT");
    };
    assert_eq!(select.limit_option(), LimitOption::WithTies);
    assert_eq!(select.limit_option() as i32, 1);

    // The statement spans, from the RawStmts as from ParseOutput.
    let out = parse("SELECT 1; SELECT 2 ;");
    let spans: Vec<(i32, i32)> = statements(&out)
        .iter()
        .map(|s| (s.stmt_location(), s.stmt_len()))
        .collect();
    assert_eq!(spans, out.stmt_spans());
    assert_eq!(spans, [(0, 8), (10, 9)]);
}

/// `policy_condition.rs` (turso, L16-L36 and L138-L166): copy a policy's
/// condition, drop the table names from its column references, and put it
/// in a new `SELECT` to print it. pg_query.rs builds `SelectStmt { op:
/// SetopNone as i32, limit_option: LimitOption::Default as i32, .. }`;
/// here `SelectStmt::default()` is `makeNode(SelectStmt)`, whose `op` and
/// `limitOption` are 0: `SETOP_NONE` and `LIMIT_OPTION_COUNT`.
#[test]
fn a_new_select_around_a_copied_condition() {
    let mut out = parse("CREATE POLICY p ON t USING (t.a > 1 AND s.t.b < 2)");
    let qual = match only_statement(&out) {
        NodeRef::CreatePolicyStmt(p) => p.qual().expect("a condition").id(),
        other => panic!("not CREATE POLICY: {other:?}"),
    };
    let ast = &mut out.ast;
    let copy = ast.copy_subtree(qual).expect("short lists");
    let columns: Vec<Id<ColumnRef>> = ast
        .view(copy)
        .unwrap()
        .descendants()
        .filter_map(|n| match n {
            NodeRef::ColumnRef(c) => Some(c.id()),
            _ => None,
        })
        .collect();
    for c in columns {
        let fields = ast.get(c).fields;
        let len = ast.lists().len(fields) as i32;
        let last = ast.lists_mut().list_copy_tail(fields, len - 1).unwrap();
        ast.get_mut(c).fields = last;
    }
    let target = ast.alloc(ResTarget {
        val: Some(copy),
        location: Loc(-1),
        ..ResTarget::default()
    });
    let target_list = ast.lists_mut().list_make(&[Some(target.node())]);
    let select = ast.alloc(SelectStmt {
        target_list,
        ..SelectStmt::default()
    });

    let select = View::new(&out.ast, select).unwrap();
    assert_eq!(select.op(), SetOperation::SetopNone);
    assert_eq!(select.limit_option(), LimitOption::Count);
    assert!(select.limit_count().is_none() && select.limit_offset().is_none());
    let Some(Some(NodeRef::ResTarget(target))) = select.target_list().first() else {
        panic!("no target");
    };
    let column_names = |root: NodeRef<'_>| -> Vec<Vec<String>> {
        root.descendants()
            .filter_map(|n| match n {
                NodeRef::ColumnRef(c) => {
                    Some(names(c.fields()).into_iter().map(str::to_owned).collect())
                }
                _ => None,
            })
            .collect()
    };
    assert_eq!(column_names(target.val().unwrap()), [["a"], ["b"]]);
    // The policy's own condition is unchanged.
    let original = out.ast.view(qual).unwrap();
    assert_eq!(
        column_names(original),
        [vec!["t", "a"], vec!["s", "t", "b"]]
    );
}

/// `translator.rs` (turso, L10797-L10864): put the schema's name into each
/// element of `CREATE SCHEMA` that has none.
#[test]
fn schema_names_put_into_create_schema_elements() {
    let mut out = parse(
        "CREATE SCHEMA s CREATE TABLE t (a int) CREATE VIEW s.v AS SELECT 1 \
         CREATE SEQUENCE q",
    );
    let (schema, relations) = match only_statement(&out) {
        NodeRef::CreateSchemaStmt(c) => {
            let relations: Vec<Id<RangeVar>> = c
                .schema_elts()
                .iter()
                .filter_map(|e| match e? {
                    NodeRef::CreateStmt(t) => t.relation(),
                    NodeRef::ViewStmt(v) => v.view(),
                    NodeRef::CreateSeqStmt(q) => q.sequence(),
                    _ => None,
                })
                .map(|r| r.id())
                .collect();
            (c.schemaname().unwrap().to_owned(), relations)
        }
        other => panic!("not CREATE SCHEMA: {other:?}"),
    };
    assert_eq!(relations.len(), 3);
    for rel in &relations {
        if out.ast.get(*rel).schemaname.is_none() {
            let name = out.ast.strs_mut().push(&schema).unwrap();
            out.ast.get_mut(*rel).schemaname = Some(name);
        }
    }
    let names: Vec<(Option<&str>, Option<&str>)> = relations
        .iter()
        .map(|&r| {
            let r = View::new(&out.ast, r).unwrap();
            (r.schemaname(), r.relname())
        })
        .collect();
    assert_eq!(
        names,
        [
            (Some("s"), Some("t")),
            (Some("s"), Some("v")),
            (Some("s"), Some("q"))
        ]
    );
}

/// `lib.rs` (turso, L173-L211, `parse_stored_table`): PostgreSQL cuts an
/// identifier to 63 bytes, with a NOTICE; turso puts the whole name back
/// from the source text at the relation's location.
#[test]
fn a_cut_relation_name_put_back_from_the_source() {
    let long = "t".repeat(70);
    let sql = format!("CREATE TABLE {long} (a int)");
    let mut out = parse(&sql);
    assert_eq!(out.notices.len(), 1, "the truncation NOTICE");
    let rel = match only_statement(&out) {
        NodeRef::CreateStmt(c) => c.relation().unwrap(),
        other => panic!("not CREATE TABLE: {other:?}"),
    };
    assert_eq!(rel.relname().map(str::len), Some(63));
    let (id, start) = (rel.id(), rel.location() as usize);
    let full = out
        .ast
        .strs_mut()
        .push(&sql[start..start + long.len()])
        .unwrap();
    out.ast.get_mut(id).relname = Some(full);
    let rel = View::new(&out.ast, id).unwrap();
    assert_eq!(rel.relname(), Some(long.as_str()));
}

/// The variants of pg_query.rs's `protobuf::Token` that turso names, each
/// with pg-lexer's code for it and SQL that is that one token. A variant
/// is libpg_query's token name in camel case (`DOMAIN_P` is `DomainP`, the
/// byte `(` is `ASCII_40`, `Ascii40`), so it is the `tok::` code of the
/// same Bison name, or the byte. The two comment tokens have none: only
/// libpg_query's patched scanner makes them (its patch 04), and turso
/// drops them.
const TOKENS: [(&str, Option<TokenCode>, &str); 21] = [
    ("After", Some(tok::AFTER), "after"),
    ("Alter", Some(tok::ALTER), "ALTER"),
    ("Ascii40", Some(b'(' as TokenCode), "("),
    ("Ascii41", Some(b')' as TokenCode), ")"),
    ("Ascii46", Some(b'.' as TokenCode), "."),
    ("Before", Some(tok::BEFORE), "before"),
    ("CComment", None, "/* c */"),
    ("Create", Some(tok::CREATE), "create"),
    ("DomainP", Some(tok::DOMAIN_P), "domain"),
    ("IdentityP", Some(tok::IDENTITY_P), "identity"),
    ("On", Some(tok::ON), "on"),
    ("Param", Some(tok::PARAM), "$1"),
    ("Rename", Some(tok::RENAME), "rename"),
    ("Sconst", Some(tok::SCONST), "'s'"),
    ("SqlComment", None, "-- c"),
    ("Stdout", Some(tok::STDOUT), "stdout"),
    ("To", Some(tok::TO), "to"),
    ("TypeP", Some(tok::TYPE_P), "type"),
    ("Uescape", Some(tok::UESCAPE), "uescape"),
    ("Usconst", Some(tok::USCONST), "U&'s'"),
    ("ValueP", Some(tok::VALUE_P), "value"),
];

/// The scanner's names turso uses (decision D61): `protobuf::Token` as in
/// [`TOKENS`], and `KeywordKind`'s `NoKeyword` and `UnreservedKeyword`
/// (`lib.rs` L1058-L1064), which are `keyword_category()`'s `None` and
/// `Some(KeywordCategory::Unreserved)`.
#[test]
fn the_scanner_names_turso_uses() {
    let camel = |name: &str| -> String {
        if let Some(byte) = name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')) {
            return format!("Ascii{}", byte.bytes().next().unwrap());
        }
        name.split('_')
            .map(|part| part[..1].to_owned() + &part[1..].to_lowercase())
            .collect()
    };
    for (name, code, sql) in TOKENS {
        let scan = pg_lexer::scan(sql, LexConfig::default()).unwrap();
        let codes: Vec<TokenCode> = scan.tokens().iter().map(|t| t.code).collect();
        match code {
            Some(code) => {
                assert_eq!(codes, [code], "{name}: {sql}");
                assert_eq!(camel(&token_name(code)), name);
            }
            None => assert_eq!(codes, [], "{name}: {sql}"),
        }
    }
    for (kind, sql, category) in [
        ("NoKeyword", "x", None),
        ("NoKeyword", "\"select\"", None),
        (
            "UnreservedKeyword",
            "abort",
            Some(KeywordCategory::Unreserved),
        ),
    ] {
        let scan = pg_lexer::scan(sql, LexConfig::default()).unwrap();
        let [token] = scan.tokens() else {
            panic!("{sql}: not one token");
        };
        assert_eq!(token.keyword_category(), category, "{kind}: {sql}");
    }
}
