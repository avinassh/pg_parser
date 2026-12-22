# Test data of `cargo xtask automaton-diff`

`old.y` and `new.y` are two small grammars, and `old.output` and
`new.output` are the reports that GNU Bison 3.8.2 writes for them, as
`xtask/src/automaton.rs` runs it (decision D94):

```bash
LC_ALL=C bison -Wno-deprecated --no-lines --report=state,solved --report-file=old.output -o old.c old.y
```

`new.y` changes `old.y` in each way that the comparison reports: it
drops a rule and a terminal (`s: D`), adds rules and terminals (`s: A
C` and `e: '(' e ')'`), which renumbers the rules after them, and makes
`'+'` right-associative, which turns a reduction into a shift and
changes the conflict that precedence resolves. The tests in
`automaton.rs` read the reports without Bison; with Bison 3.8.2,
`the_reports_are_bisons` checks that they are still its output.
