/-
`dollar.rs`: dollar-quoted strings, and a `$` that starts none.
-/
import PgLexer.Proofs.Params
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-- `Lexer::lex_dollar` -/
theorem lex_dollar_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (h0 : byteAt (text self) start.val = 36#u8) :
    dollar.Lexer.lex_dollar self start
      ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
  sorry

end ScanL
