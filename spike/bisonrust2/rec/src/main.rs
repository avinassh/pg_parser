#[allow(dead_code, non_upper_case_globals, clippy::all)]
mod tables;
mod kw;
mod lex;
mod ast;
mod helpers;
mod driver;
mod actions;
use std::collections::HashMap;
use std::io::Write;

pub fn read_stmts(path: &str) -> Vec<(u8, Vec<u8>)> {
    let b = std::fs::read(path).unwrap();
    let n = u32::from_le_bytes(b[0..4].try_into().unwrap()) as usize;
    let mut p = 4;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        let fl = b[p];
        let l = u32::from_le_bytes(b[p + 1..p + 5].try_into().unwrap()) as usize;
        p += 5;
        v.push((fl, b[p..p + l].to_vec()));
        p += l;
    }
    v
}
fn pstr(o: &mut Vec<u8>, s: &[u8]) {
    for &c in s {
        if c == b'\\' { o.extend_from_slice(b"\\\\"); } else if c < 32 || c == 127 { write!(o, "\\x{:02x}", c).unwrap(); } else { o.push(c); }
    }
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args[1].as_str() {
        "lexdump" => {
            let stmts = read_stmts(&args[2]);
            let mut o = Vec::new();
            let mut sb: Vec<u8> = Vec::new();
            for (i, (_, s)) in stmts.iter().enumerate() {
                writeln!(o, "S {}", i).unwrap();
                sb.clear();
                let mut sc = lex::Scanner::new(s);
                loop {
                    match sc.next(&mut sb) {
                        Ok(t) => {
                            if t.code == 0 { writeln!(o, "E {}", t.start).unwrap(); break; }
                            write!(o, "{} {} ", t.code, t.start).unwrap();
                            use tables::tok::*;
                            match t.code {
                                IDENT | SCONST | FCONST | BCONST | XCONST | Op | UIDENT | USCONST => pstr(&mut o, lex::Str(t.val).get(s, &sb)),
                                ICONST | PARAM => write!(o, "{}", t.val as u32 as i32).unwrap(),
                                c if c >= 275 => pstr(&mut o, lex::Str(t.val).get(s, &sb)),
                                _ => {}
                            }
                            o.push(b'\n');
                        }
                        Err(e) => { write!(o, "X {} ", e.cursor).unwrap(); pstr(&mut o, &e.msg); o.push(b'\n'); break; }
                    }
                }
            }
            std::fs::write(&args[3], o).unwrap();
        }
        "rules" => {
            // coverage + unported-rule frequency over SELECT-family statements
            let stmts = read_stmts(&args[2]);
            let rules: Vec<String> = std::fs::read_to_string("../gen/rules.txt").unwrap().lines().map(|l| l.splitn(3, '\t').nth(2).unwrap().to_string()).collect();
            let mut p = driver::Parser::new();
            let mut ast = ast::Ast::new();
            ast.track = true;
            let (mut nsel, mut ok, mut cov) = (0, 0, 0);
            let mut freq: HashMap<u16, (u32, u32)> = HashMap::new();
            let mut fails = Vec::new();
            for (i, (fl, s)) in stmts.iter().enumerate() {
                if *fl != 3 { continue; }
                nsel += 1;
                ast.reset();
                let mut sc = lex::Scanner::new(s);
                match p.parse::<true>(&mut sc, &mut ast) {
                    Ok(()) => {
                        ok += 1;
                        if ast.unported == 0 { cov += 1; }
                        let mut seen = std::collections::HashSet::new();
                        for (k, r) in ast.unported_rules.iter().enumerate() {
                            let e = freq.entry(*r).or_default();
                            if seen.insert(*r) { e.0 += 1; }
                            if k == 0 { e.1 += 1; }
                        }
                    }
                    Err(e) => { fails.push((i, format!("{:?}", e))); }
                }
            }
            println!("select_family={} parsed_ok={} covered={} ({:.1}%) ported_rules={}", nsel, ok, cov, 100.0 * cov as f64 / nsel as f64, actions::NPORTED);
            let mut v: Vec<_> = freq.into_iter().collect();
            v.sort_by(|a, b| b.1.0.cmp(&a.1.0));
            let lim: usize = args.get(3).map(|x| x.parse().unwrap()).unwrap_or(60);
            for (r, (nst, first)) in v.iter().take(lim) { println!("{:6} {:6} {:5} {}", nst, first, r, rules[*r as usize - 1]); }
            for (i, e) in fails.iter().take(10) { println!("FAIL stmt {} {}", i, e); }
        }
        "json" => {
            let stmts = read_stmts(&args[2]);
            let mut p = driver::Parser::new();
            let mut ast = ast::Ast::new();
            let mut o = Vec::new();
            for (i, (fl, s)) in stmts.iter().enumerate() {
                if *fl != 3 { continue; }
                ast.reset();
                let mut sc = lex::Scanner::new(s);
                if p.parse::<true>(&mut sc, &mut ast).is_ok() && ast.unported == 0 {
                    let mut j = ast::Json { a: &ast, src: &s[..], o: Vec::new(), bare: false, cur_bare: false };
                    j.parse_result(ast.parsetree);
                    write!(o, "{}\t", i).unwrap();
                    o.extend_from_slice(&j.o);
                    o.push(b'\n');
                }
            }
            std::fs::write(&args[3], o).unwrap();
        }
        "covered" => {
            // write the SELECT-family statements fully covered by ported actions (identical set for C and Rust)
            let stmts = read_stmts(&args[2]);
            let mut p = driver::Parser::new();
            let mut ast = ast::Ast::new();
            let mut o = vec![0u8; 4];
            let mut n = 0u32;
            for (fl, s) in stmts.iter() {
                if *fl != 3 { continue; }
                ast.reset();
                let mut sc = lex::Scanner::new(s);
                if p.parse::<true>(&mut sc, &mut ast).is_ok() && ast.unported == 0 {
                    o.push(3); o.extend_from_slice(&(s.len() as u32).to_le_bytes()); o.extend_from_slice(s); n += 1;
                }
            }
            o[0..4].copy_from_slice(&n.to_le_bytes());
            std::fs::write(&args[3], o).unwrap();
            println!("covered stmts={}", n);
        }
        "accept" => {
            // recognizer and full-parse acceptance vs C raw_parser classification, whole corpus
            let stmts = read_stmts(&args[2]);
            let mut p = driver::Parser::new();
            let mut ast = ast::Ast::new();
            let (mut agree, mut fa, mut fr, mut agree_act) = (0, Vec::new(), Vec::new(), 0);
            for (i, (fl, s)) in stmts.iter().enumerate() {
                let mut sc = lex::Scanner::new(s);
                ast.reset();
                let ok = p.parse::<false>(&mut sc, &mut ast).is_ok();
                let c_ok = fl & 1 == 1;
                if ok == c_ok { agree += 1; } else if ok { fa.push(i); } else { fr.push(i); }
                ast.reset();
                let mut sc = lex::Scanner::new(s);
                let r = p.parse::<true>(&mut sc, &mut ast);
                if r.is_ok() == c_ok { agree_act += 1; } else { println!("fullparse disagree {} c_ok={} unported={}", i, c_ok, ast.unported); }
            }
            println!("stmts={} recognizer_agree={} rust_accepts_c_rejects={} rust_rejects_c_accepts={} fullparse_agree={}", stmts.len(), agree, fa.len(), fr.len(), agree_act);
            println!("accepts-but-C-rejects (first 20): {:?}", &fa[..fa.len().min(20)]);
            println!("rejects-but-C-accepts (first 20): {:?}", &fr[..fr.len().min(20)]);
        }
        "bench" => {
            // bench covered.bin rounds
            use std::hint::black_box;
            use std::time::Instant;
            let stmts: Vec<Vec<u8>> = read_stmts(&args[2]).into_iter().map(|x| x.1).collect();
            let rounds: usize = args.get(3).map(|x| x.parse().unwrap()).unwrap_or(15);
            let bytes: usize = stmts.iter().map(|s| s.len()).sum();
            let mut p = driver::Parser::new();
            let mut ast = ast::Ast::new();
            let mut sb: Vec<u8> = Vec::new();
            let mut run = |name: &str, f: &mut dyn FnMut() -> u64| {
                f(); // warm-up
                let mut ts = Vec::new();
                let mut sink = 0u64;
                for _ in 0..rounds { let t = Instant::now(); sink = sink.wrapping_add(f()); ts.push(t.elapsed().as_secs_f64() * 1e3); }
                ts.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let med = ts[ts.len() / 2];
                println!("{:<14} median {:8.3} ms  min {:8.3}  max {:8.3}  {:8.1} MB/s  {:7.1} ns/stmt  (sink {})", name, med, ts[0], ts[ts.len() - 1],
                    bytes as f64 / 1e6 / (med / 1e3), med * 1e6 / stmts.len() as f64, sink % 1000);
            };
            println!("stmts={} bytes={} rounds={}", stmts.len(), bytes, rounds);
            run("lex_core", &mut || {
                let mut c = 0u64;
                for s in &stmts { sb.clear(); let mut lx = lex::Lexer::new(black_box(s)); loop { let t = lx.next(&mut sb).unwrap(); c = c.wrapping_add(t.val ^ t.start as u64); if t.code == 0 { break; } } }
                c
            });
            run("lex_filtered", &mut || {
                let mut c = 0u64;
                for s in &stmts { sb.clear(); let mut sc = lex::Scanner::new(black_box(s)); loop { let t = sc.next(&mut sb).unwrap(); c = c.wrapping_add(t.val ^ t.start as u64); if t.code == 0 { break; } } }
                c
            });
            run("recognize", &mut || {
                let mut c = 0u64;
                for s in &stmts { ast.reset(); let mut sc = lex::Scanner::new(black_box(s)); p.parse::<false>(&mut sc, &mut ast).unwrap(); c += 1; }
                c
            });
            run("parse_reuse", &mut || {
                let mut c = 0u64;
                for s in &stmts { ast.reset(); let mut sc = lex::Scanner::new(black_box(s)); p.parse::<true>(&mut sc, &mut ast).unwrap(); c = c.wrapping_add(black_box(ast.parsetree) as u64); }
                c
            });
            run("parse_fresh", &mut || {
                let mut c = 0u64;
                for s in &stmts { let mut a2 = ast::Ast::new(); let mut sc = lex::Scanner::new(black_box(s)); p.parse::<true>(&mut sc, &mut a2).unwrap(); c = c.wrapping_add(black_box(a2.parsetree) as u64); }
                c
            });
        }
        _ => panic!("usage"),
    }
}
