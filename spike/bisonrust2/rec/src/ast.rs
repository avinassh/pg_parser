//! Flat arena AST mirroring PostgreSQL raw parse nodes.
//! One arena per parse; nodes addressed by u32 ids (0 = NULL), lists by u32
//! ids (0 = NIL) backed by a linked cell pool (O(1) lappend/lcons/concat,
//! same-List-identity semantics as PG for in-place appends), strings as
//! 8-byte `Str` (source span / side buffer / static / keyword).
use crate::lex::Str;

pub type N = u32; // node id, 0 = NULL
pub type L = u32; // list id, 0 = NIL

pub static STATIC_STRS: &[&str] = &[
    "", "pg_catalog", "+", "-", "*", "/", "%", "^", "<", ">", "=", "<=", ">=", "<>", "~~", "!~~", "~~*", "!~~*", "~", "!~",
    "like_escape", "similar_to_escape", "bool", "int4", "int2", "int8", "float4", "float8", "numeric", "bpchar", "varchar",
    "bit", "varbit", "timestamp", "timestamptz", "time", "timetz", "interval", "text", "char", "date", "name", "unknown",
    "overlaps", "substring", "position", "trim", "btrim", "ltrim", "rtrim", "overlay", "extract", "normalize", "collation_for",
    "xmlexists", "json", "-", "?column?", "nullif", "coalesce", "greatest", "least", "count", "system_user",
    "current_user", "session_user", "user", "current_role", "current_catalog", "current_schema", "any", "all", "some",
    "timezone", "every", "NFC", "pg_collation_for", "is_normalized", "the_end",
    "BETWEEN", "NOT BETWEEN", "BETWEEN SYMMETRIC", "NOT BETWEEN SYMMETRIC", "NFD", "NFKC", "NFKD", "both", "leading", "trailing",
    "year", "month", "day", "hour", "minute", "second",
];
// static string ids (must match STATIC_STRS order)
pub mod s {
    pub const PG_CATALOG: u32 = 1;
    pub const PLUS: u32 = 2;
    pub const MINUS: u32 = 3;
    pub const STAR: u32 = 4;
    pub const SLASH: u32 = 5;
    pub const PERCENT: u32 = 6;
    pub const CARET: u32 = 7;
    pub const LT: u32 = 8;
    pub const GT: u32 = 9;
    pub const EQ: u32 = 10;
    pub const LE: u32 = 11;
    pub const GE: u32 = 12;
    pub const NE: u32 = 13;
    pub const LIKE: u32 = 14;
    pub const NLIKE: u32 = 15;
    pub const ILIKE: u32 = 16;
    pub const NILIKE: u32 = 17;
    pub const SIM: u32 = 18;
    pub const NSIM: u32 = 19;
    pub const LIKE_ESCAPE: u32 = 20;
    pub const SIMILAR_TO_ESCAPE: u32 = 21;
    pub const BOOL: u32 = 22;
    pub const INT4: u32 = 23;
    pub const INT2: u32 = 24;
    pub const INT8: u32 = 25;
    pub const FLOAT4: u32 = 26;
    pub const FLOAT8: u32 = 27;
    pub const NUMERIC: u32 = 28;
    pub const BPCHAR: u32 = 29;
    pub const VARCHAR: u32 = 30;
    pub const BIT: u32 = 31;
    pub const VARBIT: u32 = 32;
    pub const TIMESTAMP: u32 = 33;
    pub const TIMESTAMPTZ: u32 = 34;
    pub const TIME: u32 = 35;
    pub const TIMETZ: u32 = 36;
    pub const INTERVAL: u32 = 37;
    pub const TEXT: u32 = 38;
    pub const CHAR: u32 = 39;
    pub const DATE: u32 = 40;
    pub const NAME: u32 = 41;
    pub const UNKNOWN: u32 = 42;
    pub const OVERLAPS: u32 = 43;
    pub const SUBSTRING: u32 = 44;
    pub const POSITION: u32 = 45;
    pub const TRIM: u32 = 46;
    pub const BTRIM: u32 = 47;
    pub const LTRIM: u32 = 48;
    pub const RTRIM: u32 = 49;
    pub const OVERLAY: u32 = 50;
    pub const EXTRACT: u32 = 51;
    pub const NORMALIZE: u32 = 52;
    pub const COLLATION_FOR: u32 = 53;
    pub const XMLEXISTS: u32 = 54;
    pub const JSON: u32 = 55;
    pub const QCOLUMN: u32 = 57;
    pub const NULLIF: u32 = 58;
    pub const COALESCE: u32 = 59;
    pub const GREATEST: u32 = 60;
    pub const LEAST: u32 = 61;
    pub const COUNT: u32 = 62;
    pub const SYSTEM_USER: u32 = 63;
    pub const TIMEZONE: u32 = 73;
    pub const EVERY: u32 = 74;
    pub const NFC: u32 = 75;
    pub const PG_COLLATION_FOR: u32 = 76;
    pub const IS_NORMALIZED: u32 = 77;
    pub const BETWEEN: u32 = 79;
    pub const NOT_BETWEEN: u32 = 80;
    pub const BETWEEN_SYM: u32 = 81;
    pub const NOT_BETWEEN_SYM: u32 = 82;
    pub const NFD: u32 = 83;
    pub const NFKC: u32 = 84;
    pub const NFKD: u32 = 85;
    pub const YEAR: u32 = 89;
    pub const MONTH: u32 = 90;
    pub const DAY: u32 = 91;
    pub const HOUR: u32 = 92;
    pub const MINUTE: u32 = 93;
    pub const SECOND: u32 = 94;
}

