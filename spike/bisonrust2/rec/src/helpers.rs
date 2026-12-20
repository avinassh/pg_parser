//! Ports of gram.y epilogue helpers and makefuncs.c constructors used by the
//! SELECT / expression actions.
#![allow(non_snake_case, dead_code)]
use crate::ast::*;
use crate::lex::{LexErr, Str};

pub type R = Result<u64, Box<LexErr>>;

/// Action-raised error (ereport / parser_yyerror).  The cursor is the byte
/// location + 1 (exact character cursor/"at or near" text not reproduced).
#[cold]
#[inline(never)]
pub fn perr(msg: &str, loc: i32) -> Box<LexErr> {
    Box::new(LexErr { msg: msg.as_bytes().to_vec(), cursor: if loc >= 0 { loc + 1 } else { 0 } })
}

pub const RELPERSISTENCE_PERMANENT: u8 = b'p';
pub const RELPERSISTENCE_TEMP: u8 = b't';
pub const RELPERSISTENCE_UNLOGGED: u8 = b'u';

// CoercionForm
pub const COERCE_EXPLICIT_CALL: u8 = 0;
pub const COERCE_EXPLICIT_CAST: u8 = 1;
pub const COERCE_IMPLICIT_CAST: u8 = 2;
pub const COERCE_SQL_SYNTAX: u8 = 3;
// BoolExprType
pub const AND_EXPR: u8 = 0;
pub const OR_EXPR: u8 = 1;
pub const NOT_EXPR: u8 = 2;
// SubLinkType
pub const EXISTS_SUBLINK: u8 = 0;
pub const ALL_SUBLINK: u8 = 1;
pub const ANY_SUBLINK: u8 = 2;
pub const ROWCOMPARE_SUBLINK: u8 = 3;
pub const EXPR_SUBLINK: u8 = 4;
pub const MULTIEXPR_SUBLINK: u8 = 5;
pub const ARRAY_SUBLINK: u8 = 6;
// SetOperation
pub const SETOP_NONE: u8 = 0;
pub const SETOP_UNION: u8 = 1;
pub const SETOP_INTERSECT: u8 = 2;
pub const SETOP_EXCEPT: u8 = 3;
// LimitOption (libpg_query numbering: DEFAULT, COUNT, WITH_TIES)
pub const LIMIT_OPTION_DEFAULT: u8 = 0;
pub const LIMIT_OPTION_COUNT: u8 = 1;
pub const LIMIT_OPTION_WITH_TIES: u8 = 2;
// JoinType
pub const JOIN_INNER: u8 = 0;
pub const JOIN_LEFT: u8 = 1;
pub const JOIN_FULL: u8 = 2;
pub const JOIN_RIGHT: u8 = 3;
// SortBy
pub const SORTBY_DEFAULT: u8 = 0;
pub const SORTBY_ASC: u8 = 1;
pub const SORTBY_DESC: u8 = 2;
pub const SORTBY_USING: u8 = 3;
pub const SORTBY_NULLS_DEFAULT: u8 = 0;
pub const SORTBY_NULLS_FIRST: u8 = 1;
pub const SORTBY_NULLS_LAST: u8 = 2;
// NullTest / BoolTest
pub const IS_NULL: u8 = 0;
pub const IS_NOT_NULL: u8 = 1;
pub const IS_TRUE: u8 = 0;
pub const IS_NOT_TRUE: u8 = 1;
pub const IS_FALSE: u8 = 2;
pub const IS_NOT_FALSE: u8 = 3;
pub const IS_UNKNOWN: u8 = 4;
pub const IS_NOT_UNKNOWN: u8 = 5;
// GroupingSetKind
pub const GROUPING_SET_EMPTY: u8 = 0;
pub const GROUPING_SET_SIMPLE: u8 = 1;
pub const GROUPING_SET_ROLLUP: u8 = 2;
pub const GROUPING_SET_CUBE: u8 = 3;
pub const GROUPING_SET_SETS: u8 = 4;
// LockClauseStrength / LockWaitPolicy
pub const LCS_FORKEYSHARE: u8 = 1;
pub const LCS_FORSHARE: u8 = 2;
pub const LCS_FORNOKEYUPDATE: u8 = 3;
pub const LCS_FORUPDATE: u8 = 4;
pub const LOCK_WAIT_BLOCK: u8 = 0;
pub const LOCK_WAIT_SKIP: u8 = 1;
pub const LOCK_WAIT_ERROR: u8 = 2;
// CTEMaterialize
pub const CTE_MATERIALIZE_DEFAULT: u8 = 0;
pub const CTE_MATERIALIZE_ALWAYS: u8 = 1;
pub const CTE_MATERIALIZE_NEVER: u8 = 2;
// MinMaxOp
pub const IS_GREATEST: u8 = 0;
pub const IS_LEAST: u8 = 1;
// SQLValueFunctionOp
pub const SVFOP_CURRENT_DATE: u8 = 0;
pub const SVFOP_CURRENT_TIME: u8 = 1;
pub const SVFOP_CURRENT_TIME_N: u8 = 2;
pub const SVFOP_CURRENT_TIMESTAMP: u8 = 3;
pub const SVFOP_CURRENT_TIMESTAMP_N: u8 = 4;
pub const SVFOP_LOCALTIME: u8 = 5;
pub const SVFOP_LOCALTIME_N: u8 = 6;
pub const SVFOP_LOCALTIMESTAMP: u8 = 7;
pub const SVFOP_LOCALTIMESTAMP_N: u8 = 8;
pub const SVFOP_CURRENT_ROLE: u8 = 9;
pub const SVFOP_CURRENT_USER: u8 = 10;
pub const SVFOP_USER: u8 = 11;
pub const SVFOP_SESSION_USER: u8 = 12;
pub const SVFOP_CURRENT_CATALOG: u8 = 13;
pub const SVFOP_CURRENT_SCHEMA: u8 = 14;

