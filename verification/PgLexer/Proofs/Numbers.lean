/-
`numbers.rs`: the fourteen rules for numbers, and `pg_strtoint32_safe`.
-/
import PgLexer.Proofs.Token
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-- `Lexer::lex_number` -/
theorem lex_number_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self))
    (h0 : decdigit.has (byteAt (text self) start.val) = true ∨
      byteAt (text self) start.val = 46#u8 ∧
        decdigit.has (byteAt (text self) (start.val + 1)) = true) :
    numbers.Lexer.lex_number self start
      ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
  sorry

end ScanL