#[derive(Clone, Copy, Debug)]
pub struct SelectStmt {
    pub distinct_clause: L,
    pub into_clause: N,
    pub target_list: L,
    pub from_clause: L,
    pub where_clause: N,
    pub group_clause: L,
    pub group_distinct: bool,
    pub all: bool,
    pub op: u8,
    pub limit_option: u8,
    pub having_clause: N,
    pub window_clause: L,
    pub values_lists: L,
    pub sort_clause: L,
    pub limit_offset: N,
    pub limit_count: N,
    pub locking_clause: L,
    pub with_clause: N,
    pub larg: N,
    pub rarg: N,
}
impl Default for SelectStmt {
    fn default() -> Self {
        SelectStmt { distinct_clause: 0, into_clause: 0, target_list: 0, from_clause: 0, where_clause: 0, group_clause: 0, group_distinct: false, all: false, op: 0, limit_option: 0, having_clause: 0, window_clause: 0, values_lists: 0, sort_clause: 0, limit_offset: 0, limit_count: 0, locking_clause: 0, with_clause: 0, larg: 0, rarg: 0 }
    }
}

/// A_Const value kinds
pub const AC_NONE: u8 = 0;
pub const AC_INT: u8 = 1;
pub const AC_FLOAT: u8 = 2;
pub const AC_BOOL: u8 = 3;
pub const AC_STR: u8 = 4;
pub const AC_BITSTR: u8 = 5;

#[derive(Clone, Copy, Debug)]
pub enum Node {
    Null,
    List(L),
    String(Str),
    Integer(i32),
    Float(Str),
    Boolean(bool),
    BitString(Str),
    RawStmt { stmt: N, stmt_location: i32, stmt_len: i32 },
    Select(u32), // index into Ast::selects
    ResTarget { name: Str, indirection: L, val: N, location: i32 },
    ColumnRef { fields: L, location: i32 },
    ParamRef { number: i32, location: i32 },
    AExpr { kind: u8, name: L, lexpr: N, rexpr: N, rexpr_list_start: i32, rexpr_list_end: i32, location: i32 },
    AConst { kind: u8, isnull: bool, ival: i32, sval: Str, location: i32 },
    TypeCast { arg: N, type_name: N, location: i32 },
    CollateClause { arg: N, collname: L, location: i32 },
    FuncCall { funcname: L, args: L, agg_order: L, agg_filter: N, over: N, agg_within_group: bool, agg_star: bool, agg_distinct: bool, func_variadic: bool, funcformat: u8, location: i32 },
    AStar,
    AIndices { is_slice: bool, lidx: N, uidx: N },
    AIndirection { arg: N, indirection: L },
    AArrayExpr { elements: L, list_start: i32, list_end: i32, location: i32 },
    RangeVar { catalogname: Str, schemaname: Str, relname: Str, inh: bool, relpersistence: u8, alias: N, location: i32 },
    Alias { aliasname: Str, colnames: L },
    RangeSubselect { lateral: bool, subquery: N, alias: N },
    RangeFunction { lateral: bool, ordinality: bool, is_rowsfrom: bool, functions: L, alias: N, coldeflist: L },
    JoinExpr { jointype: u8, is_natural: bool, larg: N, rarg: N, using_clause: L, join_using_alias: N, quals: N, alias: N },
    BoolExpr { boolop: u8, args: L, location: i32 },
    SubLink { sub_link_type: u8, testexpr: N, oper_name: L, subselect: N, location: i32 },
    CaseExpr { arg: N, args: L, defresult: N, location: i32 },
    CaseWhen { expr: N, result: N, location: i32 },
    NullTest { arg: N, nulltesttype: u8, location: i32 },
    BooleanTest { arg: N, booltesttype: u8, location: i32 },
    SortBy { node: N, sortby_dir: u8, sortby_nulls: u8, use_op: L, location: i32 },
    WindowDef { name: Str, refname: Str, partition_clause: L, order_clause: L, frame_options: i32, start_offset: N, end_offset: N, location: i32 },
    TypeName { names: L, setof: bool, pct_type: bool, typmods: L, typemod: i32, array_bounds: L, location: i32 },
    WithClause { ctes: L, recursive: bool, location: i32 },
    CommonTableExpr { ctename: Str, aliascolnames: L, ctematerialized: u8, ctequery: N, search_clause: N, cycle_clause: N, location: i32 },
    RowExpr { args: L, row_format: u8, colnames: L, location: i32 },
    CoalesceExpr { args: L, location: i32 },
    MinMaxExpr { op: u8, args: L, location: i32 },
    SQLValueFunction { op: u8, typmod: i32, location: i32 },
    GroupingSet { kind: u8, content: L, location: i32 },
    LockingClause { locked_rels: L, strength: u8, wait_policy: u8 },
    IntoClause { rel: N, col_names: L, access_method: Str, options: L, on_commit: u8, table_space_name: Str, skip_data: bool },
    GroupingFunc { args: L, location: i32 },
    NamedArgExpr { arg: N, name: Str, location: i32 },
    SetToDefault { location: i32 },
    RangeTableSample { relation: N, method: L, args: L, repeatable: N, location: i32 },
    ColumnDef { colname: Str, type_name: N, coll_clause: N, location: i32 },
    CTESearchClause { search_col_list: L, search_breadth_first: bool, search_seq_column: Str, location: i32 },
    CTECycleClause { cycle_col_list: L, cycle_mark_column: Str, cycle_mark_value: N, cycle_mark_default: N, cycle_path_column: Str, location: i32 },
    // gram.y-private helper structs
    SelectLimit { limit_offset: N, limit_count: N, limit_option: u8, offset_loc: i32, count_loc: i32, option_loc: i32 },
    GroupClause { distinct: bool, list: L },
}