// frameOptions bits (nodes/parsenodes.h)
pub const FRAMEOPTION_NONDEFAULT: i32 = 0x00001;
pub const FRAMEOPTION_RANGE: i32 = 0x00002;
pub const FRAMEOPTION_ROWS: i32 = 0x00004;
pub const FRAMEOPTION_GROUPS: i32 = 0x00008;
pub const FRAMEOPTION_BETWEEN: i32 = 0x00010;
pub const FRAMEOPTION_START_UNBOUNDED_PRECEDING: i32 = 0x00020;
pub const FRAMEOPTION_END_UNBOUNDED_PRECEDING: i32 = 0x00040;
pub const FRAMEOPTION_START_UNBOUNDED_FOLLOWING: i32 = 0x00080;
pub const FRAMEOPTION_END_UNBOUNDED_FOLLOWING: i32 = 0x00100;
pub const FRAMEOPTION_START_CURRENT_ROW: i32 = 0x00200;
pub const FRAMEOPTION_END_CURRENT_ROW: i32 = 0x00400;
pub const FRAMEOPTION_START_OFFSET_PRECEDING: i32 = 0x00800;
pub const FRAMEOPTION_END_OFFSET_PRECEDING: i32 = 0x01000;
pub const FRAMEOPTION_START_OFFSET_FOLLOWING: i32 = 0x02000;
pub const FRAMEOPTION_END_OFFSET_FOLLOWING: i32 = 0x04000;
pub const FRAMEOPTION_EXCLUDE_CURRENT_ROW: i32 = 0x08000;
pub const FRAMEOPTION_EXCLUDE_GROUP: i32 = 0x10000;
pub const FRAMEOPTION_EXCLUDE_TIES: i32 = 0x20000;
pub const FRAMEOPTION_START_OFFSET: i32 = FRAMEOPTION_START_OFFSET_PRECEDING | FRAMEOPTION_START_OFFSET_FOLLOWING;
pub const FRAMEOPTION_END_OFFSET: i32 = FRAMEOPTION_END_OFFSET_PRECEDING | FRAMEOPTION_END_OFFSET_FOLLOWING;
pub const FRAMEOPTION_DEFAULTS: i32 = FRAMEOPTION_RANGE | FRAMEOPTION_START_UNBOUNDED_PRECEDING | FRAMEOPTION_END_CURRENT_ROW;

// interval field masks (utils/datetime.h: INTERVAL_MASK(b) = 1 << b)
pub const MONTH: i32 = 1;
pub const YEAR: i32 = 2;
pub const DAY: i32 = 3;
pub const HOUR: i32 = 10;
pub const MINUTE: i32 = 11;
pub const SECOND: i32 = 12;
pub const INTERVAL_FULL_RANGE: i32 = 0x7FFF;
pub const INTERVAL_FULL_PRECISION: i32 = 0xFFFF;
#[inline]
pub fn imask(b: i32) -> i32 { 1 << b }

