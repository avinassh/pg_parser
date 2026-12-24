/-
A whole input: the tokens that a loop over `core_yylex` gives, up to the end of
the input or to the first error. libpg_query's `scan_tokens` is this loop
(src/pg_query_scan.c L31-L84 at libpg_query 18.1.0), and so is `pg_lexer::scan`.
-/
import PgLexer.Spec.Machine
open Aeneas Aeneas.Std pg_lexer

namespace ScanL

/-- What `scanner_init` copies of its argument: `strlen(str)` bytes (scan.l L1254
and L1275). -/
def cstring (str : List U8) : List U8 := str.takeWhile (· != 0#u8)

/-- How the loop ends: the tokens of the whole input, without the end-of-input
token, or the first error; and the notices, in the order in which they came. -/
structure Tokens where
  result : core.result.Result (List Tok) diag.PgError
  notices : List diag.Notice

/-- The token `t` and the notices of its call, before the rest of the input. -/
def Tokens.cons (t : Tok) (notices : List diag.Notice) : Tokens → Tokens
  | ⟨.Ok tokens, more⟩ => ⟨.Ok (t :: tokens), notices ++ more⟩
  | ⟨.Err e, more⟩ => ⟨.Err e, notices ++ more⟩

/-- Call `core_yylex` from `pos` on until it returns 0 (scan.l L1100-L1103). -/
def scan_tokens (c : Ctx) (pos : Nat) : Option Tokens :=
  match core_yylex c pos with
  | none => none
  | some ⟨.Err e, notices⟩ => some ⟨.Err e, notices⟩
  | some ⟨.Ok t, notices⟩ =>
    if t.code = 0#u16 then some ⟨.Ok [], notices⟩
    else do
      let rest ← scan_tokens c t.pos
      some (rest.cons t notices)
partial_fixpoint

end ScanL
