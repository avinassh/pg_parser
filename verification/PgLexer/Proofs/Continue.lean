/-
A string that goes on after a newline: scan.l's `<xqs>` state, and
`strings::quote_continue`.

After a quote that may end a string, flex looks for `{quotecontinue}`: white
space with a newline in it, and another quote. The port looks for the same with
two loops. Here the loops walk through the states of flex's automaton.
-/
import PgLexer.Proofs.Comments
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL

/-! ### Sets of states -/

/-- Does each byte with the property `p` lead from each state of `S` to one of
`T`? -/
def leads (S : List Alive) (p : U8 → Bool) (T : List Alive) : Bool :=
  S.all fun a => (List.range 256).all fun n =>
    !p ⟨BitVec.ofNat 8 n⟩ || T.contains (a.next n)

variable {S T : List Alive} {p : U8 → Bool} {a : Alive} {src : List U8} {i k : Nat}

theorem mem_of_leads (h : leads S p T = true) (ha : a ∈ S) {c : U8} (hc : p c = true) :
    a.next c.val ∈ T := by
  simp only [leads, List.all_eq_true] at h
  have := h a ha c.val (by simp [List.mem_range]; scalar_tac)
  rw [Classes.ofNat_val] at this
  simpa [hc] using this

/-- One byte. -/
theorem scan_leads (h : leads S p T = true) (ha : a ∈ S) (hlt : i < src.length)
    (hp : p (byteAt src i) = true) (best : Option (Nat × Nat)) (n : Nat) :
    ∃ a' ∈ T, ∃ best', scan a best n (src.drop i) =
      scan a' best' (n + 1) (src.drop (i + 1)) :=
  ⟨_, mem_of_leads h ha hp, _, scan_byte_in hlt best n⟩

/-- As many bytes as have the property. -/
theorem scan_leads_span (h : leads S p S = true) (ha : a ∈ S) (best : Option (Nat × Nat))
    (n : Nat) : ∃ a' ∈ S, ∃ best', scan a best n (src.drop i) =
      scan a' best' (n + span p (src.drop i)) (src.drop (i + span p (src.drop i))) := by
  induction hm : src.length - i generalizing i a best n with
  | zero => rw [span_drop_of_le (by omega)]; exact ⟨a, ha, best, rfl⟩
  | succ m ih =>
    rw [span_drop (by omega)]
    split
    · next hp =>
      obtain ⟨a1, ha1, best1, h1⟩ := scan_leads h ha (by omega) hp best n
      obtain ⟨a2, ha2, best2, h2⟩ := ih ha1 best1 (n + 1) (i := i + 1) (by omega)
      refine ⟨a2, ha2, best2, ?_⟩
      rw [h1, h2]; congr 1
      · omega
      · congr 1; omega
    · exact ⟨a, ha, best, rfl⟩

/-- The end: each byte with the property ends all the rules, and in each state
rule `k` matches. -/
def ends (S : List Alive) (p : U8 → Bool) (k : Nat) : Bool :=
  leads S p [[]] && S.all fun a => a.accept == some k

theorem scan_ends (h : ends S p k = true) (ha : a ∈ S)
    (hp : i < src.length → p (byteAt src i) = true) (best : Option (Nat × Nat)) (n : Nat) :
    scan a best n (src.drop i) = some (k, n) := by
  simp only [ends, Bool.and_eq_true, List.all_eq_true, beq_iff_eq] at h
  by_cases hlt : i < src.length
  · have := mem_of_leads h.1 ha (hp hlt)
    rw [scan_byte_in hlt, List.mem_singleton.1 this, scan_nil_alive, h.2 a ha]; rfl
  · rw [List.drop_eq_nil_of_le (by omega), scan, h.2 a ha]; rfl

/-! ### The states of `<xqs>` -/

