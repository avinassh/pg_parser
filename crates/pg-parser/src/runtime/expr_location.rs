//! The raw-parse-tree subset of `exprLocation` (nodeFuncs.c L1383-L1808),
//! without recursion.
//!
//! gram.y calls it only from `insertSelectOptions`, to place "multiple
//! ORDER BY clauses not allowed" and "multiple WITH clauses not allowed".
//! It takes the arena rather than the action context, so it also works on
//! a finished tree.
//!
//! C recurses into one child per node, then combines that child's result
//! with the node's own location. The port keeps the combination as a frame
//! on an explicit stack instead (decision D21):
//!
//! ```text
//! exprLocation(A_Expr a)              push OwnFirst(a.location)
//!   = leftmostLoc(a.location,  --->   evaluate a.lexpr
//!       exprLocation(a.lexpr))        pop: r = leftmostLoc(a.location, r)
//! ```
//!
//! A list is a frame that remembers the next element: C's loop stops at
//! the first element whose location is known, so the frame asks for the
//! next element only while the result is still negative.

use pg_ast::{
    AArrayExpr, AConst, AExpr, Ast, BoolExpr, BooleanTest, CaseExpr, CaseWhen, CoalesceExpr,
    CollateClause, ColumnDef, ColumnRef, CommonTableExpr, Constraint, CteCycleClause,
    CteSearchClause, FuncCall, FuncExpr, FunctionParameter, GroupingFunc, GroupingSet, InferClause,
    IntoClause, JsonAggConstructor, JsonArrayAgg, JsonArrayConstructor, JsonArrayQueryConstructor,
    JsonBehavior, JsonFormat, JsonIsPredicate, JsonKeyValue, JsonObjectAgg, JsonObjectConstructor,
    JsonValueExpr, List, ListId, Loc, MergeSupportFunc, MinMaxExpr, MultiAssignRef, NamedArgExpr,
    NodeId, NodeTag, NullTest, OnConflictClause, ParamRef, PartitionBoundSpec, PartitionElem,
    PartitionSpec, RangeTableSample, RangeVar, ResTarget, RowExpr, SetToDefault, SortBy,
    SqlValueFunction, SubLink, TypeCast, TypeName, WindowDef, WithClause, XmlExpr, XmlSerialize,
};

use super::nth;

#[cfg(not(feature = "pg18"))]
use pg_ast::IndexElem;

/// `exprLocation` (nodeFuncs.c L1383-L1808): the leftmost known location
/// of an expression, or -1.
///
/// For most raw node types it is the node's own `location`; a list gives
/// its first element whose location is known; some types look at a child
/// as well (`A_Expr` takes the leftmost of its operator and left operand,
/// `TypeCast` the leftmost of its argument, its type and itself). Every
/// case whose node type pg-ast has is ported. The other cases are node
/// types that only parse analysis creates (`Var`, `OpExpr`, ...), which a
/// raw tree cannot hold.
///
/// Departs from the C signature: it takes `&Ast`, not the context. It
/// iterates with an explicit stack where C recurses (decision D21), and
/// allocates only for trees that need the stack.
pub fn expr_location(ast: &Ast, expr: Option<NodeId>) -> Loc {
    Loc(eval(ast, Target::Node(expr)))
}

/// `exprLocation` (nodeFuncs.c L1642-L1655), for a `List *` cast to
/// `Node *`: the location of the first element whose location is known,
/// or -1.
///
/// Gives what `expr_location(ast, ast.list_node(list))` would, without
/// allocating the `List` node.
pub fn list_location(ast: &Ast, list: ListId) -> Loc {
    Loc(eval(ast, Target::List(list)))
}

/// `leftmostLoc` (nodeFuncs.c L1815-L1824): the smaller of two locations,
/// ignoring unknown (negative) ones.
fn leftmost_loc(loc1: i32, loc2: i32) -> i32 {
    if loc1 < 0 {
        loc2
    } else if loc2 < 0 {
        loc1
    } else {
        loc1.min(loc2)
    }
}

/// What to evaluate next: `exprLocation(node)` or `exprLocation((Node *)
/// list)`.
#[derive(Clone, Copy)]
enum Target {
    Node(Option<NodeId>),
    List(ListId),
}

