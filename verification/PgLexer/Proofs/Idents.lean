/-
`idents.rs`: identifiers and keywords, quoted identifiers, and `U&` that starts
neither a string nor an identifier.
-/
import PgLexer.Proofs.Literal
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-- The letter at `i` does not start a string, nor `U&`. -/
structure PlainIdent (src : List U8) (i : Nat) : Prop where
  start : ident_start.has (byteAt src i) = true
  quote : byteAt src i ∈ [98#u8, 66#u8, 120#u8, 88#u8, 101#u8, 69#u8, 110#u8, 78#u8] →
    byteAt src (i + 1) ≠ 39#u8
  amp : byteAt src i ∈ [117#u8, 85#u8] → byteAt src (i + 1) ≠ 38#u8

/-- `Lexer::lex_identifier` -/
theorem lex_identifier_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : PlainIdent (text self) start.val) :
    idents.Lexer.lex_identifier self start sink
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  sorry

/-- `Lexer::lex_xufailed` -/
theorem lex_xufailed_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : byteAt (text self) start.val ∈ [117#u8, 85#u8])
    (h1 : byteAt (text self) (start.val + 1) = 38#u8)
    (h2 : byteAt (text self) (start.val + 2) ≠ 39#u8)
    (h3 : byteAt (text self) (start.val + 2) ≠ 34#u8) :
    idents.Lexer.lex_xufailed self start sink
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  sorry

/-- Where the text of a quoted identifier starts: after `"`, or `U&"`. -/
def OpensIdent (src : List U8) (i body : Nat) (unicode : Bool) : Prop :=
  if unicode then byteAt src i ∈ [117#u8, 85#u8] ∧ byteAt src (i + 1) = 38#u8 ∧
    byteAt src (i + 2) = 34#u8 ∧ body = i + 3
  else byteAt src i = 34#u8 ∧ body = i + 1

/-- `Lexer::lex_quoted_identifier` -/
theorem lex_quoted_identifier_spec (self : lexer.Lexer) (start body : Usize) (unicode : Bool)
    (sink : token.Sink) (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : OpensIdent (text self) start.val body.val unicode) :
    idents.Lexer.lex_quoted_identifier self start body unicode sink
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  sorry

end ScanL
