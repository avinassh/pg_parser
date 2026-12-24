/-
`base_yylex` over `core_yylex`: the theorem of Proofs/Filter.lean on top of that
of Proofs/NextToken.lean.
-/
import PgLexer.Proofs.Filter
import PgLexer.Proofs.NextToken
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-- `filter::Filter::next_token` over `lexer::Lexer::next_token` is `base_yylex` over
`core_yylex`: the same tokens with the same values and positions, the same errors
and the same notices in the same order, and the same state afterwards. -/
theorem filter_next_token_spec (self : filter.Filter)
    (sink : token.Sink) (st : Filter.State) (hi : Input (text self.core))
    (hs : Filter.Is self sink st) :
    filter.Filter.next_token self sink ⦃ x => ∃ o,
      Filter.base_yylex (text self.core) (core_yylex (ctx self.core)) st = some o ∧
      Filter.Returns self.core sink.notices.val sink.buf.val o x ⦄ :=
  Filter.next_token_spec next_token_spec self sink st hi hs

end ScanL
