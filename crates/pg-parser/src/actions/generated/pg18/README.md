# generated/pg18: output of `cargo xtask gen-actions --pg 18`

Every file in this folder except this README is written by the generator
(`xtask/src/gen_actions.rs`). Do not edit those files by hand; CI
regenerates them and fails on any difference (`cargo xtask check-fresh`).
To change an action, change the translator, or port the action by hand in
`../../hand/` (the generator then dispatches the rule there).

`../../mod.rs` declares `mod.rs` here with `#[rustfmt::skip] #[path = ...]`,
and `mod.rs` declares the rest with `#[rustfmt::skip]`, so their layout stays
what the generator wrote.

## Inputs

| Input | What it gives |
|---|---|
| `crates/pg-grammar-tables/generated/pg18/actions.manifest` | every action's rule, signature, gram.y line, hash and C text, with typed placeholders for `$$`, `$n` and `@n` |
| `vendor/postgres/pg18/src/backend/parser/gram.y` | the `%union` members and the private structs (L94-L137, L230-L282) |
| the node headers, through `gen_ast::Model` | node types and their fields, enums, constants |
| `crates/pg-parser/src/runtime/*.rs` | the helpers' Rust signatures, found by the C name that starts each one's doc comment |
| `crates/pg-parser/src/errors.rs` | the `ERRCODE_*` constants |
| `crates/pg-parser/src/actions/hand/*.rs` | hand ports, found by their ``Rule `...`, sha256 `...` `` doc line |

## Files

| File | Contents |
|---|---|
| `mod.rs` | the module tree |
| `dispatch.rs` | `dispatch(rule, cx, rhs)`: one `match` arm per action rule, calling a translated function or a hand port; unported rules fail with an error naming the rule; other rules return Bison's default, `$1` (decision D24) |
| `gNN.rs` | the translated actions, about 100 per file, grouped by left-hand side; each function is named `<lhs>_<rule>`, preceded by its gram.y line, signature and C text, and `#[inline(never)]`, so that the dispatch stays one call per action (decision D24) |
| `slots.rs` | `SlotTag` and the accessors of every `%union` member: `Slot::<member>(v)`, `slot.as_<member>()`, `rhs.<member>(k)` |
| `registry.rs` | `ACTIONS`: rule, signature, hash, gram.y line and source of every action |
| `UNPORTED.txt` | the actions with neither a translation nor a hand port, each with the translator's reason |