/// What one node contributes, read from its case in `exprLocation`.
enum Step {
    /// `loc = x->location`, or -1 (the `default` case).
    Done(i32),
    /// `loc = exprLocation(child)`.
    Child(Target),
    /// `loc = leftmostLoc(own, exprLocation(child))`.
    OwnFirst(i32, Target),
    /// `loc = leftmostLoc(exprLocation(child), own)` (`SubLink`).
    OwnLast(Target, i32),
    /// `TypeCast`: `leftmostLoc(leftmostLoc(exprLocation(arg),
    /// typeName->location), location)`.
    TypeCast(Option<NodeId>, i32, i32),
}

/// The work a C frame has left once its child's location `r` is known.
enum Frame {
    /// `leftmostLoc(own, r)`.
    OwnFirst(i32),
    /// `leftmostLoc(r, own)`.
    OwnLast(i32),
    /// `leftmostLoc(leftmostLoc(r, type_loc), cast_loc)`.
    TypeCast(i32, i32),
    /// The `T_List` loop, at element `next`.
    List { list: ListId, next: usize },
}

fn eval(ast: &Ast, start: Target) -> i32 {
    let mut stack: Vec<Frame> = Vec::new();
    let mut target = start;
    loop {
        // Descend until a location is known.
        let mut r = loop {
            match target {
                // `(Node *) NIL` is NULL: -1.
                Target::List(list) if ast.lists().len(list) == 0 => break -1,
                Target::List(list) => {
                    stack.push(Frame::List { list, next: 1 });
                    target = Target::Node(nth(ast, list, 0));
                }
                Target::Node(None) => break -1,
                Target::Node(Some(id)) => match step(ast, id) {
                    Step::Done(loc) => break loc,
                    Step::Child(child) => target = child,
                    Step::OwnFirst(own, child) => {
                        stack.push(Frame::OwnFirst(own));
                        target = child;
                    }
                    Step::OwnLast(child, own) => {
                        stack.push(Frame::OwnLast(own));
                        target = child;
                    }
                    Step::TypeCast(arg, type_loc, cast_loc) => {
                        stack.push(Frame::TypeCast(type_loc, cast_loc));
                        target = Target::Node(arg);
                    }
                },
            }
        };
        // Ascend until a list asks for its next element.
        loop {
            match stack.pop() {
                None => return r,
                Some(Frame::OwnFirst(own)) => r = leftmost_loc(own, r),
                Some(Frame::OwnLast(own)) => r = leftmost_loc(r, own),
                Some(Frame::TypeCast(type_loc, cast_loc)) => {
                    r = leftmost_loc(leftmost_loc(r, type_loc), cast_loc);
                }
                Some(Frame::List { list, next }) => {
                    // nodeFuncs.c L1648-L1653: stop at the first known
                    // location; past the end, the last element's result.
                    if r < 0 && next < ast.lists().len(list) {
                        stack.push(Frame::List {
                            list,
                            next: next + 1,
                        });
                        target = Target::Node(nth(ast, list, next));
                        break;
                    }
                }
            }
        }
    }
}

