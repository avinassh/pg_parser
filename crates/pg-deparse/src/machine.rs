//! The printing machine: a stack of work instead of recursion.
//!
//! A tree is as deep as its input is long (decision D21), so the printer
//! cannot recurse over it (AGENT.md rule 5). It keeps a stack of
//! [`Item`]s: tokens still to write, and nodes and lists still to print.
//! Printing a node pops it, and its printer pushes what the node prints
//! as, in reading order: tokens, and its children as nodes with the
//! [`Role`] they stand in. The machine then reverses what the printer
//! pushed, so that the first of it is on top, and goes on popping.
//!
//! ```text
//!   stack (top last)          pop                    push, reversed
//!   [A_Expr 1+2]              A_Expr 1+2             [2, "+", 1]
//!   [2, "+", 1]               1      -> writes "1"
//!   [2, "+"]                  "+"    -> writes " +"
//!   [2]                       2      -> writes " 2"
//! ```
//!
//! A node's children wait on the stack while its first child prints, so
//! the stack holds about two items per level of a left-deep chain, such
//! as `1 + 1 + ... + 1`. Elsewhere a level holds what its node prints
//! after the child: nothing for `NOT NOT ...`, two items for `f(f(...))`,
//! four for a CASE in the condition of another (six if each has an ELSE),
//! about twenty for a subquery with every clause. A list is one item
//! however long it is: it pushes its next element and itself again.

use pg_ast::view::{ListRef, NodeRef, absent_reads};
use pg_ast::{Ast, ListId, NodeId, NodeTag};
use pg_lexer::NAMEDATALEN;

use crate::out::{Class, Out, Punct, is_float_text};
use crate::prec::Ex;
use crate::{DeparseError, copy, dml, expr, json, merge, parts, select, stmt, table, xmltable};

/// A printer's result.
pub(crate) type R = Result<(), DeparseError>;

/// What a node stands in, which decides how it prints: the same
/// `ResTarget` is `a AS b` in a target list and `b = a` in UPDATE's SET.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Role {
    /// An expression, in a precedence context.
    Expr(Ex),
    /// A statement.
    Stmt,
    /// A `SelectStmt`, in the way [`Sel`] says.
    Select(Sel),
    /// A `String` node as a name.
    Name(Class),
    /// A `ResTarget` of a SELECT's or RETURNING's target list.
    Target,
    /// An item of FROM.
    From,
    /// A `SortBy`.
    Sort,
    /// An item of GROUP BY.
    Group,
    /// A `WindowDef` of a WINDOW clause: `name AS (spec)`.
    WindowClause,
    /// A `CommonTableExpr`.
    Cte,
    /// A `LockingClause`.
    Lock,
    /// A row of VALUES: a `List` node.
    Row,
    /// A `TypeName`.
    Type,
    /// A function's argument: an expression or a `NamedArgExpr`.
    Arg,
    /// A `ColumnDef` of a column definition list (`AS (a int, b text)`).
    ColDef,
    /// An element of an indirection: `.name`, `.*`, `[i]` or `[i:j]`.
    Indirection,
    /// An inner array of a multidimensional one: an `A_ArrayExpr` as a
    /// bare `[...]`.
    SubArray,
    /// A `CaseWhen`: `WHEN expr THEN result`.
    When,
    /// A `ResTarget` of `XMLATTRIBUTES` or `XMLFOREST`: `value [AS name]`.
    XmlAttr,
    /// A `RangeVar` that names a table and nothing more.
    Rel,
    /// A constant (`AexprConst`): CYCLE's mark values.
    Const,
    /// A namespace of XMLTABLE's XMLNAMESPACES, a `ResTarget`: `uri AS
    /// name` or `DEFAULT uri`.
    XmlNamespace,
    /// A column of XMLTABLE, a `RangeTableFuncCol`.
    XmlTableColumn,
    /// A `JsonValueExpr`: an expression and its FORMAT clause, the whole in
    /// the context given.
    JsonValue(Ex),
    /// A `JsonKeyValue`: `key : value`, the value in the context given.
    JsonKeyValue(Ex),
    /// An argument of PASSING, a `JsonArgument`: `value AS name`.
    JsonArgument,
    /// A column of JSON_TABLE, a `JsonTableColumn`.
    JsonTableColumn,
    /// A column of INSERT: a `ResTarget` without a value.
    InsertColumn,
    /// A target of SET, in a list that `dml::set_clause_list` checked.
    SetTarget,
    /// A `ReturningOption`: `OLD AS name` or `NEW AS name`.
    ReturningOption,
    /// An `IndexElem`.
    IndexElem,
    /// A `DefElem` of `reloptions`.
    RelOption,
    /// A `MergeWhenClause`: `WHEN ... THEN` and its action.
    MergeWhen,
    /// An element of CREATE TABLE's list (`TableElement`): a column, a
    /// LIKE clause or a table constraint.
    TableElement,
    /// An element of a typed table's or a partition's list
    /// (`TypedTableElement`): a column's options or a table constraint.
    TypedTableElement,
    /// A `Constraint` in a column's list (`ColConstraint`), or a
    /// `ConstraintAttr`.
    ColConstraint,
    /// An element of an EXCLUDE constraint: an index element and the
    /// operator it takes, a two-element `List`.
    ExclusionElem,
    /// A `PartitionElem` of PARTITION BY.
    PartElem,
    /// An `AlterTableCmd` of ALTER TABLE, INDEX, SEQUENCE, VIEW,
    /// MATERIALIZED VIEW or FOREIGN TABLE.
    AlterTableCmd,
    /// An `AlterTableCmd` of ALTER TYPE.
    AlterTypeCmd,
    /// A `DefElem` of `definition`: `name [= value]`.
    DefElem,
    /// A sequence option, a `DefElem`.
    SeqOption,
    /// A `DefElem` of an identity column's ALTER: `SET` and a sequence
    /// option, `RESTART`, or `SET GENERATED`.
    IdentityOption,
    /// A `DefElem` of a foreign-data option list.
    GenericOption,
    /// A `DefElem` of an `OPTIONS` list that ALTER changes.
    AlterGenericOption,
    /// A `DefElem` of a utility statement's options, as VACUUM and
    /// EXPLAIN take them.
    UtilityOption,
    /// A `DefElem` of COPY's options in parentheses.
    CopyOption,
    /// A `RoleSpec`: a role's name, `CURRENT_USER` and the like.
    #[allow(
        clippy::enum_variant_names,
        reason = "named for gram.y's RoleSpec, as the others are for theirs"
    )]
    RoleSpec,
}

