/-
`pg_lexer::Filter` as the source of the tokens, and `Recognizer` as the reducer, give the port's
driver what the calls of `Recognize.calls` give `yyparse`: `base_yylex`'s tokens and notices,
`base_yyerror`'s errors, and actions that do nothing.
-/
import PgDriver.Proofs.Automaton
import PgDriver.Proofs.Loop
import PgDriver.Spec.Recognize
import PgLexer.Proofs.FilterProgress
import PgLexer.Proofs.FilterTop
open Aeneas Aeneas.Std Result pg_parser
set_option linter.auxLemma false

namespace Driver
open pg_lexer ScanL

section
variable (src : Str) (cfg : config.LexConfig)

/-- The port's filter, its recognizer and the token that it read last are where the specification's
scanner is, on the text `src`. -/
structure Reading (f : filter.Filter) (r : driver.Recognizer) (last : token.Token)
    (s : Recognize.Scanner) : Prop where
  source : f.core.src = src
  settings : f.core.cfg = cfg
  is : Filter.Is f ⟨r.buf, r.notices⟩ s.st
  notices : s.notices = r.notices.val
  start : s.last.yylloc = last.start.val
  stop : s.last.pos = last.end.val
  inside : last.start.val ≤ (strBytes src).val.length
  ahead : ∀ t, s.st.lookahead = some t → Filter.Plain (strBytes src).val t

/-- The same with `yyparse`'s variables. The recognizer's values say nothing. -/
def Rel (f : filter.Filter) (r : driver.Recognizer) (last : token.Token) (_slots : List slot.Slot)
    (s : Recognize.Scanner) (_yyvs : List Unit) (_yylval : Option Unit) (yylloc : Int) : Prop :=
  Reading src cfg f r last s ∧ (last.start.val : Int) = yylloc

/-- What is left after an error: the same notices, over the same text. -/
def End (f : filter.Filter) (r : driver.Recognizer) (s : Recognize.Scanner) : Prop :=
  f.core.src = src ∧ s.notices = r.notices.val

variable {src cfg}

theorem site_eq : pg_lexer.site.table.gram_y.L18694 = ok 66#u16 := by
  unfold pg_lexer.site.table.gram_y.L18694
  rfl

theorem not_error {t : Tok} {text : List U8} (h : Filter.Plain text t) :
    (t.code.val : Int) ≠ Yacc.YYerror := by
  intro h'
  exact h.1 (UScalar.eq_of_val_eq (by
    have : (t.code.val : Int) = 256 := h'
    show t.code.val = 256
    omega))

