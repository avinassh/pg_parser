/-
The body of a quoted string: `strings::quoted_body` reads what flex reads in
`<xq>`, `<xe>`, `<xus>`, `<xb>` and `<xh>`, and in `<xqs>` after each quote.
-/
import PgLexer.Proofs.StringsEscape
import PgLexer.Proofs.Continue
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL.Quoted

variable {sink0 sink sink' : token.Sink} {start pos : Nat} {q : strings.Quote}
  {lit lit' : lexer.Literal} {esc esc' : strings.Escapes} {st : St} {c : Ctx}

/-! ### Plain text -/

/-- The loop of `strings::inside_end`, which stops at a quote and at `stop`. -/
theorem inside_end_loop_spec (s : Slice U8) (pos : Usize) (ext : Bool) {stop : U8}
    (hs : stop = if ext then 92#u8 else 39#u8) (h : pos.val ≤ s.val.length) :
    strings.inside_end_loop pos s stop
      ⦃ e => e.val = pos.val + span (plain ext) (s.val.drop pos.val) ⦄ := by
  unfold strings.inside_end_loop
  rw [get_eq, bind_ok]
  by_cases hlt : pos.val < s.val.length
  · rw [getElem?_eq_byteAt hlt]
    simp only
    have hd := span_drop (p := plain ext) hlt
    split
    · next hq =>
      rw [WP.spec_ok, hd, ite_eq_right (by rw [hq]; cases ext <;> decide)]; rfl
    · next hq =>
      split
      · next hb =>
        rw [WP.spec_ok, hd, ite_eq_right (by rw [hb, hs]; cases ext <;> decide)]; rfl
      · next hb =>
        have hp : plain ext (byteAt s.val pos.val) = true := by
          cases ext <;> simp_all [plain]
        step as ⟨pos1, hp1⟩
        have hp1 : pos1.val = pos.val + 1 := hp1
        refine WP.spec_mono (inside_end_loop_spec s pos1 ext hs (by omega)) fun e he => ?_
        rw [hd, ite_eq_left hp, he, hp1]; omega
  · rw [List.getElem?_eq_none_iff.2 (by omega)]
    simp only
    rw [WP.spec_ok, span_drop_of_le (by omega)]; rfl
termination_by s.val.length - pos.val
decreasing_by scalar_decr_tac

/-- `strings::inside_end` -/
theorem inside_end_spec (s : Slice U8) (pos : Usize) (ext : Bool)
    (h : pos.val ≤ s.val.length) :
    strings.inside_end s pos ext
      ⦃ e => e.val = pos.val + span (plain ext) (s.val.drop pos.val) ⦄ := by
  unfold strings.inside_end
  cases ext with
  | true => rw [ite_eq_left rfl, bind_ok]; exact inside_end_loop_spec s pos true rfl h
  | false => rw [ite_eq_right (by decide), bind_ok]; exact inside_end_loop_spec s pos false rfl h

/-- The pattern of plain text in each kind of string, and that of a quote. -/
def insidePat : strings.Quote → Pat
  | .Standard | .Unicode => .xqinside
  | .Extended _ => .xeinside
  | .Bit => .xbinside
  | .Hex => .xhinside

theorem after_addlit {w : St} {text : List U8} :
    after c (addlit w text .go) = if w.literal.length + text.length ≤ maxLiteral then
      run c { w with literal := w.literal ++ text }
    else some ⟨.Err Diag.literalTooLong, w.notices⟩ := by
  unfold addlit; split <;> rfl

/-- `{xqinside}`, `{xeinside}`, `{xbinside}` and `{xhinside}` -/
theorem run_inside (h : Body c.src sink0 start q pos lit esc sink st) (hlt : pos < c.src.length)
    (hb : plain (extended q) (byteAt c.src pos) = true) {e : Nat}
    (he : e = pos + 1 + span (plain (extended q)) (c.src.drop (pos + 1))) :
    run c st = if st.literal.length + (slice c.src pos e).length ≤ maxLiteral then
        run c { st with pos := e, literal := st.literal ++ slice c.src pos e }
      else some ⟨.Err Diag.literalTooLong, st.notices⟩ := by
  have h1 := h.here
  subst h1
  obtain ⟨h1, h2, -⟩ := turn (c := c) (st := st) (p := insidePat q)
    (by rw [h.cond]; exact choice_inside q hlt hb) (by omega)
    (by rw [h.cond]; cases q <;> rfl)
  rw [take_drop_eq, show st.pos + (1 + span (plain (extended q)) (c.src.drop (st.pos + 1))) = e by
    omega] at h1 h2
  have h3 : action c st (insidePat q) (slice c.src st.pos e) =
      some (addlit { st with pos := e } (slice c.src st.pos e) .go) := by
    rw [action, h.cond, h2, show st.pos + (1 + span (plain (extended q))
      (c.src.drop (st.pos + 1))) = e by omega]
    cases q <;> rfl
  rw [run_step (h1.trans h3), after_addlit]

/-! ### Quotes -/

/-- `{xqdouble}` -/
theorem run_double (h : Body c.src sink0 start q pos lit esc sink st) (hd : doubling q = true)
    (h0 : byteAt c.src pos = 39#u8) (h1 : byteAt c.src (pos + 1) = 39#u8) :
    run c st = if st.literal.length + 1 ≤ maxLiteral then
        run c { st with pos := pos + 2, literal := st.literal ++ [39#u8] }
      else some ⟨.Err Diag.literalTooLong, st.notices⟩ := by
  have h2 := h.here
  subst h2
  obtain ⟨h1, h2, -⟩ := turn (c := c) (st := st) (p := .xqdouble)
    (by rw [h.cond]; exact choice_double q hd h0 h1) (by omega)
    (by rw [h.cond]; cases q <;> first | rfl | cases hd)
  have h3 : action c st .xqdouble ((c.src.drop st.pos).take 2) =
      some (addlitchar { st with pos := st.pos + 2 } 39#u8 .go) := by
    rw [action, h.cond, h2]
    cases q <;> first | rfl | cases hd
  rw [run_step (h1.trans h3), addlitchar, after_addlit]; rfl

/-- `{quote}`, which goes to `<xqs>` -/
theorem run_quote (h : Body c.src sink0 start q pos lit esc sink st)
    (h0 : byteAt c.src pos = 39#u8)
    (h1 : doubling q = true → byteAt c.src (pos + 1) ≠ 39#u8) :
    run c st = run c { st with
      pos := pos + 1, state_before_str_stop := cond q, start := .xqs } := by
  have h2 := h.here
  subst h2
  obtain ⟨h1, h2, -⟩ := turn (c := c) (st := st) (p := .quote)
    (by rw [h.cond]; exact choice_quote q h0 h1) (by omega)
    (by rw [h.cond]; cases q <;> rfl)
  have h3 : action c st .quote ((c.src.drop st.pos).take 1) =
      some (quoteAction { st with pos := st.pos + 1 }) := by
    rw [action, h.cond, h2]
    cases q <;> rfl
  rw [run_step (h1.trans h3), quoteAction, after, ← h.cond]

/-- `<xqs>{quotecontinue}` -/
theorem run_continue {w : St} (hs : w.start = .xqs) {e : Nat}
    (h : choice .xqs c.src w.pos = some (0, e - w.pos)) (he : w.pos < e) :
    run c w = run c { w with pos := e, start := w.state_before_str_stop } := by
  obtain ⟨h1, h2, -⟩ := turn (c := c) (st := w) (p := .quotecontinue)
    (by rw [hs]; exact h) (by omega) (by rw [hs]; rfl)
  rw [run_go (h1.trans (by rw [action, hs]; rfl)), h2, show w.pos + (e - w.pos) = e by omega]

/-- What is left of a run when the string ends in `w`. -/
def endsIn (c : Ctx) (w : St) : Option Outcome := (endOfString w).bind (after c)

theorem run_endOfString {w : St} {o : Option Step} (h : step c w = o)
    (h1 : ∃ a, o = some a) : run c w = o.bind (after c) := by
  obtain ⟨a, rfl⟩ := h1
  exact run_step h

/-- `<xqs>{quotecontinuefail}`, `<xqs>{other}` and `<xqs><<EOF>>` -/
theorem run_ends {w : St} (hs : w.start = .xqs) (hb : w.state_before_str_stop = cond q)
    (h : c.src.length ≤ w.pos ∨ NotContinued (choice .xqs c.src w.pos)) :
    run c w = endsIn c { w with start := .initial } := by
  have hsome : ∃ a, endOfString { w with start := .initial } = some a := by
    unfold endOfString
    simp only [hb]
    cases q <;> exact ⟨_, rfl⟩
  refine run_endOfString ?_ hsome
  rcases h with h | ⟨k, n, h, hk, hn⟩
  · rw [step_eof h, eofAction, hs]
  · rcases hk with rfl | rfl
    · obtain ⟨h1, h2, -⟩ := turn (c := c) (st := w) (p := .quotecontinuefail)
        (by rw [hs]; exact h) hn (by rw [hs]; rfl)
      rw [h1, action, hs]; rfl
    · obtain ⟨h1, h2, -⟩ := turn (c := c) (st := w) (p := .other)
        (by rw [hs]; exact h) hn (by rw [hs]; rfl)
      rw [h1, action, hs]; rfl

/-! ### The end of the input -/

theorem L742_eq : site.table.scan_l.L742 = ok 106#u16 := by unfold site.table.scan_l.L742; rfl
theorem L517_eq : site.table.scan_l.L517 = ok 98#u16 := by unfold site.table.scan_l.L517; rfl
theorem L503_eq : site.table.scan_l.L503 = ok 97#u16 := by unfold site.table.scan_l.L503; rfl

/-- The error of a string of the kind `q` that the input ends in. -/
def unterminated (src : List U8) (start : Nat) : strings.Quote → diag.PgError
  | .Bit => Diag.yyerror 97#u16 src (toStr "unterminated bit string literal") start src.length
  | .Hex => Diag.yyerror 98#u16 src (toStr "unterminated hexadecimal string literal") start
      src.length
  | .Standard | .Extended _ | .Unicode =>
    Diag.yyerror 106#u16 src (toStr "unterminated quoted string") start src.length

/-- `strings::unterminated` -/
theorem unterminated_eq (s : Slice U8) (q : strings.Quote) (at_ : Usize)
    (h1 : at_.val < 2 ^ 32) (h2 : s.val.length < 2 ^ 32) :
    strings.unterminated s q at_ = ok (unterminated s.val at_.val q) := by
  have h3 : ∀ (site : site.Site) (m : Str),
      strings.unterminated.closure.Insts.CoreOpsFunctionFnPairSiteShared1StrBoxPgError.call
        (s, at_) (site, m) = ok (Diag.yyerror site s.val m at_.val s.val.length) := by
    intro site m
    unfold strings.unterminated.closure.Insts.CoreOpsFunctionFnPairSiteShared1StrBoxPgError.call
    simp only
    exact yyerror_eq s site m at_ (Slice.len s) h1 h2
  unfold strings.unterminated
  cases q
  · simp only [L742_eq, bind_ok, h3]; rfl
  · simp only [L742_eq, bind_ok, h3]; rfl
  · simp only [L742_eq, bind_ok, h3]; rfl
  · simp only [L503_eq, bind_ok, h3]; rfl
  · simp only [L517_eq, bind_ok, h3]; rfl

/-- `<<EOF>>` in a string -/
theorem run_unterminated (h : Body c.src sink0 start q pos lit esc sink st)
    (hle : c.src.length ≤ pos) :
    run c st = some ⟨.Err (unterminated c.src start q), st.notices⟩ := by
  have h1 : st.pos = c.src.length := Nat.le_antisymm (h.here ▸ h.le) (h.here ▸ hle)
  have h2 := h.yylloc
  have h3 := h.cond
  clear h
  subst h2
  cases q <;>
  · refine (run_eof (Nat.le_of_eq h1.symm) (by rw [eofAction, h3]; rfl)).trans ?_
    rw [unterminated, ← h1]; rfl

/-! ### The loop -/

/-- The port has read to the end of the string: to the quote that ends it, or
to an error, as flex has. -/
def Ends (c : Ctx) (sink0 : token.Sink) (start : Nat) (q : strings.Quote) (out : Option Outcome)
    (r : core.result.Result Usize diag.PgError) (lit' : lexer.Literal) (esc' : strings.Escapes)
    (sink' : token.Sink) : Prop :=
  match r with
  | .Ok e => ∃ st', out = endsIn c { st' with
        pos := e.val, state_before_str_stop := cond q, start := .initial } ∧
      Body c.src sink0 start q e.val lit' esc' sink' st'
  | .Err e => ∃ ns, out = some ⟨.Err e, ns⟩ ∧ sink'.notices.val = sink0.notices.val ++ ns ∧
      sink0.buf.val <+: sink'.buf.val

/-- `strings::quoted_body` -/
theorem quoted_body_loop_spec {lit : lexer.Literal} {esc : strings.Escapes} {sink : token.Sink}
    {st : St} (s : Slice U8) (cfg : config.LexConfig) (pos : Usize)
    (back : token.Sink → alloc.vec.Vec U8 × alloc.vec.Vec diag.Notice)
    (hs : s.val.length ≤ 2 ^ 30) (hr : Room s.val start sink0)
    (h : Body s.val sink0 start q pos.val lit esc sink st) :
    strings.quoted_body_loop pos back s cfg q lit esc sink (extended q) (doubling q)
      ⦃ (r, lit', esc', sink', back') => back' = back ∧
        Ends ⟨cfg, s.val⟩ sink0 start q (run ⟨cfg, s.val⟩ st) r lit' esc' sink' ⦄ := by
  have h' : Body (⟨cfg, s.val⟩ : Ctx).src sink0 start q pos.val lit esc sink st := h
  obtain ⟨r1, r2⟩ := h.room hr
  have hlits := h.lits
  have hle := h.le
  unfold strings.quoted_body_loop
  rw [get_eq, bind_ok]
  by_cases hlt : pos.val < s.val.length
  · rw [getElem?_eq_byteAt hlt]
    simp only
    have htext : plain (extended q) (byteAt s.val pos.val) = true →
        (Std.bind (pos + 1#usize) fun i =>
          Std.bind (strings.inside_end s i (extended q)) fun e =>
          Std.bind (lexer.Literal.add_src lit s pos e sink.buf) (uncurry fun r => uncurry fun lit1 v =>
          Std.bind (core.result.Result.Insts.CoreOpsTry.branch r) fun cf =>
          match cf with
          | core.ops.control_flow.ControlFlow.Continue _ =>
            strings.quoted_body_loop e back s cfg q lit1 esc { sink with buf := v } (extended q)
              (doubling q)
          | core.ops.control_flow.ControlFlow.Break residual =>
            Std.bind (core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
              Usize (core.convert.FromSame diag.PgError) residual) fun r1 =>
            ok (r1, lit1, esc, { sink with buf := v }, back)))
          ⦃ (r, lit', esc', sink', back') => back' = back ∧
            Ends ⟨cfg, s.val⟩ sink0 start q (run ⟨cfg, s.val⟩ st) r lit' esc' sink' ⦄ := by
      intro hb
      step as ⟨i, hi⟩
      have hi : i.val = pos.val + 1 := hi
      step with inside_end_spec s i (extended q) (by omega) as ⟨e, he⟩
      rw [hi] at he
      have hle2 := add_span_le (l := s.val) (i := pos.val + 1) (p := plain (extended q)) (by omega)
      have hrun := run_inside h' hlt hb he
      have hl := slice_length (l := s.val) (i := pos.val) (e := e.val) (by omega)
      step with Literal.add_src_spec pos e h.literal (by omega) (by omega) (by omega)
        as ⟨r, lit1, v, h2⟩
      have h2 := (h.advance (pos' := e.val) (st' := { st with pos := e.val })
        (by omega) (by omega) rfl rfl rfl rfl rfl rfl rfl).added
        (by simp only; rw [hl]; omega) h2
      split at h2
      · next hmax =>
        obtain ⟨rfl, h3⟩ := h2
        rw [ite_eq_left (show st.literal.length + _ ≤ _ from hmax)] at hrun
        rw [branch_Ok, bind_ok]
        dsimp only
        rw [hrun]
        exact quoted_body_loop_spec s cfg e back hs hr h3
      · next hmax =>
        obtain ⟨rfl, h3⟩ := h2
        rw [ite_eq_right (show ¬ st.literal.length + _ ≤ _ from hmax)] at hrun
        rw [branch_Err, bind_ok]
        simp only [from_residual_Err, bind_ok, WP.spec_ok]
        exact ⟨rfl, _, hrun, h.notices, h3⟩
    split
    · next h0 =>
      -- A quote.
      have hquote : (doubling q = true → byteAt s.val (pos.val + 1) ≠ 39#u8) →
          ∀ i : Usize, i.val = pos.val + 1 →
          (Std.bind (strings.quote_continue s i) fun o1 =>
            match o1 with
            | none => ok (core.result.Result.Ok (E := diag.PgError) i, lit, esc, sink, back)
            | some resume => strings.quoted_body_loop resume back s cfg q lit esc sink (extended q)
                (doubling q))
            ⦃ (r, lit', esc', sink', back') => back' = back ∧
              Ends ⟨cfg, s.val⟩ sink0 start q (run ⟨cfg, s.val⟩ st) r lit' esc' sink' ⦄ := by
        intro h1 i hi
        have hrun := run_quote h' h0 h1
        step with quote_continue_spec s hs i (by omega) as ⟨o, ho⟩
        cases o with
        | none =>
          simp only at ho ⊢
          rw [WP.spec_ok]
          have h2 := h.advance (pos' := i.val) (st' := { st with pos := i.val })
            (by omega) (by omega) rfl rfl rfl rfl rfl rfl rfl
          refine ⟨rfl, _, ?_, h2⟩
          rw [hrun, run_ends rfl rfl (by simp only [← hi]; exact ho), hi]
        | some resume =>
          simp only at ho ⊢
          obtain ⟨g1, g2, g3⟩ := ho
          rw [hrun, run_continue rfl (by simp only [← hi]; exact g3) (by simp only; omega)]
          exact quoted_body_loop_spec s cfg resume back hs hr
            (h.advance (by omega) g2 rfl h.cond.symm rfl rfl rfl rfl rfl)
      split
      · next hd =>
        step as ⟨i, hi⟩
        have hi : i.val = pos.val + 1 := hi
        rw [byte_at_eq, bind_ok, hi]
        split
        · next h1 =>
          -- Two quotes.
          have hlt1 := lt_of_byteAt_ne (show byteAt s.val (pos.val + 1) ≠ 0#u8 by rw [h1]; decide)
          have hrun := run_double h' hd h0 h1
          step with Literal.add_byte_spec 39#u8 h.literal (by omega) as ⟨r, lit1, v, h2⟩
          have h2 := (h.advance (pos' := pos.val + 2) (st' := { st with pos := pos.val + 2 })
            (by omega) (by omega) rfl rfl rfl rfl rfl rfl rfl).added (text := [39#u8])
            (by simp only [List.length_singleton]; omega) h2
          split at h2
          · next hmax =>
            obtain ⟨rfl, h3⟩ := h2
            rw [ite_eq_left (show st.literal.length + 1 ≤ _ from hmax)] at hrun
            rw [branch_Ok, bind_ok]
            dsimp only
            step as ⟨pos1, hp1⟩
            have hp1 : pos1.val = pos.val + 2 := hp1
            rw [← hp1] at h3
            rw [hrun, ← hp1]
            exact quoted_body_loop_spec s cfg pos1 back hs hr h3
          · next hmax =>
            obtain ⟨rfl, h3⟩ := h2
            rw [ite_eq_right (show ¬ st.literal.length + 1 ≤ _ from hmax)] at hrun
            rw [branch_Err, bind_ok]
            simp only [from_residual_Err, bind_ok, WP.spec_ok]
            exact ⟨rfl, _, hrun, h.notices, h3⟩
        · next h1 =>
          exact hquote (fun _ => h1) i hi
      · next hd =>
        step as ⟨i, hi⟩
        exact hquote (fun g => (hd g).elim) i hi
    · next h0 =>
      split
      · next hq =>
        split
        · next hb =>
          -- An escape.
          step with lex_escape_spec s cfg pos hs hr h hq hb
            as ⟨r, lit1, esc1, sink1, back1, hb1, h2⟩
          subst hb1
          cases r with
          | Ok p =>
            obtain ⟨h3, st1, h4, h5⟩ := h2
            rw [branch_Ok, bind_ok]
            dsimp only
            rw [h4]
            exact quoted_body_loop_spec s cfg p back hs hr h5
          | Err e =>
            rw [branch_Err, bind_ok]
            simp only [from_residual_Err, bind_ok, WP.spec_ok]
            exact ⟨rfl, h2⟩
        · next hb => exact htext (by simp [plain, h0, hb])
      · next hq => exact htext (by simp [plain, h0, hq])
  · rw [List.getElem?_eq_none_iff.2 (by omega)]
    simp only
    rw [unterminated_eq s q esc.start (by rw [h.begins]; omega) (by omega), bind_ok, WP.spec_ok]
    refine ⟨rfl, _, ?_, h.notices, h.literal.prefix⟩
    rw [run_unterminated h' (by simp only; omega), h.begins]
termination_by s.val.length - pos.val
decreasing_by all_goals scalar_decr_tac

end ScanL.Quoted