#[derive(Clone, Copy, Default)]
pub struct ListHdr { pub head: u32, pub tail: u32, pub len: u32 }
#[derive(Clone, Copy, Default)]
pub struct Cell { pub val: N, pub next: u32 }

pub struct Ast {
    pub nodes: Vec<Node>,
    pub selects: Vec<SelectStmt>,
    pub lists: Vec<ListHdr>,
    pub cells: Vec<Cell>,
    /// side buffer for decoded strings (lexer + actions)
    pub sb: Vec<u8>,
    /// number of reduced rules whose action is not ported
    pub unported: u32,
    pub track: bool,
    pub unported_rules: Vec<u16>,
    pub parsetree: L,
}

impl Default for Ast { fn default() -> Self { Self::new() } }

impl Ast {
    pub fn new() -> Self {
        let mut a = Ast { nodes: Vec::new(), selects: Vec::new(), lists: Vec::new(), cells: Vec::new(), sb: Vec::new(), unported: 0, track: false, unported_rules: Vec::new(), parsetree: 0 };
        a.reset();
        a
    }
    pub fn with_capacity(n: usize) -> Self {
        let mut a = Ast { nodes: Vec::with_capacity(n), selects: Vec::with_capacity(n / 16), lists: Vec::with_capacity(n / 2), cells: Vec::with_capacity(n), sb: Vec::with_capacity(n), unported: 0, track: false, unported_rules: Vec::new(), parsetree: 0 };
        a.reset();
        a
    }
    /// Reset for reuse (keeps capacity).
    pub fn reset(&mut self) {
        self.nodes.clear();
        self.nodes.push(Node::Null);
        self.selects.clear();
        self.lists.clear();
        self.lists.push(ListHdr::default());
        self.cells.clear();
        self.cells.push(Cell::default());
        self.sb.clear();
        self.unported = 0;
        self.unported_rules.clear();
        self.parsetree = 0;
    }
    #[inline]
    pub fn mk(&mut self, n: Node) -> u64 {
        let id = self.nodes.len() as u32;
        self.nodes.push(n);
        id as u64
    }
    #[inline]
    pub fn node(&self, id: N) -> &Node { &self.nodes[id as usize] }
    #[inline]
    pub fn node_mut(&mut self, id: N) -> &mut Node { &mut self.nodes[id as usize] }
    #[inline]
    pub fn sel(&mut self, id: N) -> &mut SelectStmt {
        match self.nodes[id as usize] { Node::Select(i) => &mut self.selects[i as usize], _ => panic!("not a SelectStmt") }
    }
    pub fn sel_ref(&self, id: N) -> &SelectStmt {
        match self.nodes[id as usize] { Node::Select(i) => &self.selects[i as usize], _ => panic!("not a SelectStmt") }
    }
    #[inline]
    pub fn new_select(&mut self) -> (u64, &mut SelectStmt) {
        let i = self.selects.len() as u32;
        self.selects.push(SelectStmt::default());
        let id = self.mk(Node::Select(i));
        (id, self.selects.last_mut().unwrap())
    }
    pub fn is_select(&self, id: N) -> bool { matches!(self.nodes[id as usize], Node::Select(_)) }

    // ---- lists
    #[inline]
    fn cell(&mut self, v: N, next: u32) -> u32 {
        let c = self.cells.len() as u32;
        self.cells.push(Cell { val: v, next });
        c
    }
    #[inline]
    pub fn list1(&mut self, v: N) -> u64 {
        let c = self.cell(v, 0);
        let id = self.lists.len() as u32;
        self.lists.push(ListHdr { head: c, tail: c, len: 1 });
        id as u64
    }
    #[inline]
    pub fn list2(&mut self, a: N, b: N) -> u64 { let l = self.list1(a); self.lappend(l, b) }
    #[inline]
    pub fn list3(&mut self, a: N, b: N, c: N) -> u64 { let l = self.list2(a, b); self.lappend(l, c) }
    /// lappend: returns the (possibly new) list id; appends in place.
    #[inline]
    pub fn lappend(&mut self, l: u64, v: N) -> u64 {
        let l = l as u32;
        if l == 0 { return self.list1(v); }
        let c = self.cell(v, 0);
        let h = &mut self.lists[l as usize];
        let t = h.tail;
        h.tail = c;
        h.len += 1;
        self.cells[t as usize].next = c;
        l as u64
    }
    #[inline]
    pub fn lcons(&mut self, v: N, l: u64) -> u64 {
        let l = l as u32;
        if l == 0 { return self.list1(v); }
        let h = self.lists[l as usize].head;
        let c = self.cell(v, h);
        let hd = &mut self.lists[l as usize];
        hd.head = c;
        hd.len += 1;
        l as u64
    }
    /// list_concat(a, b): appends b's cells (copied) to a, in place.
    pub fn concat(&mut self, a: u64, b: u64) -> u64 {
        if b == 0 { return a; }
        if a == 0 { return self.copy_list(b); }
        let items = self.items(b as u32);
        let mut l = a;
        for v in items { l = self.lappend(l, v); }
        l
    }
    pub fn copy_list(&mut self, l: u64) -> u64 {
        let items = self.items(l as u32);
        let mut r = 0;
        for v in items { r = self.lappend(r, v); }
        r
    }
    #[inline]
    pub fn llen(&self, l: L) -> usize { if l == 0 { 0 } else { self.lists[l as usize].len as usize } }
    pub fn items(&self, l: L) -> Vec<N> {
        let mut v = Vec::with_capacity(self.llen(l));
        if l == 0 { return v; }
        let mut c = self.lists[l as usize].head;
        while c != 0 {
            v.push(self.cells[c as usize].val);
            c = self.cells[c as usize].next;
        }
        v
    }
    #[inline]
    pub fn first(&self, l: L) -> N { if l == 0 { 0 } else { self.cells[self.lists[l as usize].head as usize].val } }
    #[inline]
    pub fn last(&self, l: L) -> N { if l == 0 { 0 } else { self.cells[self.lists[l as usize].tail as usize].val } }
    pub fn nth(&self, l: L, n: usize) -> N {
        let mut c = self.lists[l as usize].head;
        for _ in 0..n { c = self.cells[c as usize].next; }
        self.cells[c as usize].val
    }
    /// Wrap a List as a node (PG Lists are Nodes); NIL -> NULL.
    #[inline]
    pub fn lnode(&mut self, l: u64) -> N { if l == 0 { 0 } else { self.mk(Node::List(l as u32)) as N } }