/-- Before the newline: nothing yet, or white space. -/
def start0 : Alive := Start.xqs.after []
def blanks : List Alive := [Start.xqs.after [32], Start.xqs.after [32, 32]]
/-- A dash. -/
def dash : List Alive := [Start.xqs.after [45], Start.xqs.after [32, 45]]
/-- In a comment. -/
def inComment : List Alive := [Start.xqs.after [45, 45], Start.xqs.after [45, 45, 32],
  Start.xqs.after [45, 45, 45], Start.xqs.after [45, 45, 45, 45]]
/-- After the newline: white space. -/
def blanksN : List Alive := [Start.xqs.after [10], Start.xqs.after [13], Start.xqs.after [10, 32]]
def dashN : List Alive := [Start.xqs.after [10, 45]]
def inCommentN : List Alive := [Start.xqs.after [10, 45, 45], Start.xqs.after [10, 45, 45, 32],
  Start.xqs.after [10, 45, 45, 45], Start.xqs.after [10, 45, 45, 45, 45]]
/-- After the quote. -/
def quoteN : List Alive := [Start.xqs.after [10, 39]]
/-- A byte that is not white space. -/
def otherS : List Alive := [Start.xqs.after [39]]

/-- White space, but not a newline. -/
def nnSpace (b : U8) : Bool := non_newline_space.has b
def isNl (b : U8) : Bool := newline.has b
def isDash (b : U8) : Bool := b == 45#u8
def notDash (b : U8) : Bool := b != 45#u8
/-- A byte that cannot come before the newline. -/
def stops (b : U8) : Bool := !space.has b && b != 45#u8
/-- A byte that cannot come after it. -/
def stopsN (b : U8) : Bool := !space.has b && b != 45#u8 && b != 39#u8

