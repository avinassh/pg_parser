# generated/pg18: output of `cargo xtask gen-grammar --pg 18`

Every file in this folder except this README is written by the generator
(`xtask/src/gen_grammar.rs`, with the Bison skeleton `xtask/skeleton/rust.m4`;
decision D23). Do not edit those files by hand; CI regenerates them and fails
on any difference (`cargo xtask check-fresh`).

The `.rs` files are complete modules: `src/pg18.rs` declares them with
`#[rustfmt::skip] #[path = "../generated/pg18/<file>.rs"]` and implements the
`Grammar` trait over them by hand. They are not `include!` fragments, because
rustc rejects inner attributes such as `#![allow(...)]` in an `include!`d
file, and rustfmt skips them so their layout stays what the generator wrote.

| File | Contents | Consumed by |
|---|---|---|
| `tables.rs` | `SOURCE`, `BISON_VERSION`, `GRAM_Y_SHA256` (copied from `vendor/postgres/pg18/SHA256SUMS`, decision D17), the `YY*` constants with the `Grammar` trait's types, and `YYTRANSLATE`, `YYPACT`, `YYDEFACT`, `YYPGOTO`, `YYDEFGOTO`, `YYTABLE`, `YYCHECK`, `YYR1`, `YYR2`, `YYRLINE` as `static` arrays in the narrowest integer type, indexed exactly like Bison's C arrays (rule numbers per decision D16) | `src/pg18.rs` |
| `tokens.rs` | `pub const IDENT: u16 = 258;` and so on for every named token, with the external codes of `gram.h` (single-character tokens have no constant) | `pg_grammar_tables::pg18::tok`: the lexer, the keyword generator, tests |
| `symbols.rs` | `YYTNAME` (Bison's symbol names) and `RULE_SIGNATURES`, one `"lhs: rhs1 rhs2"` per rule (`""` for rule 0), spelled as in the Grammar section of Bison's report | `Grammar::symbol_name`, `Grammar::rule_signature`: diagnostics, coverage, the action registry |
| `actions.manifest` | one record per rule that has an action (2,279 in PG 18), format below | `xtask gen-actions` and the action-hash test in `pg-parser` (M3) |

`gen-grammar` checks all of it against Bison's stock `yacc.c` output and
report for the same gram.y before writing anything: constants, every table
element, every symbol name, every action's rule, and every signature.

## actions.manifest

Line-oriented, because PostgreSQL upgrades are reviewed as diffs of this
file.

```text
=== 2 parse_toplevel: stmtmulti
yyrline 915
sha256 2def0521ad3c894ae1e38964388cc4245d260d6bf0180ceb232c82dab4222f63
                        {
				pg_yyget_extra(yyscanner)->parsetree = «$1:list»;
				(void) yynerrs;		/* suppress compiler warning */
			}
```

- Lines before the first record are `#` comments (the generated-file header).
- A record starts with a line `=== <rule number> <signature>`. The rule
  number is the C tables' (decision D16); the signature is the rule's entry
  in `RULE_SIGNATURES`. C code never starts a line with `=== `, and the
  generator refuses an action that does, so the text needs no escaping.
- `yyrline` is Bison's `yyrline` entry for the rule: its line in gram.y.
- `sha256` is the SHA-256 of the action text (decision D17), as `sha256sum`
  would print it.
- The action text follows, byte for byte as Bison passes it to the skeleton
  (run with `--no-lines`): it starts with spaces up to the column of gram.y's
  `{`, and Bison's `$$`, `$n`, `@$` and `@n` are rewritten to typed
  placeholders: `«$$:node»`, `«$2:list»` (the `%type` of that symbol, or the
  `$<tag>n` given in the action), `«@$»`, `«@1»`.
- The text runs up to the next `=== ` line or the end of the file. The
  generator ends every record with one newline that is not part of the text,
  so a reader removes exactly one trailing newline before hashing.