/// The case of `exprLocation`'s switch for node `id`.
fn step(ast: &Ast, id: NodeId) -> Step {
    use Step::{Child, Done, OwnFirst, OwnLast};
    use Target::{List as L, Node as N};

    /// The node as `$t`; a tag that does not match its type (impossible
    /// for a well-formed arena) reads as the `default` case.
    macro_rules! get {
        ($t:ty) => {
            match ast.try_get::<$t>(id) {
                Some(n) => n,
                None => return Done(-1),
            }
        };
    }
    /// `loc = ((const $t *) expr)->location`.
    macro_rules! own {
        ($t:ty) => {
            Done(get!($t).location.0)
        };
    }

    match ast.tag(id) {
        NodeTag::RangeVar => own!(RangeVar),
        NodeTag::GroupingFunc => own!(GroupingFunc),
        NodeTag::MergeSupportFunc => own!(MergeSupportFunc),
        NodeTag::FuncExpr => {
            let n = get!(FuncExpr);
            OwnFirst(n.location.0, L(n.args))
        }
        NodeTag::NamedArgExpr => {
            let n = get!(NamedArgExpr);
            OwnFirst(n.location.0, N(n.arg))
        }
        NodeTag::BoolExpr => {
            let n = get!(BoolExpr);
            OwnFirst(n.location.0, L(n.args))
        }
        NodeTag::SubLink => {
            let n = get!(SubLink);
            OwnLast(N(n.testexpr), n.location.0)
        }
        NodeTag::CaseExpr => own!(CaseExpr),
        NodeTag::CaseWhen => own!(CaseWhen),
        NodeTag::RowExpr => own!(RowExpr),
        NodeTag::CoalesceExpr => own!(CoalesceExpr),
        NodeTag::MinMaxExpr => own!(MinMaxExpr),
        NodeTag::SqlvalueFunction => own!(SqlValueFunction),
        NodeTag::XmlExpr => {
            let n = get!(XmlExpr);
            OwnFirst(n.location.0, L(n.args))
        }
        NodeTag::JsonFormat => own!(JsonFormat),
        NodeTag::JsonValueExpr => Child(N(get!(JsonValueExpr).raw_expr)),
        NodeTag::JsonIsPredicate => own!(JsonIsPredicate),
        NodeTag::JsonBehavior => Child(N(get!(JsonBehavior).expr)),
        NodeTag::NullTest => {
            let n = get!(NullTest);
            OwnFirst(n.location.0, N(n.arg))
        }
        NodeTag::BooleanTest => {
            let n = get!(BooleanTest);
            OwnFirst(n.location.0, N(n.arg))
        }
        NodeTag::SetToDefault => own!(SetToDefault),
        NodeTag::IntoClause => Child(N(get!(IntoClause).rel.map(|r| r.node()))),
        NodeTag::List => Child(L(get!(List).items)),
        NodeTag::AExpr => {
            let n = get!(AExpr);
            OwnFirst(n.location.0, N(n.lexpr))
        }
        NodeTag::ColumnRef => own!(ColumnRef),
        NodeTag::ParamRef => own!(ParamRef),
        NodeTag::AConst => own!(AConst),
        NodeTag::FuncCall => {
            let n = get!(FuncCall);
            OwnFirst(n.location.0, L(n.args))
        }
        NodeTag::AArrayExpr => own!(AArrayExpr),
        NodeTag::ResTarget => own!(ResTarget),
        NodeTag::MultiAssignRef => Child(N(get!(MultiAssignRef).source)),
        NodeTag::TypeCast => {
            let n = get!(TypeCast);
            // C dereferences typeName unchecked; a raw TypeCast always has
            // one, and its absence reads as an unknown location.
            let type_loc = n
                .type_name
                .and_then(|t| ast.try_get::<TypeName>(t.node()))
                .map_or(-1, |t| t.location.0);
            Step::TypeCast(n.arg, type_loc, n.location.0)
        }
        NodeTag::CollateClause => Child(N(get!(CollateClause).arg)),
        NodeTag::SortBy => Child(N(get!(SortBy).node)),
        NodeTag::WindowDef => own!(WindowDef),
        NodeTag::RangeTableSample => own!(RangeTableSample),
        NodeTag::TypeName => own!(TypeName),
        NodeTag::ColumnDef => own!(ColumnDef),
        // PostgreSQL 19 gave IndexElem a location (nodeFuncs.c L1740-L1742
        // at REL_19_0); PostgreSQL 18's has none, so it falls to the
        // default arm (decision D68).
        #[cfg(not(feature = "pg18"))]
        NodeTag::IndexElem => own!(IndexElem),
        NodeTag::Constraint => own!(Constraint),
        NodeTag::FunctionParameter => own!(FunctionParameter),
        NodeTag::XmlSerialize => own!(XmlSerialize),
        NodeTag::GroupingSet => own!(GroupingSet),
        NodeTag::WithClause => own!(WithClause),
        NodeTag::InferClause => own!(InferClause),
        NodeTag::OnConflictClause => own!(OnConflictClause),
        NodeTag::CtesearchClause => own!(CteSearchClause),
        NodeTag::CtecycleClause => own!(CteCycleClause),
        NodeTag::CommonTableExpr => own!(CommonTableExpr),
        NodeTag::JsonKeyValue => Child(N(get!(JsonKeyValue).key)),
        NodeTag::JsonObjectConstructor => own!(JsonObjectConstructor),
        NodeTag::JsonArrayConstructor => own!(JsonArrayConstructor),
        NodeTag::JsonArrayQueryConstructor => own!(JsonArrayQueryConstructor),
        NodeTag::JsonAggConstructor => own!(JsonAggConstructor),
        NodeTag::JsonObjectAgg => Child(N(get!(JsonObjectAgg).constructor.map(|c| c.node()))),
        NodeTag::JsonArrayAgg => Child(N(get!(JsonArrayAgg).constructor.map(|c| c.node()))),
        NodeTag::PartitionElem => own!(PartitionElem),
        NodeTag::PartitionSpec => own!(PartitionSpec),
        NodeTag::PartitionBoundSpec => own!(PartitionBoundSpec),
        // nodeFuncs.c L1802-L1805: "for any other node type it's just
        // unknown".
        _ => Done(-1),
    }
}

