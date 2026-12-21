//! A recycled arena allocates nothing (decision D19).
//!
//! The prototype measured arena reuse at about a quarter of parse time, and
//! C allocates from a memory context that is reset per statement. This test
//! builds a statement's worth of nodes, lists and strings (lexer spans,
//! interned constants and computed strings), with lists that grow while
//! other lists are made, as target lists do, and checks that the second
//! build into recycled buffers makes no allocation at all.

#[global_allocator]
static ALLOC: alloc_count::Counting = alloc_count::Counting;

use pg_ast::{AConst, ArenaRoom, Ast, AstBuffers, Integer, ListId, Loc, PgString, Value};

const SQL: &str = "SELECT a, b, c FROM t WHERE x = 1";

fn build(ast: &mut Ast) -> ListId {
    let mut targets = ListId::NIL;
    for i in 0..64 {
        let name = ast.strs_mut().span(7, 1);
        let col = ast.alloc(PgString { sval: name });
        // A `ColumnRef.fields`-like list, made between appends to `targets`,
        // so `targets` keeps moving to the end of the pool.
        let fields = ast.lists_mut().list_make(&[Some(col.node())]);
        // `makeString("pg_catalog")`: stored once, then the same id.
        let catalog = ast.strs_mut().intern("pg_catalog");
        let qual = ast.alloc(PgString { sval: catalog });
        let fields = ast
            .lists_mut()
            .lcons(Some(qual.node()), fields)
            .expect("short");
        let value = ast.alloc(AConst {
            val: Some(Value::Integer(Integer { ival: i })),
            location: Loc(i),
        });
        let fields = ast
            .lists_mut()
            .lappend(fields, Some(value.node()))
            .expect("short");
        // A computed string, such as `psprintf("%s.%s", ...)`.
        let dotted = ast.strs_mut().push("a.b").expect("room");
        let dotted = ast.alloc(PgString { sval: dotted });
        let fields = ast
            .lists_mut()
            .lappend(fields, Some(dotted.node()))
            .expect("short");
        let first = ast.lists().nth(fields, 0);
        targets = ast.lists_mut().lappend(targets, first).expect("short");
    }
    targets
}

#[test]
fn a_recycled_arena_allocates_nothing() {
    let mut buffers = AstBuffers::default();
    // Warm up: let every vector reach its peak size.
    for _ in 0..2 {
        let mut ast = Ast::with_buffers(SQL, std::mem::take(&mut buffers));
        build(&mut ast);
        ast.seal().expect("valid UTF-8");
        buffers = ast.into_buffers();
    }
    let ((), allocations) = alloc_count::count(|| {
        let mut ast = Ast::with_buffers(SQL, std::mem::take(&mut buffers));
        let targets = build(&mut ast);
        assert_eq!(ast.lists().len(targets), 64);
        ast.seal().expect("valid UTF-8");
        assert_eq!(ast.source(), SQL);
        buffers = ast.into_buffers();
    });
    assert_eq!(
        allocations, 0,
        "a warmed-up, recycled arena must not allocate"
    );
}

#[test]
fn a_reset_arena_allocates_nothing() {
    let mut ast = Ast::new(SQL);
    // Warm up: let every vector reach its peak size.
    for _ in 0..2 {
        ast.reset(SQL);
        build(&mut ast);
        ast.seal().expect("valid UTF-8");
    }
    let ((), allocations) = alloc_count::count(|| {
        ast.reset(SQL);
        let targets = build(&mut ast);
        assert_eq!(ast.lists().len(targets), 64);
        ast.seal().expect("valid UTF-8");
        assert_eq!(ast.source(), SQL);
    });
    assert_eq!(allocations, 0, "a warmed-up, reset arena must not allocate");
    // Nothing of the last parse survives a reset.
    ast.reset("SELECT 1");
    assert_eq!(ast.source(), "SELECT 1");
    assert_eq!(ast.len(), 0);
    assert!(ast.strs().is_empty());
}

#[test]
fn reserved_room_is_used_before_anything_grows() {
    let mut ast = Ast::new(SQL);
    let room = ArenaRoom {
        nodes: 64,
        lists: 64,
        list_items: 64,
        strings: 64,
    };
    ast.reserve(room);
    let (lists, allocations) = alloc_count::count(|| {
        let mut lists = Vec::with_capacity(64);
        for _ in 0..64 {
            let name = ast.strs_mut().span(7, 1);
            let col = ast.alloc(PgString { sval: name });
            lists.push(ast.lists_mut().list_make(&[Some(col.node())]));
        }
        lists
    });
    // The vector of ids above is the only allocation.
    assert_eq!(allocations, 1, "64 nodes, lists and strings fit the room");
    assert_eq!((ast.len(), ast.strs().len()), (64, 64));
    assert!(lists.iter().all(|&l| ast.lists().len(l) == 1));
    // Room an arena already has changes nothing.
    let ((), allocations) = alloc_count::count(|| {
        ast.reset(SQL);
        ast.reserve(room);
    });
    assert_eq!(allocations, 0);
}

#[test]
fn a_fresh_arena_allocates_per_vector_not_per_list() {
    let (_, allocations) = alloc_count::count(|| {
        let mut ast = Ast::new(SQL);
        build(&mut ast);
        ast
    });
    // 64 rounds make 128 lists. One allocation per list would exceed this
    // bound; growing a handful of vectors stays far below it.
    assert!(allocations < 64, "{allocations} allocations for 128 lists");
}
