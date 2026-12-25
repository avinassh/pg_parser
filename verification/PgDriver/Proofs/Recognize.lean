/-
`driver::recognize` over `pg_lexer::Filter`, on a whole text: it is PostgreSQL 18's automaton on the
tokens of `base_yylex`, it neither panics nor runs on, and what it accepts is a sentence of gram.y.
-/
import PgDriver.Cert.Pg18.Names
import PgDriver.Proofs.Parse
import PgDriver.Proofs.Pg18
import PgDriver.Proofs.Scanner
import PgLexer.Proofs.New
open Aeneas Aeneas.Std Result pg_parser
set_option linter.auxLemma false

/-! ### What is accepted -/

namespace Bison

mutual
/-- A symbol of a derived text is on the right-hand side of a rule, or it is the start itself. -/
theorem Phrase.mem {G : List Rule} {a : String} (h : ∀ r ∈ G, a ∉ r.rhs) :
    ∀ {A : String} {w : List String} {rs : List Nat}, Phrase G A w rs → a ∈ w → A = a
  | _, _, _, .token b, ha => (List.mem_singleton.1 ha).symm
  | _, _, _, .rule (r := r) hr hs, ha => by
    exact absurd (Phrases.mem h hs ha) (h r (List.mem_of_getElem? hr))
theorem Phrases.mem {G : List Rule} {a : String} (h : ∀ r ∈ G, a ∉ r.rhs) :
    ∀ {As : List String} {w : List String} {rs : List Nat}, Phrases G As w rs → a ∈ w → a ∈ As
  | _, _, _, .nil, ha => ha
  | _, _, _, .cons h₁ h₂, ha => by
    rcases List.mem_append.1 ha with ha | ha
    · rw [Phrase.mem h h₁ ha]; exact List.mem_cons_self
    · exact List.mem_cons_of_mem _ (Phrases.mem h h₂ ha)
end

end Bison

/-- No rule of gram.y has the end of the input, which only Bison's own first rule has. -/
theorem Pg18.no_end : ∀ r ∈ Pg18.rules, "$end" ∉ r.rhs := by
  decide +kernel

namespace Recognize
open pg_lexer ScanL