#[cfg(test)]
mod tests {
    use pg_ast::{AExprKind, Id, SelectStmt, StrId};

    use super::*;

    fn col(ast: &mut Ast, location: i32) -> NodeId {
        ast.alloc(ColumnRef {
            fields: ListId::NIL,
            location: Loc(location),
        })
        .node()
    }

    fn int(ast: &mut Ast, location: i32) -> NodeId {
        ast.alloc(AConst {
            val: Some(pg_ast::Value::Integer(pg_ast::Integer { ival: 1 })),
            location: Loc(location),
        })
        .node()
    }

    fn op(ast: &mut Ast, lexpr: Option<NodeId>, rexpr: Option<NodeId>, location: i32) -> NodeId {
        ast.alloc(AExpr {
            kind: AExprKind::AexprOp,
            lexpr,
            rexpr,
            location: Loc(location),
            ..AExpr::default()
        })
        .node()
    }

    fn type_name(ast: &mut Ast, location: i32) -> Id<TypeName> {
        ast.alloc(TypeName {
            location: Loc(location),
            ..TypeName::default()
        })
    }

    fn cast(ast: &mut Ast, arg: Option<NodeId>, type_loc: i32, location: i32) -> NodeId {
        let t = type_name(ast, type_loc);
        ast.alloc(TypeCast {
            arg,
            type_name: Some(t),
            location: Loc(location),
        })
        .node()
    }

    fn loc(ast: &Ast, n: NodeId) -> i32 {
        expr_location(ast, Some(n)).0
    }

    #[test]
    fn null_and_unknown_types_are_minus_one() {
        let mut ast = Ast::new("");
        assert_eq!(expr_location(&ast, None), Loc(-1));
        assert_eq!(list_location(&ast, ListId::NIL), Loc(-1));
        // nodeFuncs.c L1802-L1805: a SelectStmt has no case.
        let s = ast.alloc(SelectStmt::default()).node();
        assert_eq!(loc(&ast, s), -1);
    }

    /// nodeFuncs.c L1656-L1665: the leftmost of the operator and the left
    /// operand; the right operand is never looked at.
    #[test]
    fn a_expr_uses_operator_and_left_operand() {
        let mut ast = Ast::new("");
        // "SELECT a + b": a at 7, + at 9.
        let (a, b) = (col(&mut ast, 7), col(&mut ast, 11));
        let e = op(&mut ast, Some(a), Some(b), 9);
        assert_eq!(loc(&ast, e), 7);
        // "SELECT - b": no left operand.
        let e = op(&mut ast, None, Some(b), 7);
        assert_eq!(loc(&ast, e), 7);
        // Unknown operator location: the operand's.
        let e = op(&mut ast, Some(a), None, -1);
        assert_eq!(loc(&ast, e), 7);
        let r = col(&mut ast, 2);
        let e = op(&mut ast, None, Some(r), 9);
        assert_eq!(loc(&ast, e), 9);
    }

    /// nodeFuncs.c L1696-L1708: any of argument, type and cast can be
    /// leftmost (`CAST(x AS t)`, `x::t`, `t 'literal'`).
    #[test]
    fn type_cast_takes_the_leftmost_of_three() {
        let mut ast = Ast::new("");
        // "SELECT 'x'::int": arg at 7, :: at 10, int at 12.
        let arg = int(&mut ast, 7);
        let c = cast(&mut ast, Some(arg), 12, 10);
        assert_eq!(loc(&ast, c), 7);
        // "SELECT CAST(x AS int)": CAST at 7, x at 12, int at 17.
        let arg = col(&mut ast, 12);
        let c = cast(&mut ast, Some(arg), 17, 7);
        assert_eq!(loc(&ast, c), 7);
        // "SELECT int '1'" (makeStringConstCast): int at 7, '1' at 11,
        // the cast at -1.
        let arg = int(&mut ast, 11);
        let c = cast(&mut ast, Some(arg), 7, -1);
        assert_eq!(loc(&ast, c), 7);
    }

