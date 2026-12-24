/-
`strings.rs`: quoted strings of every kind but dollar quotes.
-/
import PgLexer.Proofs.StringsLoop
import PgLexer.Proofs.Encoding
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

theorem Opens.body_le {cfg : config.LexConfig} {src : List U8} {i body : Nat} {q : strings.Quote}
    (h : Opens cfg src i q body) : body ≤ src.length := by
  cases h with
  | standard g => exact lt_of_byteAt_ne (by rw [g]; decide)
  | plain g => exact lt_of_byteAt_ne (by rw [g]; decide)
  | extended _ g => exact lt_of_byteAt_ne (by rw [g]; decide)
  | bit _ g => exact lt_of_byteAt_ne (by rw [g]; decide)
  | hex _ g => exact lt_of_byteAt_ne (by rw [g]; decide)
  | unicode _ _ g => exact lt_of_byteAt_ne (by rw [g]; decide)

theorem Opens.lt_body {cfg : config.LexConfig} {src : List U8} {i body : Nat} {q : strings.Quote}
    (h : Opens cfg src i q body) : i < body := by
  cases h <;> omega

namespace Quoted

/-! ### One state for all

The lemmas on strings follow one state of flex. The answer is the same from
every state that flex can be in between two tokens. -/

theorem spec_forall {α β : Type} {m : Result α} {P : β → α → Prop} (b0 : β)
    (h : ∀ b, WP.spec m (P b)) : WP.spec m fun a => ∀ b, P b a := by
  obtain ⟨a, rfl, -⟩ := ok_of_spec (h b0)
  exact (WP.spec_ok _).2 fun b => (WP.spec_ok _).1 (h b)

/-- An outcome that matches is the only one. -/
theorem _root_.ScanL.Matches.unique {self self' : lexer.Lexer} {start : Nat} {sink sink' : token.Sink}
    {o1 o2 : Outcome} {r : core.result.Result token.Token diag.PgError}
    (h1 : Matches self start sink o1 r self' sink') (h2 : Matches self start sink o2 r self' sink') :
    o1 = o2 := by
  obtain ⟨res1, n1⟩ := o1
  obtain ⟨res2, n2⟩ := o2
  obtain ⟨-, -, c1, -, g1⟩ := h1
  obtain ⟨-, -, c2, -, g2⟩ := h2
  have hn : n1 = n2 := List.append_cancel_left (c1.symm.trans c2)
  subst hn
  congr 1
  cases r with
  | Ok t =>
    cases res1 with
    | Err e => exact g1.elim
    | Ok t1 =>
      cases res2 with
      | Err e => exact g2.elim
      | Ok t2 =>
        obtain ⟨a1, a2, a3, -, -, a4, -⟩ := g1
        obtain ⟨b1, b2, b3, -, -, b4, -⟩ := g2
        obtain ⟨_, _, _, _⟩ := t1
        obtain ⟨_, _, _, _⟩ := t2
        simp only at a1 a2 a3 a4 b1 b2 b3 b4
        rw [a1, a2, a3, a4, b1, b2, b3, b4]
  | Err e =>
    cases res1 with
    | Ok t1 => exact g1.elim
    | Err e1 =>
      cases res2 with
      | Ok t2 => exact g2.elim
      | Err e2 =>
        simp only at g1 g2
        rw [g1, g2]

