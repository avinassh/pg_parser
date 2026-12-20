//! Table-driven LALR(1) driver equivalent to Bison 3.8 yacc.c yyparse
//! (LAC off, no error-token productions in gram.y), with PostgreSQL's
//! YYLLOC_DEFAULT and an 8-byte value slot per stack entry.  Tokens are
//! pulled lazily from the base_yylex filter, like PG's yylex.
use crate::ast::Ast;
use crate::lex::{LexErr, Scanner};
use crate::tables::*;

pub const YYINITDEPTH: usize = 200;
pub const YYMAXDEPTH: usize = 10000;

#[derive(Debug)]
pub enum PErr {
    Lex(Box<LexErr>),
    Syntax { loc: usize, end: usize },
    Exhausted,
}

pub struct Parser {
    ss: Vec<u16>,
    ls: Vec<i32>,
    vs: Vec<u64>,
}

#[inline(always)]
fn get<T: Copy>(t: &[T], i: usize) -> T {
    #[cfg(feature = "checked")]
    {
        t[i]
    }
    #[cfg(not(feature = "checked"))]
    unsafe {
        *t.get_unchecked(i)
    }
}

impl Default for Parser { fn default() -> Self { Self::new() } }

impl Parser {
    pub fn new() -> Self {
        Parser { ss: Vec::with_capacity(YYINITDEPTH), ls: Vec::with_capacity(YYINITDEPTH), vs: Vec::with_capacity(YYINITDEPTH) }
    }

    /// ACT=false: recognizer only (no semantic actions; lexer still runs).
    #[inline(never)]
    pub fn parse<const ACT: bool>(&mut self, sc: &mut Scanner, ast: &mut Ast) -> Result<(), PErr> {
        let (ss, ls, vs) = (&mut self.ss, &mut self.ls, &mut self.vs);
        ss.clear();
        ls.clear();
        vs.clear();
        const EMPTY: usize = usize::MAX;
        let mut la_kind: usize = EMPTY;
        let mut la_loc: i32 = -1;
        let mut la_end: u32 = 0;
        let mut la_val: u64 = 0;
        let mut state: usize = 0;
        ls.push(-1);
        vs.push(0);
        'parse: loop {
            ss.push(state as u16);
            if ss.len() >= YYMAXDEPTH {
                return Err(PErr::Exhausted);
            }
            if state == YYFINAL {
                return Ok(());
            }
            let pact = get(YYPACT, state) as i32;
            let rule: usize;
            'decide: {
                if pact != YYPACT_NINF {
                    if la_kind == EMPTY {
                        let t = sc.next(&mut ast.sb).map_err(PErr::Lex)?;
                        let code = t.code as usize;
                        la_kind = if code <= YYMAXUTOK { get(YYTRANSLATE, code) as usize } else { YYUNDEF_KIND };
                        la_loc = t.start as i32;
                        la_end = t.end;
                        la_val = t.val;
                    }
                    let idx = pact + la_kind as i32;
                    if idx >= 0 && idx as usize <= YYLAST && get(YYCHECK, idx as usize) as usize == la_kind {
                        let act = get(YYTABLE, idx as usize) as i32;
                        if act > 0 {
                            state = act as usize;
                            vs.push(la_val);
                            ls.push(la_loc);
                            la_kind = EMPTY;
                            continue 'parse;
                        }
                        if act == YYTABLE_NINF {
                            return Err(PErr::Syntax { loc: la_loc as usize, end: la_end as usize });
                        }
                        rule = (-act) as usize;
                        break 'decide;
                    }
                }
                let d = get(YYDEFACT, state) as usize;
                if d == 0 {
                    return Err(PErr::Syntax { loc: la_loc as usize, end: la_end as usize });
                }
                rule = d;
            }
            // yyreduce
            let len = get(YYR2, rule) as usize;
            let top = ss.len();
            let base = top - len;
            let mut loc = -1;
            for k in base..top {
                let l = get(ls, k);
                if l >= 0 {
                    loc = l;
                    break;
                }
            }
            let val = if ACT {
                match crate::actions::reduce(ast, rule, &vs[base..top], &ls[base..top], sc.src()) {
                    Ok(v) => v,
                    Err(e) => return Err(PErr::Lex(e)),
                }
            } else if len > 0 {
                get(vs, base)
            } else {
                0
            };
            ss.truncate(base);
            ls.truncate(base);
            vs.truncate(base);
            vs.push(val);
            ls.push(loc);
            let lhs = get(YYR1, rule) as usize - YYNTOKENS;
            let s = *ss.last().unwrap() as i32;
            let i = get(YYPGOTO, lhs) as i32 + s;
            state = if i >= 0 && i as usize <= YYLAST && get(YYCHECK, i as usize) as i32 == s {
                get(YYTABLE, i as usize) as usize
            } else {
                get(YYDEFGOTO, lhs) as usize
            };
        }
    }
}