    /// nodeFuncs.c L1642-L1655: the first element with a known location,
    /// not the smallest; NULL elements are -1.
    #[test]
    fn lists_stop_at_the_first_known_location() {
        let mut ast = Ast::new("");
        let unknown = op(&mut ast, None, None, -1);
        let deep_unknown = op(&mut ast, Some(unknown), None, -1);
        let (c30, c5) = (col(&mut ast, 30), col(&mut ast, 5));
        let l = ast
            .lists_mut()
            .list_make(&[None, Some(deep_unknown), Some(c30), Some(c5)]);
        assert_eq!(list_location(&ast, l), Loc(30));
        let as_node = ast.list_node(l).unwrap();
        assert_eq!(loc(&ast, as_node), 30);
        let none = ast.lists_mut().list_make(&[Some(unknown), None]);
        assert_eq!(list_location(&ast, none), Loc(-1));
    }

    /// nodeFuncs.c L1476-L1484: `leftmostLoc(exprLocation(testexpr),
    /// location)`.
    #[test]
    fn sublink_and_pass_through_cases() {
        let mut ast = Ast::new("");
        // "SELECT a IN (SELECT 1)": a at 7, IN at 9.
        let a = col(&mut ast, 7);
        let s = ast
            .alloc(SubLink {
                testexpr: Some(a),
                location: Loc(9),
                ..SubLink::default()
            })
            .node();
        assert_eq!(loc(&ast, s), 7);
        let s = ast
            .alloc(SubLink {
                location: Loc(9),
                ..SubLink::default()
            })
            .node();
        assert_eq!(loc(&ast, s), 9);
        // SortBy (L1713-L1716) and CollateClause (L1709-L1712) look only at
        // their argument.
        let sb = ast
            .alloc(SortBy {
                node: Some(a),
                location: Loc(40),
                ..SortBy::default()
            })
            .node();
        assert_eq!(loc(&ast, sb), 7);
        let cc = ast
            .alloc(CollateClause {
                arg: None,
                collname: ListId::NIL,
                location: Loc(3),
            })
            .node();
        assert_eq!(loc(&ast, cc), -1);
        // FuncCall (L1675-L1684): name and leftmost argument.
        let args = ast.lists_mut().list_make(&[Some(a)]);
        let f = ast
            .alloc(FuncCall {
                args,
                location: Loc(20),
                ..FuncCall::default()
            })
            .node();
        assert_eq!(loc(&ast, f), 7);
        // WithClause (L1742-L1744): its own location.
        let w = ast
            .alloc(WithClause {
                location: Loc(1),
                ..WithClause::default()
            })
            .node();
        assert_eq!(loc(&ast, w), 1);
        // IntoClause (L1638-L1641): its RangeVar's.
        let rel = ast.alloc(RangeVar {
            relname: None::<StrId>,
            location: Loc(17),
            ..RangeVar::default()
        });
        let into = ast
            .alloc(IntoClause {
                rel: Some(rel),
                ..IntoClause::default()
            })
            .node();
        assert_eq!(loc(&ast, into), 17);
    }

    /// Decision D21: a million-level chain on a 256 KiB thread, as
    /// `tests/spec_depth.rs` runs the parser. `1 + 1 + ... + 1` nests to
    /// the left, a cast chain through `arg`, and lists through elements.
    #[test]
    fn deep_trees_do_not_use_the_native_stack() {
        const N: usize = 1_000_000;
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                let mut ast = Ast::new("");
                let mut e = int(&mut ast, 7);
                for i in 0..N {
                    let r = int(&mut ast, 11 + 4 * i as i32);
                    e = op(&mut ast, Some(e), Some(r), 9 + 4 * i as i32);
                }
                assert_eq!(loc(&ast, e), 7);

                let mut c = col(&mut ast, -1);
                for _ in 0..N {
                    c = cast(&mut ast, Some(c), -1, -1);
                }
                assert_eq!(loc(&ast, c), -1);
                let c = cast(&mut ast, Some(c), 3, 5);
                assert_eq!(loc(&ast, c), 3);

                let mut l = col(&mut ast, 12);
                for i in 0..N {
                    let before = if i % 2 == 0 {
                        None
                    } else {
                        Some(col(&mut ast, -1))
                    };
                    let list = ast.lists_mut().list_make(&[before, Some(l)]);
                    l = ast.list_node(list).unwrap();
                }
                assert_eq!(loc(&ast, l), 12);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