/-- One call of the filter, in both. -/
theorem Reading.next {f : filter.Filter} {r : driver.Recognizer} {last : token.Token}
    {s : Recognize.Scanner} (hi : Input (strBytes src).val) (h : Reading src cfg f r last s) :
    ∃ x o, filter.Filter.next_token f ⟨r.buf, r.notices⟩ = ok x ∧
      Filter.base_yylex (strBytes src).val (core_yylex ⟨cfg, (strBytes src).val⟩) s.st = some o ∧
      x.2.1.core.src = src ∧ x.2.2.2 = id ∧ x.2.2.1.notices.val = s.notices ++ o.notices ∧
      match x.1, o.result with
      | .Ok t, .Ok (t', st) =>
        Reading src cfg x.2.1 ⟨x.2.2.1.buf, x.2.2.1.notices⟩ t ⟨st, t', s.notices ++ o.notices⟩ ∧
          t'.code = t.code ∧ Filter.Plain (strBytes src).val t' ∧
          (t'.code ≠ 0#u16 →
            Filter.measure (strBytes src).val st < Filter.measure (strBytes src).val s.st)
      | .Err e, .Err e' => e' = e
      | _, _ => False := by
  have ht : text f.core = (strBytes src).val := by rw [text, h.source]
  obtain ⟨⟨x, f', sink', back⟩, h1, o, h2, h3⟩ := ok_of_spec
    (filter_next_token_spec f ⟨r.buf, r.notices⟩ s.st (by rw [ht]; exact hi) h.is)
  have h2' : Filter.base_yylex (strBytes src).val (core_yylex ⟨cfg, (strBytes src).val⟩) s.st =
      some o := by
    rw [← h2, ← ht]
    simp only [ctx, h.settings]
  have hsrc : f'.core.src = src := h3.src.trans h.source
  have hn : sink'.notices.val = s.notices ++ o.notices := by rw [h.notices]; exact h3.notices
  refine ⟨_, o, h1, h2', hsrc, h3.back, hn, ?_⟩
  have hres := h3.result
  have hcfg := h3.cfg.trans h.settings
  revert hres
  dsimp only
  match x, hr : o.result with
  | .Err _, .Err _ => exact id
  | .Err _, .Ok _ => exact id
  | .Ok _, .Err _ => exact id
  | .Ok t, .Ok (t', st) =>
    rintro ⟨hsame, his⟩
    have hle : st.pos ≤ (strBytes src).val.length := by
      obtain ⟨hpos, hin, -, -⟩ := his
      rw [hpos]
      rwa [text, hsrc] at hin
    obtain ⟨k1, k2, k3⟩ :=
      Filter.base_yylex_moves (fun p o t h ht => core_yylex_lexed h ht) h.ahead h2' hr hle
    exact ⟨⟨hsrc, hcfg, his, hn.symm, hsame.start, hsame.stop,
      by rw [← hsame.start]; exact k1.2, k2⟩, hsame.code, k1, k3⟩

theorem i32_val {x : U32} (h : x.val ≤ 2 ^ 30) : (UScalar.hcast .I32 x : I32).val = x.val := by
  have h' : x.val ≤ IScalar.max .I32 := by simp only [IScalar.max]; scalar_tac
  simpa using UScalar.hcast_inBounds_spec .I32 x h'

/-- The driver's functions have what they need. -/
theorem implements (hi : Input (strBytes src).val) :
    Implements filter.Filter.Insts.Pg_lexerTokenSource
      driver.Recognizer.Insts.Pg_parserDriverReducer (Recognize.calls cfg (strBytes src).val)
      (Rel src cfg) (End src) where
  finish h := ⟨h.1.source, h.1.notices⟩
  yylloc h := by
    obtain ⟨h, rfl⟩ := h
    have h1 := h.inside
    have h2 := hi.len
    exact i32_val (by omega)
  yyerror h := by
    obtain ⟨h, rfl⟩ := h
    refine ⟨src, strBytes src, ?_, rfl, ?_, ?_⟩
    · exact congrArg ok h.source
    · unfold errors.syntax_error
      rw [site_eq, bind_ok, pg_lexer.diag.scanner_yyerror, diag.scanner_yyerror]
      simp only [Recognize.calls, Recognize.base_yyerror, h.start, h.stop]
    · unfold errors.memory_exhausted
      rw [site_eq, bind_ok, pg_lexer.diag.scanner_yyerror, diag.scanner_yyerror]
      simp only [Recognize.calls, Recognize.base_yyerror, h.start, h.stop]
  yylex h hc := by
    obtain ⟨h, rfl⟩ := h
    obtain ⟨⟨x, f', sink', back⟩, o, h1, h2, h3, h4, h5, h6⟩ := h.next hi
    dsimp only at h3 h4 h5 h6
    subst h4
    refine ⟨_, _, x, f', sink', id, rfl, h1, ?_⟩
    simp only [Recognize.calls, h2, Option.bind_eq_bind, Option.bind_some] at hc
    match x, hr : o.result with
    | .Err e, .Err e' =>
      rw [hr] at hc h6
      cases hc
      exact ⟨h6.symm, h3, h5.symm⟩
    | .Err _, .Ok _ => rw [hr] at h6; exact h6.elim
    | .Ok _, .Err _ => rw [hr] at h6; exact h6.elim
    | .Ok t, .Ok (t', st) =>
      rw [hr] at hc h6
      cases hc
      obtain ⟨k1, k2, -, -⟩ := h6
      exact ⟨by rw [k2], _, rfl, k1, by rw [k1.start]⟩
  shift h := ⟨_, _, rfl, h⟩
  action h _ _ _ _ hc := by
    cases hc
    exact ⟨_, _, rfl, h⟩

/-- `yyparse` has what it needs of these calls: they have a result wherever the port can be, and the
scanner comes to the end of the text. -/
theorem total (hi : Input (strBytes src).val) (T : Yacc.Tables) :
    (Recognize.calls cfg (strBytes src).val).Total T
      (fun s => ∃ f r last, Reading src cfg f r last s)
      (fun s => Filter.measure (strBytes src).val s.st) where
  yylex := by
    rintro s ⟨f, r, last, h⟩
    obtain ⟨⟨x, f', sink', back⟩, o, h1, h2, h3, h4, h5, h6⟩ := h.next hi
    simp only [Recognize.calls, h2, Option.bind_eq_bind, Option.bind_some]
    match x, hr : o.result with
    | .Err e, .Err e' => exact ⟨_, _, rfl, by intro _ _ _ h; cases h⟩
    | .Err _, .Ok _ => rw [hr] at h6; exact h6.elim
    | .Ok _, .Err _ => rw [hr] at h6; exact h6.elim
    | .Ok t, .Ok (t', st) =>
      rw [hr] at h6
      obtain ⟨k1, -, k3, k4⟩ := h6
      refine ⟨_, _, rfl, ?_⟩
      intro yychar yylval yylloc h
      cases h
      exact ⟨⟨_, _, _, k1⟩, not_error k3, fun h0 => k4 fun hc => by simp [hc] at h0⟩
  action s yyn yyvs yyls yyloc h _ _ := ⟨_, _, rfl, fun _ _ => ⟨h, le_refl _⟩⟩

end
end Driver