theorem Lexes.concat {cfg : config.LexConfig} {src : List U8} {st st₁ st₂ : Filter.State}
    {codes : List Nat} {token : Tok} {notices : List diag.Notice} (h : Lexes cfg src st codes st₁)
    (h' : Filter.base_yylex src (core_yylex ⟨cfg, src⟩) st₁ = some ⟨.Ok (token, st₂), notices⟩) :
    Lexes cfg src st (codes ++ [token.code.val]) st₂ := by
  induction h with
  | nil => exact .cons h' .nil
  | cons h _ ih => exact .cons h (ih h')

/-- The tokens that `yyparse` asked for are those that `base_yylex` returns, one after another. -/
theorem lexes_of_reaches {cfg : config.LexConfig} {src : List U8} {s s' : Scanner}
    {codes rules : List Int} (h : (calls cfg src).Reaches s codes rules s') :
    ∃ codes' : List Nat, codes = codes'.map (fun c : Nat => (c : Int)) ∧ Lexes cfg src s.st codes' s'.st := by
  induction h with
  | start => exact ⟨[], rfl, .nil⟩
  | action _ h ih => cases h; exact ih
  | @yylex codes rules s₁ s₂ yychar yylval yylloc _ h ih =>
    obtain ⟨codes', rfl, ih⟩ := ih
    simp only [calls, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨⟨r, notices⟩, h1, h2⟩ := h
    match r with
    | .Err e => cases h2
    | .Ok (token, st) =>
      cases h2
      exact ⟨codes' ++ [token.code.val], by simp, ih.concat h1⟩

end Recognize

namespace Recognize
open pg_lexer ScanL

/-- What `yyparse` accepts, the grammar derives. -/
theorem sentence_of_accepted {G : List Bison.Rule} {start e : String} {names : Int → Option String}
    {cfg : config.LexConfig} {mode_token : Option U16} {src : List U8} {s : Scanner}
    (hend : names 0 = some e) (hrules : ∀ r ∈ G, e ∉ r.rhs) (hstart : start ≠ e)
    (h : Yacc.Accepted (calls cfg src) G start names (Scanner.init mode_token) s) :
    Sentence G start names cfg mode_token src := by
  obtain ⟨codes, last, w, rs, h1, h2, h3, h4⟩ := h
  obtain ⟨codes', h5, h6⟩ := lexes_of_reaches h1
  obtain ⟨cs, l, rfl⟩ : ∃ cs l, codes' = cs ++ [l] := by
    rcases List.eq_nil_or_concat codes' with rfl | ⟨cs, l, rfl⟩
    · simp at h5
    · exact ⟨cs, l, by simp⟩
  rw [List.map_append, List.map_singleton] at h5
  obtain ⟨rfl, h7⟩ := List.append_inj' h5 rfl
  have h8 : last = (l : Int) := by simpa using h7
  have h9 : l = 0 := by omega
  subst h9
  rw [List.map_map] at h3
  refine ⟨cs, s.st, w, rs, h6, fun h0 => hstart ?_, h3, h4⟩
  have h10 : some e ∈ w.map some := by
    rw [← h3]
    exact List.mem_map.2 ⟨0, h0, hend⟩
  exact Bison.Phrase.mem hrules h4 (by simpa using h10)

end Recognize

/-! ### The whole run -/

namespace Driver
open pg_lexer ScanL

/-- The tokens of the parse modes other than `RAW_PARSE_DEFAULT`, `MODE_TYPE_NAME` to
`MODE_PLPGSQL_ASSIGN3` (gram.y L817-L821). -/
def modeTokens : List U16 := [774#u16, 775#u16, 776#u16, 777#u16, 778#u16]

/-- `Filter::new`, or `Filter::with_mode_token` in a mode that has a token. -/
def filterOf (core : lexer.Lexer) : Option U16 → Result filter.Filter
  | none => filter.Filter.new core
  | some mode_token => filter.Filter.with_mode_token core mode_token

/-- The filter over a new scanner is where `yyparse` starts. -/
theorem reading_start {core : lexer.Lexer} {mode_token : Option U16}
    (hmode : ∀ code, mode_token = some code → code ∈ modeTokens) (hpos : core.pos.val = 0)
    (hlen : (text core).length ≤ 2 ^ 30 - 3) :
    ∃ f, filterOf core mode_token = ok f ∧ f.core = core ∧
      Reading core.src core.cfg f ⟨alloc.vec.Vec.new U8, alloc.vec.Vec.new diag.Notice⟩ noToken
        (Recognize.Scanner.init mode_token) := by
  have hr : Filter.Enough (text core)
      ⟨alloc.vec.Vec.new U8, alloc.vec.Vec.new diag.Notice⟩ 0 0 :=
    ⟨by simp; omega, by simp; omega⟩
  match mode_token with
  | none =>
    obtain ⟨f, h1, h2, h3⟩ := Filter.new_spec core _ hpos hr
    refine ⟨f, h1, h2, ⟨by rw [h2], by rw [h2], h3, rfl, rfl, rfl, Nat.zero_le _, ?_⟩⟩
    intro t ht; cases ht
  | some code =>
    have hc := hmode code rfl
    obtain ⟨f, h1, h2, h3⟩ :=
      Filter.with_mode_token_spec core _ code (Filter.mode_tokens_not_special code hc) hpos hr
    refine ⟨f, h1, h2, ⟨by rw [h2], by rw [h2], h3, rfl, rfl, rfl, Nat.zero_le _, ?_⟩⟩
    intro t ht
    cases ht
    refine ⟨?_, Nat.zero_le _⟩
    show code ≠ 256#u16
    rintro rfl
    exact absurd hc (by decide)

/-- `yyparse` has a result for every text, and what it accepts is a sentence of gram.y. -/
theorem yyparse_total {src : Str} {cfg : config.LexConfig} {mode_token : Option U16}
    {f : filter.Filter} {r : driver.Recognizer} (hi : Input (strBytes src).val)
    (h : Reading src cfg f r noToken (Recognize.Scanner.init mode_token)) :
    ∃ o, Recognize.recognize Pg18.tables cfg mode_token (strBytes src).val = some o ∧
      (o.1 = .ok () → Recognize.Sentence Pg18.rules Pg18.start Pg18.token cfg mode_token
        (strBytes src).val) := by
  obtain ⟨result, s', h1, h2⟩ := Yacc.yyparse_fine Pg18.Cert.checked Pg18.Cert.named
    (total (cfg := cfg) hi Pg18.tables) _ ⟨_, _, _, h⟩
  exact ⟨_, h1, fun hr => Recognize.sentence_of_accepted (e := "$end") rfl Pg18.no_end
    (by decide) (h2 hr)⟩

/-- The tables of PostgreSQL 18, in Rust. -/
noncomputable abbrev pg18 := pg_grammar_tables.pg18.Pg18.Insts.Pg_grammar_tablesGrammarGrammar

/-- `driver::parse` with the `Recognizer`, on a filter that is where `yyparse` starts, gives the
result of the specification, after the same notices. -/
theorem parse_recognizer {src : Str} {cfg : config.LexConfig} {mode_token : Option U16}
    {f : filter.Filter} {r : driver.Recognizer} (S : driver.Stacks)
    (hi : Input (strBytes src).val)
    (h : Reading src cfg f r noToken (Recognize.Scanner.init mode_token)) :
    ∃ o, Recognize.recognize Pg18.tables cfg mode_token (strBytes src).val = some o ∧
      ∃ x S' f' r', driver.parse pg18 filter.Filter.Insts.Pg_lexerTokenSource
          driver.Recognizer.Insts.Pg_parserDriverReducer S f r = ok (x, S', f', r') ∧
        SameResult x o.1 ∧ r'.notices.val = o.2.notices ∧
        (x = .Ok () → Recognize.Sentence Pg18.rules Pg18.start Pg18.token cfg mode_token
          (strBytes src).val) := by
  obtain ⟨o, h1, h2⟩ := yyparse_total hi h
  obtain ⟨x, S', f', r', h3, h4, h5⟩ := parse_eq reads (implements hi) (S := S)
    (congrArg ok h.source) hi.len ⟨h, rfl⟩ h1
  refine ⟨o, h1, x, S', f', r', h3, h4, h5.2.symm, ?_⟩
  rintro rfl
  refine h2 ?_
  revert h4
  match o.1 with
  | .ok () => exact fun _ => rfl
  | .error e => exact False.elim

/-- What `Parser::recognize` does with the text `src`: the filter over a new scanner, then the
driver, with the stacks that earlier texts have left. -/
noncomputable def recognizeText (src : Str) (cfg : config.LexConfig) (mode_token : Option U16)
    (S : driver.Stacks) :
    Result (core.result.Result Unit diag.PgError × driver.Stacks × filter.Filter) := do
  let core ← lexer.Lexer.new src cfg
  let tokens ← filterOf core mode_token
  driver.recognize filter.Filter.Insts.Pg_lexerTokenSource S tokens

section
variable (src : Str) (cfg : config.LexConfig) (mode_token : Option U16) (S : driver.Stacks)

/-- The recognizer is `yyparse` with Bison's tables for PostgreSQL 18's gram.y, on the tokens of
`base_yylex`: it accepts the same texts, and gives the same error for any other. What it accepts is
a sentence of gram.y. -/
theorem recognize_spec (hmode : ∀ code, mode_token = some code → code ∈ modeTokens)
    (hs : Fits (strBytes src).val) (hlen : (cstring (strBytes src).val).length ≤ 2 ^ 30 - 3) :
    recognizeText src cfg mode_token S ⦃ x =>
      (∃ o, Recognize.recognize Pg18.tables cfg mode_token (cstring (strBytes src).val) = some o ∧
        SameResult x.1 o.1) ∧
      (x.1 = .Ok () → Recognize.Sentence Pg18.rules Pg18.start Pg18.token cfg mode_token
        (cstring (strBytes src).val)) ⦄ := by
  unfold recognizeText
  refine WP.spec_bind (new_spec src cfg hs) fun core hcore => ?_
  obtain ⟨h1, h2, h3⟩ := hcore
  obtain ⟨f, h4, -, h5⟩ := reading_start hmode h2 (by rw [h1]; exact hlen)
  have ht : (strBytes core.src).val = cstring (strBytes src).val := h1
  obtain ⟨o, h6, x, S', f', r', h7, h8, -, h9⟩ :=
    parse_recognizer S (by rw [ht]; exact ⟨noNul_cstring _, hlen⟩) h5
  rw [h4, bind_ok]
  unfold driver.recognize driver.Recognizer.Insts.CoreDefaultDefault.default
    alloc.vec.Vec.Insts.CoreDefaultDefault.default
  simp only [bind_ok]
  rw [h7, bind_ok]
  rw [ht, h3] at h6 h9
  exact (WP.spec_ok _).2 ⟨⟨o, h6, h8⟩, h9⟩

/-- A longer text is an error at once, as `scanner_init`'s `palloc` refuses the memory for its
copy (scan.l L1274). -/
theorem recognize_too_long (hs : Fits (strBytes src).val)
    (hlen : 2 ^ 30 - 3 < (cstring (strBytes src).val).length) :
    recognizeText src cfg mode_token S ⦃ x =>
      x.1 = .Err (Diag.inputTooLong (cstring (strBytes src).val).length) ⦄ := by
  unfold recognizeText
  refine WP.spec_bind (new_spec src cfg hs) fun l hl => ?_
  obtain ⟨h1, -, -⟩ := hl
  obtain ⟨f, h2, h3⟩ : ∃ f, filterOf l mode_token = ok f ∧ f.core = l := by
    match mode_token with
    | none => exact ⟨_, rfl, rfl⟩
    | some _ => exact ⟨_, rfl, rfl⟩
  obtain ⟨m, hmax, hm⟩ := max_input_len
  have hlen' : (Slice.len l.src).val = (cstring (strBytes src).val).length := by
    rw [← h1]; rfl
  rw [h2, bind_ok]
  unfold driver.recognize driver.Recognizer.Insts.CoreDefaultDefault.default
    alloc.vec.Vec.Insts.CoreDefaultDefault.default driver.parse core.str.Str.len
  have hsrc : filter.Filter.Insts.Pg_lexerTokenSource.source f = ok l.src := by
    show ok f.core.src = _
    rw [h3]
  simp only [bind_ok]
  rw [hsrc, bind_ok, hmax, bind_ok, ite_eq_left (by scalar_tac)]
  simp only [pg_lexer.diag.input_too_long, diag.input_too_long, bind_ok, box_eq, hlen']
  exact (WP.spec_ok _).2 rfl

/-- Whatever the text, the settings and the stacks, the recognizer ends without a panic. -/
theorem recognize_total (hmode : ∀ code, mode_token = some code → code ∈ modeTokens)
    (hs : Fits (strBytes src).val) :
    ∃ x, recognizeText src cfg mode_token S = ok x := by
  by_cases hlen : (cstring (strBytes src).val).length ≤ 2 ^ 30 - 3
  · obtain ⟨x, h, -⟩ := ok_of_spec (recognize_spec src cfg mode_token S hmode hs hlen)
    exact ⟨x, h⟩
  · obtain ⟨x, h, -⟩ := ok_of_spec (recognize_too_long src cfg mode_token S hs (by omega))
    exact ⟨x, h⟩

end
end Driver
