//! Tests of the node types that hold for every major (they were in
//! `pg18.rs` until PostgreSQL 19 arrived).

use crate::NodeKind;
use crate::ids::Loc;
use crate::values::{AConst, Integer};
use crate::*;

#[test]
fn node_kind_round_trip() {
    let mut big = BigNodes::default();
    let node = Integer { ival: 7 }.store(&mut big);
    assert_eq!(node.tag(), Integer::TAG);
    assert_eq!(Integer::get(&node, &big), Some(&Integer { ival: 7 }));
    assert_eq!(AConst::get(&node, &big), None);
    let c = AConst {
        val: None,
        location: Loc(3),
    };
    let node = c.store(&mut big);
    assert!(AConst::get(&node, &big).is_some_and(AConst::isnull));
}

#[test]
fn big_nodes_live_in_side_vectors() {
    let mut big = BigNodes::default();
    let s = SelectStmt {
        all: true,
        ..SelectStmt::default()
    };
    let node = s.store(&mut big);
    assert_eq!(node, Node::SelectStmt(0));
    assert_eq!(SelectStmt::get(&node, &big).map(|s| s.all), Some(true));
    assert_eq!(RangeVar::get(&node, &big), None);
    // `long howMany` would raise `Node`'s alignment to 8.
    let fetch = FetchStmt {
        how_many: FETCH_ALL,
        ..FetchStmt::default()
    };
    assert_eq!(fetch.store(&mut big), Node::FetchStmt(0));
    big.clear();
    assert_eq!(SelectStmt::get(&node, &big), None);
}

#[test]
fn node_stays_small() {
    // 32 bytes of fields plus the discriminant (decision D19).
    assert_eq!(std::mem::size_of::<Node>(), 36);
    assert_eq!(std::mem::align_of::<Node>(), 4);
}

#[test]
fn tags_are_dense_and_in_order() {
    for (i, t) in NodeTag::ALL.iter().enumerate() {
        assert_eq!(*t as usize, i);
        assert_eq!(NODES[i].tag, *t);
    }
    assert_eq!(NodeTag::ALL[0], NodeTag::List);
}

#[test]
fn enums_keep_c_values() {
    // PARTITION_STRATEGY_LIST = 'l' (parsenodes.h); the oracle prints
    // PARTITION BY LIST as `:strategy 108`.
    assert_eq!(PartitionStrategy::List as i32, 108);
    assert_eq!(PartitionStrategy::default(), PartitionStrategy::Undefined);
    assert_eq!(
        FunctionParameterMode::FuncParamDefault as i32,
        i32::from(b'd')
    );
    assert_eq!(SetOperation::default(), SetOperation::SetopNone);
    assert_eq!(AExprKind::from_c(1), Some(AExprKind::AexprOpAny));
    assert_eq!(LimitOption::from_c(3), None);
    assert_eq!(FETCH_ALL, i64::MAX);
    assert_eq!(FKCONSTR_ACTION_CASCADE, b'c');
}