#[inline(always)]
pub fn n(v: u64) -> N { v as N }
#[inline(always)]
pub fn st(v: u64) -> Str { Str(v) }

impl Ast {
    #[inline]
    pub fn makeString(&mut self, s: u64) -> N { self.string(s) }
    pub fn makeSimpleA_Expr(&mut self, kind: u8, op: u32, lexpr: N, rexpr: N, location: i32) -> u64 {
        let nm = self.sstr(op);
        let name = self.list1(nm) as L;
        self.mk(Node::AExpr { kind, name, lexpr, rexpr, rexpr_list_start: 0, rexpr_list_end: 0, location })
    }
    pub fn makeA_Expr(&mut self, kind: u8, name: u64, lexpr: N, rexpr: N, location: i32) -> u64 {
        self.mk(Node::AExpr { kind, name: name as L, lexpr, rexpr, rexpr_list_start: 0, rexpr_list_end: 0, location })
    }
    pub fn makeIntConst(&mut self, v: i32, location: i32) -> u64 { self.mk(Node::AConst { kind: AC_INT, isnull: false, ival: v, sval: Str::NULL, location }) }
    pub fn makeFloatConst(&mut self, s: u64, location: i32) -> u64 { self.mk(Node::AConst { kind: AC_FLOAT, isnull: false, ival: 0, sval: Str(s), location }) }
    pub fn makeStringConst(&mut self, s: u64, location: i32) -> u64 { self.mk(Node::AConst { kind: AC_STR, isnull: false, ival: 0, sval: Str(s), location }) }
    pub fn makeBitStringConst(&mut self, s: u64, location: i32) -> u64 { self.mk(Node::AConst { kind: AC_BITSTR, isnull: false, ival: 0, sval: Str(s), location }) }
    pub fn makeBoolAConst(&mut self, b: bool, location: i32) -> u64 { self.mk(Node::AConst { kind: AC_BOOL, isnull: false, ival: b as i32, sval: Str::NULL, location }) }
    pub fn makeNullAConst(&mut self, location: i32) -> u64 { self.mk(Node::AConst { kind: AC_NONE, isnull: true, ival: 0, sval: Str::NULL, location }) }
    pub fn makeTypeCast(&mut self, arg: N, tn: N, location: i32) -> u64 { self.mk(Node::TypeCast { arg, type_name: tn, location }) }
    pub fn makeStringConstCast(&mut self, s: u64, location: i32, tn: N) -> u64 {
        let c = self.makeStringConst(s, location) as N;
        self.makeTypeCast(c, tn, -1)
    }
    pub fn makeTypeNameFromNameList(&mut self, names: u64) -> u64 {
        self.mk(Node::TypeName { names: names as L, setof: false, pct_type: false, typmods: 0, typemod: -1, array_bounds: 0, location: -1 })
    }
    pub fn SystemFuncName(&mut self, name: u32) -> u64 {
        let a = self.sstr(s::PG_CATALOG);
        let b = self.sstr(name);
        self.list2(a, b)
    }
    pub fn SystemTypeName(&mut self, name: u32) -> u64 {
        let l = self.SystemFuncName(name);
        self.makeTypeNameFromNameList(l)
    }
    pub fn makeFuncCall(&mut self, name: u64, args: u64, funcformat: u8, location: i32) -> u64 {
        self.mk(Node::FuncCall { funcname: name as L, args: args as L, agg_order: 0, agg_filter: 0, over: 0, agg_within_group: false, agg_star: false, agg_distinct: false, func_variadic: false, funcformat, location })
    }
    pub fn makeBoolExpr(&mut self, op: u8, args: u64, location: i32) -> u64 { self.mk(Node::BoolExpr { boolop: op, args: args as L, location }) }
    pub fn makeAndExpr(&mut self, lexpr: N, rexpr: N, location: i32) -> u64 { self.and_or(AND_EXPR, lexpr, rexpr, location) }
    pub fn makeOrExpr(&mut self, lexpr: N, rexpr: N, location: i32) -> u64 { self.and_or(OR_EXPR, lexpr, rexpr, location) }
    fn and_or(&mut self, op: u8, lexpr: N, rexpr: N, location: i32) -> u64 {
        if let Node::BoolExpr { boolop, args, .. } = *self.node(lexpr) {
            if boolop == op {
                let na = self.lappend(args as u64, rexpr) as L;
                if let Node::BoolExpr { args, .. } = self.node_mut(lexpr) { *args = na; }
                return lexpr as u64;
            }
        }
        let l = self.list2(lexpr, rexpr);
        self.makeBoolExpr(op, l, location)
    }
    pub fn makeNotExpr(&mut self, e: N, location: i32) -> u64 {
        let l = self.list1(e);
        self.makeBoolExpr(NOT_EXPR, l, location)
    }
    /// doNegate (mutates an A_Const in place)
    pub fn doNegate(&mut self, nd: N, location: i32, src: &[u8]) -> u64 {
        if let Node::AConst { kind, sval, .. } = *self.node(nd) {
            if kind == AC_INT {
                if let Node::AConst { ival, location: lc, .. } = self.node_mut(nd) { *ival = ival.wrapping_neg(); *lc = location; }
                return nd as u64;
            }
            if kind == AC_FLOAT {
                let ns = self.negate_float(sval, src);
                if let Node::AConst { sval, location: lc, .. } = self.node_mut(nd) { *sval = ns; *lc = location; }
                return nd as u64;
            }
            if let Node::AConst { location: lc, .. } = self.node_mut(nd) { *lc = location; }
        }
        self.makeSimpleA_Expr(aexpr::OP, s::MINUS, 0, nd, location)
    }
    /// doNegateFloat: strip a leading '-' (after an optional '+') or prepend '-'.
    /// Needs the source to read spans; floats from the lexer are source spans
    /// (TAG_SRC) or buffer entries, so we only manipulate offsets/copies.
    fn negate_float(&mut self, v: Str, src: &[u8]) -> Str {
        let (off, len, tag) = (v.0 as u32 as usize, ((v.0 >> 32) & 0x3fff_ffff) as usize, v.0 >> 62);
        let bytes: Vec<u8> = match tag { 1 => self.sb[off..off + len].to_vec(), _ => src[off..off + len].to_vec() };
        let mut b: &[u8] = &bytes;
        if b.first() == Some(&b'+') { b = &b[1..]; }
        if b.first() == Some(&b'-') { let t = b[1..].to_vec(); return self.push_str(&t); }
        let mut t = Vec::with_capacity(b.len() + 1);
        t.push(b'-');
        t.extend_from_slice(b);
        self.push_str(&t)
    }
    pub fn makeColumnRef(&mut self, colname: u64, indirection: u64, location: i32) -> R {
        let ind = indirection as L;
        let items = self.items(ind);
        let mut nfields = 0usize;
        for (i, &it) in items.iter().enumerate() {
            match *self.node(it) {
                Node::AIndices { .. } => {
                    let cs = self.string(colname);
                    let (fields, iind) = if nfields == 0 {
                        (self.list1(cs), self.check_indirection(indirection)?)
                    } else {
                        let mut tail = 0u64;
                        for &x in &items[nfields..] { tail = self.lappend(tail, x); }
                        let tail = self.check_indirection(tail)?;
                        let mut f = self.list1(cs);
                        for &x in &items[..nfields] { f = self.lappend(f, x); }
                        (f, tail)
                    };
                    let c = self.mk(Node::ColumnRef { fields: fields as L, location }) as N;
                    return Ok(self.mk(Node::AIndirection { arg: c, indirection: iind as L }));
                }
                Node::AStar => {
                    if i + 1 < items.len() { return Err(perr("improper use of \"*\"", location)); }
                }
                _ => {}
            }
            nfields += 1;
        }
        let cs = self.string(colname);
        let fields = self.lcons(cs, indirection);
        Ok(self.mk(Node::ColumnRef { fields: fields as L, location }))
    }
    pub fn check_indirection(&mut self, ind: u64) -> R {
        let items = self.items(ind as L);
        for (i, &it) in items.iter().enumerate() {
            if matches!(self.node(it), Node::AStar) && i + 1 < items.len() {
                return Err(perr("improper use of \"*\"", -1));
            }
        }
        Ok(ind)
    }
    pub fn check_func_name(&mut self, names: u64) -> R {
        for it in self.items(names as L) {
            if !matches!(self.node(it), Node::String(_)) { return Err(perr("syntax error", -1)); }
        }
        Ok(names)
    }
    pub fn check_qualified_name(&mut self, names: u64) -> Result<(), Box<LexErr>> {
        for it in self.items(names as L) {
            if !matches!(self.node(it), Node::String(_)) { return Err(perr("syntax error", -1)); }
        }
        Ok(())
    }
    pub fn makeRangeVar(&mut self, schemaname: Str, relname: Str, location: i32) -> u64 {
        self.mk(Node::RangeVar { catalogname: Str::NULL, schemaname, relname, inh: true, relpersistence: RELPERSISTENCE_PERMANENT, alias: 0, location })
    }
    pub fn makeAlias(&mut self, name: u64, colnames: u64) -> u64 { self.mk(Node::Alias { aliasname: Str(name), colnames: colnames as L }) }
    pub fn strval(&self, nd: N) -> Str { if let Node::String(s) = *self.node(nd) { s } else { Str::NULL } }
    pub fn makeSetOp(&mut self, op: u8, all: bool, larg: N, rarg: N) -> u64 {
        let (id, s) = self.new_select();
        s.op = op;
        s.all = all;
        s.larg = larg;
        s.rarg = rarg;
        id
    }
    pub fn insertSelectOptions(&mut self, stmt: N, sort_clause: u64, locking_clause: u64, limit: N, with_clause: N) -> Result<(), Box<LexErr>> {
        if sort_clause != 0 {
            if self.sel(stmt).sort_clause != 0 { return Err(perr("multiple ORDER BY clauses not allowed", -1)); }
            self.sel(stmt).sort_clause = sort_clause as L;
        }
        let lc = self.sel(stmt).locking_clause as u64;
        let nl = self.concat(lc, locking_clause);
        self.sel(stmt).locking_clause = nl as L;
        if limit != 0 {
            if let Node::SelectLimit { limit_offset, limit_count, limit_option, offset_loc, count_loc, option_loc } = *self.node(limit) {
                if limit_offset != 0 {
                    if self.sel(stmt).limit_offset != 0 { return Err(perr("multiple OFFSET clauses not allowed", offset_loc)); }
                    self.sel(stmt).limit_offset = limit_offset;
                }
                if limit_count != 0 {
                    if self.sel(stmt).limit_count != 0 { return Err(perr("multiple LIMIT clauses not allowed", count_loc)); }
                    self.sel(stmt).limit_count = limit_count;
                }
                if self.sel(stmt).sort_clause == 0 && limit_option == LIMIT_OPTION_WITH_TIES {
                    return Err(perr("WITH TIES cannot be specified without ORDER BY clause", option_loc));
                }
                if limit_option == LIMIT_OPTION_WITH_TIES {
                    let lcs = self.sel(stmt).locking_clause;
                    for it in self.items(lcs) {
                        if let Node::LockingClause { wait_policy: LOCK_WAIT_SKIP, .. } = *self.node(it) {
                            return Err(perr("SKIP LOCKED and WITH TIES options cannot be used together", option_loc));
                        }
                    }
                }
                self.sel(stmt).limit_option = limit_option;
            }
        }
        if with_clause != 0 {
            if self.sel(stmt).with_clause != 0 { return Err(perr("multiple WITH clauses not allowed", -1)); }
            self.sel(stmt).with_clause = with_clause;
        }
        Ok(())
    }
    pub fn makeAArrayExpr(&mut self, elements: u64, location: i32, end_location: i32) -> u64 {
        self.mk(Node::AArrayExpr { elements: elements as L, list_start: location, list_end: end_location, location })
    }
    pub fn makeSQLValueFunction(&mut self, op: u8, typmod: i32, location: i32) -> u64 { self.mk(Node::SQLValueFunction { op, typmod, location }) }
    pub fn makeGroupingSet(&mut self, kind: u8, content: u64, location: i32) -> u64 { self.mk(Node::GroupingSet { kind, content: content as L, location }) }
    pub fn makeRawStmt(&mut self, stmt: N, loc: i32) -> u64 { self.mk(Node::RawStmt { stmt, stmt_location: loc, stmt_len: 0 }) }
    pub fn updateRawStmtEnd(&mut self, rs: N, end: i32) {
        if let Node::RawStmt { stmt_location, stmt_len, .. } = self.node_mut(rs) {
            if *stmt_len > 0 { return; }
            *stmt_len = end - *stmt_location;
        }
    }
    pub fn makeTypeName(&mut self, name: u64) -> u64 {
        let s = self.string(name);
        let l = self.list1(s);
        self.makeTypeNameFromNameList(l)
    }
    pub fn tn_set_loc(&mut self, tn: N, loc: i32) { if let Node::TypeName { location, .. } = self.node_mut(tn) { *location = loc; } }
    pub fn tn_set_typmods(&mut self, tn: N, mods: u64) { if let Node::TypeName { typmods, .. } = self.node_mut(tn) { *typmods = mods as L; } }
}

