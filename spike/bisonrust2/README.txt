bisonrust2 -- throwaway prototype: PG18 SELECT parser in pure Rust driven by Bison's own LALR(1) tables,
with a faithful scan.l lexer + base_yylex filter and real gram.y actions building a flat arena AST.
Benchmarked against libpg_query 18.6's C raw_parser (built -O3) on the identical statement set.
Not in any repository. All paths below are relative to this directory.

Layout
  skel/rust.m4          Bison skeleton -> gen/tables.rs (+ gen/actions.txt, gen/gram.xml via --xml)
  gen/rules.txt         "rulenum<TAB>has_action<TAB>lhs: rhs" (C/yacc numbering)       [tools/rules.py]
  rec/src/tables.rs     = gen/tables.rs with "#![allow(dead_code, clippy::all)]" removed (mod-level allow in main.rs)
  rec/src/kw.rs         keyword table + PG perfect hash                                  [tools/gen_kw.py]
  rec/src/lex.rs        faithful scan.l port (safe Rust) + base_yylex filter (Scanner)
  rec/src/driver.rs     yyparse port; parse::<ACT=true|false> (false = recognizer only)
  rec/src/ast.rs        flat arena AST (u32 ids, list-cell pool, Str spans) + libpg_query-format JSON writer
  rec/src/helpers.rs    ports of makefuncs.c / gram.y epilogue helpers
  rec/actions.in        hand-ported gram.y actions (Rust bodies keyed by rule text)
  rec/src/actions.rs    GENERATED from actions.in + auto-ported mechanical actions        [tools/genact.py]
  cbench/mkcorpus.c     corpus builder + C token dumps + C JSON (pg_query_parse)
  cbench/bench.c        C benchmark (raw_parser / core_yylex / base_yylex)
  tools/cmptoks.py      token-stream diff C vs Rust;  tools/fuzzlex.py lexer fuzz inputs
  tools/cmpjson.py      tree diff Rust JSON vs libpg_query JSON

Regenerate generated sources
  bison -Wno-deprecated -S $PWD/skel/rust.m4 --xml=gen/gram.xml -o gen/tables.rs ../pgsrc/pg18/src/backend/parser/gram.y
  python3 tools/rules.py                                  # -> gen/rules.txt
  python3 tools/gen_kw.py ../pgsrc/pg18/src/include/parser/kwlist.h ../../lpqbuild/src/postgres/include/kwlist_d.h rec/src/kw.rs
  python3 tools/genact.py rec/actions.in                  # -> rec/src/actions.rs

Build
  L=/tmp/claude-0/s/017084568228/scratchpad/lpqbuild      # libpg_query 18.6 checkout, libpg_query.a built with its default -O3
  INC="-I$L -I$L/src -I$L/src/include -I$L/src/postgres/include -I$L/vendor"
  gcc -O2 $INC cbench/mkcorpus.c $L/libpg_query.a -lpthread -lm -o cbench/mkcorpus
  gcc -O2 $INC cbench/bench.c    $L/libpg_query.a -lpthread -lm -o cbench/bench
  (cd rec && cargo build --release)                       # lto=fat, codegen-units=1, panic=abort, default (generic x86-64) CPU
  (cd rec && cargo build --release --features checked --target-dir target-checked)   # bounds-checked table access, no unsafe at all

Corpus (PG18 regression SQL; 51,972 statements, 17,909 SELECT-family)
  cbench/mkcorpus stmts.bin ctoks.txt sel.json ../pgsrc/pg18/src/test/regress/sql/*.sql

Lexer parity
  rec/target/release/rec lexdump stmts.bin rtoks.txt && python3 tools/cmptoks.py ctoks.txt rtoks.txt stmts.bin
  python3 tools/fuzzlex.py fz.bin 7 40000 && cbench/mkcorpus -dump fz.bin fzc.txt && \
    rec/target/release/rec lexdump fz.bin fzr.txt && python3 tools/cmptoks.py fzc.txt fzr.txt fz.bin

Coverage / acceptance / tree parity   (run "rules" from rec/, it reads ../gen/rules.txt)
  (cd rec && ./target/release/rec rules ../stmts.bin 60)  # coverage + most frequent unported rules
  rec/target/release/rec accept stmts.bin                  # accept/reject agreement with C on all 51,972 stmts
  rec/target/release/rec json stmts.bin rust.json && python3 tools/cmpjson.py sel.json rust.json
  rec/target/release/rec covered stmts.bin covered.bin     # the 17,175 fully-covered SELECTs = benchmark set

Benchmarks (same covered.bin for both; 21 timed rounds after 1 warm-up; median)
  cbench/bench covered.bin 21
  rec/target/release/rec bench covered.bin 21
  rec/target-checked/release/rec bench covered.bin 21
  python3 -c "import struct;s=b'SELECT 1';n=17175;open('small.bin','wb').write(struct.pack('<I',n)+b''.join(bytes([3])+struct.pack('<I',len(s))+s for _ in range(n)))"
  cbench/bench small.bin 21 ; rec/target/release/rec bench small.bin 21     # per-statement fixed cost