    // ---- strings
    #[inline]
    pub fn string(&mut self, s: u64) -> N { self.mk(Node::String(Str(s))) as N }
    #[inline]
    pub fn sstr(&mut self, id: u32) -> N { self.mk(Node::String(Str::stat(id))) as N }
    pub fn str_bytes<'a>(&'a self, src: &'a [u8], s: Str) -> &'a [u8] { s.get(src, &self.sb) }
    pub fn push_str(&mut self, b: &[u8]) -> Str {
        let off = self.sb.len();
        self.sb.extend_from_slice(b);
        Str::buf(off, b.len())
    }
}

// ---------------------------------------------------------------------------
// enum name tables for JSON output (libpg_query 18 naming)
pub static AEXPR_KIND: [&str; 14] = ["AEXPR_OP", "AEXPR_OP_ANY", "AEXPR_OP_ALL", "AEXPR_DISTINCT", "AEXPR_NOT_DISTINCT", "AEXPR_NULLIF", "AEXPR_IN", "AEXPR_LIKE", "AEXPR_ILIKE", "AEXPR_SIMILAR", "AEXPR_BETWEEN", "AEXPR_NOT_BETWEEN", "AEXPR_BETWEEN_SYM", "AEXPR_NOT_BETWEEN_SYM"];
pub mod aexpr {
    pub const OP: u8 = 0; pub const OP_ANY: u8 = 1; pub const OP_ALL: u8 = 2; pub const DISTINCT: u8 = 3; pub const NOT_DISTINCT: u8 = 4; pub const NULLIF: u8 = 5; pub const IN: u8 = 6; pub const LIKE: u8 = 7; pub const ILIKE: u8 = 8; pub const SIMILAR: u8 = 9; pub const BETWEEN: u8 = 10; pub const NOT_BETWEEN: u8 = 11; pub const BETWEEN_SYM: u8 = 12; pub const NOT_BETWEEN_SYM: u8 = 13;
}
pub static SETOP: [&str; 4] = ["SETOP_NONE", "SETOP_UNION", "SETOP_INTERSECT", "SETOP_EXCEPT"];
pub static LIMITOPT: [&str; 3] = ["LIMIT_OPTION_DEFAULT", "LIMIT_OPTION_COUNT", "LIMIT_OPTION_WITH_TIES"];
pub static SORTDIR: [&str; 4] = ["SORTBY_DEFAULT", "SORTBY_ASC", "SORTBY_DESC", "SORTBY_USING"];
pub static SORTNULLS: [&str; 3] = ["SORTBY_NULLS_DEFAULT", "SORTBY_NULLS_FIRST", "SORTBY_NULLS_LAST"];
pub static JOINTYPE: [&str; 10] = ["JOIN_INNER", "JOIN_LEFT", "JOIN_FULL", "JOIN_RIGHT", "JOIN_SEMI", "JOIN_ANTI", "JOIN_RIGHT_SEMI", "JOIN_RIGHT_ANTI", "JOIN_UNIQUE_OUTER", "JOIN_UNIQUE_INNER"];
pub static BOOLOP: [&str; 3] = ["AND_EXPR", "OR_EXPR", "NOT_EXPR"];
pub static SUBLINK: [&str; 8] = ["EXISTS_SUBLINK", "ALL_SUBLINK", "ANY_SUBLINK", "ROWCOMPARE_SUBLINK", "EXPR_SUBLINK", "MULTIEXPR_SUBLINK", "ARRAY_SUBLINK", "CTE_SUBLINK"];
pub static NULLTEST: [&str; 2] = ["IS_NULL", "IS_NOT_NULL"];
pub static BOOLTEST: [&str; 6] = ["IS_TRUE", "IS_NOT_TRUE", "IS_FALSE", "IS_NOT_FALSE", "IS_UNKNOWN", "IS_NOT_UNKNOWN"];
pub static COERCE: [&str; 4] = ["COERCE_EXPLICIT_CALL", "COERCE_EXPLICIT_CAST", "COERCE_IMPLICIT_CAST", "COERCE_SQL_SYNTAX"];
pub static MINMAX: [&str; 2] = ["IS_GREATEST", "IS_LEAST"];
pub static SVFOP: [&str; 15] = ["SVFOP_CURRENT_DATE", "SVFOP_CURRENT_TIME", "SVFOP_CURRENT_TIME_N", "SVFOP_CURRENT_TIMESTAMP", "SVFOP_CURRENT_TIMESTAMP_N", "SVFOP_LOCALTIME", "SVFOP_LOCALTIME_N", "SVFOP_LOCALTIMESTAMP", "SVFOP_LOCALTIMESTAMP_N", "SVFOP_CURRENT_ROLE", "SVFOP_CURRENT_USER", "SVFOP_USER", "SVFOP_SESSION_USER", "SVFOP_CURRENT_CATALOG", "SVFOP_CURRENT_SCHEMA"];
pub static GSKIND: [&str; 5] = ["GROUPING_SET_EMPTY", "GROUPING_SET_SIMPLE", "GROUPING_SET_ROLLUP", "GROUPING_SET_CUBE", "GROUPING_SET_SETS"];
pub static LCS: [&str; 5] = ["LCS_NONE", "LCS_FORKEYSHARE", "LCS_FORSHARE", "LCS_FORNOKEYUPDATE", "LCS_FORUPDATE"];
pub static LWP: [&str; 3] = ["LockWaitBlock", "LockWaitSkip", "LockWaitError"];
pub static CTEMAT: [&str; 3] = ["CTEMaterializeDefault", "CTEMaterializeAlways", "CTEMaterializeNever"];
pub static ONCOMMIT: [&str; 4] = ["ONCOMMIT_NOOP", "ONCOMMIT_PRESERVE_ROWS", "ONCOMMIT_DELETE_ROWS", "ONCOMMIT_DROP"];

