/-
`strings.rs`: quoted strings of every kind but dollar quotes.
-/
import PgLexer.Proofs.Literal
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-- A string of the kind `quote` starts at `i`, and its text at `body`. -/
inductive Opens (cfg : config.LexConfig) (src : List U8) (i : Nat) : strings.Quote → Nat → Prop
  | standard : byteAt src i = 39#u8 → cfg.standard_conforming_strings = true →
      Opens cfg src i .Standard (i + 1)
  | plain : byteAt src i = 39#u8 → cfg.standard_conforming_strings = false →
      Opens cfg src i (.Extended true) (i + 1)
  | extended : byteAt src i ∈ [101#u8, 69#u8] → byteAt src (i + 1) = 39#u8 →
      Opens cfg src i (.Extended false) (i + 2)
  | bit : byteAt src i ∈ [98#u8, 66#u8] → byteAt src (i + 1) = 39#u8 → Opens cfg src i .Bit (i + 2)
  | hex : byteAt src i ∈ [120#u8, 88#u8] → byteAt src (i + 1) = 39#u8 →
      Opens cfg src i .Hex (i + 2)
  | unicode : byteAt src i ∈ [117#u8, 85#u8] → byteAt src (i + 1) = 38#u8 →
      byteAt src (i + 2) = 39#u8 → cfg.standard_conforming_strings = true →
      Opens cfg src i .Unicode (i + 3)

/-- `Lexer::lex_quoted` -/
theorem lex_quoted_spec (self : lexer.Lexer) (start body : Usize) (quote : strings.Quote)
    (sink : token.Sink) (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : Opens self.cfg (text self) start.val quote body.val) :
    strings.Lexer.lex_quoted self start body quote sink
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  sorry

/-- `Lexer::lex_unicode_string` -/
theorem lex_unicode_string_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : byteAt (text self) start.val ∈ [117#u8, 85#u8])
    (h1 : byteAt (text self) (start.val + 1) = 38#u8)
    (h2 : byteAt (text self) (start.val + 2) = 39#u8) :
    strings.Lexer.lex_unicode_string self start sink
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  sorry

end ScanL
