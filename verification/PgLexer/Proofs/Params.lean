/-
`params.rs`: `$` and digits.
-/
import PgLexer.Proofs.Numbers
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-- `Lexer::lex_param` -/
theorem lex_param_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (h0 : byteAt (text self) start.val = 36#u8)
    (h1 : decdigit.has (byteAt (text self) (start.val + 1)) = true) :
    params.Lexer.lex_param self start
      ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
  sorry

end ScanL