/// Set fields of an existing node in place: set!(a, id, Variant { f: v, ... })
#[macro_export]
macro_rules! set {
    ($a:expr, $id:expr, $V:ident { $($f:ident : $v:expr),* $(,)? }) => {{
        let __id = $id as u32;
        $( { let __v = $v; if let Node::$V { $f, .. } = $a.node_mut(__id) { *$f = __v; } else { panic!(concat!("set!: not ", stringify!($V))); } } )*
    }};
}
/// Read a field of a node: get!(a, id, Variant, field)
#[macro_export]
macro_rules! get {
    ($a:expr, $id:expr, $V:ident, $f:ident) => {{
        if let Node::$V { $f, .. } = *$a.node($id as u32) { $f } else { panic!(concat!("get!: not ", stringify!($V))) }
    }};
}
pub const SET_QUANTIFIER_DEFAULT: u64 = 0;
pub const SET_QUANTIFIER_ALL: u64 = 1;
pub const SET_QUANTIFIER_DISTINCT: u64 = 2;
impl Ast {
    /// Node that is a List wrapper -> its list id (else 0)
    pub fn unlnode(&self, nd: N) -> L { if let Node::List(l) = *self.node(nd) { l } else { 0 } }
    pub fn make_join(&mut self, jt: u8, larg: N, rarg: N, qual: N) -> u64 {
        let (mut using, mut jua, mut quals) = (0, 0, 0);
        if qual != 0 && matches!(self.node(qual), Node::List(_)) {
            let l = self.unlnode(qual);
            let u = self.first(l);
            using = self.unlnode(u);
            jua = self.nth(l, 1);
        } else {
            quals = qual;
        }
        self.mk(Node::JoinExpr { jointype: jt, is_natural: false, larg, rarg, using_clause: using, join_using_alias: jua, quals, alias: 0 })
    }
}
#[inline(always)]
pub fn iv(v: u64) -> i32 { v as u32 as i32 }
impl Ast {
    pub fn set_first(&mut self, l: L, v: N) { let h = self.lists[l as usize].head; self.cells[h as usize].val = v; }
    pub fn SystemTypeNameS(&mut self, name: Str) -> u64 {
        let a0 = self.sstr(s::PG_CATALOG);
        let b = self.string(name.0);
        let l = self.list2(a0, b);
        self.makeTypeNameFromNameList(l)
    }
    pub fn tn_typmods_loc(&mut self, tn: u64, mods: u64, loc: i32) -> u64 { set!(self, tn, TypeName { typmods: mods as L, location: loc }); tn }
    pub fn int_list1(&mut self, v: i32, loc: i32) -> u64 { let c = self.makeIntConst(v, loc) as N; self.list1(c) }
}
impl Ast {
    /// Explicitly unported construct (XML etc.): mark the parse unported.
    #[cold]
    pub fn unported_now(&mut self) -> u64 { self.unported += 1; 0 }
}
impl Ast {
    pub fn makeRangeVarFromQualifiedName(&mut self, name: u64, names: u64, location: i32) -> R {
        self.check_qualified_name(names)?;
        let it = self.items(names as L);
        match it.len() {
            1 => { let r = self.strval(it[0]); Ok(self.makeRangeVar(Str(name), r, location)) }
            2 => {
                let sc = self.strval(it[0]); let r = self.strval(it[1]);
                let id = self.mk(Node::RangeVar { catalogname: Str(name), schemaname: sc, relname: r, inh: true, relpersistence: RELPERSISTENCE_PERMANENT, alias: 0, location });
                Ok(id)
            }
            _ => Err(perr("improper qualified name (too many dotted names)", location)),
        }
    }
    pub fn mk_windef(&mut self, fo: i32, so: N, eo: N, loc: i32) -> u64 {
        self.mk(Node::WindowDef { name: Str::NULL, refname: Str::NULL, partition_clause: 0, order_clause: 0, frame_options: fo, start_offset: so, end_offset: eo, location: loc })
    }
    pub fn sysfunc(&mut self, name: u32, args: u64, loc: i32) -> u64 {
        let f = self.SystemFuncName(name);
        self.makeFuncCall(f, args, COERCE_SQL_SYNTAX, loc)
    }
}