// ---------------------------------------------------------------------------
// JSON writer in libpg_query's pg_query_parse format (defaults omitted).
pub struct Json<'a> { pub a: &'a Ast, pub src: &'a [u8], pub o: Vec<u8>, pub bare: bool, pub cur_bare: bool }

impl<'a> Json<'a> {
    fn s(&mut self, b: &[u8]) { self.o.extend_from_slice(b); }
    fn tok(&mut self, b: &[u8]) {
        self.o.push(b'"');
        for &c in b {
            match c {
                b'"' => self.s(b"\\\""),
                b'\\' => self.s(b"\\\\"),
                b'\n' => self.s(b"\\n"),
                b'\r' => self.s(b"\\r"),
                b'\t' => self.s(b"\\t"),
                0x08 => self.s(b"\\b"),
                0x0c => self.s(b"\\f"),
                c if c < 0x20 => { let t = format!("\\u{:04x}", c); self.s(t.as_bytes()) }
                c => self.o.push(c),
            }
        }
        self.o.push(b'"');
    }
    fn fstr(&mut self, k: &str, v: Str) {
        if v.is_null() { return; }
        let b = v.get(self.src, &self.a.sb);
        if b.is_empty() { return; }
        let b = b.to_vec();
        self.key(k);
        self.tok(&b);
        self.o.push(b',');
    }
    /// value nodes (String/Float/BitString): always written, NULL -> null
    fn fval(&mut self, k: &str, v: Str) {
        self.key(k);
        if v.is_null() { self.s(b"null,"); return; }
        let b = v.get(self.src, &self.a.sb).to_vec();
        self.tok(&b);
        self.o.push(b',');
    }
    fn key(&mut self, k: &str) { self.o.push(b'"'); self.s(k.as_bytes()); self.s(b"\":"); }
    fn fint(&mut self, k: &str, v: i32) { if v != 0 { self.key(k); let t = v.to_string(); self.s(t.as_bytes()); self.o.push(b','); } }
    fn fbool(&mut self, k: &str, v: bool) { if v { self.key(k); self.s(b"true,"); } }
    fn fenum(&mut self, k: &str, v: &str) { self.key(k); self.o.push(b'"'); self.s(v.as_bytes()); self.s(b"\","); }
    fn fchar(&mut self, k: &str, v: u8) { if v != 0 { self.key(k); self.o.push(b'"'); self.o.push(v); self.s(b"\","); } }
    fn fnode(&mut self, k: &str, n: N) { if n != 0 { self.key(k); self.node(n); self.o.push(b','); } }
    fn flist(&mut self, k: &str, l: L) {
        if l == 0 { return; }
        self.key(k);
        self.list(l);
        self.o.push(b',');
    }
    fn list(&mut self, l: L) {
        self.o.push(b'[');
        let items = self.a.items(l);
        for (i, v) in items.iter().enumerate() {
            if i > 0 { self.o.push(b','); }
            if *v == 0 { self.s(b"{}"); } else { self.node(*v); }
        }
        self.o.push(b']');
    }
    fn end(&mut self) {
        if self.o.last() == Some(&b',') { self.o.pop(); }
        self.o.push(b'}');
    }
    fn begin(&mut self, t: &str) {
        if self.cur_bare { self.cur_bare = false; self.o.push(b'{'); return; }
        self.o.push(b'"'); self.s(t.as_bytes()); self.s(b"\":{");
    }
    pub fn node(&mut self, id: N) {
        let n = *self.a.node(id);
        let bare = std::mem::take(&mut self.bare);
        self.cur_bare = bare;
        if !bare { self.o.push(b'{'); }
        match n {
            Node::Null => {}
            Node::List(l) => { self.begin("List"); self.flist("items", l); self.end(); }
            Node::String(v) => { self.begin("String"); self.fval("sval", v); self.end(); }
            Node::Integer(v) => { self.begin("Integer"); self.fint("ival", v); self.end(); }
            Node::Float(v) => { self.begin("Float"); self.fval("fval", v); self.end(); }
            Node::Boolean(v) => { self.begin("Boolean"); self.fbool("boolval", v); self.end(); }
            Node::BitString(v) => { self.begin("BitString"); self.fval("bsval", v); self.end(); }
            Node::RawStmt { stmt, stmt_location, stmt_len } => { self.begin("RawStmt"); self.fnode("stmt", stmt); self.fint("stmt_location", stmt_location); self.fint("stmt_len", stmt_len); self.end(); }
            Node::Select(i) => {
                let s = self.a.selects[i as usize];
                self.begin("SelectStmt");
                self.flist("distinctClause", s.distinct_clause);
                self.fspec("intoClause", s.into_clause);
                self.flist("targetList", s.target_list);
                self.flist("fromClause", s.from_clause);
                self.fnode("whereClause", s.where_clause);
                self.flist("groupClause", s.group_clause);
                self.fbool("groupDistinct", s.group_distinct);
                self.fnode("havingClause", s.having_clause);
                self.flist("windowClause", s.window_clause);
                self.flist("valuesLists", s.values_lists);
                self.flist("sortClause", s.sort_clause);
                self.fnode("limitOffset", s.limit_offset);
                self.fnode("limitCount", s.limit_count);
                self.fenum("limitOption", LIMITOPT[s.limit_option as usize]);
                self.flist("lockingClause", s.locking_clause);
                self.fspec("withClause", s.with_clause);
                self.fenum("op", SETOP[s.op as usize]);
                self.fbool("all", s.all);
                self.fspec("larg", s.larg);
                self.fspec("rarg", s.rarg);
                self.end();
            }
            Node::ResTarget { name, indirection, val, location } => { self.begin("ResTarget"); self.fstr("name", name); self.flist("indirection", indirection); self.fnode("val", val); self.fint("location", location); self.end(); }
            Node::ColumnRef { fields, location } => { self.begin("ColumnRef"); self.flist("fields", fields); self.fint("location", location); self.end(); }
            Node::ParamRef { number, location } => { self.begin("ParamRef"); self.fint("number", number); self.fint("location", location); self.end(); }
            Node::AExpr { kind, name, lexpr, rexpr, rexpr_list_start, rexpr_list_end, location } => {
                self.begin("A_Expr"); self.fenum("kind", AEXPR_KIND[kind as usize]); self.flist("name", name); self.fnode("lexpr", lexpr); self.fnode("rexpr", rexpr);
                self.fint("rexpr_list_start", rexpr_list_start); self.fint("rexpr_list_end", rexpr_list_end); self.fint("location", location); self.end();
            }
            Node::AConst { kind, isnull, ival, sval, location } => {
                self.begin("A_Const");
                if isnull { self.fbool("isnull", true); } else {
                    match kind {
                        AC_INT => { self.key("ival"); self.o.push(b'{'); self.fint("ival", ival); self.end(); self.o.push(b','); }
                        AC_FLOAT => { self.key("fval"); self.o.push(b'{'); self.fval("fval", sval); self.end(); self.o.push(b','); }
                        AC_BOOL => { self.key("boolval"); self.o.push(b'{'); self.fbool("boolval", ival != 0); self.end(); self.o.push(b','); }
                        AC_STR => { self.key("sval"); self.o.push(b'{'); self.fval("sval", sval); self.end(); self.o.push(b','); }
                        AC_BITSTR => { self.key("bsval"); self.o.push(b'{'); self.fval("bsval", sval); self.end(); self.o.push(b','); }
                        _ => {}
                    }
                }
                self.fint("location", location);
                self.end();
            }
            Node::TypeCast { arg, type_name, location } => { self.begin("TypeCast"); self.fnode("arg", arg); self.fspec("typeName", type_name); self.fint("location", location); self.end(); }
            Node::CollateClause { arg, collname, location } => { self.begin("CollateClause"); self.fnode("arg", arg); self.flist("collname", collname); self.fint("location", location); self.end(); }
            Node::FuncCall { funcname, args, agg_order, agg_filter, over, agg_within_group, agg_star, agg_distinct, func_variadic, funcformat, location } => {
                self.begin("FuncCall"); self.flist("funcname", funcname); self.flist("args", args); self.flist("agg_order", agg_order); self.fnode("agg_filter", agg_filter);
                self.fspec("over", over); self.fbool("agg_within_group", agg_within_group); self.fbool("agg_star", agg_star); self.fbool("agg_distinct", agg_distinct);
                self.fbool("func_variadic", func_variadic); self.fenum("funcformat", COERCE[funcformat as usize]); self.fint("location", location); self.end();
            }
            Node::AStar => { self.begin("A_Star"); self.end(); }
            Node::AIndices { is_slice, lidx, uidx } => { self.begin("A_Indices"); self.fbool("is_slice", is_slice); self.fnode("lidx", lidx); self.fnode("uidx", uidx); self.end(); }
            Node::AIndirection { arg, indirection } => { self.begin("A_Indirection"); self.fnode("arg", arg); self.flist("indirection", indirection); self.end(); }
            Node::AArrayExpr { elements, list_start, list_end, location } => { self.begin("A_ArrayExpr"); self.flist("elements", elements); self.fint("list_start", list_start); self.fint("list_end", list_end); self.fint("location", location); self.end(); }
            Node::RangeVar { catalogname, schemaname, relname, inh, relpersistence, alias, location } => {
                self.rangevar_body(catalogname, schemaname, relname, inh, relpersistence, alias, location);
            }
            Node::Alias { aliasname, colnames } => { self.begin("Alias"); self.fstr("aliasname", aliasname); self.flist("colnames", colnames); self.end(); }
            Node::RangeSubselect { lateral, subquery, alias } => { self.begin("RangeSubselect"); self.fbool("lateral", lateral); self.fnode("subquery", subquery); self.fspec("alias", alias); self.end(); }
            Node::RangeFunction { lateral, ordinality, is_rowsfrom, functions, alias, coldeflist } => {
                self.begin("RangeFunction"); self.fbool("lateral", lateral); self.fbool("ordinality", ordinality); self.fbool("is_rowsfrom", is_rowsfrom); self.flist("functions", functions); self.fspec("alias", alias); self.flist("coldeflist", coldeflist); self.end();
            }
            Node::JoinExpr { jointype, is_natural, larg, rarg, using_clause, join_using_alias, quals, alias } => {
                self.begin("JoinExpr"); self.fenum("jointype", JOINTYPE[jointype as usize]); self.fbool("isNatural", is_natural); self.fnode("larg", larg); self.fnode("rarg", rarg);
                self.flist("usingClause", using_clause); self.fspec("join_using_alias", join_using_alias); self.fnode("quals", quals); self.fspec("alias", alias); self.end();
            }
            Node::BoolExpr { boolop, args, location } => { self.begin("BoolExpr"); self.fenum("boolop", BOOLOP[boolop as usize]); self.flist("args", args); self.fint("location", location); self.end(); }
            Node::SubLink { sub_link_type, testexpr, oper_name, subselect, location } => {
                self.begin("SubLink"); self.fenum("subLinkType", SUBLINK[sub_link_type as usize]); self.fnode("testexpr", testexpr); self.flist("operName", oper_name); self.fnode("subselect", subselect); self.fint("location", location); self.end();
            }
            Node::CaseExpr { arg, args, defresult, location } => { self.begin("CaseExpr"); self.fnode("arg", arg); self.flist("args", args); self.fnode("defresult", defresult); self.fint("location", location); self.end(); }
            Node::CaseWhen { expr, result, location } => { self.begin("CaseWhen"); self.fnode("expr", expr); self.fnode("result", result); self.fint("location", location); self.end(); }
            Node::NullTest { arg, nulltesttype, location } => { self.begin("NullTest"); self.fnode("arg", arg); self.fenum("nulltesttype", NULLTEST[nulltesttype as usize]); self.fint("location", location); self.end(); }
            Node::BooleanTest { arg, booltesttype, location } => { self.begin("BooleanTest"); self.fnode("arg", arg); self.fenum("booltesttype", BOOLTEST[booltesttype as usize]); self.fint("location", location); self.end(); }
            Node::SortBy { node, sortby_dir, sortby_nulls, use_op, location } => {
                self.begin("SortBy"); self.fnode("node", node); self.fenum("sortby_dir", SORTDIR[sortby_dir as usize]); self.fenum("sortby_nulls", SORTNULLS[sortby_nulls as usize]); self.flist("useOp", use_op); self.fint("location", location); self.end();
            }
            Node::WindowDef { .. } => { self.begin("WindowDef"); self.windowdef_body(id); self.end(); }
            Node::TypeName { .. } => { self.begin("TypeName"); self.typename_body(id); self.end(); }
            Node::WithClause { ctes, recursive, location } => { self.begin("WithClause"); self.withclause_body(ctes, recursive, location); self.end(); }
            Node::CommonTableExpr { ctename, aliascolnames, ctematerialized, ctequery, search_clause, cycle_clause, location } => {
                self.begin("CommonTableExpr"); self.fstr("ctename", ctename); self.flist("aliascolnames", aliascolnames); self.fenum("ctematerialized", CTEMAT[ctematerialized as usize]);
                self.fnode("ctequery", ctequery); self.fspec("search_clause", search_clause); self.fspec("cycle_clause", cycle_clause); self.fint("location", location); self.end();
            }
            Node::RowExpr { args, row_format, colnames, location } => { self.begin("RowExpr"); self.flist("args", args); self.fenum("row_format", COERCE[row_format as usize]); self.flist("colnames", colnames); self.fint("location", location); self.end(); }
            Node::CoalesceExpr { args, location } => { self.begin("CoalesceExpr"); self.flist("args", args); self.fint("location", location); self.end(); }
            Node::MinMaxExpr { op, args, location } => { self.begin("MinMaxExpr"); self.fenum("op", MINMAX[op as usize]); self.flist("args", args); self.fint("location", location); self.end(); }
            Node::SQLValueFunction { op, typmod, location } => { self.begin("SQLValueFunction"); self.fenum("op", SVFOP[op as usize]); self.fint("typmod", typmod); self.fint("location", location); self.end(); }
            Node::GroupingSet { kind, content, location } => { self.begin("GroupingSet"); self.fenum("kind", GSKIND[kind as usize]); self.flist("content", content); self.fint("location", location); self.end(); }
            Node::LockingClause { locked_rels, strength, wait_policy } => { self.begin("LockingClause"); self.flist("lockedRels", locked_rels); self.fenum("strength", LCS[strength as usize]); self.fenum("waitPolicy", LWP[wait_policy as usize]); self.end(); }
            Node::IntoClause { rel, col_names, access_method, options, on_commit, table_space_name, skip_data } => {
                self.begin("IntoClause"); self.fspec("rel", rel); self.flist("colNames", col_names); self.fstr("accessMethod", access_method); self.flist("options", options);
                self.fenum("onCommit", ONCOMMIT[on_commit as usize]); self.fstr("tableSpaceName", table_space_name); self.fbool("skipData", skip_data); self.end();
            }
            Node::GroupingFunc { args, location } => { self.begin("GroupingFunc"); self.flist("args", args); self.fint("location", location); self.end(); }
            Node::NamedArgExpr { arg, name, location } => { self.begin("NamedArgExpr"); self.fnode("arg", arg); self.fstr("name", name); self.fint("argnumber", -1); self.fint("location", location); self.end(); }
            Node::SetToDefault { location } => { self.begin("SetToDefault"); self.fint("location", location); self.end(); }
            Node::RangeTableSample { relation, method, args, repeatable, location } => {
                self.begin("RangeTableSample"); self.fnode("relation", relation); self.flist("method", method); self.flist("args", args); self.fnode("repeatable", repeatable); self.fint("location", location); self.end();
            }
            Node::ColumnDef { colname, type_name, coll_clause, location } => {
                self.begin("ColumnDef"); self.fstr("colname", colname); self.fspec("typeName", type_name); self.fbool("is_local", true); self.fspec("collClause", coll_clause); self.fint("location", location); self.end();
            }
            Node::CTESearchClause { search_col_list, search_breadth_first, search_seq_column, location } => {
                self.begin("CTESearchClause"); self.flist("search_col_list", search_col_list); self.fbool("search_breadth_first", search_breadth_first); self.fstr("search_seq_column", search_seq_column); self.fint("location", location); self.end();
            }
            Node::CTECycleClause { cycle_col_list, cycle_mark_column, cycle_mark_value, cycle_mark_default, cycle_path_column, location } => {
                self.begin("CTECycleClause"); self.flist("cycle_col_list", cycle_col_list); self.fstr("cycle_mark_column", cycle_mark_column); self.fnode("cycle_mark_value", cycle_mark_value);
                self.fnode("cycle_mark_default", cycle_mark_default); self.fstr("cycle_path_column", cycle_path_column); self.fint("location", location); self.end();
            }
            Node::SelectLimit { .. } | Node::GroupClause { .. } => { self.begin("INTERNAL"); self.end(); }
        }
        if !bare { self.o.push(b'}'); }
    }
    /// Typed (non-Node*) struct fields are written without the type wrapper.
    fn fspec(&mut self, k: &str, n: N) {
        if n == 0 { return; }
        self.key(k);
        self.bare = true;
        self.node(n);
        self.o.push(b',');
    }
    fn rangevar_body(&mut self, catalogname: Str, schemaname: Str, relname: Str, inh: bool, relpersistence: u8, alias: N, location: i32) {
        self.begin("RangeVar");
        self.fstr("catalogname", catalogname); self.fstr("schemaname", schemaname); self.fstr("relname", relname); self.fbool("inh", inh);
        self.fchar("relpersistence", relpersistence); self.fspec("alias", alias); self.fint("location", location);
        self.end();
    }
    fn typename_body(&mut self, n: N) {
        if let Node::TypeName { names, setof, pct_type, typmods, typemod, array_bounds, location } = *self.a.node(n) {
            self.flist("names", names); self.fbool("setof", setof); self.fbool("pct_type", pct_type); self.flist("typmods", typmods); self.fint("typemod", typemod); self.flist("arrayBounds", array_bounds); self.fint("location", location);
        }
    }
    fn windowdef_body(&mut self, n: N) {
        if let Node::WindowDef { name, refname, partition_clause, order_clause, frame_options, start_offset, end_offset, location } = *self.a.node(n) {
            self.fstr("name", name); self.fstr("refname", refname); self.flist("partitionClause", partition_clause); self.flist("orderClause", order_clause);
            self.fint("frameOptions", frame_options); self.fnode("startOffset", start_offset); self.fnode("endOffset", end_offset); self.fint("location", location);
        }
    }
    fn withclause_body(&mut self, ctes: L, recursive: bool, location: i32) { self.flist("ctes", ctes); self.fbool("recursive", recursive); self.fint("location", location); }

    /// {"version":180006,"stmts":[{"stmt":...,"stmt_location":..,"stmt_len":..},...]}
    pub fn parse_result(&mut self, stmts: L) {
        self.s(b"{\"version\":180006,\"stmts\":[");
        let items = self.a.items(stmts);
        for (i, r) in items.iter().enumerate() {
            if i > 0 { self.o.push(b','); }
            if let Node::RawStmt { stmt, stmt_location, stmt_len } = *self.a.node(*r) {
                self.o.push(b'{');
                self.fnode("stmt", stmt);
                self.fint("stmt_location", stmt_location);
                self.fint("stmt_len", stmt_len);
                self.end();
            }
        }
        self.s(b"]}");
    }
}