/-- What flex answers from `st` matches. -/
def Answered (self : lexer.Lexer) (start : Nat) (sink : token.Sink) (st : St)
    (r : core.result.Result token.Token diag.PgError) (self' : lexer.Lexer)
    (sink' : token.Sink) : Prop :=
  ∃ o, run (ctx self) st = some o ∧ Matches self start sink o r self' sink'

theorem lexes_of_each {self self' : lexer.Lexer} {start : Nat} {sink sink' : token.Sink}
    {r : core.result.Result token.Token diag.PgError}
    (h : ∀ st, Idle st start → Answered self start sink st r self' sink') :
    Lexes self start sink r self' sink' := by
  obtain ⟨o, -, h1⟩ := h { pos := start } ⟨rfl, rfl, rfl⟩
  refine ⟨o, fun st hst => ?_, h1⟩
  obtain ⟨o', h2, h3⟩ := h st hst
  rw [h2, h3.unique h1]

/-! ### How a string starts -/

variable {src : List U8} {i : Nat}

theorem states : (Start.initial.after [66, 39] = Start.initial.after [98, 39] ∧
    Start.initial.after [88, 39] = Start.initial.after [120, 39] ∧
    Start.initial.after [69, 39] = Start.initial.after [101, 39] ∧
    Start.initial.after [85, 38, 39] = Start.initial.after [117, 38, 39]) ∧
    ((Start.initial.after [39]).accept = some 5 ∧ (Start.initial.after [98, 39]).accept = some 2 ∧
      (Start.initial.after [120, 39]).accept = some 3 ∧
      (Start.initial.after [101, 39]).accept = some 6 ∧
      (Start.initial.after [117, 38, 39]).accept = some 7) ∧
    dies .initial [39] (fun _ => true) = true ∧ dies .initial [98, 39] (fun _ => true) = true ∧
    dies .initial [120, 39] (fun _ => true) = true ∧
    dies .initial [101, 39] (fun _ => true) = true ∧
    dies .initial [117, 38, 39] (fun _ => true) = true := by
  decide +kernel

theorem choice_xqstart (h0 : byteAt src i = 39#u8) : choice .initial src i = some (5, 1) := by
  obtain ⟨-, ⟨ha, -⟩, hd, -⟩ := states
  rw [choice, scan_byte h0 (by decide)]
  show scan (Start.initial.after [39]) _ _ _ = _
  rw [scan_dies hd (fun _ => rfl), ha]
  rfl

theorem choice_xbstart (h0 : byteAt src i ∈ [98#u8, 66#u8]) (h1 : byteAt src (i + 1) = 39#u8) :
    choice .initial src i = some (2, 2) := by
  obtain ⟨⟨hs, -⟩, ⟨-, ha, -⟩, -, hd, -⟩ := states
  simp only [List.mem_cons, List.not_mem_nil, or_false] at h0
  rcases h0 with h0 | h0
  · rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
    show scan (Start.initial.after [98, 39]) _ _ _ = _
    rw [scan_dies hd (fun _ => rfl), ha]
    rfl
  · rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
    show scan (Start.initial.after [66, 39]) _ _ _ = _
    rw [hs, scan_dies hd (fun _ => rfl), ha]
    rfl

theorem choice_xhstart (h0 : byteAt src i ∈ [120#u8, 88#u8]) (h1 : byteAt src (i + 1) = 39#u8) :
    choice .initial src i = some (3, 2) := by
  obtain ⟨⟨-, hs, -⟩, ⟨-, -, ha, -⟩, -, -, hd, -⟩ := states
  simp only [List.mem_cons, List.not_mem_nil, or_false] at h0
  rcases h0 with h0 | h0
  · rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
    show scan (Start.initial.after [120, 39]) _ _ _ = _
    rw [scan_dies hd (fun _ => rfl), ha]
    rfl
  · rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
    show scan (Start.initial.after [88, 39]) _ _ _ = _
    rw [hs, scan_dies hd (fun _ => rfl), ha]
    rfl

theorem choice_xestart (h0 : byteAt src i ∈ [101#u8, 69#u8]) (h1 : byteAt src (i + 1) = 39#u8) :
    choice .initial src i = some (6, 2) := by
  obtain ⟨⟨-, -, hs, -⟩, ⟨-, -, -, ha, -⟩, -, -, -, hd, -⟩ := states
  simp only [List.mem_cons, List.not_mem_nil, or_false] at h0
  rcases h0 with h0 | h0
  · rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
    show scan (Start.initial.after [101, 39]) _ _ _ = _
    rw [scan_dies hd (fun _ => rfl), ha]
    rfl
  · rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
    show scan (Start.initial.after [69, 39]) _ _ _ = _
    rw [hs, scan_dies hd (fun _ => rfl), ha]
    rfl

theorem choice_xusstart (h0 : byteAt src i ∈ [117#u8, 85#u8]) (h1 : byteAt src (i + 1) = 38#u8)
    (h2 : byteAt src (i + 2) = 39#u8) : choice .initial src i = some (7, 3) := by
  obtain ⟨⟨-, -, -, hs⟩, ⟨-, -, -, -, ha⟩, -, -, -, -, hd⟩ := states
  simp only [List.mem_cons, List.not_mem_nil, or_false] at h0
  rcases h0 with h0 | h0
  · rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide), scan_byte h2 (by decide)]
    show scan (Start.initial.after [117, 38, 39]) _ _ _ = _
    rw [scan_dies hd (fun _ => rfl), ha]
    rfl
  · rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide), scan_byte h2 (by decide)]
    show scan (Start.initial.after [85, 38, 39]) _ _ _ = _
    rw [hs, scan_dies hd (fun _ => rfl), ha]
    rfl

/-- What a literal begins with: `xb` and `xh` start theirs with a letter. -/
def lead : strings.Quote → List U8
  | .Bit => [98#u8]
  | .Hex => [120#u8]
  | .Standard | .Extended _ | .Unicode => []

/-- Does the first escape give a warning? -/
def warns : strings.Quote → Bool
  | .Extended b => b
  | _ => false

/-- The start of a string, in flex: the port's variables, as they are then,
agree with the state that it goes to. -/
theorem run_opens {cfg : config.LexConfig} {start : Usize} {body : Nat} {q : strings.Quote}
    {sink sink1 : token.Sink} {lit : lexer.Literal} {esc : strings.Escapes} {st : St}
    (h : Opens cfg src start.val q body) (hst : Idle st start.val)
    (hl : Holds src sink.buf.val lit sink1.buf.val (lead q)) (hn : sink1.notices = sink.notices)
    (he : esc.start = start) (hw : esc.warn_on_first_escape = warns q)
    (hs : esc.saw_non_ascii = false) :
    ∃ st1, run ⟨cfg, src⟩ st = run ⟨cfg, src⟩ st1 ∧
      Body src sink start.val q body lit esc sink1 st1 := by
  obtain ⟨h1, h2, h3⟩ := hst
  have hle := h.body_le
  have hbody : ∀ st1 : St, st1.start = cond q → st1.pos = body → st1.yylloc = start.val →
      st1.literal = lead q → st1.notices = [] →
      (extended q = true → st1.warn_on_first_escape = warns q) →
      (q = .Standard ∨ extended q = true → st1.saw_non_ascii = false) →
      Body src sink start.val q body lit esc sink1 st1 := by
    intro st1 g1 g2 g3 g4 g5 g6 g7
    refine ⟨g1, g2, g3, by rw [he], by rw [g4]; exact hl, by rw [hn, g5, List.append_nil],
      fun g => by rw [hw, g6 g], fun g => by rw [hs, g7 g], ?_, ?_, hle⟩
    · rw [g4]; cases h <;> simp [lead] <;> omega
    · rw [g5]; cases h <;> simp
  cases h with
  | standard g g1 =>
    refine ⟨_, run_go ((turn_initial h1 (by rw [h2]; exact choice_xqstart g) (by decide)
      (p := .xqstart) rfl).trans rfl), hbody _ ?_ (by rw [← h2]; rfl) h2 rfl h3
      (fun g => by cases g) fun _ => rfl⟩
    simp only [g1, ite_true]; rfl
  | plain g g1 =>
    refine ⟨_, run_go ((turn_initial h1 (by rw [h2]; exact choice_xqstart g) (by decide)
      (p := .xqstart) rfl).trans rfl), hbody _ ?_ (by rw [← h2]; rfl) h2 rfl h3
      (fun _ => rfl) fun _ => rfl⟩
    simp only [g1, Bool.false_eq_true, ite_false]; rfl
  | extended g g1 =>
    exact ⟨_, run_go ((turn_initial h1 (by rw [h2]; exact choice_xestart g g1) (by decide)
      (p := .xestart) rfl).trans rfl), hbody _ rfl (by rw [← h2]; rfl) h2 rfl h3
      (fun _ => rfl) fun _ => rfl⟩
  | bit g g1 =>
    exact ⟨_, run_go ((turn_initial h1 (by rw [h2]; exact choice_xbstart g g1) (by decide)
      (p := .xbstart) rfl).trans rfl), hbody _ rfl (by rw [← h2]; rfl) h2 rfl h3
      (fun g => by cases g) fun g => by rcases g with g | g <;> cases g⟩
  | hex g g1 =>
    exact ⟨_, run_go ((turn_initial h1 (by rw [h2]; exact choice_xhstart g g1) (by decide)
      (p := .xhstart) rfl).trans rfl), hbody _ rfl (by rw [← h2]; rfl) h2 rfl h3
      (fun g => by cases g) fun g => by rcases g with g | g <;> cases g⟩
  | unicode g g1 g2 g3 =>
    refine ⟨{ st with pos := start.val + 3, yylloc := start.val, start := .xus, literal := [] },
      run_go ((turn_initial h1 (by rw [h2]; exact choice_xusstart g g1 g2) (by decide)
        (p := .xusstart) rfl).trans ?_), hbody _ rfl rfl rfl rfl h3
      (fun g => by cases g) fun g => by rcases g with g | g <;> cases g⟩
    simp only [initialAction, g3, h2, St.set_yylloc]; rfl

/-! ### How a string ends -/

variable {self : lexer.Lexer} {sink sink1 : token.Sink} {q : strings.Quote} {c : Ctx}
  {lit : lexer.Literal} {esc : strings.Escapes} {st st1 w : St}

/-- `SCONST`, `USCONST`, `BCONST` and `XCONST` -/
def codeOf : strings.Quote → U16
  | .Standard | .Extended _ => 261#u16
  | .Unicode => 262#u16
  | .Bit => 263#u16
  | .Hex => 264#u16

theorem codes : pg_grammar_tables.pg18.tok.SCONST = 261#u16 ∧
    pg_grammar_tables.pg18.tok.USCONST = 262#u16 ∧ pg_grammar_tables.pg18.tok.BCONST = 263#u16 ∧
    pg_grammar_tables.pg18.tok.XCONST = 264#u16 := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · unfold pg_grammar_tables.pg18.tok.SCONST; rfl
  · unfold pg_grammar_tables.pg18.tok.USCONST; rfl
  · unfold pg_grammar_tables.pg18.tok.BCONST; rfl
  · unfold pg_grammar_tables.pg18.tok.XCONST; rfl

theorem endsIn_other (h : w.state_before_str_stop = cond q)
    (hq : ¬ (q = .Standard ∨ extended q = true)) :
    endsIn c w = some ⟨.Ok ⟨codeOf q, .str w.literal, w.yylloc, w.pos⟩, w.notices⟩ := by
  unfold endsIn endOfString
  rw [h]
  cases q with
  | Standard => exact (hq (.inl rfl)).elim
  | Extended b => exact (hq (.inr rfl)).elim
  | Unicode => rfl
  | Bit => rfl
  | Hex => rfl

theorem endsIn_sconst (h : w.state_before_str_stop = cond q)
    (hq : q = .Standard ∨ extended q = true) :
    endsIn c w = if w.saw_non_ascii = true ∧ utf8_verifystr w.literal ≠ w.literal.length then
        some ⟨.Err (Diag.invalidByteSequence (w.literal.drop (utf8_verifystr w.literal))),
          w.notices⟩
      else some ⟨.Ok ⟨261#u16, .str w.literal, w.yylloc, w.pos⟩, w.notices⟩ := by
  have h1 : endsIn c w = after c (if w.saw_non_ascii then
      pg_verifymbstr w fun st => st.ret 261#u16 (.str st.literal)
      else w.ret 261#u16 (.str w.literal)) := by
    unfold endsIn endOfString
    rw [h]
    cases q with
    | Standard => rfl
    | Extended b => rfl
    | Unicode => rcases hq with hq | hq <;> cases hq
    | Bit => rcases hq with hq | hq <;> cases hq
    | Hex => rcases hq with hq | hq <;> cases hq
  rw [h1]
  cases hs : w.saw_non_ascii with
  | false => simp only [Bool.false_eq_true, false_and, ite_false]; rfl
  | true =>
    simp only [true_and, ite_true, pg_verifymbstr]
    by_cases h2 : utf8_verifystr w.literal = w.literal.length
    · rw [ite_eq_left h2, ite_eq_right (fun g => g h2)]; rfl
    · rw [ite_eq_right h2, ite_eq_left h2]; rfl

/-- The port returns the token that flex does. -/
theorem token_spec {start e : Usize} {code : U16} {back : token.Sink → token.Sink}
    (hlen : (text self).length ≤ 2 ^ 30) (hr : Room (text self) start.val sink)
    (h : Body (text self) sink start.val q e.val lit esc sink1 st1)
    (hrun : run (ctx self) st =
      some ⟨.Ok ⟨code, .str st1.literal, start.val, e.val⟩, st1.notices⟩)
    (hback : back = id) :
    (Std.bind (lexer.Literal.span lit) fun ss =>
      Std.bind (lexer.Lexer.token self code start e (.Str ss)) (uncurry fun t self1 =>
        ok (core.result.Result.Ok (E := diag.PgError) t, self1, sink1, back)))
      ⦃ (r, self', sink', back) => Answered self start.val sink st r self' sink' ∧ back = id ⦄ := by
  have h1 := h.lits
  have h2 := h.count
  have h3 := h.le
  have h4 := h.literal.buf_length
  have h5 := hr.buf
  have c1 := cast_u32 (n := start) (by omega)
  have c2 := cast_u32 (n := e) (by omega)
  step with Literal.span_spec h.literal.spans (by omega) (by omega) as ⟨ss, hv, hsp⟩
  rw [token_eq, bind_ok, uncurry_apply_pair, WP.spec_ok]
  refine ⟨⟨_, hrun, ⟨rfl, rfl, h.notices, h.literal.prefix, ?_⟩⟩, hback⟩
  exact ⟨rfl, c1.symm, c2.symm, c2.symm, by rw [c2]; exact h3, hv.symm, hsp,
    by rw [c2]; omega, by rw [c2]; exact h2⟩

/-- `strings::quoted_body` -/
theorem quoted_body_spec (s : Slice U8) (cfg : config.LexConfig) (pos : Usize) {start : Nat}
    (hs : s.val.length ≤ 2 ^ 30) (hr : Room s.val start sink)
    (h : Body s.val sink start q pos.val lit esc sink1 st1) :
    strings.quoted_body s cfg pos q lit esc sink1 ⦃ (r, lit', esc', sink', back) => back = id ∧
      Ends ⟨cfg, s.val⟩ sink start q (run ⟨cfg, s.val⟩ st1) r lit' esc' sink' ⦄ := by
  have h1 : strings.quoted_body s cfg pos q lit esc sink1 =
      Std.bind (strings.quoted_body_loop pos (fun s1 => (s1.buf, s1.notices)) s cfg q lit esc sink1
        (extended q) (doubling q)) fun (r, lit1, esc1, sink1, back) =>
          ok (r, lit1, esc1, sink1, fun sink2 =>
            ({ buf := (back sink2).1, notices := (back sink2).2 } : token.Sink)) := by
    unfold strings.quoted_body
    cases q <;> simp only [bind_ok] <;> rfl
  rw [h1]
  refine WP.spec_bind (quoted_body_loop_spec s cfg pos _ hs hr h) ?_
  rintro ⟨r, lit1, esc1, sink2, back1⟩ ⟨rfl, h2⟩
  exact (WP.spec_ok _).2 ⟨rfl, h2⟩

/-- What `lex_quoted` does with an error of the body. -/
theorem error_spec {start : Usize} {e : diag.PgError} {ns : List diag.Notice}
    {back : token.Sink → token.Sink}
    (hrun : run (ctx self) st = some ⟨.Err e, ns⟩)
    (hn : sink1.notices.val = sink.notices.val ++ ns) (hb : sink.buf.val <+: sink1.buf.val)
    (hback : back = id) :
    (Std.bind (core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
        token.Token (core.convert.FromSame diag.PgError) (.Err e)) fun r1 =>
      ok (r1, self, sink1, back))
      ⦃ (r, self', sink', back) => Answered self start.val sink st r self' sink' ∧ back = id ⦄ := by
  rw [from_residual_Err, bind_ok, WP.spec_ok]
  exact ⟨⟨_, hrun, ⟨rfl, rfl, hn, hb, rfl⟩⟩, hback⟩

/-- What `lex_quoted` does after the body of a string that needs no check. -/
theorem finish_spec {start : Usize} {r : core.result.Result Usize diag.PgError} {code : U16}
    {back : token.Sink → token.Sink} (hq : ¬ (q = .Standard ∨ extended q = true))
    (hcode : code = codeOf q) (hlen : (text self).length ≤ 2 ^ 30)
    (hr : Room (text self) start.val sink)
    (hrun : run (ctx self) st = run (ctx self) st1)
    (h : Ends (ctx self) sink start.val q (run (ctx self) st1) r lit esc sink1)
    (hback : back = id) :
    (Std.bind (core.result.Result.Insts.CoreOpsTry.branch r) fun cf =>
      match cf with
      | core.ops.control_flow.ControlFlow.Continue val =>
        Std.bind (lexer.Literal.span lit) fun ss =>
        Std.bind (lexer.Lexer.token self code start val (.Str ss)) (uncurry fun t self1 =>
          ok (core.result.Result.Ok t, self1, sink1, back))
      | core.ops.control_flow.ControlFlow.Break residual =>
        Std.bind (core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
          token.Token (core.convert.FromSame diag.PgError) residual) fun r1 =>
        ok (r1, self, sink1, back))
      ⦃ (r, self', sink', back) => Answered self start.val sink st r self' sink' ∧ back = id ⦄ := by
  cases r with
  | Err e =>
    obtain ⟨ns, h3, h4, h5⟩ := h
    rw [branch_Err, bind_ok]
    exact error_spec (hrun.trans h3) h4 h5 hback
  | Ok e =>
    obtain ⟨st2, h3, h4⟩ := h
    rw [branch_Ok, bind_ok]
    refine token_spec hlen hr h4 ?_ hback
    rw [hcode]
    exact (hrun.trans h3).trans ((endsIn_other (q := q) rfl hq).trans (by rw [← h4.yylloc]))

/-- What `lex_quoted` does after the body of a string whose bytes are checked if
an escape made one that is not ASCII. -/
theorem finish_sconst {start : Usize} {r : core.result.Result Usize diag.PgError}
    {back : token.Sink → token.Sink} (hq : q = .Standard ∨ extended q = true)
    (hlen : (text self).length ≤ 2 ^ 30) (hr : Room (text self) start.val sink)
    (hrun : run (ctx self) st = run (ctx self) st1)
    (h : Ends (ctx self) sink start.val q (run (ctx self) st1) r lit esc sink1)
    (hback : back = id) :
    (Std.bind (core.result.Result.Insts.CoreOpsTry.branch r) fun cf =>
      match cf with
      | core.ops.control_flow.ControlFlow.Continue val =>
        if esc.saw_non_ascii then
          Std.bind (lexer.Literal.bytes lit (strBytes self.src) (alloc.vec.Vec.deref sink1.buf))
            fun s2 =>
          Std.bind (encoding.verify_literal s2) fun r1 =>
          Std.bind (core.result.Result.Insts.CoreOpsTry.branch r1) fun cf1 =>
          match cf1 with
          | core.ops.control_flow.ControlFlow.Continue _ =>
            Std.bind (lexer.Literal.span lit) fun ss =>
            Std.bind (lexer.Lexer.token self pg_grammar_tables.pg18.tok.SCONST start val (.Str ss))
              (uncurry fun t self1 => ok (core.result.Result.Ok t, self1, sink1, back))
          | core.ops.control_flow.ControlFlow.Break residual =>
            Std.bind (core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
              token.Token (core.convert.FromSame diag.PgError) residual) fun r2 =>
            ok (r2, self, sink1, back)
        else
          Std.bind (lexer.Literal.span lit) fun ss =>
          Std.bind (lexer.Lexer.token self pg_grammar_tables.pg18.tok.SCONST start val (.Str ss))
            (uncurry fun t self1 => ok (core.result.Result.Ok t, self1, sink1, back))
      | core.ops.control_flow.ControlFlow.Break residual =>
        Std.bind (core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
          token.Token (core.convert.FromSame diag.PgError) residual) fun r1 =>
        ok (r1, self, sink1, back))
      ⦃ (r, self', sink', back) => Answered self start.val sink st r self' sink' ∧ back = id ⦄ := by
  cases r with
  | Err e =>
    obtain ⟨ns, h3, h4, h5⟩ := h
    rw [branch_Err, bind_ok]
    exact error_spec (hrun.trans h3) h4 h5 hback
  | Ok e =>
    obtain ⟨st2, h3, h4⟩ := h
    have hsaw := h4.saw hq
    have hend := (hrun.trans h3).trans (endsIn_sconst (q := q) rfl hq)
    simp only [← hsaw] at hend
    have h5 := h4.lits
    have h6 : e.val ≤ (text self).length := h4.le
    rw [branch_Ok, bind_ok]
    dsimp only
    split
    · next hs =>
      rw [hs] at hend
      simp only [true_and] at hend
      have hd : (alloc.vec.Vec.deref sink1.buf).val = sink1.buf.val := by
        simp [alloc.vec.Vec.deref]
      step with Literal.bytes_spec (src := strBytes self.src) (buf := alloc.vec.Vec.deref sink1.buf)
        (lits := st2.literal) (by rw [hd]; exact h4.literal.spans) as ⟨b, hb⟩
      step with verify_literal_spec b (by rw [hb]; omega) as ⟨r1, hr1⟩
      rw [hb] at hr1
      by_cases hv : utf8_verifystr st2.literal = st2.literal.length
      · rw [ite_eq_left hv] at hr1
        rw [ite_eq_right (fun g => g hv)] at hend
        subst hr1
        rw [branch_Ok, bind_ok]
        refine token_spec hlen hr h4 ?_ hback
        rw [codes.1, hend, ← h4.yylloc]
      · rw [ite_eq_right hv] at hr1
        rw [ite_eq_left hv] at hend
        subst hr1
        rw [branch_Err, bind_ok]
        exact error_spec hend h4.notices h4.literal.prefix hback
    · next hs =>
      rw [ite_eq_right (fun g => hs g.1)] at hend
      refine token_spec hlen hr h4 ?_ hback
      rw [codes.1, hend, ← h4.yylloc]

theorem lex_quoted_each (self : lexer.Lexer) (start body : Usize) (quote : strings.Quote)
    (sink : token.Sink) (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : Opens self.cfg (text self) start.val quote body.val) (st : St)
    (hst : Idle st start.val) :
    strings.Lexer.lex_quoted self start body quote sink
      ⦃ (r, self', sink', back) => Answered self start.val sink st r self' sink' ∧ back = id ⦄ := by
  have hlen : (text self).length ≤ 2 ^ 30 := Nat.le_trans hi.len (by omega)
  have hle := h0.body_le
  have hlt := h0.lt_body
  have hbuf := hr.buf
  unfold strings.Lexer.lex_quoted
  rw [bytes_eq, bind_ok]
  step with Literal.new_spec (src := text self) (buf0 := sink.buf.val) body hle as ⟨lit, hl⟩
  cases quote with
  | Standard =>
    simp only [strings.Escapes.new, bind_ok]
    obtain ⟨st1, hrun, hbody⟩ := run_opens h0 hst hl rfl
      (esc := { start, warn_on_first_escape := false, saw_non_ascii := false }) rfl rfl rfl
    step with quoted_body_spec (strBytes self.src) self.cfg body hlen hr hbody
      as ⟨r, lit1, esc1, sink1, back1, hback, h2⟩
    exact finish_sconst (.inl rfl) hlen hr hrun h2 hback
  | Extended b =>
    obtain ⟨esc, he, he1, he2, he3⟩ : ∃ esc, strings.Escapes.new start (.Extended b) = ok esc ∧
        esc.start = start ∧ esc.warn_on_first_escape = warns (.Extended b) ∧
        esc.saw_non_ascii = false := by
      cases b <;> exact ⟨_, rfl, rfl, rfl, rfl⟩
    rw [he, bind_ok]
    dsimp only
    obtain ⟨st1, hrun, hbody⟩ := run_opens h0 hst hl rfl he1 he2 he3
    step with quoted_body_spec (strBytes self.src) self.cfg body hlen hr hbody
      as ⟨r, lit1, esc1, sink1, back1, hback, h2⟩
    exact finish_sconst (.inr rfl) hlen hr hrun h2 hback
  | Unicode =>
    simp only [strings.Escapes.new, bind_ok]
    obtain ⟨st1, hrun, hbody⟩ := run_opens h0 hst hl rfl
      (esc := { start, warn_on_first_escape := false, saw_non_ascii := false }) rfl rfl rfl
    step with quoted_body_spec (strBytes self.src) self.cfg body hlen hr hbody
      as ⟨r, lit1, esc1, sink1, back1, hback, h2⟩
    exact finish_spec (q := .Unicode) (by simp [extended]) codes.2.1 hlen hr hrun h2 hback
  | Bit =>
    simp only [strings.Escapes.new, bind_ok]
    have h9 : ([] : List U8).length = 0 := rfl
    step with Literal.add_byte_spec 98#u8 hl (by omega) as ⟨r0, lit0, v, h1⟩
    unfold Added at h1
    rw [ite_eq_left (by decide)] at h1
    obtain ⟨rfl, hl1⟩ := h1
    obtain ⟨st1, hrun, hbody⟩ := run_opens (sink1 := { sink with buf := v }) h0 hst hl1 rfl
      (esc := { start, warn_on_first_escape := false, saw_non_ascii := false }) rfl rfl rfl
    rw [branch_Ok, bind_ok]
    dsimp only
    step with quoted_body_spec (strBytes self.src) self.cfg body hlen hr hbody
      as ⟨r, lit1, esc1, sink1, back1, hback, h2⟩
    exact finish_spec (q := .Bit) (by simp [extended]) codes.2.2.1 hlen hr hrun h2 hback
  | Hex =>
    simp only [strings.Escapes.new, bind_ok]
    have h9 : ([] : List U8).length = 0 := rfl
    step with Literal.add_byte_spec 120#u8 hl (by omega) as ⟨r0, lit0, v, h1⟩
    unfold Added at h1
    rw [ite_eq_left (by decide)] at h1
    obtain ⟨rfl, hl1⟩ := h1
    obtain ⟨st1, hrun, hbody⟩ := run_opens (sink1 := { sink with buf := v }) h0 hst hl1 rfl
      (esc := { start, warn_on_first_escape := false, saw_non_ascii := false }) rfl rfl rfl
    rw [branch_Ok, bind_ok]
    dsimp only
    step with quoted_body_spec (strBytes self.src) self.cfg body hlen hr hbody
      as ⟨r, lit1, esc1, sink1, back1, hback, h2⟩
    exact finish_spec (q := .Hex) (by simp [extended]) codes.2.2.2 hlen hr hrun h2 hback

theorem L565_eq : site.table.scan_l.L565 = ok 99#u16 := by unfold site.table.scan_l.L565; rfl

theorem code0A000_eq : diag.errcodes.ERRCODE_FEATURE_NOT_SUPPORTED =
    ERRCODE_FEATURE_NOT_SUPPORTED := by
  unfold diag.errcodes.ERRCODE_FEATURE_NOT_SUPPORTED; rfl

/-- The error of `U&'...'` when `standard_conforming_strings` is off. -/
def unicodeOff (at_ : Nat) : diag.PgError :=
  ⟨ERRCODE_FEATURE_NOT_SUPPORTED,
    Str.toText (toStr "unsafe use of string constant with Unicode escapes"),
    some (Str.toText (toStr "String constants with Unicode escapes cannot be used when \"standard_conforming_strings\" is off.")),
    none, some (u32 at_), siteAt 565⟩

end Quoted

/-- `Lexer::lex_quoted` -/
theorem lex_quoted_spec (self : lexer.Lexer) (start body : Usize) (quote : strings.Quote)
    (sink : token.Sink) (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : Opens self.cfg (text self) start.val quote body.val) :
    strings.Lexer.lex_quoted self start body quote sink
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  refine WP.spec_mono (Quoted.spec_forall
    (⟨{ pos := start.val }, rfl, rfl, rfl⟩ : { st : St // Idle st start.val }) fun st =>
      Quoted.lex_quoted_each self start body quote sink hi hr h0 st.1 st.2) ?_
  rintro ⟨r, self', sink', back⟩ h
  exact ⟨Quoted.lexes_of_each fun st hst => (h ⟨st, hst⟩).1,
    (h ⟨{ pos := start.val }, rfl, rfl, rfl⟩).2⟩

/-- `Lexer::lex_unicode_string` -/
theorem lex_unicode_string_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : byteAt (text self) start.val ∈ [117#u8, 85#u8])
    (h1 : byteAt (text self) (start.val + 1) = 38#u8)
    (h2 : byteAt (text self) (start.val + 2) = 39#u8) :
    strings.Lexer.lex_unicode_string self start sink
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  have h3 := lt_of_byteAt_ne (show byteAt (text self) (start.val + 2) ≠ 0#u8 by rw [h2]; decide)
  have h4 := hi.len
  unfold strings.Lexer.lex_unicode_string config.LexConfig.standard_strings
  cases hc : self.cfg.standard_conforming_strings with
  | true =>
    simp only [ite_true, bind_ok]
    step as ⟨i, hv⟩
    exact lex_quoted_spec self start i .Unicode sink hi hr (by rw [hv]; exact .unicode h0 h1 h2 hc)
  | false =>
    simp only [Bool.false_eq_true, ite_false, bind_ok, lift_eq, Quoted.L565_eq, diag.error_at,
      Quoted.into_string, Quoted.code0A000_eq, Quoted.cast_eq_u32]
    rw [WP.spec_ok]
    refine ⟨⟨⟨.Err (Quoted.unicodeOff start.val), []⟩, ?_, ⟨rfl, rfl, ?_, List.prefix_refl _, rfl⟩⟩,
      rfl⟩
    · rintro st ⟨g1, g2, g3⟩
      rw [run_stop ((turn_initial g1 (by rw [g2]; exact Quoted.choice_xusstart h0 h1 h2) (by decide)
        (p := .xusstart) rfl).trans (by simp only [initialAction, hc]; rfl)), g2, g3]
      rfl
    · rw [List.append_nil]

end ScanL
