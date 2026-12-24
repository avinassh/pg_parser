/-
`comments.rs`: white space and comments, which no token shows.
-/
import PgLexer.Proofs.Machine
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL

/-! ### What flex chooses -/

variable {src : List U8} {i : Nat}

/-- A run of spaces is `{whitespace}`. -/
theorem choice_space (hb : space.has (byteAt src i) = true) :
    choice .initial src i = some (0, 1 + span space.has (src.drop (i + 1))) := by
  rw [choice, scan_byte rfl (by rintro h; rw [h] at hb; exact absurd hb (by decide))]
  exact scan_of_loops
    (S := [Start.initial.after [32], Start.initial.after [10], Start.initial.after [32, 32]])
    (by decide +kernel) (mem_of_enters (w := []) (by decide +kernel) hb) _ _ _

/-- So is a comment that starts with `--`, to the end of its line. -/
theorem choice_line_comment (h0 : byteAt src i = 45#u8) (h1 : byteAt src (i + 1) = 45#u8) :
    choice .initial src i = some (0, 2 + span non_newline.has (src.drop (i + 2))) := by
  rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
  exact scan_of_loops (S := [Start.initial.after [45, 45], Start.initial.after [45, 45, 97]])
    (by decide +kernel) (by decide +kernel) _ _ _

theorem choice_xcstart (h0 : byteAt src i = 47#u8) (h1 : byteAt src (i + 1) = 42#u8) :
    choice .initial src i = some (1, 2 + span op_chars.has (src.drop (i + 2))) := by
  rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
  exact scan_of_loops (S := [Start.initial.after [47, 42]])
    (by decide +kernel) (by decide +kernel) _ _ _

/-! In a comment: -/

theorem choice_xc_start (h0 : byteAt src i = 47#u8) (h1 : byteAt src (i + 1) = 42#u8) :
    choice .xc src i = some (0, 2 + span op_chars.has (src.drop (i + 2))) := by
  rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
  exact scan_of_loops (S := [Start.xc.after [47, 42]])
    (by decide +kernel) (by decide +kernel) _ _ _

/-- A slash that starts no comment. -/
theorem choice_xc_slash (h0 : byteAt src i = 47#u8) (h1 : byteAt src (i + 1) ≠ 42#u8) :
    choice .xc src i = some (3, 1) := by
  rw [choice, scan_byte h0 (by decide), List.nil_append,
    scan_dies (p := (· ≠ 42#u8)) (by decide +kernel) (fun _ => by simpa using h1)]
  decide +kernel

/-- `[^*/]` -/
def xcinside_byte (b : U8) : Bool := b ≠ 42#u8 && b ≠ 47#u8

theorem choice_xc_inside (hlt : i < src.length) (hb : xcinside_byte (byteAt src i) = true) :
    choice .xc src i = some (2, 1 + span xcinside_byte (src.drop (i + 1))) := by
  rw [choice, scan_byte_in hlt, after_next]
  exact scan_of_loops (S := [Start.xc.after [97], Start.xc.after [43], Start.xc.after [97, 97]])
    (by decide +kernel) (mem_of_enters (w := []) (by decide +kernel) hb) _ _ _

/-! ### Turns of the machine -/

variable {c : Ctx} {st : St}

/-- Skipping one space, or a whole run of them, is the same. -/
theorem run_space (hs : st.start = .initial) (hb : space.has (byteAt c.src st.pos) = true) :
    run c st = run c { st with pos := st.pos + 1 } := by
  rw [run_go (turn_initial hs (choice_space hb) (by omega) (p := .whitespace) rfl)]
  by_cases hn : st.pos + 1 < c.src.length ∧ space.has (byteAt c.src (st.pos + 1)) = true
  · rw [run_go (st := { st with pos := st.pos + 1 })
      (turn_initial hs (choice_space hn.2) (by omega) (p := .whitespace) rfl),
      span_drop hn.1, hn.2]
    congr 2; simp; omega
  · have : span space.has (c.src.drop (st.pos + 1)) = 0 := by
      by_cases hl : st.pos + 1 < c.src.length
      · rw [span_drop hl]; simp_all
      · exact span_drop_of_le (by omega)
    rw [this]

theorem run_line_comment (hs : st.start = .initial) (h0 : byteAt c.src st.pos = 45#u8)
    (h1 : byteAt c.src (st.pos + 1) = 45#u8) :
    run c st =
      run c { st with pos := st.pos + (2 + span non_newline.has (c.src.drop (st.pos + 2))) } :=
  run_go (turn_initial hs (choice_line_comment h0 h1) (by omega) (p := .whitespace) rfl)

theorem run_xcstart (hs : st.start = .initial) (h0 : byteAt c.src st.pos = 47#u8)
    (h1 : byteAt c.src (st.pos + 1) = 42#u8) :
    run c st = run c { st with
      pos := st.pos + 2, yylloc := st.pos, xcdepth := 0, start := .xc } :=
  run_go (turn_initial hs (choice_xcstart h0 h1) (by omega) (p := .xcstart) rfl)

theorem run_xc_start (hs : st.start = .xc) (h0 : byteAt c.src st.pos = 47#u8)
    (h1 : byteAt c.src (st.pos + 1) = 42#u8) :
    run c st = run c { st with pos := st.pos + 2, xcdepth := st.xcdepth + 1 } :=
  run_go (turn_xc hs (choice_xc_start h0 h1) (by omega) (p := .xcstart) rfl)

theorem run_xc_slash (hs : st.start = .xc) (h0 : byteAt c.src st.pos = 47#u8)
    (h1 : byteAt c.src (st.pos + 1) ≠ 42#u8) :
    run c st = run c { st with pos := st.pos + 1 } :=
  run_go (turn_xc hs (choice_xc_slash h0 h1) (by omega) (p := .op_chars) rfl)

/-- Skipping one byte of a comment's text, or all of them up to the next star
or slash, is the same. -/
theorem run_xc_inside (hs : st.start = .xc) (hlt : st.pos < c.src.length)
    (hb : xcinside_byte (byteAt c.src st.pos) = true) :
    run c st = run c { st with pos := st.pos + 1 } := by
  rw [run_go (turn_xc hs (choice_xc_inside hlt hb) (by omega) (p := .xcinside) rfl)]
  by_cases hn : st.pos + 1 < c.src.length ∧ xcinside_byte (byteAt c.src (st.pos + 1)) = true
  · rw [run_go (st := { st with pos := st.pos + 1 })
      (turn_xc hs (choice_xc_inside hn.1 hn.2) (by omega) (p := .xcinside) rfl),
      span_drop hn.1, hn.2]
    congr 2; simp; omega
  · have : span xcinside_byte (c.src.drop (st.pos + 1)) = 0 := by
      by_cases hl : st.pos + 1 < c.src.length
      · rw [span_drop hl]; simp_all
      · exact span_drop_of_le (by omega)
    rw [this]

/-- Is it a star? -/
def isStar (b : U8) : Bool := b == 42#u8

theorem choice_xc_star_slash (h0 : byteAt src i = 42#u8) (h1 : byteAt src (i + 1) = 47#u8) :
    choice .xc src i = some (1, 2) := by
  rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide),
    scan_dies (p := fun _ => true) (by decide +kernel) (fun _ => rfl)]
  decide +kernel

theorem choice_xc_star (h0 : byteAt src i = 42#u8) (h1 : byteAt src (i + 1) ≠ 47#u8)
    (h2 : byteAt src (i + 1) ≠ 42#u8) : choice .xc src i = some (3, 1) := by
  rw [choice, scan_byte h0 (by decide), List.nil_append,
    scan_dies (p := fun b => b ≠ 47#u8 && b ≠ 42#u8) (by decide +kernel)
      (fun _ => by simp [h1, h2])]
  decide +kernel

/-- Two stars or more, up to `e`. -/
theorem choice_xc_stars (h0 : byteAt src i = 42#u8) (h1 : byteAt src (i + 1) = 42#u8) :
    choice .xc src i =
      let n := 2 + span isStar (src.drop (i + 2))
      if byteAt src (i + n) = 47#u8 then some (1, n + 1) else some (4, n) := by
  have hs := scan_while (a := Start.xc.after [42, 42]) (k := 4) isStar (by decide +kernel)
    (fun c hc => by
      simp only [isStar, beq_iff_eq] at hc; subst hc; decide +kernel)
  rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
  rw [show ([] ++ [(42#u8 : U8).val] ++ [(42#u8 : U8).val] : List Nat) = [42, 42] from rfl]
  rw [hs _ none, List.drop_drop]
  simp only [Nat.add_assoc, Nat.zero_add, Nat.reduceAdd]
  split
  · next h =>
    rw [scan_byte h (by decide), scan_dies (p := fun _ => true) (by decide +kernel) (fun _ => rfl)]
    rw [show ((Start.xc.after ([42, 42] ++ [(47#u8 : U8).val])).accept = some 1) by decide +kernel]
    rfl
  · next h =>
    rw [scan_dies (p := fun b => b ≠ 47#u8 && b ≠ 42#u8) (by decide +kernel) (fun hlt => by
      have := byteAt_span (p := isStar) (l := src) (i := i + 2) (by omega)
      simp only [isStar, beq_eq_false_iff_ne, Nat.add_assoc] at this
      simp [h, this])]
    rw [show ((Start.xc.after [42, 42]).accept = some 4) by decide +kernel]
    rfl

/-- At a star: up to the end of the stars, or of the comment. -/
theorem run_xc_stars (hs : st.start = .xc) (h0 : byteAt c.src st.pos = 42#u8) :
    run c st =
      let e := st.pos + span isStar (c.src.drop st.pos)
      if byteAt c.src e = 47#u8 then
        run c (if st.xcdepth ≤ 0 then { st with pos := e + 1, start := .initial }
          else { st with pos := e + 1, xcdepth := st.xcdepth - 1 })
      else run c { st with pos := e } := by
  have h1 : span isStar (c.src.drop st.pos) = 1 + span isStar (c.src.drop (st.pos + 1)) := by
    rw [span_drop (lt_of_byteAt_ne (by rw [h0]; decide)), h0]
    exact Nat.add_comm _ _
  rw [h1]
  by_cases h2 : byteAt c.src (st.pos + 1) = 42#u8
  · have h3 : span isStar (c.src.drop (st.pos + 1)) = 1 + span isStar (c.src.drop (st.pos + 2)) := by
      rw [span_drop (lt_of_byteAt_ne (by rw [h2]; decide)), h2]
      exact Nat.add_comm _ _
    have hc := choice_xc_stars h0 h2
    rw [h3, ← Nat.add_assoc 1 1]
    simp only [Nat.reduceAdd] at hc ⊢
    split
    · next h =>
      rw [ite_eq_left h] at hc
      exact run_go (turn_xc hs hc (by omega) (p := .xcstop) rfl)
    · next h =>
      rw [ite_eq_right h] at hc
      exact run_go (turn_xc hs hc (by omega) (p := .stars) rfl)
  · have h3 : span isStar (c.src.drop (st.pos + 1)) = 0 :=
      span_drop_eq_zero (fun _ => by simpa [isStar] using h2)
    rw [h3]
    simp only [Nat.add_zero]
    split
    · next h => exact run_go (turn_xc hs (choice_xc_star_slash h0 h) (by omega) (p := .xcstop) rfl)
    · next h => exact run_go (turn_xc hs (choice_xc_star h0 h h2) (by omega) (p := .op_chars) rfl)

/-! ### The Rust functions -/

/-- `comments::stars_end` -/
theorem stars_end_spec (s : Slice U8) (pos : Usize) (hs : s.val.length ≤ 2 ^ 30) :
    comments.stars_end s pos ⦃ r => r.val = pos.val + span isStar (s.val.drop pos.val) ⦄ := by
  unfold comments.stars_end comments.stars_end_loop
  simp only [byte_at_eq, bind_ok]
  split
  · next hb =>
    have hlt := lt_of_byteAt_ne (l := s.val) (i := pos.val) (by rw [hb]; decide)
    step as ⟨p1, hp1⟩
    apply WP.spec_mono (stars_end_spec s p1 hs)
    intro r hr
    rw [hr, hp1, span_drop hlt]; simp [hb, isStar]; omega
  · next hb =>
    rw [WP.spec_ok, span_drop_eq_zero (fun _ => by simpa [isStar] using hb)]; rfl
termination_by s.val.length - pos.val
decreasing_by scalar_decr_tac

/-- A state between two tokens. -/
structure Idle (st : St) (pos : Nat) : Prop where
  start : st.start = .initial
  pos : st.pos = pos
  notices : st.notices = []

theorem isNone_eq {α} (o : Option α) : o = none ∨ ∃ a, o = some a := by cases o <;> simp

/-- `comments::c_comment_end`'s loop. In a comment `depth` deep, at `pos`: flex
gets to the end of the comment, or reports that it has none. -/
theorem c_comment_end_loop_spec (cfg : config.LexConfig) (s : Slice U8)
    (hs : s.val.length ≤ 2 ^ 30) (depth : U32) (pos : Usize) (hd : depth.val ≤ pos.val)
    (hp : pos.val ≤ s.val.length) (st : St) (h1 : st.start = .xc) (h2 : st.pos = pos.val)
    (h3 : st.xcdepth = depth.val) (h4 : st.notices = []) :
    comments.c_comment_end_loop s depth pos ⦃ r =>
      match r with
      | some e => pos.val < e.val ∧ e.val ≤ s.val.length ∧
          ∃ st', Idle st' e.val ∧ run ⟨cfg, s.val⟩ st = run ⟨cfg, s.val⟩ st'
      | none => run ⟨cfg, s.val⟩ st = some ⟨.Err (Diag.yyerror 96#u16 s.val
          (toStr "unterminated /* comment") st.yylloc s.val.length), []⟩ ⦄ := by
  unfold comments.c_comment_end_loop
  by_cases hlt : pos.val < s.val.length
  · simp only [get_eq, bind_ok, getElem?_eq_byteAt hlt, branch_some, byte_at_eq]
    split
    · next hb =>
      step as ⟨p1, hp1⟩
      split
      · next hb2 =>
        -- "/*"
        step as ⟨d1, hd1⟩
        step as ⟨p2, hp2⟩
        have hlt2 := lt_of_byteAt_ne (l := s.val) (i := p1.val) (by rw [hb2]; decide)
        rw [run_xc_start h1 (by simpa [h2] using hb) (by simpa [h2, ← hp1] using hb2)]
        apply WP.spec_mono (c_comment_end_loop_spec cfg s hs d1 p2 (by scalar_tac) (by scalar_tac)
          { st with pos := st.pos + 2, xcdepth := st.xcdepth + 1 } h1 (by simp; scalar_tac)
          (by simp; scalar_tac) h4)
        intro r hr
        split at hr
        · exact ⟨by scalar_tac, hr.2⟩
        · exact hr
      · next hb2 =>
        -- A slash alone
        simp only [hb]
        split
        · next h => exact absurd h (by decide)
        rw [run_xc_slash h1 (by simpa [h2] using hb) (by simpa [h2, ← hp1] using hb2)]
        apply WP.spec_mono (c_comment_end_loop_spec cfg s hs depth p1 (by scalar_tac) (by scalar_tac)
          { st with pos := st.pos + 1 } h1 (by simp; scalar_tac) h3 h4)
        intro r hr
        split at hr
        · exact ⟨by scalar_tac, hr.2⟩
        · exact hr
    · next hb =>
      split
      · next hb2 =>
        -- Stars
        step with stars_end_spec as ⟨p1, hp1⟩
        have hrun := run_xc_stars (c := ⟨cfg, s.val⟩) h1 (by simpa [h2] using hb2)
        have hle := add_span_le (l := s.val) isStar (i := pos.val) (by omega)
        have hpos : 0 < span isStar (s.val.drop pos.val) := by
          rw [span_drop hlt, hb2]; exact Nat.succ_pos _
        simp only [h2, ← hp1] at hrun
        split
        · next hb3 =>
          have hlt1 := lt_of_byteAt_ne (l := s.val) (i := p1.val) (by rw [hb3]; decide)
          rw [ite_eq_left hb3] at hrun
          step as ⟨p2, hp2⟩
          split
          · next hd0 =>
            -- The end of the outermost comment
            rw [WP.spec_ok]
            refine ⟨by scalar_tac, by scalar_tac, _, ⟨?_, ?_, ?_⟩, hrun⟩
            all_goals simp [h3, hd0, hp2, h4]
          · next hd0 =>
            step as ⟨d1, hd1⟩
            rw [hrun, ite_eq_right (by rw [h3]; scalar_tac)]
            apply WP.spec_mono (c_comment_end_loop_spec cfg s hs d1 p2 (by scalar_tac)
              (by scalar_tac) { st with pos := p1.val + 1, xcdepth := st.xcdepth - 1 } h1
              (by simp; scalar_tac) (by simp; scalar_tac) h4)
            intro r hr
            split at hr
            · exact ⟨by scalar_tac, hr.2⟩
            · exact hr
        · next hb3 =>
          rw [ite_eq_right hb3] at hrun
          rw [hrun]
          apply WP.spec_mono (c_comment_end_loop_spec cfg s hs depth p1 (by scalar_tac)
            (by scalar_tac) { st with pos := p1.val } h1 rfl h3 h4)
          intro r hr
          split at hr
          · exact ⟨by scalar_tac, hr.2⟩
          · exact hr
      · next hb2 =>
        -- Any other byte
        step as ⟨p1, hp1⟩
        rw [run_xc_inside h1 (by simpa [h2] using hlt)
          (by simp only [h2, xcinside_byte]; simp [hb, hb2])]
        apply WP.spec_mono (c_comment_end_loop_spec cfg s hs depth p1 (by scalar_tac) (by scalar_tac)
          { st with pos := st.pos + 1 } h1 (by simp; scalar_tac) h3 h4)
        intro r hr
        split at hr
        · exact ⟨by scalar_tac, hr.2⟩
        · exact hr
  · simp only [get_eq, bind_ok, List.getElem?_eq_none (show s.val.length ≤ pos.val by omega),
      branch_none, from_residual_none, WP.spec_ok]
    have he : pos.val = s.val.length := by omega
    rw [run_eof (by simp; omega) (by rw [eofAction, h1])]
    simp [after, yyerror, St.raise, siteAt, h2, h4, he]
termination_by s.val.length - pos.val
decreasing_by all_goals scalar_decr_tac

theorem non_newline_eq (b : U8) : non_newline.has b = !newline.has b := by
  revert b; each_byte

/-- `comments::line_end` -/
theorem line_end_spec (s : Slice U8) (pos : Usize) (hs : s.val.length ≤ 2 ^ 30) :
    comments.line_end s pos
      ⦃ r => r.val = pos.val + span non_newline.has (s.val.drop pos.val) ⦄ := by
  unfold comments.line_end comments.line_end_loop
  by_cases hlt : pos.val < s.val.length
  · reads [getElem?_eq_byteAt hlt, Classes.is_newline_eq]
    split
    · next hb =>
      rw [WP.spec_ok, span_drop_eq_zero (fun _ => by rw [non_newline_eq, hb]; rfl)]; rfl
    · next hb =>
      step as ⟨p1, hp1⟩
      apply WP.spec_mono (line_end_spec s p1 hs)
      intro r hr
      have : non_newline.has (byteAt s.val pos.val) = true := by
        rw [non_newline_eq]; simpa using hb
      rw [hr, hp1, span_drop hlt, this]; simp only [ite_true]; omega
  · reads [List.getElem?_eq_none (show s.val.length ≤ pos.val by omega)]
    rw [WP.spec_ok, span_drop_of_le (by omega)]; rfl
termination_by s.val.length - pos.val
decreasing_by scalar_decr_tac

/-- No white space and no comment starts at `i`. -/
structure NoBlank (src : List U8) (i : Nat) : Prop where
  space : space.has (byteAt src i) = false
  line : ¬ (byteAt src i = 45#u8 ∧ byteAt src (i + 1) = 45#u8)
  comment : ¬ (byteAt src i = 47#u8 ∧ byteAt src (i + 1) = 42#u8)

theorem yyerror_eq (s : Slice U8) (site : site.Site) (m : Str) (loc e : Usize)
    (h1 : loc.val < 2 ^ 32) (h2 : e.val < 2 ^ 32) :
    lexer.yyerror s site m loc e = ok (Diag.yyerror site s.val m loc.val e.val) := by
  have h3 : (UScalar.cast .U32 loc).val = loc.val := by
    rw [UScalar.cast_val_eq]; exact Nat.mod_eq_of_lt h1
  have h4 : (UScalar.cast .U32 e).val = e.val := by
    rw [UScalar.cast_val_eq]; exact Nat.mod_eq_of_lt h2
  simp only [lexer.yyerror, diag.scanner_yyerror, lift_eq, bind_ok, h3, h4]

theorem L483_eq : site.table.scan_l.L483 = ok 96#u16 := by unfold site.table.scan_l.L483; rfl

/-- `comments::whitespace_and_comments_end` -/
theorem whitespace_and_comments_end_spec (cfg : config.LexConfig) (s : Slice U8)
    (hs : s.val.length ≤ 2 ^ 30) (pos : Usize) (hp : pos.val ≤ s.val.length) (st : St)
    (hst : Idle st pos.val) :
    comments.whitespace_and_comments_end s pos ⦃ r =>
      match r with
      | .Ok e => pos.val ≤ e.val ∧ e.val ≤ s.val.length ∧ NoBlank s.val e.val ∧
          ∃ st', Idle st' e.val ∧ run ⟨cfg, s.val⟩ st = run ⟨cfg, s.val⟩ st'
      | .Err err => run ⟨cfg, s.val⟩ st = some ⟨.Err err, []⟩ ⦄ := by
  unfold comments.whitespace_and_comments_end comments.whitespace_and_comments_end_loop
  obtain ⟨h1, h2, h3⟩ := hst
  reads [Classes.is_space_eq]
  split
  · next hb =>
    -- A space
    have hlt := lt_of_byteAt_ne (l := s.val) (i := pos.val)
      (by rintro h; rw [h] at hb; exact absurd hb (by decide))
    step as ⟨p1, hp1⟩
    rw [run_space h1 (by simpa [h2] using hb)]
    apply WP.spec_mono (whitespace_and_comments_end_spec cfg s hs p1 (by scalar_tac)
      { st with pos := st.pos + 1 } ⟨h1, by simp; scalar_tac, h3⟩)
    intro r hr
    split at hr
    · exact ⟨by scalar_tac, hr.2⟩
    · exact hr
  · next hb =>
    split
    · next hb1 =>
      -- A dash
      have hlt := lt_of_byteAt_ne (l := s.val) (i := pos.val) (by rw [hb1]; decide)
      step as ⟨p1, hp1⟩
      split
      · next hb2 =>
        have hlt1 := lt_of_byteAt_ne (l := s.val) (i := p1.val) (by rw [hb2]; decide)
        step as ⟨p2, hp2⟩
        step with line_end_spec as ⟨p3, hp3⟩
        have hle := add_span_le (l := s.val) non_newline.has (i := p2.val) (by scalar_tac)
        rw [run_line_comment h1 (by simpa [h2] using hb1) (by simpa [h2, ← hp1] using hb2)]
        apply WP.spec_mono (whitespace_and_comments_end_spec cfg s hs p3 (by scalar_tac)
          { st with pos := st.pos + (2 + span non_newline.has (s.val.drop (st.pos + 2))) }
          ⟨h1, by simp only [h2, hp3, hp2]; omega, h3⟩)
        intro r hr
        split at hr
        · exact ⟨by scalar_tac, hr.2⟩
        · exact hr
      · next hb2 =>
        simp only [hb1]
        split
        · next h => exact absurd h (by decide)
        rw [WP.spec_ok]
        refine ⟨le_refl _, hp, ⟨by simpa using hb, ?_, ?_⟩, st, ⟨h1, h2, h3⟩, rfl⟩
        · rintro ⟨-, h⟩; exact hb2 (by rw [hp1]; exact h)
        · rintro ⟨h, -⟩; rw [hb1] at h; exact absurd h (by decide)
    · next hb1 =>
      split
      · next hb2 =>
        -- A slash
        have hlt := lt_of_byteAt_ne (l := s.val) (i := pos.val) (by rw [hb2]; decide)
        step as ⟨p1, hp1⟩
        split
        · next hb3 =>
          have hlt1 := lt_of_byteAt_ne (l := s.val) (i := p1.val) (by rw [hb3]; decide)
          rw [run_xcstart h1 (by simpa [h2] using hb2) (by simpa [h2, ← hp1] using hb3)]
          unfold comments.c_comment_end
          simp only [Std.bind_assoc]
          step as ⟨p2, hp2⟩
          step with c_comment_end_loop_spec cfg s hs 0#u32 p2 (by scalar_tac) (by scalar_tac)
            { st with pos := st.pos + 2, yylloc := st.pos, xcdepth := 0, start := .xc } rfl
            (by simp; scalar_tac) rfl h3 as ⟨o, ho⟩
          rcases isNone_eq o with h | ⟨e, h⟩
          · subst h
            have hl : (Slice.len s).val < 2 ^ 32 := by simp; omega
            simp only [L483_eq, bind_ok, yyerror_eq s _ _ pos (Slice.len s) (by omega) hl,
              WP.spec_ok]
            simp only at ho
            rw [ho]
            simp [h2]
          · subst h
            simp only at ho
            obtain ⟨ho1, ho2, st', hst', hrun⟩ := ho
            rw [hrun]
            have hlt : pos.val < e.val := by scalar_tac
            apply WP.spec_mono (whitespace_and_comments_end_spec cfg s hs e ho2 st' hst')
            intro r hr
            split at hr
            · exact ⟨le_trans (Nat.le_of_lt hlt) hr.1, hr.2⟩
            · exact hr
        · next hb3 =>
          rw [WP.spec_ok]
          refine ⟨le_refl _, hp, ⟨by simpa using hb, ?_, ?_⟩, st, ⟨h1, h2, h3⟩, rfl⟩
          · rintro ⟨h, -⟩; exact hb1 h
          · rintro ⟨-, h⟩; exact hb3 (by rw [hp1]; exact h)
      · next hb2 =>
        rw [WP.spec_ok]
        refine ⟨le_refl _, hp, ⟨by simpa using hb, ?_, ?_⟩, st, ⟨h1, h2, h3⟩, rfl⟩
        · rintro ⟨h, -⟩; exact hb1 h
        · rintro ⟨h, -⟩; exact hb2 h
termination_by s.val.length - pos.val
decreasing_by all_goals scalar_decr_tac

/-- `Lexer::skip_whitespace_and_comments`: what comes next is a token's first
byte, or the end, and the machine gets there; or it reports the comment that
does not end. -/
theorem skip_whitespace_and_comments_spec (self : lexer.Lexer)
    (hs : (text self).length ≤ 2 ^ 30) (hp : self.pos.val ≤ (text self).length) :
    comments.Lexer.skip_whitespace_and_comments self ⦃ (r, self') =>
      match r with
      | .Ok _ => self'.src = self.src ∧ self'.cfg = self.cfg ∧ self.pos.val ≤ self'.pos.val ∧
          self'.pos.val ≤ (text self).length ∧ NoBlank (text self) self'.pos.val ∧
          ∀ o, Answers (ctx self) self'.pos.val o → Answers (ctx self) self.pos.val o
      | .Err err => Answers (ctx self) self.pos.val ⟨.Err err, []⟩ ⦄ := by
  unfold comments.Lexer.skip_whitespace_and_comments
  have key := fun st hst =>
    whitespace_and_comments_end_spec self.cfg (strBytes self.src) hs self.pos hp st hst
  obtain ⟨r, hr, -⟩ := ok_of_spec (key { pos := self.pos.val } ⟨rfl, rfl, rfl⟩)
  simp only [hr, WP.spec_ok] at key
  reads [bytes_eq, hr]
  cases r with
  | Ok e =>
    reads [WP.spec_ok]
    have h := key { pos := self.pos.val } ⟨rfl, rfl, rfl⟩
    refine ⟨rfl, rfl, h.1, h.2.1, h.2.2.1, ?_⟩
    intro o ho st h1 h2 h3
    obtain ⟨-, -, -, st', hst', hrun⟩ := key st ⟨h1, h2, h3⟩
    show run ⟨self.cfg, text self⟩ st = _
    rw [text, hrun]
    exact ho st' hst'.start hst'.pos hst'.notices
  | Err err =>
    reads [WP.spec_ok]
    intro st h1 h2 h3
    exact key st ⟨h1, h2, h3⟩

end ScanL