/// How a `SelectStmt` prints.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sel {
    /// A statement, or where gram.y takes `SelectStmt` (`select_no_parens`
    /// or `select_with_parens`): as it is.
    Plain,
    /// In parentheses: a subquery, a CTE's query (`select_with_parens`).
    Parens,
    /// The left or right operand of a set operation of the given level.
    Arm { level: u8, right: bool },
    /// PL/pgSQL's expression mode: the clauses without `SELECT`
    /// (`PLpgSQL_Expr`, gram.y L17560-L17591).
    Plpgsql,
}

/// What goes between the elements of a list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sep {
    Comma,
    /// Nothing: the elements print their own words (`FOR UPDATE FOR
    /// SHARE`).
    Nothing,
    And,
    Or,
}

/// A piece of work.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Item<'a> {
    /// Keywords, as written (upper case).
    Kw(&'static str),
    /// No token: the word before it ends an `IS JSON` without its
    /// uniqueness clause ([`Out::open_json`]).
    OpenJson,
    Name(&'a str, Class),
    Op(&'a str),
    Prefix(&'a str),
    Str(&'a str),
    /// A bit string constant: `B` or `X`, and the digits.
    Bits(char, &'a str),
    /// A number as written.
    Num(&'a str),
    /// A parameter: `$n`.
    Param(i32),
    Int(i64),
    P(Punct),
    Node(NodeId, Role),
    /// The elements `next..end` of a list, `sep` between them and none
    /// before the element `start`.
    List {
        list: ListId,
        start: u32,
        next: u32,
        end: u32,
        sep: Sep,
        role: Role,
    },
}

/// The printer: the tree, the text and the work.
pub(crate) struct Printer<'a> {
    pub ast: &'a Ast,
    out: Out,
    /// The error of a string or a list that no text gives back, once one
    /// was pushed: `string` and `list` return nothing.
    pushed: R,
    stack: Vec<Item<'a>>,
    /// [`absent_reads`] when the printer was made.
    absent_reads: u64,
}

/// An error for a tree no parse produces. [`Printer::print`] adds the node.
pub(crate) fn invalid(tag: Option<NodeTag>, detail: &'static str) -> DeparseError {
    DeparseError {
        node: None,
        tag,
        detail,
    }
}

/// The error for a field with a value that no parse gives it. gram.y
/// leaves the field at 0, NULL or NIL, for parse analysis to fill in, or
/// because the node's form does not use it, or sets it to one value.
pub(crate) fn never_set(tag: NodeTag) -> DeparseError {
    invalid(Some(tag), "a field with a value that gram.y never sets")
}

impl<'a> Printer<'a> {
    /// A printer for nodes of `ast`. Make it before the first read of one
    /// through the view: it refuses the tree if an id reads as absent from
    /// then on.
    pub(crate) fn new(ast: &'a Ast) -> Self {
        // Room for a common statement, so that neither grows from nothing.
        Printer {
            ast,
            out: Out::with_room(128),
            pushed: Ok(()),
            stack: Vec::with_capacity(16),
            absent_reads: absent_reads(),
        }
    }

    /// Prints everything pushed so far, and the text.
    pub(crate) fn finish(mut self) -> Result<String, DeparseError> {
        self.check_ids(None)?;
        self.stack.reverse();
        self.pushed?;
        while let Some(item) = self.stack.pop() {
            self.step(item)?;
        }
        Ok(self.out.into_string())
    }

    /// Refuses the tree if the view has read an id of it as absent: one
    /// that names nothing in the tree, a node of another type than the
    /// field's, or a string whose bytes are not UTF-8. The view gives the
    /// same for a field that is not set, so a printer cannot tell the two
    /// apart and would leave a clause out.
    fn check_ids(&self, tag: Option<NodeTag>) -> R {
        if absent_reads() == self.absent_reads {
            Ok(())
        } else {
            Err(invalid(
                tag,
                "an id that names nothing in the tree, a node of another type, \
                 or a string that is not UTF-8",
            ))
        }
    }

    fn step(&mut self, item: Item<'a>) -> R {
        match item {
            Item::Kw(k) => self.out.kw(k),
            Item::OpenJson => self.out.open_json(),
            Item::Name(n, class) => self.out.name(n, class),
            Item::Op(o) => self.out.op(o),
            Item::Prefix(o) => self.out.prefix(o),
            Item::Str(s) => self.out.string(s),
            Item::Bits(prefix, digits) => self.out.bits(prefix, digits),
            Item::Num(n) => self.out.number(n),
            Item::Param(n) => self.out.number(&format!("${n}")),
            Item::Int(i) => self.out.int(i),
            Item::P(p) => self.out.punct(p),
            Item::Node(id, role) => {
                let node = self
                    .ast
                    .view(id)
                    .ok_or_else(|| invalid(None, "a node id outside the tree"))?;
                let start = self.stack.len();
                self.print(node, |p| {
                    let printed = p.dispatch(node, role);
                    // Before the printer's own error, which such an id can cause.
                    p.check_ids(Some(node.tag()))?;
                    printed
                })?;
                if let Some(pushed) = self.stack.get_mut(start..) {
                    pushed.reverse();
                }
            }
            Item::List {
                list,
                start,
                next,
                end,
                sep,
                role,
            } => {
                if next >= end {
                    return Ok(());
                }
                let elem = ListRef::new(self.ast, list).ids().get(next as usize);
                let Some(&Some(elem)) = elem else {
                    // `list_range` refuses such a list.
                    return Err(invalid(None, "a list without the element"));
                };
                if next > start {
                    match sep {
                        Sep::Comma => self.out.punct(Punct::Comma),
                        Sep::Nothing => {}
                        Sep::And => self.out.kw("AND"),
                        Sep::Or => self.out.kw("OR"),
                    }
                }
                self.stack.push(Item::List {
                    list,
                    start,
                    next: next + 1,
                    end,
                    sep,
                    role,
                });
                self.stack.push(Item::Node(elem, role));
            }
        }
        Ok(())
    }

    /// Runs the printer of `node`. An error, its own or that of what it
    /// pushed, gets the node.
    pub(crate) fn print(&mut self, node: NodeRef<'a>, print: impl FnOnce(&mut Self) -> R) -> R {
        print(self).and(self.pushed).map_err(|e| e.at(node))
    }

    fn dispatch(&mut self, node: NodeRef<'a>, role: Role) -> R {
        match role {
            Role::Expr(ex) => expr::expr(self, node, ex),
            Role::Stmt => stmt::stmt(self, node),
            Role::Select(how) => select::select_stmt(self, node, how),
            Role::Name(class) => match node {
                NodeRef::String(s) => self.name(s.sval(), class),
                _ => Err(invalid(Some(node.tag()), "a name that is not a String")),
            },
            Role::Target => select::target(self, node),
            Role::From => select::from_item(self, node),
            Role::Sort => select::sort_by(self, node),
            Role::Group => select::group_item(self, node),
            Role::WindowClause => select::window_clause(self, node),
            Role::Cte => select::cte(self, node),
            Role::Lock => select::locking(self, node),
            Role::Row => select::values_row(self, node),
            Role::Type => expr::type_name(self, node),
            Role::Arg => expr::func_arg(self, node),
            Role::ColDef => select::col_def(self, node),
            Role::Indirection => expr::indirection_el(self, node),
            Role::SubArray => expr::sub_array(self, node),
            Role::When => expr::case_when(self, node),
            Role::XmlAttr => expr::xml_attr(self, node),
            Role::Rel => select::rel(self, node),
            Role::Const => select::constant(self, node),
            Role::XmlNamespace => xmltable::namespace(self, node),
            Role::XmlTableColumn => xmltable::column(self, node),
            Role::JsonValue(ex) => json::value(self, node, ex),
            Role::JsonKeyValue(ex) => json::key_value(self, node, ex),
            Role::JsonArgument => json::argument(self, node),
            Role::JsonTableColumn => json::table_column(self, node),
            Role::InsertColumn => dml::insert_column(self, node),
            Role::SetTarget => dml::set_target(self, node),
            Role::ReturningOption => dml::returning_option(self, node),
            Role::IndexElem => parts::index_elem(self, node),
            Role::RelOption => parts::reloption(self, node),
            Role::MergeWhen => merge::merge_when(self, node),
            Role::TableElement => table::table_element(self, node),
            Role::TypedTableElement => table::typed_table_element(self, node),
            Role::ColConstraint => table::col_constraint(self, node),
            Role::ExclusionElem => table::exclusion_elem(self, node),
            Role::PartElem => table::part_elem(self, node),
            Role::AlterTableCmd => table::alter_table_cmd(self, node),
            Role::AlterTypeCmd => table::alter_type_cmd(self, node),
            Role::DefElem => parts::def_elem(self, node),
            Role::SeqOption => parts::seq_option(self, node),
            Role::IdentityOption => table::identity_option(self, node),
            Role::GenericOption => parts::generic_option(self, node),
            Role::AlterGenericOption => parts::alter_generic_option(self, node),
            Role::UtilityOption => parts::utility_option(self, node),
            Role::CopyOption => copy::copy_generic_opt_elem(self, node),
            Role::RoleSpec => parts::role_spec(self, node),
        }
    }

    // What printers push, in reading order.

    pub(crate) fn kw(&mut self, kw: &'static str) {
        self.stack.push(Item::Kw(kw));
    }

    /// The end of an `IS JSON` without its uniqueness clause.
    pub(crate) fn open_json(&mut self) {
        self.stack.push(Item::OpenJson);
    }

    /// A name, which must not be empty: no identifier is (scan.l
    /// L799-L818). The scanner cuts a longer one to NAMEDATALEN - 1 bytes
    /// (`truncate_identifier`, scan.l L807, L1092), and no text holds a
    /// NUL: the parse stops at the first.
    pub(crate) fn name(&mut self, name: &'a str, class: Class) -> R {
        if name.is_empty() || name.len() >= NAMEDATALEN || name.contains('\0') {
            return Err(invalid(
                None,
                "a name that is empty, of NAMEDATALEN bytes or more, or with a NUL",
            ));
        }
        self.stack.push(Item::Name(name, class));
        Ok(())
    }

    /// A name that the tree must have.
    pub(crate) fn req_name(&mut self, name: Option<&'a str>, tag: NodeTag, class: Class) -> R {
        let name = name.ok_or_else(|| invalid(Some(tag), "a NULL name"))?;
        self.name(name, class)
    }

    pub(crate) fn op(&mut self, op: &'a str) {
        self.stack.push(Item::Op(op));
    }

    pub(crate) fn prefix(&mut self, op: &'a str) {
        self.stack.push(Item::Prefix(op));
    }

    pub(crate) fn string(&mut self, s: &'a str) {
        if s.contains('\0') {
            self.pushed = Err(invalid(None, "a string with a NUL"));
        }
        self.stack.push(Item::Str(s));
    }

    /// A bit string constant: `bsval` is `b` or `x`, then the digits.
    pub(crate) fn bits(&mut self, bsval: &'a str) -> R {
        let mut chars = bsval.chars();
        let prefix = match chars.next() {
            Some('b') => 'B',
            Some('x') => 'X',
            _ => {
                return Err(invalid(
                    Some(NodeTag::BitString),
                    "a bit string's value that starts with neither b nor x",
                ));
            }
        };
        // `xbinside` and `xhinside` take anything but a quote (scan.l L251,
        // L255).
        let digits = chars.as_str();
        if digits.contains(['\'', '\0']) {
            return Err(invalid(
                Some(NodeTag::BitString),
                "a bit string with a quote or a NUL",
            ));
        }
        self.stack.push(Item::Bits(prefix, digits));
        Ok(())
    }

    pub(crate) fn int(&mut self, i: i64) {
        self.stack.push(Item::Int(i));
    }

    /// An `Integer`'s value. -2147483648 is too long for an integer token,
    /// so gram.y reads it as a Float.
    pub(crate) fn integer(&mut self, i: i32, tag: NodeTag) -> R {
        if i == i32::MIN {
            return Err(invalid(Some(tag), "-2147483648 as an Integer"));
        }
        self.int(i64::from(i));
        Ok(())
    }

    /// A `Float`'s text, as the scanner kept it.
    pub(crate) fn float(&mut self, text: &'a str, tag: NodeTag) -> R {
        if !is_float_text(text) {
            return Err(invalid(
                Some(tag),
                "a Float whose text is no number that the scanner keeps as text",
            ));
        }
        self.stack.push(Item::Num(text));
        Ok(())
    }

    /// A parameter, `$n` (scan.l L994-L1004: `n` fits an `int`).
    pub(crate) fn param(&mut self, n: i32) -> R {
        if n < 0 {
            return Err(invalid(
                Some(NodeTag::ParamRef),
                "a negative parameter number",
            ));
        }
        self.stack.push(Item::Param(n));
        Ok(())
    }

    pub(crate) fn p(&mut self, p: Punct) {
        self.stack.push(Item::P(p));
    }

    pub(crate) fn node(&mut self, node: NodeRef<'a>, role: Role) {
        self.stack.push(Item::Node(node.id(), role));
    }

    /// A child that the tree must have.
    pub(crate) fn req(&mut self, node: Option<NodeRef<'a>>, tag: NodeTag, role: Role) -> R {
        let node =
            node.ok_or_else(|| invalid(Some(tag), "a NULL child where gram.y puts a node"))?;
        self.node(node, role);
        Ok(())
    }

    /// A list's elements, `sep` between them.
    pub(crate) fn list(&mut self, list: ListRef<'a>, sep: Sep, role: Role) {
        self.list_range(list, 0, list.len(), sep, role);
    }

    /// The elements `from..to` of a list, `sep` between them and none
    /// before the first.
    pub(crate) fn list_range(
        &mut self,
        list: ListRef<'a>,
        from: usize,
        to: usize,
        sep: Sep,
        role: Role,
    ) {
        if list.ids().iter().take(to).skip(from).any(Option::is_none) {
            self.pushed = Err(invalid(None, "a NULL element where gram.y puts none"));
        }
        // A list holds fewer than 2^26 cells (pg-ast's `MAX_LIST_LEN`).
        let start = u32::try_from(from).unwrap_or(u32::MAX);
        let end = u32::try_from(to.min(list.len())).unwrap_or(u32::MAX);
        if start < end {
            self.stack.push(Item::List {
                list: list.id(),
                start,
                next: start,
                end,
                sep,
                role,
            });
        }
    }

    /// A list in parentheses, commas between: `(a, b)`.
    pub(crate) fn paren_list(&mut self, list: ListRef<'a>, role: Role) {
        self.p(Punct::Open);
        self.list(list, Sep::Comma, role);
        self.p(Punct::Close);
    }

    /// Names in parentheses: `(a, b)`.
    pub(crate) fn name_list(&mut self, list: ListRef<'a>, class: Class) {
        self.paren_list(list, Role::Name(class));
    }

    /// The columns of a name: `t(a, b)`.
    pub(crate) fn column_names(&mut self, list: ListRef<'a>) {
        self.p(Punct::Call);
        self.list(list, Sep::Comma, Role::Name(Class::ColId));
        self.p(Punct::Close);
    }

    /// A dotted name: `ColId` then `attr_name`s (`any_name`,
    /// `qualified_name`, the qualified `func_name`).
    pub(crate) fn dotted(&mut self, names: ListRef<'a>, first: Class, tag: NodeTag) -> R {
        if names.is_empty() {
            return Err(invalid(Some(tag), "an empty name list"));
        }
        for (i, n) in names.iter().enumerate() {
            if i > 0 {
                self.p(Punct::Dot);
            }
            let Some(NodeRef::String(s)) = n else {
                return Err(invalid(
                    Some(tag),
                    "a name list holds a node that is not a String",
                ));
            };
            self.name(s.sval(), if i == 0 { first } else { Class::ColLabel })?;
        }
        Ok(())
    }
}