theorem to_blanks : leads (start0 :: blanks) nnSpace blanks = true := by decide +kernel
theorem to_dash : leads (start0 :: blanks) isDash dash = true := by decide +kernel
theorem to_other : leads [start0] stops otherS = true := by decide +kernel
theorem blanks_end : ends blanks stops 1 = true := by decide +kernel
theorem dash_end : ends dash notDash 1 = true := by decide +kernel
theorem to_comment : leads dash isDash inComment = true := by decide +kernel
theorem in_comment : leads inComment non_newline.has inComment = true := by decide +kernel
theorem to_newline : leads (start0 :: blanks ++ inComment) isNl blanksN = true := by decide +kernel
theorem comment_accept : ends inComment (fun _ => false) 1 = true := by decide +kernel
theorem other_end : ends otherS (fun _ => true) 2 = true := by decide +kernel
theorem to_blanksN : leads blanksN space.has blanksN = true := by decide +kernel
theorem to_dashN : leads blanksN isDash dashN = true := by decide +kernel
theorem to_quoteN : leads blanksN (· == 39#u8) quoteN = true := by decide +kernel
theorem blanksN_end : ends blanksN stopsN 1 = true := by decide +kernel
theorem dashN_end : ends dashN notDash 1 = true := by decide +kernel
theorem to_commentN : leads dashN isDash inCommentN = true := by decide +kernel
theorem in_commentN : leads inCommentN non_newline.has inCommentN = true := by decide +kernel
theorem commentN_newline : leads inCommentN isNl blanksN = true := by decide +kernel
theorem commentN_accept : ends inCommentN (fun _ => false) 1 = true := by decide +kernel
theorem quoteN_end : ends quoteN (fun _ => true) 0 = true := by decide +kernel

/-- The string ends: flex chooses another rule, and a match that is not empty. -/
def NotContinued (o : Option (Nat × Nat)) : Prop :=
  ∃ k n, o = some (k, n) ∧ (k = 1 ∨ k = 2) ∧ 0 < n

/-! ### The loops -/

theorem nl_iff (b : U8) : newline.has b = !non_newline.has b := by revert b; each_byte
theorem space_split (b : U8) : space.has b = (nnSpace b || isNl b) := by revert b; each_byte
theorem zero_stops : stops 0#u8 = true ∧ stopsN 0#u8 = true := by decide +kernel

/-- `strings::quote_after_special_whitespace`, once flex has seen the newline and
`n` bytes in all. -/
theorem quote_after_special_whitespace_spec (s : Slice U8) (hs : s.val.length ≤ 2 ^ 30)
    (pos : Usize) (_hp : pos.val ≤ s.val.length) (a : Alive) (ha : a ∈ blanksN)
    (best : Option (Nat × Nat)) (n : Nat) (hn : 0 < n) :
    strings.quote_after_special_whitespace_loop s pos ⦃ r =>
      match r with
      | some e => pos.val < e.val ∧ e.val ≤ s.val.length ∧
          scan a best n (s.val.drop pos.val) = some (0, n + (e.val - pos.val))
      | none => NotContinued (scan a best n (s.val.drop pos.val)) ⦄ := by
  unfold strings.quote_after_special_whitespace_loop
  reads [Classes.is_space_eq]
  split
  · next hb =>
    -- White space.
    have hlt := lt_of_byteAt_ne (l := s.val) (i := pos.val)
      (by rintro h; rw [h] at hb; exact absurd hb (by decide))
    step as ⟨p1, hp1⟩
    obtain ⟨a1, ha1, best1, h1⟩ := scan_leads to_blanksN ha hlt hb best n
    refine WP.spec_mono (quote_after_special_whitespace_spec s hs p1 (by omega) a1 ha1 best1 (n + 1)
      (by omega)) fun r hr => ?_
    rw [h1]
    rw [hp1] at hr
    split at hr
    · refine ⟨by omega, hr.2.1, ?_⟩
      rw [hr.2.2]; congr 2; omega
    · exact hr
  · next hb =>
    split
    · next hd =>
      have hlt := lt_of_byteAt_ne (l := s.val) (i := pos.val) (by rw [hd]; decide)
      obtain ⟨a1, ha1, best1, h1⟩ := scan_leads to_dashN ha hlt (by rw [hd]; decide) best n
      step as ⟨p1, hp1⟩
      split
      · next hd1 =>
        -- A comment, to the end of its line.
        rw [hp1] at hd1
        have hlt1 := lt_of_byteAt_ne (l := s.val) (i := pos.val + 1) (by rw [hd1]; decide)
        obtain ⟨a2, ha2, best2, h2⟩ := scan_leads to_commentN ha1 hlt1 (by rw [hd1]; decide) best1 (n + 1)
        obtain ⟨a3, ha3, best3, h3⟩ := scan_leads_span (i := pos.val + 2) (src := s.val) in_commentN ha2 best2 (n + 2)
        step as ⟨p2, hp2⟩
        step with line_end_spec as ⟨e, he⟩
        have hle := add_span_le (l := s.val) (i := pos.val + 2) non_newline.has (by omega)
        rw [hp2] at he
        rw [h1, h2]
        rw [show pos.val + 1 + 1 = pos.val + 2 from rfl, show n + 1 + 1 = n + 2 from rfl, h3, ← he]
        split
        · next hge =>
          rw [WP.spec_ok, scan_ends commentN_accept ha3 (fun h => by scalar_tac)]
          exact ⟨_, _, rfl, .inl rfl, by omega⟩
        · next hge =>
          have hlt3 : e.val < s.val.length := by scalar_tac
          have hnl : isNl (byteAt s.val e.val) = true := by
            have := byteAt_span (l := s.val) (i := pos.val + 2) (p := non_newline.has) (by omega)
            rw [← he] at this
            rw [isNl, nl_iff, this]; rfl
          obtain ⟨a4, ha4, best4, h4⟩ := scan_leads commentN_newline ha3 hlt3 hnl best3
            (n + 2 + span non_newline.has (s.val.drop (pos.val + 2)))
          step as ⟨p3, hp3⟩
          refine WP.spec_mono (quote_after_special_whitespace_spec s hs p3 (by omega) a4 ha4 best4
            (n + 2 + span non_newline.has (s.val.drop (pos.val + 2)) + 1) (by omega)) fun r hr => ?_
          rw [h4]
          rw [hp3] at hr
          split at hr
          · refine ⟨by omega, hr.2.1, ?_⟩
            rw [hr.2.2]; congr 2; omega
          · exact hr
      · next hd1 =>
        rw [hp1] at hd1
        rw [ite_eq_right (by rw [hd]; decide), WP.spec_ok, h1,
          scan_ends dashN_end ha1 (fun _ => by simpa [notDash] using hd1)]
        exact ⟨_, _, rfl, .inl rfl, by omega⟩
    · next hd =>
      split
      · next hq =>
        -- The quote.
        have hlt := lt_of_byteAt_ne (l := s.val) (i := pos.val) (by rw [hq]; decide)
        obtain ⟨a1, ha1, best1, h1⟩ := scan_leads to_quoteN ha hlt (by rw [hq]; decide) best n
        step as ⟨p1, hp1⟩
        refine ⟨by omega, by omega, ?_⟩
        rw [h1, scan_ends quoteN_end ha1 (fun _ => rfl)]
        congr 2; omega
      · next hq =>
        rw [WP.spec_ok, scan_ends blanksN_end ha (fun _ => by
          have hb : space.has (byteAt s.val pos.val) = false := by simpa using hb
          simp [stopsN, hb, hd, hq])]
        exact ⟨_, _, rfl, .inl rfl, hn⟩
termination_by s.val.length - pos.val
decreasing_by
  all_goals scalar_decr_tac

/-- What flex has seen before the newline, `n` bytes of it, when it is at `i`. -/
def Before (src : List U8) (i n : Nat) (a : Alive) : Prop :=
  (n = 0 ∧ a = start0) ∨ (0 < n ∧ a ∈ blanks) ∨
    (0 < n ∧ a ∈ inComment ∧ (i < src.length → isNl (byteAt src i) = true))

theorem Before.mem (h : Before src i k a) : a ∈ start0 :: blanks ++ inComment := by
  rcases h with ⟨-, rfl⟩ | ⟨-, h⟩ | ⟨-, h, -⟩
  · simp
  · simp [h]
  · simp [h]

/-- At a byte that is no newline, flex is not at the end of a comment. -/
theorem Before.not_comment (h : Before src i k a) (hlt : i < src.length)
    (hb : isNl (byteAt src i) = false) : a ∈ start0 :: blanks := by
  rcases h with ⟨-, rfl⟩ | ⟨-, h⟩ | ⟨-, -, h⟩
  · simp
  · simp [h]
  · rw [h hlt] at hb; cases hb

/-- `strings::non_newline_whitespace_end`, once flex has seen `n` bytes. -/
theorem non_newline_whitespace_end_spec (s : Slice U8) (hs : s.val.length ≤ 2 ^ 30)
    (pos : Usize) (hp : pos.val ≤ s.val.length) (a : Alive) (best : Option (Nat × Nat)) (n : Nat)
    (ha : Before s.val pos.val n a) :
    strings.non_newline_whitespace_end_loop s pos ⦃ e =>
      pos.val ≤ e.val ∧ e.val ≤ s.val.length ∧
      nnSpace (byteAt s.val e.val) = false ∧
      ¬ (byteAt s.val e.val = 45#u8 ∧ byteAt s.val (e.val + 1) = 45#u8) ∧
      ∃ a' best', Before s.val e.val (n + (e.val - pos.val)) a' ∧
        scan a best n (s.val.drop pos.val) =
          scan a' best' (n + (e.val - pos.val)) (s.val.drop e.val) ⦄ := by
  unfold strings.non_newline_whitespace_end_loop
  reads [Classes.is_non_newline_space_eq]
  split
  · next hb =>
    have hlt := lt_of_byteAt_ne (l := s.val) (i := pos.val)
      (by rintro h; rw [h] at hb; exact absurd hb (by decide))
    have hnl : isNl (byteAt s.val pos.val) = false := by
      have : ∀ b : U8, non_newline_space.has b = true → isNl b = false := by each_byte
      exact this _ hb
    step as ⟨p1, hp1⟩
    obtain ⟨a1, ha1, best1, h1⟩ := scan_leads to_blanks (ha.not_comment hlt hnl) hlt hb best n
    refine WP.spec_mono (non_newline_whitespace_end_spec s hs p1 (by omega) a1 best1 (n + 1)
      (.inr (.inl ⟨by omega, ha1⟩))) fun r hr => ?_
    obtain ⟨h2, h3, h4, h5, a2, best2, h6, h7⟩ := hr
    refine ⟨by omega, h3, h4, h5, a2, best2, ?_, ?_⟩
    · rw [show n + (r.val - pos.val) = n + 1 + (r.val - p1.val) by omega]; exact h6
    · rw [h1, ← hp1, h7]; congr 1; omega
  · next hb =>
    have hb : nnSpace (byteAt s.val pos.val) = false := by simpa [nnSpace] using hb
    split
    · next hd =>
      have hlt := lt_of_byteAt_ne (l := s.val) (i := pos.val) (by rw [hd]; decide)
      step as ⟨p1, hp1⟩
      split
      · next hd1 =>
        rw [hp1] at hd1
        have hlt1 := lt_of_byteAt_ne (l := s.val) (i := pos.val + 1) (by rw [hd1]; decide)
        obtain ⟨a1, ha1, best1, h1⟩ := scan_leads to_dash
          (ha.not_comment hlt (by rw [hd]; decide)) hlt (by rw [hd]; decide) best n
        obtain ⟨a2, ha2, best2, h2⟩ := scan_leads to_comment ha1 hlt1 (by rw [hd1]; decide) best1 (n + 1)
        obtain ⟨a3, ha3, best3, h3⟩ := scan_leads_span (i := pos.val + 2) (src := s.val) in_comment ha2 best2 (n + 2)
        step as ⟨p2, hp2⟩
        step with line_end_spec as ⟨e, he⟩
        have hle := add_span_le (l := s.val) (i := pos.val + 2) non_newline.has (by omega)
        rw [hp2] at he
        have hb3 : Before s.val e.val (n + 2 + span non_newline.has (s.val.drop (pos.val + 2))) a3 := by
          refine .inr (.inr ⟨by omega, ha3, fun hlt3 => ?_⟩)
          have := byteAt_span (l := s.val) (i := pos.val + 2) (p := non_newline.has) (by omega)
          rw [← he] at this
          rw [isNl, nl_iff, this]; rfl
        refine WP.spec_mono (non_newline_whitespace_end_spec s hs e (by omega) a3 best3 _ hb3)
          fun r hr => ?_
        obtain ⟨h4, h5, h6, h7, a4, best4, h8, h9⟩ := hr
        have hn : n + (r.val - pos.val) =
            n + 2 + span non_newline.has (s.val.drop (pos.val + 2)) + (r.val - e.val) := by omega
        refine ⟨by omega, h5, h6, h7, a4, best4, ?_, ?_⟩
        · rw [hn]; exact h8
        · rw [h1, h2, hn, ← h9, he]; exact h3
      · next hd1 =>
        rw [hp1] at hd1
        rw [WP.spec_ok]
        exact ⟨le_refl _, hp, hb, fun h => hd1 h.2, a, best, by simpa using ha, by simp⟩
    · next hd =>
      rw [WP.spec_ok]
      exact ⟨le_refl _, hp, hb, fun h => hd h.1, a, best, by simpa using ha, by simp⟩
termination_by s.val.length - pos.val
decreasing_by
  all_goals scalar_decr_tac

/-- `strings::quote_continue`, at `pos`, just after a quote. -/
theorem quote_continue_spec (s : Slice U8) (hs : s.val.length ≤ 2 ^ 30) (pos : Usize)
    (hp : pos.val ≤ s.val.length) :
    strings.quote_continue s pos ⦃ r =>
      match r with
      | some e => pos.val < e.val ∧ e.val ≤ s.val.length ∧
          choice .xqs s.val pos.val = some (0, e.val - pos.val)
      | none => s.val.length ≤ pos.val ∨ NotContinued (choice .xqs s.val pos.val) ⦄ := by
  unfold strings.quote_continue
  step with non_newline_whitespace_end_spec s hs pos hp start0 none 0 (.inl ⟨rfl, rfl⟩)
    as ⟨e, h1, h2, h3, h4, a, best, h5, h6⟩
  have hc : choice .xqs s.val pos.val =
      scan a best (0 + (e.val - pos.val)) (s.val.drop e.val) := h6
  reads [Classes.is_newline_eq]
  split
  · next hnl =>
    -- The newline.
    have hlt := lt_of_byteAt_ne (l := s.val) (i := e.val)
      (by rintro h; rw [h] at hnl; exact absurd hnl (by decide))
    obtain ⟨a1, ha1, best1, h7⟩ := scan_leads to_newline h5.mem hlt hnl best (0 + (e.val - pos.val))
    step as ⟨p1, hp1⟩
    refine WP.spec_mono (quote_after_special_whitespace_spec s hs p1 (by omega) a1 ha1 best1
      (0 + (e.val - pos.val) + 1) (by omega)) fun r hr => ?_
    rw [hc, h7, ← hp1]
    split at hr
    · refine ⟨by omega, hr.2.1, ?_⟩
      rw [hr.2.2]; congr 2; omega
    · exact .inr hr
  · next hnl =>
    have hnl : isNl (byteAt s.val e.val) = false := by simpa [isNl] using hnl
    rw [WP.spec_ok]
    show _ ∨ _
    rw [hc]
    by_cases hlt : e.val < s.val.length
    · -- Some other byte.
      have ha := h5.not_comment hlt hnl
      have hsp : space.has (byteAt s.val e.val) = false := by rw [space_split, h3, hnl]; rfl
      by_cases hd : byteAt s.val e.val = 45#u8
      · obtain ⟨a1, ha1, best1, h7⟩ := scan_leads to_dash ha hlt (by rw [hd]; decide) best
          (0 + (e.val - pos.val))
        rw [h7, scan_ends dash_end ha1 (fun _ => by simpa [notDash] using fun h => h4 ⟨hd, h⟩)]
        exact .inr ⟨_, _, rfl, .inl rfl, by omega⟩
      · have hst : stops (byteAt s.val e.val) = true := by simp [stops, hsp, hd]
        rcases h5 with ⟨h8, rfl⟩ | ⟨h8, h9⟩ | ⟨-, -, h9⟩
        · obtain ⟨a1, ha1, best1, h7⟩ := scan_leads to_other (List.mem_singleton.2 rfl) hlt hst best
            (0 + (e.val - pos.val))
          rw [h7, scan_ends other_end ha1 (fun _ => rfl)]
          exact .inr ⟨_, _, rfl, .inr rfl, by omega⟩
        · rw [scan_ends blanks_end h9 (fun _ => hst)]
          exact .inr ⟨_, _, rfl, .inl rfl, h8⟩
        · rw [h9 hlt] at hnl; cases hnl
    · -- The end of the input.
      rcases h5 with ⟨h8, rfl⟩ | ⟨h8, h9⟩ | ⟨h8, h9, -⟩
      · exact .inl (by omega)
      · rw [scan_ends blanks_end h9 (fun h => absurd h hlt)]
        exact .inr ⟨_, _, rfl, .inl rfl, h8⟩
      · rw [scan_ends comment_accept h9 (fun h => absurd h hlt)]
        exact .inr ⟨_, _, rfl, .inl rfl, h8⟩

end ScanL
