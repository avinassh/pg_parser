/-
The escapes of `E'...'` strings: `strings::xeunicode` and `strings::lex_escape`
are scan.l's rules of `<xe>` and `<xeu>`.
-/
import PgLexer.Proofs.StringsBody
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL.Quoted

variable {sink0 sink sink' : token.Sink} {start pos : Nat} {q : strings.Quote}
  {lit lit' : lexer.Literal} {esc esc' : strings.Escapes} {st : St} {c : Ctx}

theorem L663_eq : site.table.scan_l.L663 = ok 101#u16 := by unfold site.table.scan_l.L663; rfl
theorem L679_eq : site.table.scan_l.L679 = ok 102#u16 := by unfold site.table.scan_l.L679; rfl
theorem L695_eq : site.table.scan_l.L695 = ok 103#u16 := by unfold site.table.scan_l.L695; rfl
theorem L700_eq : site.table.scan_l.L700 = ok 104#u16 := by unfold site.table.scan_l.L700; rfl
theorem L712_eq : site.table.scan_l.L712 = ok 105#u16 := by unfold site.table.scan_l.L712; rfl
theorem L1385_eq : site.table.scan_l.L1385 = ok 124#u16 := by unfold site.table.scan_l.L1385; rfl

theorem code22025_eq : diag.errcodes.ERRCODE_INVALID_ESCAPE_SEQUENCE =
    ERRCODE_INVALID_ESCAPE_SEQUENCE := by
  unfold diag.errcodes.ERRCODE_INVALID_ESCAPE_SEQUENCE; rfl

/-- The error of `{xeunicodefail}` at `pos`. -/
def unicodeFail (pos : Nat) : diag.PgError :=
  ⟨ERRCODE_INVALID_ESCAPE_SEQUENCE, Str.toText (toStr "invalid Unicode escape"), none,
    some (Str.toText (toStr "Unicode escapes must be \\uXXXX or \\UXXXXXXXX.")),
    some (u32 pos), siteAt 700⟩

/-- `strings::xeunicodefail` -/
theorem xeunicodefail_eq (pos : Usize) :
    strings.xeunicodefail pos = ok (unicodeFail pos.val) := by
  unfold strings.xeunicodefail
  simp only [lift_eq, bind_ok, L700_eq, diag.error_at, into_string, code22025_eq, cast_eq_u32]
  rfl

theorem xeunicodefailAction_eq (st : St) (start : Nat) :
    xeunicodefailAction st start = (st.set_yylloc start).raise (unicodeFail start) := rfl

/-! ### The second half of a surrogate pair -/

theorem xeu_dot : enters .xeu [] (fun b => b != 92#u8 && b != 10#u8) [Start.xeu.after [39]] = true := by
  decide +kernel
theorem xeu_dot_end : dies .xeu [39] (fun _ => true) = true ∧
    (Start.xeu.after [39]).accept = some 1 := by decide +kernel
theorem xeu_newline : dies .xeu [10] (fun _ => true) = true ∧
    (Start.xeu.after [10]).accept = some 2 := by decide +kernel
theorem xeu_backslash : dies .xeu [92] (fun b => b != 117#u8 && b != 85#u8) = true ∧
    (Start.xeu.after [92]).accept = some 1 := by decide +kernel

/-- What is not an escape: `<xeu>.` or `<xeu>\\n`, one byte. -/
theorem choice_xeu {src : List U8} {i : Nat} (hlt : i < src.length)
    (h : byteAt src i = 92#u8 → byteAt src (i + 1) ≠ 117#u8 ∧ byteAt src (i + 1) ≠ 85#u8) :
    choice .xeu src i = some (1, 1) ∨ choice .xeu src i = some (2, 1) := by
  by_cases h1 : byteAt src i = 92#u8
  · left
    obtain ⟨h2, h3⟩ := h h1
    rw [choice, scan_byte h1 (by decide)]
    rw [show ([] ++ [(92#u8).val] : List Nat) = [92] from rfl,
      scan_dies xeu_backslash.1 (fun _ => by simp [h2, h3]), xeu_backslash.2]
    rfl
  · by_cases h4 : byteAt src i = 10#u8
    · right
      rw [choice, scan_byte h4 (by decide)]
      rw [show ([] ++ [(10#u8).val] : List Nat) = [10] from rfl,
        scan_dies xeu_newline.1 (fun _ => rfl), xeu_newline.2]
      rfl
    · left
      rw [choice, scan_byte_in hlt, after_next,
        List.mem_singleton.1 (mem_of_enters xeu_dot (by simp [h1, h4])),
        scan_dies xeu_dot_end.1 (fun _ => rfl), xeu_dot_end.2]
      rfl

/-- `<xeu>. | <xeu>\\n | <xeu><<EOF>>` -/
theorem run_xeu_other (hs : st.start = .xeu) (hle : st.pos ≤ c.src.length)
    (h : byteAt c.src st.pos = 92#u8 →
      byteAt c.src (st.pos + 1) ≠ 117#u8 ∧ byteAt c.src (st.pos + 1) ≠ 85#u8) :
    run c st = some ⟨.Err (Diag.yyerror 103#u16 c.src (toStr "invalid Unicode surrogate pair")
      st.pos (if st.pos < c.src.length then st.pos + 1 else st.pos)), st.notices⟩ := by
  by_cases hlt : st.pos < c.src.length
  · rw [ite_eq_left hlt]
    rcases choice_xeu hlt h with h1 | h1
    · exact run_stop (turn_xeu hs h1 (by decide) (p := .dot) rfl)
    · exact run_stop (turn_xeu hs h1 (by decide) (p := .newlineChar) rfl)
  · rw [ite_eq_right hlt, run_eof (by omega) (a := yyerror c { st with yylloc := st.pos } 695
      (toStr "invalid Unicode surrogate pair")) (by unfold eofAction; rw [hs])]
    rfl

/-- `<xeu>{xeunicodefail}` -/
theorem run_xeu_fail {u : U8} {n : Nat} (hs : st.start = .xeu) (hu : Letter u n)
    (h0 : byteAt c.src st.pos = 92#u8) (h1 : byteAt c.src (st.pos + 1) = u)
    (hr : HexShort c.src (st.pos + 2) n) :
    run c st = some ⟨.Err (unicodeFail st.pos), st.notices⟩ := by
  obtain ⟨m, h2, h3⟩ := choice_unicodefail (.inr rfl) hu h0 h1 hr
  exact run_stop (turn_xeu hs h2 h3 (p := .xeunicodefail) rfl)

/-- `<xeu>{xeunicode}` -/
theorem step_xeu {u : U8} {n : Nat} (hs : st.start = .xeu) (hu : Letter u n)
    (h0 : byteAt c.src st.pos = 92#u8) (h1 : byteAt c.src (st.pos + 1) = u)
    (hr : HexRun c.src (st.pos + 2) n) :
    step c st = xeuAction c { st with pos := st.pos + (2 + n) } st.pos
      (slice c.src st.pos (st.pos + (2 + n))) .xeunicode :=
  turn_xeu hs (choice_unicode (.inr rfl) hu h0 h1 hr) (by omega) rfl

/-- `<xe>{xeunicode}` -/
theorem step_xe_unicode {u : U8} {n : Nat} (hs : st.start = .xe) (hu : Letter u n)
    (h0 : byteAt c.src st.pos = 92#u8) (h1 : byteAt c.src (st.pos + 1) = u)
    (hr : HexRun c.src (st.pos + 2) n) :
    step c st = xeAction c { st with pos := st.pos + (2 + n) } st.pos
      (slice c.src st.pos (st.pos + (2 + n))) .xeunicode :=
  turn_xe hs (choice_unicode (.inl rfl) hu h0 h1 hr) (by omega) rfl

/-- Adding a character to the literal. -/
theorem Body.added {src text : List U8} {r : core.result.Result Unit diag.PgError}
    {v : alloc.vec.Vec U8}
    (h : Body src sink0 start q pos lit esc sink st)
    (h1 : st.literal.length + text.length + start ≤ pos)
    (h2 : Added src sink0.buf.val st.literal text r lit' v.val) :
    if st.literal.length + text.length ≤ maxLiteral then
      r = .Ok () ∧ Body src sink0 start q pos lit' esc { sink with buf := v }
        { st with literal := st.literal ++ text }
    else r = .Err Diag.literalTooLong ∧ sink0.buf.val <+: v.val := by
  unfold Added at h2
  split at h2
  · next hle =>
    obtain ⟨h3, h4⟩ := h2
    rw [ite_eq_left hle]
    exact ⟨h3, h.cond, h.here, h.yylloc, h.begins, h4, h.notices, h.warn, h.saw,
      by simp only [List.length_append]; omega, h.count, h.le⟩
  · next hle =>
    rw [ite_eq_right hle]
    exact ⟨h2.1, h2.2.prefix⟩

theorem utf8_length (n : Nat) : (unicode_to_utf8 n).length ≤ 4 := by
  unfold unicode_to_utf8; repeat' split
  all_goals simp

theorem cond_xe (hq : extended q = true) : cond q = .xe := by cases q <;> first | rfl | cases hq

/-- What flex does with an escape `\\uXXXX` or `\\UXXXXXXXX` that ends at `e`. -/
theorem run_xe_unicode {u : U8} {n e : Nat} (h : Body c.src sink0 start q pos lit esc sink st)
    (hq : extended q = true) (hu : Letter u n) (h0 : byteAt c.src pos = 92#u8)
    (h1 : byteAt c.src (pos + 1) = u) (hx : HexRun c.src (pos + 2) n) (he : e = pos + 2 + n)
    {v : Nat} (hv : v = strtoul 16 (slice c.src (pos + 2) e)) {w : St}
    (hw : w = check_escape_warning c { st with pos := e }) :
    run c st = after c
      (if is_utf16_surrogate_first v then
        .go { w with utf16_first_part := v, start := .xeu }
      else if is_utf16_surrogate_second v then
        yyerror c (w.set_yylloc pos) 663 (toStr "invalid Unicode surrogate pair")
      else addunicode c (w.set_yylloc pos) v fun st => .go { st with yylloc := w.yylloc }) := by
  have h2 := h.here
  subst h2
  have h3 := step_xe_unicode (c := c) (st := st) (h.cond.trans (cond_xe hq)) hu h0 h1 hx
  rw [show st.pos + (2 + n) = e by omega] at h3
  rw [run_step h3]
  simp only [slice_drop, ← hv, ← hw]
  rfl

theorem surrogates_disjoint {v : Nat} (h : is_utf16_surrogate_second v = true) :
    is_utf16_surrogate_first v = false := by
  simp only [is_utf16_surrogate_first, is_utf16_surrogate_second, decide_eq_true_eq,
    decide_eq_false_iff_not] at *
  omega

/-- A surrogate pair is a code point past the first 2^16. -/
theorem pair_range {a b : Nat} : 0 < surrogate_pair_to_codepoint a b ∧
    surrogate_pair_to_codepoint a b ≤ 0x10FFFF := by
  unfold surrogate_pair_to_codepoint; omega

byte_match is_u_eq : strings.xeunicode.match_3 2 = (fun b => b == 117#u8 || b == 85#u8)

/-- What flex does with the second half of a pair, at `st.pos..e`. -/
theorem run_xeu_unicode {u : U8} {n e : Nat} (hs : st.start = .xeu) (hu : Letter u n)
    (h0 : byteAt c.src st.pos = 92#u8) (h1 : byteAt c.src (st.pos + 1) = u)
    (hx : HexRun c.src (st.pos + 2) n) (he : e = st.pos + 2 + n)
    {v : Nat} (hv : v = strtoul 16 (slice c.src (st.pos + 2) e)) :
    run c st = after c
      (if !is_utf16_surrogate_second v then
        yyerror c ({ st with pos := e }.set_yylloc st.pos) 679
          (toStr "invalid Unicode surrogate pair")
      else addunicode c ({ st with pos := e }.set_yylloc st.pos)
        (surrogate_pair_to_codepoint st.utf16_first_part v)
        fun st' => .go { st' with yylloc := st.yylloc, start := .xe }) := by
  have h3 := step_xeu (c := c) (st := st) hs hu h0 h1 hx
  rw [show st.pos + (2 + n) = e by omega] at h3
  rw [run_step h3]
  simp only [slice_drop, ← hv]
  rfl

/-- `addunicode` of a valid code point, with `yylloc` at the escape. -/
theorem after_addunicode {w : St} {at_ v : Nat} {k : St → Step} (h : 0 < v ∧ v ≤ 0x10FFFF) :
    after c (addunicode c (w.set_yylloc at_) v k) =
      if w.literal.length + (unicode_to_utf8 v).length ≤ maxLiteral then
        after c (k { w with yylloc := at_, literal := w.literal ++ unicode_to_utf8 v })
      else some ⟨.Err Diag.literalTooLong, w.notices⟩ := by
  rw [addunicode, ite_eq_left h, addlit]
  by_cases h1 : w.literal.length + (unicode_to_utf8 v).length ≤ maxLiteral
  · rw [ite_eq_left h1, ite_eq_left (show (w.set_yylloc at_).literal.length + _ ≤ _ from h1)]; rfl
  · rw [ite_eq_right h1, ite_eq_right (show ¬ (w.set_yylloc at_).literal.length + _ ≤ _ from h1)]
    rfl

/-- `strings::xeunicode`, for the escape at `pos..e` with the value `v`. -/
theorem xeunicode_spec (s : Slice U8) (cfg : config.LexConfig) (pos e : Usize) (v : U32)
    {u : U8} {n : Nat} (hs : s.val.length ≤ 2 ^ 30) (hr : Room s.val start sink0)
    (h : Body s.val sink0 start q pos.val lit esc sink st) (hq : extended q = true)
    (hu : Letter u n) (h0 : byteAt s.val pos.val = 92#u8) (h1 : byteAt s.val (pos.val + 1) = u)
    (hx : HexRun s.val (pos.val + 2) n) (he : e.val = pos.val + 2 + n)
    (hv : v.val = strtoul 16 (slice s.val (pos.val + 2) e.val)) :
    strings.xeunicode s cfg pos e v lit esc sink ⦃ (r, lit', esc', sink', back) => back = id ∧
      Goes ⟨cfg, s.val⟩ sink0 start q pos.val (run ⟨cfg, s.val⟩ st) r lit' esc' sink' ⦄ := by
  have hn : 4 ≤ n ∧ n ≤ 8 := by rcases hu with ⟨-, rfl⟩ | ⟨-, rfl⟩ <;> omega
  have hle := hx.lt (by omega)
  obtain ⟨r1, r2⟩ := h.room hr
  have hlits := h.lits
  generalize hc : (⟨cfg, s.val⟩ : Ctx) = c
  have hsrc : s.val = c.src := by rw [← hc]
  have hcfg : cfg = c.cfg := by rw [← hc]
  rw [hsrc] at h h0 h1 hx hv hle r1 r2 hr hs
  have hrun := run_xe_unicode h hq hu h0 h1 hx he hv rfl
  unfold strings.xeunicode
  rw [hcfg]
  step with check_escape_warning_spec h hq (pos' := e.val) (by omega) (by omega) (by omega)
    as ⟨esc1, sink1, back1, hb1, h2, h3⟩
  subst hb1
  generalize check_escape_warning c { st with pos := e.val } = w at h2 h3 hrun
  rw [is_utf16_surrogate_second_eq, bind_ok]
  split
  · next hsec =>
    -- The second half alone.
    rw [L663_eq, bind_ok, yyerror_eq _ _ _ _ _ (by omega) (by omega), bind_ok, WP.spec_ok]
    rw [ite_eq_right (by rw [surrogates_disjoint hsec]; decide), ite_eq_left hsec] at hrun
    refine ⟨rfl, w.notices, ?_, h2.notices, h2.literal.prefix⟩
    rw [hrun, hsrc, ← h2.here]; rfl
  · next hsec =>
    have hsec : is_utf16_surrogate_second v.val = false := by simpa using hsec
    rw [is_utf16_surrogate_first_eq, bind_ok]
    split
    · next hfst =>
      -- The first half: `<xeu>`.
      rw [ite_eq_left hfst] at hrun
      generalize hw1 : ({ w with utf16_first_part := v.val, start := .xeu } : St) = w1 at hrun
      have hp1 : w1.pos = e.val := by rw [← hw1]; exact h2.here
      have hc1 : w1.start = .xeu := by rw [← hw1]
      have hn1 : w1.notices = w.notices := by rw [← hw1]
      have hf1 : w1.utf16_first_part = v.val := by rw [← hw1]
      have hrun : run c st = run c w1 := hrun
      have hother : (byteAt c.src e.val = 92#u8 →
          byteAt c.src (e.val + 1) ≠ 117#u8 ∧ byteAt c.src (e.val + 1) ≠ 85#u8) →
          run c st = some ⟨.Err (Diag.yyerror 103#u16 c.src
            (toStr "invalid Unicode surrogate pair") e.val
            (if e.val < c.src.length then e.val + 1 else e.val)), w.notices⟩ := by
        intro g
        rw [hrun, run_xeu_other hc1 (by omega) (by rw [hp1]; exact g), hp1, hn1]
      have hbad : (byteAt c.src e.val = 92#u8 →
          byteAt c.src (e.val + 1) ≠ 117#u8 ∧ byteAt c.src (e.val + 1) ≠ 85#u8) →
          ∀ i i2 : Usize, i.val = e.val + 1 → i2.val = c.src.length →
          (Std.bind (if e < i2 then ok i else ok e) fun match_end =>
            Std.bind site.table.scan_l.L695 fun s1 =>
            Std.bind (lexer.yyerror s s1 (toStr "invalid Unicode surrogate pair") e match_end)
              fun pe => ok (core.result.Result.Err (T := Usize) pe, lit, esc1, sink1,
                fun (sink1 : token.Sink) => sink1))
            ⦃ (r, lit', esc', sink', back) => back = id ∧
              Goes c sink0 start q pos.val (run c st) r lit' esc' sink' ⦄ := by
        intro g i i2 hi hi2
        rw [ok_ite, bind_ok, L695_eq, bind_ok, yyerror_eq _ _ _ _ _ (by omega)
          (by split <;> omega), bind_ok, WP.spec_ok]
        refine ⟨rfl, w.notices, ?_, h2.notices, h2.literal.prefix⟩
        rw [hother g, hsrc]
        congr 4
        by_cases g1 : e.val < c.src.length
        · rw [ite_eq_left g1, ite_eq_left (show e < i2 by scalar_tac), hi]
        · rw [ite_eq_right g1, ite_eq_right (show ¬ e < i2 by scalar_tac)]
      step as ⟨i, hi⟩
      simp only [byte_at_eq, bind_ok, hi, hsrc]
      split
      · next g =>
        have g : byteAt c.src e.val ≠ 92#u8 := by simpa using g
        exact hbad (fun g1 => (g g1).elim) i _ hi (by simp [hsrc])
      · next g =>
        have g : byteAt c.src e.val = 92#u8 := by
          simpa only [bne_iff_ne, ne_eq, Decidable.not_not] using g
        erw [is_u_eq]
        rw [bind_ok]
        dsimp only
        split
        · next g2 =>
          -- `\u` or `\U` again.
          simp only [Bool.or_eq_true, beq_iff_eq] at g2
          obtain ⟨digits, hd, hu2⟩ : ∃ digits : Usize,
              (if byteAt c.src (e.val + 1) = 117#u8 then ok 4#usize else ok 8#usize) = ok digits ∧
              Letter (byteAt c.src (e.val + 1)) digits.val := by
            rcases g2 with g2 | g2
            · exact ⟨4#usize, by rw [ite_eq_left g2], .inl ⟨g2, rfl⟩⟩
            · exact ⟨8#usize, by rw [ite_eq_right (by rw [g2]; decide)], .inr ⟨g2, rfl⟩⟩
          have hd8 : 4 ≤ digits.val ∧ digits.val ≤ 8 := by
            rcases hu2 with ⟨-, h9⟩ | ⟨-, h9⟩ <;> omega
          rw [hd, bind_ok]
          step as ⟨i2, hi2⟩
          have hi2 : i2.val = e.val + 2 := hi2
          step with hex_value_spec s i2 digits (by rw [hsrc]; exact hs) hd8.2
            (by rw [hsrc]; omega) as ⟨o, ho⟩
          rw [hi2, hsrc] at ho
          cases o with
          | none =>
            simp only at ho ⊢
            rw [xeunicodefail_eq, bind_ok, WP.spec_ok]
            refine ⟨rfl, w.notices, ?_, h2.notices, h2.literal.prefix⟩
            rw [hrun, run_xeu_fail hc1 hu2 (by rw [hp1]; exact g) (by rw [hp1])
              (by rw [hp1]; exact ho), hp1, hn1]
          | some c2 =>
            simp only at ho ⊢
            obtain ⟨ho1, ho2⟩ := ho
            have hle2 := ho1.lt (by omega)
            step as ⟨end2, hend2⟩
            have hend2 : end2.val = e.val + 2 + digits.val := by omega
            have hrun2 := run_xeu_unicode (c := c) hc1 hu2 (by rw [hp1]; exact g) (by rw [hp1])
              (by rw [hp1]; exact ho1) (e := end2.val) (by rw [hp1]; exact hend2) (v := c2.val)
              (by rw [hp1, hend2]; exact ho2)
            rw [← hrun, hp1, hf1] at hrun2
            rw [is_utf16_surrogate_second_eq, bind_ok]
            split
            · next hsec2 =>
              rw [ite_eq_right (by rw [hsec2]; decide)] at hrun2
              step with surrogate_pair_to_codepoint_spec v c2 as ⟨i3, hi3⟩
              have hvalid := pair_range (a := v.val) (b := c2.val)
              rw [← hi3] at hvalid hrun2
              have hu4 := utf8_length i3.val
              step with Literal.add_utf8_spec (src := s) i3 hvalid.2
                (by rw [hsrc]; exact h2.literal) (by rw [h3]; omega) as ⟨r, lit1, v1, h4⟩
              rw [hsrc] at h4
              have h5 : Body c.src sink0 start q end2.val lit esc1 sink1
                  { w1 with pos := end2.val, start := .xe, utf16_first_part := v.val } :=
                h2.advance (by omega) (by omega) rfl
                  (by rw [h2.cond, cond_xe hq]) (by rw [← hw1]) (by rw [← hw1]) (by rw [← hw1])
                  (by rw [← hw1]) (by rw [← hw1])
              have hl1 : w1.literal = w.literal := by rw [← hw1]
              have h6 := h5.added (text := unicode_to_utf8 i3.val)
                (by simp only [hl1, h3]; omega) (by simp only [hl1]; exact h4)
              have hrun2 := hrun2.trans
                (after_addunicode (w := { w1 with pos := end2.val, utf16_first_part := v.val }) hvalid)
              split at h6
              · next hmax =>
                obtain ⟨rfl, h7⟩ := h6
                rw [ite_eq_left (show w1.literal.length + _ ≤ _ from hmax)] at hrun2
                rw [branch_Ok, bind_ok]
                dsimp only
                rw [WP.spec_ok]
                exact ⟨rfl, by omega, _, hrun2, h7⟩
              · next hmax =>
                obtain ⟨rfl, h7⟩ := h6
                rw [ite_eq_right (show ¬ w1.literal.length + _ ≤ _ from hmax)] at hrun2
                rw [branch_Err, bind_ok]
                simp only [from_residual_Err, bind_ok, WP.spec_ok]
                exact ⟨rfl, _, hrun2, by simp only [hn1]; exact h2.notices, h7⟩
            · next hsec2 =>
              have hsec2 : is_utf16_surrogate_second c2.val = false := by simpa using hsec2
              rw [ite_eq_left (by rw [hsec2]; decide)] at hrun2
              rw [L679_eq, bind_ok, yyerror_eq _ _ _ _ _ (by omega) (by omega), bind_ok, WP.spec_ok]
              refine ⟨rfl, w.notices, ?_, h2.notices, h2.literal.prefix⟩
              rw [hrun2, hsrc, ← hn1]; rfl
        · next g2 =>
          simp only [Bool.or_eq_true, beq_iff_eq, not_or] at g2
          exact hbad (fun _ => g2) i _ hi (by simp [hsrc])
    · next hfst =>
      have hfst : is_utf16_surrogate_first v.val = false := by simpa using hfst
      rw [ite_eq_right (by rw [hfst]; decide), ite_eq_right (by rw [hsec]; decide)] at hrun
      rw [is_valid_codepoint_eq, bind_ok]
      split
      · next hvalid =>
        have hvalid : 0 < v.val ∧ v.val ≤ 0x10FFFF := by simpa using hvalid
        have hu4 := utf8_length v.val
        step with Literal.add_utf8_spec (src := s) v hvalid.2 (by rw [hsrc]; exact h2.literal)
          (by rw [h3]; omega) as ⟨r, lit1, v1, h4⟩
        rw [hsrc] at h4
        have h5 := h2.added (by rw [h3]; omega) h4
        rw [after_addunicode hvalid] at hrun
        split at h5
        · next hmax =>
          obtain ⟨rfl, h6⟩ := h5
          rw [ite_eq_left hmax] at hrun
          rw [branch_Ok, bind_ok]
          dsimp only
          rw [WP.spec_ok]
          exact ⟨rfl, by omega, _, hrun, h6⟩
        · next hmax =>
          obtain ⟨rfl, h6⟩ := h5
          rw [ite_eq_right hmax] at hrun
          rw [branch_Err, bind_ok]
          simp only [from_residual_Err, bind_ok, WP.spec_ok]
          exact ⟨rfl, _, hrun, h2.notices, h6⟩
      · next hvalid =>
        have hvalid : ¬ (0 < v.val ∧ v.val ≤ 0x10FFFF) := by simpa using hvalid
        rw [L1385_eq, bind_ok, yyerror_eq _ _ _ _ _ (by omega) (by omega), bind_ok, WP.spec_ok]
        rw [addunicode, ite_eq_right hvalid] at hrun
        refine ⟨rfl, w.notices, ?_, h2.notices, h2.literal.prefix⟩
        rw [hrun, hsrc, ← h2.here]; rfl

/-! ### The other escapes -/

theorem Goes.ok {out : Option Outcome} {p : Usize} {pos' : Nat} {st' : St}
    (h1 : out = run c st') (h2 : p.val = pos')
    (h3 : Body c.src sink0 start q pos' lit' esc' sink' st') (h4 : pos < pos') :
    Goes c sink0 start q pos out (.Ok p) lit' esc' sink' := ⟨h2 ▸ h4, st', h1, h2 ▸ h3⟩

theorem cast_u8 (v : U32) : UScalar.cast .U8 v = ⟨BitVec.ofNat 8 v.val⟩ := by
  apply UScalar.eq_of_val_eq
  rw [UScalar.cast_val_eq]
  show _ = (BitVec.ofNat 8 v.val).toNat
  rw [BitVec.toNat_ofNat]; rfl

/-- What flex does with an escape that stands for the byte `b`, once it has
given the warning, which leaves it in `w`. -/
def addsEscaped (c : Ctx) (w : St) (b : U8) : Option Outcome :=
  if w.literal.length + 1 ≤ maxLiteral then
    run c { w with literal := w.literal ++ [b], saw_non_ascii := w.saw_non_ascii || nulOrHigh b }
  else some ⟨.Err Diag.literalTooLong, w.notices⟩

theorem after_addEscaped {w : St} {b : U8} :
    after c (addlitchar w b fun st =>
      .go { st with saw_non_ascii := st.saw_non_ascii || nulOrHigh b }) = addsEscaped c w b := by
  rw [addlitchar_eq, addsEscaped]; split <;> rfl

theorem after_escaped {w : St} {b : U8} :
    after c (addlitchar { w with saw_non_ascii := w.saw_non_ascii || nulOrHigh b } b .go) =
      addsEscaped c w b := by
  rw [addlitchar_eq, addsEscaped]; split <;> rfl

/-- The error of `\\'` when `backslash_quote` is off. -/
def unsafeQuote (at_ : Nat) : diag.PgError :=
  ⟨ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER,
    Str.toText (toStr "unsafe use of \\' in a string literal"), none,
    some (Str.toText
      (toStr "Use '' to write quotes in strings. \\' is insecure in client-only encodings.")),
    some (u32 at_), siteAt 712⟩

/-- `<xe>{xeescape}` -/
theorem run_xeescape (h : Body c.src sink0 start q pos lit esc sink st) (hq : extended q = true)
    (h0 : byteAt c.src pos = 92#u8) (hlt : pos + 1 < c.src.length)
    (h1 : special (byteAt c.src (pos + 1)) = false ∨
      byteAt c.src (pos + 1) = 120#u8 ∧ hexdigit.has (byteAt c.src (pos + 2)) = false)
    {b : U8} (hb : byteAt c.src (pos + 1) = b) :
    run c st = if b = 39#u8 ∧ c.cfg.backslash_quote = .Off then
        some ⟨.Err (unsafeQuote start), st.notices⟩
      else addsEscaped c (check_string_escape_warning c { st with pos := pos + 2 } b)
        (unescape_single_char b) := by
  have h2 := h.here
  subst h2
  rw [run_step (turn_xe (h.cond.trans (cond_xe hq)) (choice_escape h0 hlt h1) (by decide)
    (p := .xeescape) rfl)]
  simp only [slice_getD (l := c.src) (i := st.pos) (e := st.pos + 2) 1 (by omega) (by omega), hb]
  split
  · rw [← h.yylloc]; rfl
  · exact after_escaped

/-- `<xe>{xeoctesc}` -/
theorem run_xeoctesc (h : Body c.src sink0 start q pos lit esc sink st) (hq : extended q = true)
    (h0 : byteAt c.src pos = 92#u8) {m v : Nat} (ho : Octal c.src (pos + 1) m v) :
    run c st = addsEscaped c (check_escape_warning c { st with pos := pos + 1 + m })
      ⟨BitVec.ofNat 8 v⟩ := by
  have h2 := h.here
  subst h2
  rw [run_step (turn_xe (h.cond.trans (cond_xe hq)) (ho.choice st.pos rfl h0) (by omega)
    (p := .xeoctesc) rfl)]
  simp only [slice_drop, show st.pos + (1 + m) = st.pos + 1 + m by omega, ← ho.value]
  exact after_addEscaped

/-- `<xe>{xehexesc}` -/
theorem run_xehexesc (h : Body c.src sink0 start q pos lit esc sink st) (hq : extended q = true)
    (h0 : byteAt c.src pos = 92#u8) (h1 : byteAt c.src (pos + 1) = 120#u8)
    (h2 : hexdigit.has (byteAt c.src (pos + 2)) = true) {n : Nat}
    (hn : n = if hexdigit.has (byteAt c.src (pos + 3)) then 2 else 1) :
    run c st = addsEscaped c (check_escape_warning c { st with pos := pos + (2 + n) })
      ⟨BitVec.ofNat 8 (strtoul 16 (slice c.src (pos + 2) (pos + (2 + n))))⟩ := by
  have h3 := h.here
  subst h3
  have h4 := choice_hex h0 h1 h2
  rw [show (if hexdigit.has (byteAt c.src (st.pos + 3)) then 4 else 3) = 2 + n by
    rw [hn]; split <;> rfl] at h4
  rw [run_step (turn_xe (h.cond.trans (cond_xe hq)) h4 (by omega) (p := .xehexesc) rfl)]
  simp only [slice_drop]
  exact after_addEscaped

/-- `<xe>.`: a backslash at the end of the input. -/
theorem run_xe_last (h : Body c.src sink0 start q pos lit esc sink st) (hq : extended q = true)
    (h0 : byteAt c.src pos = 92#u8) (hle : c.src.length ≤ pos + 1) :
    run c st = if st.literal.length + 1 ≤ maxLiteral then
        run c { st with pos := pos + 1, literal := st.literal ++ [92#u8] }
      else some ⟨.Err Diag.literalTooLong, st.notices⟩ := by
  have h3 := h.here
  subst h3
  have hlt := lt_of_byteAt_ne (show byteAt c.src st.pos ≠ 0#u8 by rw [h0]; decide)
  rw [run_step (turn_xe (h.cond.trans (cond_xe hq)) (choice_last h0 hle) (by decide)
    (p := .dot) rfl)]
  simp only [slice_getD (l := c.src) (i := st.pos) (e := st.pos + 1) 0 (by omega) (by omega),
    Nat.add_zero, h0]
  rw [addlitchar_eq]
  split <;> rfl

/-! ### `lex_escape` -/

set_option hygiene false in
/-- The end of every escape that stands for one byte: the warning has been
given, which left flex in the state of `h2`; now the port adds the byte and
returns where the escape ends, which is what `hrun` says of flex. -/
macro "adds_escaped " h2:ident hrun:ident : tactic => `(tactic| (
  step with add_escaped_byte_spec _ _ $h2 (by omega) (by omega)
    as ⟨r, lit1, esc2, sink2, back2, hb2, h4⟩
  subst hb2
  rw [addsEscaped] at $hrun:ident
  split at h4
  · next hmax =>
    obtain ⟨rfl, h5⟩ := h4
    rw [ite_eq_left hmax] at $hrun:ident
    rw [branch_Ok, bind_ok]
    dsimp only
    first
    | rw [WP.spec_ok]
      exact ⟨rfl, .ok $hrun (by omega) h5 (by omega)⟩
    | step as ⟨e, he⟩
      · have h8 := usize_max
        have h9 : (2#usize).val = 2 := rfl
        omega
      · exact ⟨rfl, .ok $hrun (by omega) h5 (by omega)⟩
    | step as ⟨e, he⟩
      exact ⟨rfl, .ok $hrun (by omega) h5 (by omega)⟩
  · next hmax =>
    obtain ⟨rfl, h5, h6⟩ := h4
    rw [ite_eq_right hmax] at $hrun:ident
    rw [branch_Err, bind_ok]
    simp only [from_residual_Err, bind_ok, WP.spec_ok]
    exact ⟨rfl, _, $hrun, by rw [h5]; exact Body.notices $h2, h6⟩))

theorem from_string (s : Str) :
    alloc.string.String.Insts.CoreConvertFromShared0Str.from s = ok (Str.toText s) := rfl

theorem octdigit_iff (b : U8) : octdigit.has b = decide (48#u8 ≤ b ∧ b ≤ 55#u8) := by
  revert b; each_byte

theorem with_quote {cfg : config.LexConfig} {b : config.BackslashQuote}
    (h : cfg.backslash_quote = b) : { cfg with backslash_quote := b } = cfg := by subst h; rfl

/-- `<xe>{xeunicodefail}` -/
theorem run_xe_fail {u : U8} {n : Nat} (h : Body c.src sink0 start q pos lit esc sink st)
    (hq : extended q = true) (hu : Letter u n) (h0 : byteAt c.src pos = 92#u8)
    (h1 : byteAt c.src (pos + 1) = u) (hr : HexShort c.src (pos + 2) n) :
    run c st = some ⟨.Err (unicodeFail pos), st.notices⟩ := by
  have h4 := h.here
  subst h4
  obtain ⟨m, h2, h3⟩ := choice_unicodefail (.inl rfl) hu h0 h1 hr
  exact run_stop (turn_xe (h.cond.trans (cond_xe hq)) h2 h3 (p := .xeunicodefail) rfl)

set_option hygiene false in
/-- `{xeescape}`, of the byte `b`, where it is safe: `hrun` says what flex does. -/
macro "xeescape_adds" : tactic => `(tactic| (
  step with check_string_escape_warning_spec (c := ⟨cfg, s.val⟩) _ h' hq (pos' := pos.val + 2)
    (by omega) (by simp only; omega) (by omega) as ⟨esc1, sink1, back1, hb1, h2, h3⟩
  subst hb1
  rw [unescape_eq, bind_ok]
  have hlit := congrArg List.length h3
  adds_escaped h2 hrun))

set_option hygiene false in
/-- `{xeescape}`: the end of `lex_escape`, which its translation has three times. -/
macro "xeescape" : tactic => `(tactic| (
  split
  · next g =>
    cases hbq : cfg.backslash_quote with
    | Off =>
      rw [ite_eq_left ⟨g, hbq⟩] at hrun
      rw [bind_ok, uncurry_apply_pair, ite_eq_left rfl]
      simp only [bind_ok, lift_eq, L712_eq, diag.error_at, into_string, from_string, code_eq,
        cast_eq_u32, h.begins]
      rw [WP.spec_ok]
      exact ⟨rfl, _, hrun, h.notices, h.literal.prefix⟩
    | On =>
      rw [ite_eq_right (fun g => by rw [hbq] at g; cases g.2)] at hrun
      rw [bind_ok, uncurry_apply_pair, ite_eq_right (by decide), with_quote hbq]
      xeescape_adds
    | SafeEncoding =>
      rw [ite_eq_right (fun g => by rw [hbq] at g; cases g.2)] at hrun
      rw [bind_ok, uncurry_apply_pair, ite_eq_right (by decide), with_quote hbq]
      xeescape_adds
  · next g =>
    rw [ite_eq_right (fun g1 => g g1.1)] at hrun
    xeescape_adds))

/-- `strings::lex_escape` -/
theorem lex_escape_spec (s : Slice U8) (cfg : config.LexConfig) (pos : Usize)
    (hs : s.val.length ≤ 2 ^ 30) (hr : Room s.val start sink0)
    (h : Body s.val sink0 start q pos.val lit esc sink st) (hq : extended q = true)
    (h0 : byteAt s.val pos.val = 92#u8) :
    strings.lex_escape s cfg pos lit esc sink ⦃ (r, lit', esc', sink', back) => back = id ∧
      Goes ⟨cfg, s.val⟩ sink0 start q pos.val (run ⟨cfg, s.val⟩ st) r lit' esc' sink' ⦄ := by
  have hlt := lt_of_byteAt_ne (show byteAt s.val pos.val ≠ 0#u8 by rw [h0]; decide)
  obtain ⟨r1, r2⟩ := h.room hr
  have hlits := h.lits
  have h' : Body (⟨cfg, s.val⟩ : Ctx).src sink0 start q pos.val lit esc sink st := h
  unfold strings.lex_escape
  step as ⟨i, hi⟩
  rw [get_eq, bind_ok]
  cases hb : s.val[i.val]? with
  | none =>
    -- A backslash at the end of the input.
    have hle : s.val.length ≤ pos.val + 1 := by rw [← hi]; exact List.getElem?_eq_none_iff.1 hb
    have hrun := run_xe_last h' hq h0 hle
    simp only
    step with Literal.add_byte_spec 92#u8 h.literal (by omega) as ⟨r, lit1, v, h1⟩
    have h2 := (h.advance (pos' := pos.val + 1) (st' := { st with pos := pos.val + 1 })
      (by omega) (by omega) rfl rfl rfl rfl rfl rfl rfl).added (text := [92#u8])
      (by simp only [List.length_singleton]; omega) h1
    split at h2
    · next hmax =>
      obtain ⟨rfl, h3⟩ := h2
      rw [ite_eq_left (show st.literal.length + 1 ≤ _ from hmax)] at hrun
      rw [branch_Ok, bind_ok]
      dsimp only
      rw [WP.spec_ok]
      exact ⟨rfl, .ok hrun hi h3 (by omega)⟩
    · next hmax =>
      obtain ⟨rfl, h3⟩ := h2
      rw [ite_eq_right (show ¬ st.literal.length + 1 ≤ _ from hmax)] at hrun
      rw [branch_Err, bind_ok]
      simp only [from_residual_Err, bind_ok, WP.spec_ok]
      exact ⟨rfl, _, hrun, h.notices, h3⟩
  | some b =>
    have hlt1 : pos.val + 1 < s.val.length := by
      rw [← hi]; exact (List.getElem?_eq_some_iff.1 hb).1
    have hb : byteAt s.val (pos.val + 1) = b := by
      rw [hi, getElem?_eq_byteAt hlt1] at hb; exact Option.some.inj hb
    simp only
    split
    iterate 2
      · -- `\u` or `\U`
        rw [ok_ite, bind_ok]
        generalize hd : (if (_ : U8) = 117#u8 then 4#usize else 8#usize) = digits
        have hu : Letter (byteAt s.val (pos.val + 1)) digits.val := by
          rw [← hd]
          first
          | exact .inl ⟨hb, by decide⟩
          | exact .inr ⟨hb, by decide⟩
        have hd8 : 4 ≤ digits.val ∧ digits.val ≤ 8 := by
          rcases hu with ⟨-, h9⟩ | ⟨-, h9⟩ <;> omega
        step as ⟨i1, hi1⟩
        have hi1 : i1.val = pos.val + 2 := hi1
        step with hex_value_spec s i1 digits hs hd8.2 (by omega) as ⟨o, ho⟩
        rw [hi1] at ho
        cases o with
        | none =>
          simp only at ho ⊢
          rw [xeunicodefail_eq, bind_ok, WP.spec_ok]
          exact ⟨rfl, _, run_xe_fail h' hq hu h0 rfl ho, h.notices, h.literal.prefix⟩
        | some v =>
          simp only at ho ⊢
          obtain ⟨ho1, ho2⟩ := ho
          have hle := ho1.lt (by omega)
          step as ⟨i2, hi2⟩
          have hi2 : i2.val = pos.val + 2 + digits.val := by omega
          exact xeunicode_spec s cfg pos i2 v hs hr h hq hu h0 rfl ho1 hi2 (by rw [hi2]; exact ho2)
    · -- `\x`
      step as ⟨i1, hi1⟩
      have hi1 : i1.val = pos.val + 2 := hi1
      rw [byte_at_eq, bind_ok, Classes.is_ascii_hexdigit_eq, bind_ok, hi1]
      split
      · next hx =>
        step as ⟨i3, hi3⟩
        have hi3 : i3.val = pos.val + 3 := hi3
        rw [byte_at_eq, bind_ok, Classes.is_ascii_hexdigit_eq, bind_ok, hi3, ok_ite, bind_ok]
        generalize hl : (if hexdigit.has (byteAt s.val (pos.val + 3)) = true then 2#usize
          else 1#usize) = len
        have hn : len.val = if hexdigit.has (byteAt s.val (pos.val + 3)) then 2 else 1 := by
          rw [← hl]; split <;> rfl
        have hn2 : 1 ≤ len.val ∧ len.val ≤ 2 := by rw [hn]; split <;> decide
        have hrun := run_xehexesc h' hq h0 hb hx hn
        have hx2 : HexRun s.val (pos.val + 2) len.val := by
          intro k hk
          rcases Nat.lt_or_ge k 1 with hk1 | hk1
          · rw [show k = 0 by omega]; exact hx
          · by_cases hx3 : hexdigit.has (byteAt s.val (pos.val + 3)) = true
            · rw [show pos.val + 2 + k = pos.val + 3 by omega]; exact hx3
            · rw [ite_eq_right hx3] at hn; omega
        have hle := hx2.lt (by omega)
        step with hex_value_spec s i1 len hs (by omega) (by omega) as ⟨o, ho⟩
        rw [hi1] at ho
        cases o with
        | none =>
          obtain ⟨k, hk, -, h9⟩ := ho
          rw [hx2 k hk] at h9; cases h9
        | some v =>
          obtain ⟨-, ho2⟩ := ho
          rw [show core.option.Option.unwrap_or (some v) 0#u32 = v from rfl, lift_eq, bind_ok]
          step with check_escape_warning_spec (c := ⟨cfg, s.val⟩) h' hq
            (pos' := pos.val + (2 + len.val)) (by omega) (by simp only; omega) (by omega)
            as ⟨esc1, sink1, back1, hb1, h2, h3⟩
          subst hb1
          have hlit := congrArg List.length h3
          rw [lift_eq, bind_ok, cast_u8, ho2, Nat.add_assoc]
          adds_escaped h2 hrun
      · next hx =>
        have hx : hexdigit.has (byteAt s.val (pos.val + 2)) = false := by simpa using hx
        have hrun := run_xeescape h' hq h0 hlt1 (.inr ⟨hb, hx⟩) hb
        xeescape
    · -- The others.
      next h1 h2 h3 =>
      have hoct : octdigit.has (byteAt s.val (pos.val + 1)) = decide (48#u8 ≤ b ∧ b ≤ 55#u8) := by
        rw [hb, octdigit_iff]
      have hspecial : ¬ (48#u8 ≤ b ∧ b ≤ 55#u8) → special (byteAt s.val (pos.val + 1)) = false := by
        intro g
        rw [special, hoct, hb]
        simp only [g, decide_false, Bool.false_or, Bool.or_eq_false_iff, beq_eq_false_iff_ne]
        exact ⟨⟨h1, h2⟩, h3⟩
      split
      · next h4 =>
        split
        · next h5 =>
          have h9 : octdigit.has (byteAt s.val (pos.val + 1)) = true := by
            rw [hoct]; simp [h4, h5]
          step with octal_value_spec s i hs (by rw [hi]; exact h9) as ⟨value, e, m, he, ho⟩
          rw [hi] at he ho
          have hle := ho.le
          have hm := ho.pos
          have hrun := run_xeoctesc h' hq h0 ho
          step with check_escape_warning_spec (c := ⟨cfg, s.val⟩) h' hq
            (pos' := pos.val + 1 + m) (by omega) (by simp only; omega) (by omega)
            as ⟨esc1, sink1, back1, hb1, h2, h3⟩
          subst hb1
          have hlit := congrArg List.length h3
          rw [lift_eq, bind_ok, cast_u8]
          adds_escaped h2 hrun
        · next h5 =>
          have hrun := run_xeescape h' hq h0 hlt1 (.inl (hspecial fun g => h5 g.2)) hb
          xeescape
      · next h4 =>
        have hrun := run_xeescape h' hq h0 hlt1 (.inl (hspecial fun g => h4 g.1)) hb
        xeescape

end ScanL.Quoted
