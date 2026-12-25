/-
gram.y's automaton on the tokens of a text, without actions: `base_yyparse` with `base_yylex`
as its scanner (parser.c L42-L85), and with nothing in place of the actions. A text that it
rejects, `raw_parser` rejects with the same error, unless an action raised one before.
-/
import PgLexer.Spec.Filter
import PgDriver.Spec.Grammar
import PgDriver.Spec.Yyparse
open Aeneas Aeneas.Std pg_lexer ScanL

namespace Recognize

/-- What the calls of `base_yyparse` read and write. -/
structure Scanner where
  /-- What `base_yylex` keeps from one call to the next. -/
  st : Filter.State
  /-- The token that it returned last: `*yylloc` is its start, and its text ends where
  parser.c L190 or flex put a NUL. -/
  last : Tok
  notices : List diag.Notice

/-- `base_yyerror` (gram.y L18690-L18695), which calls `scanner_yyerror` (scan.l L1222-L1243).
The site is that of its line 18694. -/
def base_yyerror (src : List U8) (message : Yacc.Message) (s : Scanner) : diag.PgError :=
  let message := match message with
    | .syntaxError => toStr "syntax error"
    | .memoryExhausted => toStr "memory exhausted"
  Diag.yyerror 66#u16 src message s.last.yylloc s.last.pos

/-- The calls of `base_yyparse` on the text `src`. A semantic value is `()`. -/
def calls (cfg : config.LexConfig) (src : List U8) : Yacc.Calls Scanner Unit diag.PgError where
  yylex s := do
    let r ← Filter.base_yylex src (core_yylex ⟨cfg, src⟩) s.st
    let notices := s.notices ++ r.notices
    match r.result with
    | .Err e => some (.error e, { s with notices })
    | .Ok (token, st) => some (.ok (token.code.val, (), token.yylloc), ⟨st, token, notices⟩)
  action _ _ _ _ s := some (.ok (), s)
  yyerror message _ s := base_yyerror src message s

/-- Before the first call (parser.c L52-L78). `mode_token` is the token of the parse mode,
`none` in RAW_PARSE_DEFAULT. -/
def Scanner.init (mode_token : Option U16) : Scanner :=
  ⟨Filter.State.init mode_token, ⟨0#u16, .none, 0, 0⟩, []⟩

/-- Parse `src`, which has no NUL, with the tables `T`. -/
def recognize (T : Yacc.Tables) (cfg : config.LexConfig) (mode_token : Option U16)
    (src : List U8) : Option (Except diag.PgError Unit × Scanner) :=
  Yacc.yyparse T (calls cfg src) (Scanner.init mode_token)

/-! ### What it means that gram.y derives a text -/

/-- `Lexes cfg src st codes st'`: from the state `st`, calls of `base_yylex` return tokens with
these codes, one after another, and leave the state `st'`. -/
inductive Lexes (cfg : config.LexConfig) (src : List U8) :
    Filter.State → List Nat → Filter.State → Prop
  | nil {st : Filter.State} : Lexes cfg src st [] st
  | cons {st st₁ st₂ : Filter.State} {token : Tok} {notices : List diag.Notice}
      {codes : List Nat} :
      Filter.base_yylex src (core_yylex ⟨cfg, src⟩) st = some ⟨.Ok (token, st₁), notices⟩ →
      Lexes cfg src st₁ codes st₂ → Lexes cfg src st (token.code.val :: codes) st₂

/-- The rules `G` derive the tokens of `src`, up to the end of the input, from the symbol `start`.
`names` gives the name that a token's code has in the rules. -/
def Sentence (G : List Bison.Rule) (start : String) (names : Int → Option String)
    (cfg : config.LexConfig) (mode_token : Option U16) (src : List U8) : Prop :=
  ∃ codes st w rs, Lexes cfg src (Filter.State.init mode_token) (codes ++ [0]) st ∧ 0 ∉ codes ∧
    codes.map (fun code : Nat => names code) = w.map some ∧ Bison.Phrase G start w rs

end Recognize
