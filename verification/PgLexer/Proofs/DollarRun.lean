/-
Dollar-quoted strings as scan.l's machine reads them: what flex chooses at a
`$`, and the run through the body of a string to its closing delimiter.
-/
import PgLexer.Proofs.Token
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL.Dollar

variable {src : List U8} {i : Nat}

/-! ### What flex chooses at a `$` -/

/-- The end of the tag `({dolq_start}{dolq_cont}*)?` at `i`. -/
def tagEnd (src : List U8) (i : Nat) : Nat :=
  if dolq_start.has (byteAt src i) then i + 1 + span dolq_cont.has (src.drop (i + 1)) else i

/-- What is left of `{dolqdelim}`, which is rule `kd`, and of `{dolqfailed}`,
rule `kf`, inside a tag. -/
def tagState (kd kf : Nat) : Alive :=
  [(kd, .seq (.star dolq_cont) (.cls false [(36, 36)])), (kf, .star dolq_cont)]

/-- Do the rules `a`, which are left after a `$`, choose between `{dolqdelim}`,
`{dolqfailed}` and the rule `ko` for the `$` alone, unless the next byte is
without the property `p`? -/
def atDollar (a : Alive) (kd kf ko : Nat) (p : U8 → Bool) : Bool :=
  a.accept == some ko && (tagState kd kf).accept == some kf &&
  (List.range 256).all fun n =>
    let b : U8 := ⟨BitVec.ofNat 8 n⟩
    (if dolq_start.has b then a.next n == tagState kd kf
      else if n == 36 then a.next n == [(kd, .eps)]
      else !p b || (a.next n).isEmpty) &&
    (if dolq_cont.has b then (tagState kd kf).next n == tagState kd kf
      else if n == 36 then (tagState kd kf).next n == [(kd, .eps)]
      else ((tagState kd kf).next n).isEmpty)

theorem atDollar_initial : atDollar (Start.initial.after [36]) 8 9 40 (!decdigit.has ·) = true := by
  decide +kernel

theorem atDollar_xdolq : atDollar (Start.xdolq.after [36]) 0 2 3 (fun _ => true) = true := by
  decide +kernel

theorem scan_eps (k : Nat) (best : Option (Nat × Nat)) (n : Nat) (w : List U8) :
    scan [(k, .eps)] best n w = some (k, n) := by
  cases w <;> simp [scan, Alive.accept, Alive.next, Re.nullable, Re.der]

/-- What `atDollar` says of one byte. -/
theorem atDollar_byte {a : Alive} {kd kf ko : Nat} {p : U8 → Bool}
    (h : atDollar a kd kf ko p = true) (b : U8) :
    a.accept = some ko ∧ (tagState kd kf).accept = some kf ∧
    (dolq_start.has b = true → a.next b.val = tagState kd kf) ∧
    (b = 36#u8 → a.next b.val = [(kd, .eps)]) ∧
    (dolq_start.has b = false → b ≠ 36#u8 → p b = true → a.next b.val = []) ∧
    (dolq_cont.has b = true → (tagState kd kf).next b.val = tagState kd kf) ∧
    (b = 36#u8 → (tagState kd kf).next b.val = [(kd, .eps)]) ∧
    (dolq_cont.has b = false → b ≠ 36#u8 → (tagState kd kf).next b.val = []) := by
  simp only [atDollar, Bool.and_eq_true, beq_iff_eq, List.all_eq_true] at h
  obtain ⟨⟨h1, h2⟩, h3⟩ := h
  have h3 := h3 b.val (by simp [List.mem_range]; scalar_tac)
  simp only [Classes.ofNat_val] at h3
  have h36 : b = 36#u8 ↔ b.val = 36 := by rw [← val_eq]; rfl
  obtain ⟨h4, h5⟩ := h3
  refine ⟨h1, h2, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro hb; simpa [hb] using h4
  · intro hb; subst hb; simpa [show dolq_start.has 36#u8 = false by decide] using h4
  · intro hb hne hp
    simpa [hb, hp, mt h36.2 hne] using h4
  · intro hb; simpa [hb] using h5
  · intro hb; subst hb; simpa [show dolq_cont.has 36#u8 = false by decide] using h5
  · intro hb hne; simpa [hb, mt h36.2 hne] using h5

/-- In a tag: `{dolqdelim}` if a `$` ends it, or else `{dolqfailed}`. -/
theorem scan_tag {a : Alive} {kd kf ko : Nat} {p : U8 → Bool}
    (h : atDollar a kd kf ko p = true) (best : Option (Nat × Nat)) (n : Nat) :
    scan (tagState kd kf) best n (src.drop i) =
      if byteAt src (i + span dolq_cont.has (src.drop i)) = 36#u8 then
        some (kd, n + span dolq_cont.has (src.drop i) + 1)
      else some (kf, n + span dolq_cont.has (src.drop i)) := by
  rw [scan_while dolq_cont.has (atDollar_byte h 0#u8).2.1
    (fun c hc => (atDollar_byte h c).2.2.2.2.2.1 hc) best none, List.drop_drop]
  by_cases hlt : i + span dolq_cont.has (src.drop i) < src.length
  · obtain ⟨-, h2, -, -, -, -, h3, h4⟩ :=
      atDollar_byte h (byteAt src (i + span dolq_cont.has (src.drop i)))
    rw [scan_byte_in hlt, h2]
    split
    · next hb => rw [h3 hb, scan_eps]
    · next hb => rw [h4 (byteAt_span hlt) hb, scan_nil_alive]; rfl
  · have hl : src.length ≤ i + span dolq_cont.has (src.drop i) := by omega
    rw [byteAt_of_le hl, List.drop_eq_nil_of_le hl, scan, (atDollar_byte h 0#u8).2.1]
    rfl

/-- At a `$`, in INITIAL and in `xdolq`. -/
theorem choice_dollar {s : Start} {kd kf ko : Nat} {p : U8 → Bool}
    (h : atDollar (s.after [36]) kd kf ko p = true) (h0 : byteAt src i = 36#u8)
    (h1 : p (byteAt src (i + 1)) = true) :
    choice s src i =
      if byteAt src (tagEnd src (i + 1)) = 36#u8 then some (kd, tagEnd src (i + 1) + 1 - i)
      else if dolq_start.has (byteAt src (i + 1)) then some (kf, tagEnd src (i + 1) - i)
      else some (ko, 1) := by
  obtain ⟨h2, -, h3, h4, h5, -⟩ := atDollar_byte h (byteAt src (i + 1))
  rw [choice, scan_byte h0 (by decide), List.nil_append]
  show scan (s.after [36]) _ _ _ = _
  by_cases hlt : i + 1 < src.length
  · rw [scan_byte_in hlt, h2]
    unfold tagEnd
    by_cases hb : dolq_start.has (byteAt src (i + 1)) = true
    · rw [h3 hb, scan_tag h]
      simp only [hb, ite_true]
      split <;> (congr 2; omega)
    · have hb : dolq_start.has (byteAt src (i + 1)) = false := by simpa using hb
      simp only [hb, Bool.false_eq_true, ite_false]
      split
      · next h36 => rw [h4 h36, scan_eps]; congr 2; omega
      · next h36 => rw [h5 hb h36 h1, scan_nil_alive]; rfl
  · rw [List.drop_eq_nil_of_le (by omega), scan, h2]
    have hb : byteAt src (i + 1) = 0#u8 := byteAt_of_le (by omega)
    simp [tagEnd, hb, show dolq_start.has 0#u8 = false by decide]

/-- `[^$]` -/
def notDollar (b : U8) : Bool := b ≠ 36#u8

theorem choice_inside (hlt : i < src.length) (hb : byteAt src i ≠ 36#u8) :
    choice .xdolq src i = some (1, 1 + span notDollar (src.drop (i + 1))) := by
  rw [choice, scan_byte_in hlt, after_next]
  exact scan_of_loops (S := [Start.xdolq.after [97], Start.xdolq.after [97, 97]])
    (by decide +kernel) (mem_of_enters (p := notDollar) (w := []) (by decide +kernel)
      (by simpa [notDollar] using hb)) _ _ _

/-! ### Tags -/

theorem dolq_cont_ne {b : U8} (h : dolq_cont.has b = true) : b ≠ 36#u8 := by
  rintro rfl; exact absurd h (by decide)

theorem dolq_start_ne {b : U8} (h : dolq_start.has b = true) : b ≠ 36#u8 := by
  rintro rfl; exact absurd h (by decide)

theorem le_tagEnd (src : List U8) (i : Nat) : i ≤ tagEnd src i := by
  unfold tagEnd; split <;> omega

theorem tagEnd_le (h : i ≤ src.length) : tagEnd src i ≤ src.length := by
  unfold tagEnd
  split
  · next hb =>
    have hlt := lt_of_byteAt_ne (l := src) (i := i)
      (by rintro h0; rw [h0] at hb; exact absurd hb (by decide))
    exact add_span_le _ (by omega)
  · exact h

/-- The bytes that a span takes have the property. -/
theorem byteAt_of_lt_span {l : List U8} {p : U8 → Bool} {j : Nat} (i : Nat) (h : i ≤ j)
    (hj : j < i + span p (l.drop i)) : p (byteAt l j) = true := by
  induction hn : j - i generalizing i with
  | zero =>
    obtain rfl : i = j := by omega
    by_contra hp
    rw [span_drop_eq_zero (fun _ => by simpa using hp)] at hj
    omega
  | succ n ih =>
    have hlt : i < l.length := by
      by_contra hl; rw [span_drop_of_le (by omega)] at hj; omega
    rw [span_drop hlt] at hj
    split at hj
    · exact ih (i + 1) (by omega) (by omega) (by omega)
    · omega

/-- No byte of a tag is a `$`. -/
theorem tag_ne {j : Nat} (h : i ≤ j) (hj : j < tagEnd src i) : byteAt src j ≠ 36#u8 := by
  unfold tagEnd at hj
  split at hj
  · next hb =>
    rcases Nat.eq_or_lt_of_le h with rfl | h
    · exact dolq_start_ne hb
    · exact dolq_cont_ne (byteAt_of_lt_span (i + 1) h hj)
  · omega

theorem span_congr {p : U8 → Bool} {i j m : Nat} (hi : i + m < src.length)
    (hj : j + m < src.length) (h : ∀ k ≤ m, byteAt src (i + k) = byteAt src (j + k))
    (hm : span p (src.drop j) = m) : span p (src.drop i) = m := by
  induction m generalizing i j with
  | zero =>
    rw [span_drop (by omega)] at hm ⊢
    have := h 0 (le_refl _)
    simp only [Nat.add_zero] at this
    rw [this]
    split at hm
    · omega
    · next hb => exact ite_eq_right hb
  | succ m ih =>
    rw [span_drop (by omega)] at hm ⊢
    have h0 := h 0 (by omega)
    simp only [Nat.add_zero] at h0
    rw [h0]
    split at hm
    · next hb =>
      rw [ite_eq_left hb, ih (i := i + 1) (j := j + 1) (by omega) (by omega) ?_ (by omega)]
      intro k hk
      have := h (k + 1) (by omega)
      rwa [show i + (k + 1) = i + 1 + k by omega, show j + (k + 1) = j + 1 + k by omega] at this
    · omega

/-- The same text has the same tag. -/
theorem tagEnd_congr {i j m : Nat} (hi : i + m < src.length) (hj : j + m < src.length)
    (h : ∀ k ≤ m, byteAt src (i + k) = byteAt src (j + k)) (hm : tagEnd src j = j + m) :
    tagEnd src i = i + m := by
  have h0 := h 0 (Nat.zero_le _)
  simp only [Nat.add_zero] at h0
  unfold tagEnd at hm ⊢
  rw [h0]
  split at hm
  · next hb =>
    rw [ite_eq_left hb]
    obtain ⟨m, rfl⟩ : ∃ m', m = m' + 1 := ⟨m - 1, by omega⟩
    rw [span_congr (m := m) (j := j + 1) (by omega) (by omega) ?_ (by omega)]
    · omega
    · intro k hk
      have := h (k + 1) (by omega)
      rwa [show i + (k + 1) = i + 1 + k by omega, show j + (k + 1) = j + 1 + k by omega] at this
  · next hb => rw [ite_eq_right hb]; omega

/-! ### Turns inside a string -/

variable {c : Ctx} {st : St}

theorem turn_xdolq {k n : Nat} {p : Pat} (hs : st.start = .xdolq)
    (h : choice .xdolq c.src st.pos = some (k, n)) (hn : 0 < n)
    (hp : Start.xdolq.pats[k]? = some p) :
    step c st =
        xdolqAction { st with pos := st.pos + n } st.pos ((c.src.drop st.pos).take n) p ∧
      ((c.src.drop st.pos).take n).length = n ∧ st.pos + n ≤ c.src.length := by
  obtain ⟨h1, h2, h3⟩ := turn (c := c) (st := st) (by rw [hs]; exact h) hn (by rw [hs]; exact hp)
  refine ⟨?_, h2, h3⟩
  rw [h1, action, h2, hs]

/-- A turn anywhere but at the closing delimiter adds text to the literal, and
no `$` is passed: only the first byte of the text can be one. -/
theorem turn_body (hs : st.start = .xdolq) (hlt : st.pos < c.src.length)
    (hd : byteAt c.src st.pos = 36#u8 →
      (c.src.drop st.pos).take st.dolqstart.length ≠ st.dolqstart) :
    ∃ n, 0 < n ∧ st.pos + n ≤ c.src.length ∧
      (∀ j, st.pos < j → j < st.pos + n → byteAt c.src j ≠ 36#u8) ∧
      step c st = some (addlit { st with pos := st.pos + n } ((c.src.drop st.pos).take n) .go) := by
  by_cases h0 : byteAt c.src st.pos = 36#u8
  · have hc := choice_dollar atDollar_xdolq h0 rfl
    have hle := le_tagEnd c.src (st.pos + 1)
    split at hc
    · next h1 =>
      obtain ⟨h2, h3, h4⟩ := turn_xdolq hs hc (by omega) (p := .dolqdelim) rfl
      refine ⟨tagEnd c.src (st.pos + 1) - st.pos, by omega, by omega,
        fun j hj hj' => tag_ne (i := st.pos + 1) (by omega) (by omega), ?_⟩
      rw [h2, xdolqAction]
      simp only
      rw [ite_eq_right (by
        intro he
        apply hd h0
        rw [← he, h3])]
      rw [h3, List.take_take, show min (tagEnd c.src (st.pos + 1) + 1 - st.pos - 1)
        (tagEnd c.src (st.pos + 1) + 1 - st.pos) = tagEnd c.src (st.pos + 1) - st.pos by omega,
        show tagEnd c.src (st.pos + 1) + 1 - st.pos - 1 = tagEnd c.src (st.pos + 1) - st.pos by omega]
      unfold addlit
      split <;> rfl
    · next h1 =>
      split at hc
      · next h1' =>
        obtain ⟨h2, h3, h4⟩ := turn_xdolq hs hc (by omega) (p := .dolqfailed) rfl
        exact ⟨_, by omega, h4, fun j hj hj' => tag_ne (i := st.pos + 1) (by omega) (by omega), h2⟩
      · next h1' =>
        obtain ⟨h2, h3, h4⟩ := turn_xdolq hs hc (by omega) (p := .dot) rfl
        refine ⟨1, by omega, h4, fun j hj hj' => by omega, ?_⟩
        rw [h2, xdolqAction, addlitchar, drop_eq_cons hlt]; rfl
  · obtain ⟨h2, h3, h4⟩ :=
      turn_xdolq hs (choice_inside hlt h0) (by omega) (p := .dolqinside) rfl
    refine ⟨_, by omega, h4, fun j hj hj' => ?_, h2⟩
    have := byteAt_of_lt_span (l := c.src) (p := notDollar) (st.pos + 1) (j := j) (by omega)
      (by omega)
    simpa [notDollar] using this

theorem slice_append {l : List U8} {i m e : Nat} (h1 : i ≤ m) (h2 : m ≤ e) :
    slice l i m ++ (l.drop m).take (e - m) = slice l i e := by
  unfold slice
  rw [show e - i = (m - i) + (e - m) by omega, List.take_add, List.drop_drop,
    show i + (m - i) = m by omega]

/-- From one place in the body of a string to another, `stop`, with no closing
delimiter before it: the literal grows to the text between, unless that is more
than a literal can hold. -/
theorem run_body {body stop : Nat} (hs : st.start = .xdolq)
    (hlit : st.literal = slice c.src body st.pos) (hb : body ≤ st.pos)
    (hmax : st.pos - body ≤ maxLiteral) (hp : st.pos ≤ stop) (hstop : stop ≤ c.src.length)
    (hend : stop = c.src.length ∨ byteAt c.src stop = 36#u8)
    (hno : ∀ i, st.pos ≤ i → i < stop → byteAt c.src i = 36#u8 →
      (c.src.drop i).take st.dolqstart.length ≠ st.dolqstart) :
    run c st =
      if stop - body ≤ maxLiteral then
        run c { st with pos := stop, literal := slice c.src body stop }
      else some ⟨.Err Diag.literalTooLong, st.notices⟩ := by
  induction hn : stop - st.pos using Nat.strong_induction_on generalizing st with
  | _ m ih =>
  rcases Nat.eq_or_lt_of_le hp with he | hlt
  · subst he
    rw [ite_eq_left hmax, ← hlit]
  · obtain ⟨n, h1, h2, h3, h4⟩ := turn_body hs (by omega) (hno _ (le_refl _) hlt)
    have hle : st.pos + n ≤ stop := by
      rcases hend with he | he
      · omega
      · by_contra hgt
        exact h3 stop hlt (by omega) he
    have hl : ((c.src.drop st.pos).take n).length = n := by
      simp only [List.length_take, List.length_drop]; omega
    have hsl : st.literal.length = st.pos - body := by rw [hlit, slice_length (by omega)]
    rw [run_step h4]
    unfold addlit
    rw [hl]
    simp only [hsl]
    split
    · next hm =>
      simp only [after]
      have hlit' : st.literal ++ (c.src.drop st.pos).take n = slice c.src body (st.pos + n) := by
        rw [hlit, ← slice_append hb (Nat.le_add_right st.pos n), Nat.add_sub_cancel_left]
      rw [ih (stop - (st.pos + n)) (by omega)
        (st := { st with pos := st.pos + n, literal := st.literal ++ (c.src.drop st.pos).take n })
        hs hlit' (by simp only; omega) (by simp only; omega) hle
        (fun i hi hi' => hno i (by simp only at hi; omega) hi') rfl]
    · next hm =>
      rw [ite_eq_right (by omega)]
      simp [after, St.raise]

/-! ### A whole string

It starts at `start` with the delimiter `src[start..body]`. -/

theorem byteAt_of_take_eq {l : List U8} {a b n k : Nat}
    (h : (l.drop a).take n = (l.drop b).take n) (hk : k < n) :
    byteAt l (a + k) = byteAt l (b + k) := by
  have := congrArg (fun w => w.getD k 0#u8) h
  simpa [byteAt, List.getD_eq_getElem?_getD, List.getElem?_take_of_lt hk] using this

/-- `{dolqdelim}` in INITIAL -/
theorem run_open (hs : st.start = .initial) (h0 : byteAt c.src st.pos = 36#u8)
    (h1 : decdigit.has (byteAt c.src (st.pos + 1)) = false)
    (h2 : byteAt c.src (tagEnd c.src (st.pos + 1)) = 36#u8) :
    run c st = run c { st with
      pos := tagEnd c.src (st.pos + 1) + 1, yylloc := st.pos
      dolqstart := (c.src.drop st.pos).take (tagEnd c.src (st.pos + 1) + 1 - st.pos)
      start := .xdolq, literal := [] } := by
  have hc := choice_dollar atDollar_initial h0 (by simp [h1])
  have hle := le_tagEnd c.src (st.pos + 1)
  rw [ite_eq_left h2] at hc
  rw [run_go (turn_initial hs hc (by omega) (p := .dolqdelim) rfl)]
  simp only [St.set_yylloc]
  rw [show st.pos + (tagEnd c.src (st.pos + 1) + 1 - st.pos) = tagEnd c.src (st.pos + 1) + 1 by
    omega]

/-- The closing delimiter. -/
theorem run_close {start : Nat} (hs : st.start = .xdolq)
    (h2 : byteAt c.src (tagEnd c.src (start + 1)) = 36#u8)
    (hd : st.dolqstart = (c.src.drop start).take (tagEnd c.src (start + 1) + 1 - start))
    (h0 : byteAt c.src st.pos = 36#u8)
    (he : (c.src.drop st.pos).take (tagEnd c.src (start + 1) + 1 - start) =
      (c.src.drop start).take (tagEnd c.src (start + 1) + 1 - start)) :
    run c st = some ⟨.Ok ⟨261#u16, .str st.literal, st.yylloc,
      st.pos + (tagEnd c.src (start + 1) + 1 - start)⟩, st.notices⟩ := by
  have hle := le_tagEnd c.src (start + 1)
  have hlt := lt_of_byteAt_ne (l := c.src) (i := tagEnd c.src (start + 1)) (by rw [h2]; decide)
  have hb := byteAt_of_take_eq he (k := tagEnd c.src (start + 1) - start) (by omega)
  rw [show start + (tagEnd c.src (start + 1) - start) = tagEnd c.src (start + 1) by omega, h2] at hb
  have hlt' := lt_of_byteAt_ne (l := c.src)
    (i := st.pos + (tagEnd c.src (start + 1) - start)) (by rw [hb]; decide)
  have ht : tagEnd c.src (st.pos + 1) = st.pos + 1 + (tagEnd c.src (start + 1) - (start + 1)) := by
    refine tagEnd_congr (j := start + 1) (by omega) (by omega) (fun k hk => ?_) (by omega)
    have := byteAt_of_take_eq he (k := k + 1) (by omega)
    rwa [show st.pos + (k + 1) = st.pos + 1 + k by omega,
      show start + (k + 1) = start + 1 + k by omega] at this
  have ht' : tagEnd c.src (st.pos + 1) = st.pos + (tagEnd c.src (start + 1) - start) := by omega
  have hc := choice_dollar atDollar_xdolq h0 rfl
  rw [ite_eq_left (by rw [ht', hb]), show tagEnd c.src (st.pos + 1) + 1 - st.pos =
    tagEnd c.src (start + 1) + 1 - start by omega] at hc
  obtain ⟨h3, -, -⟩ := turn_xdolq hs hc (by omega) (p := .dolqdelim) rfl
  refine run_stop (h3.trans ?_)
  rw [xdolqAction]
  simp only
  rw [ite_eq_left (by rw [he, hd])]
  rfl

/-- The string ends at the first place after its opening delimiter that has the
delimiter's text. -/
theorem answers_string {start stop : Nat} (h0 : byteAt c.src start = 36#u8)
    (h1 : decdigit.has (byteAt c.src (start + 1)) = false)
    (h2 : byteAt c.src (tagEnd c.src (start + 1)) = 36#u8)
    (hle : tagEnd c.src (start + 1) + 1 ≤ stop) (h3 : byteAt c.src stop = 36#u8)
    (he : (c.src.drop stop).take (tagEnd c.src (start + 1) + 1 - start) =
      (c.src.drop start).take (tagEnd c.src (start + 1) + 1 - start))
    (hno : ∀ i, tagEnd c.src (start + 1) + 1 ≤ i → i < stop → byteAt c.src i = 36#u8 →
      (c.src.drop i).take (tagEnd c.src (start + 1) + 1 - start) ≠
        (c.src.drop start).take (tagEnd c.src (start + 1) + 1 - start)) :
    Answers c start (if stop - (tagEnd c.src (start + 1) + 1) ≤ maxLiteral then
        ⟨.Ok ⟨261#u16, .str (slice c.src (tagEnd c.src (start + 1) + 1) stop), start,
          stop + (tagEnd c.src (start + 1) + 1 - start)⟩, []⟩
      else ⟨.Err Diag.literalTooLong, []⟩) := by
  rintro st ⟨s1, s2, s3⟩
  subst s2
  have hlt := lt_of_byteAt_ne (l := c.src) (i := tagEnd c.src (st.pos + 1)) (by rw [h2]; decide)
  have hlt' := lt_of_byteAt_ne (l := c.src) (i := stop) (by rw [h3]; decide)
  have hge := le_tagEnd c.src (st.pos + 1)
  have hlen : ((c.src.drop st.pos).take (tagEnd c.src (st.pos + 1) + 1 - st.pos)).length =
      tagEnd c.src (st.pos + 1) + 1 - st.pos := by
    simp only [List.length_take, List.length_drop]; omega
  rw [run_open s1 h0 h1 h2, run_body (body := tagEnd c.src (st.pos + 1) + 1) (stop := stop) rfl
    (by simp [slice_nil]) (le_refl _) (by simp) hle (by omega) (.inr h3)
    (fun i hi hi' h36 => by simp only [hlen]; exact hno i hi hi' h36)]
  split
  · rw [run_close (start := st.pos) rfl h2 rfl h3 he]
    simp only [s3]
  · simp only [s3]

/-- No place after the opening delimiter has its text. -/
theorem answers_unterminated {start : Nat} (h0 : byteAt c.src start = 36#u8)
    (h1 : decdigit.has (byteAt c.src (start + 1)) = false)
    (h2 : byteAt c.src (tagEnd c.src (start + 1)) = 36#u8)
    (hno : ∀ i, tagEnd c.src (start + 1) + 1 ≤ i → i < c.src.length → byteAt c.src i = 36#u8 →
      (c.src.drop i).take (tagEnd c.src (start + 1) + 1 - start) ≠
        (c.src.drop start).take (tagEnd c.src (start + 1) + 1 - start)) :
    Answers c start (if c.src.length - (tagEnd c.src (start + 1) + 1) ≤ maxLiteral then
        ⟨.Err (Diag.yyerror 107#u16 c.src (toStr "unterminated dollar-quoted string")
          start c.src.length), []⟩
      else ⟨.Err Diag.literalTooLong, []⟩) := by
  rintro st ⟨s1, s2, s3⟩
  subst s2
  have hlt := lt_of_byteAt_ne (l := c.src) (i := tagEnd c.src (st.pos + 1)) (by rw [h2]; decide)
  have hge := le_tagEnd c.src (st.pos + 1)
  have hlen : ((c.src.drop st.pos).take (tagEnd c.src (st.pos + 1) + 1 - st.pos)).length =
      tagEnd c.src (st.pos + 1) + 1 - st.pos := by
    simp only [List.length_take, List.length_drop]; omega
  rw [run_open s1 h0 h1 h2, run_body (body := tagEnd c.src (st.pos + 1) + 1)
    (stop := c.src.length) rfl
    (by simp [slice_nil]) (le_refl _) (by simp)
    (show tagEnd c.src (st.pos + 1) + 1 ≤ c.src.length by omega) (le_refl _) (.inl rfl)
    (fun i hi hi' h36 => by simp only [hlen]; exact hno i hi hi' h36)]
  split
  · rw [run_eof (le_refl _) (by rw [eofAction])]
    simp [after, yyerror, St.raise, siteAt, s3]
  · simp only [s3]

/-- A `$` that starts no string and no parameter. -/
theorem answers_dollar {start : Nat} (h0 : byteAt c.src start = 36#u8)
    (h1 : decdigit.has (byteAt c.src (start + 1)) = false)
    (h2 : byteAt c.src (tagEnd c.src (start + 1)) ≠ 36#u8) :
    Answers c start ⟨.Ok ⟨36#u16, .none, start, start + 1⟩, []⟩ := by
  rintro st ⟨s1, s2, s3⟩
  subst s2
  have hlt := lt_of_byteAt_ne (l := c.src) (i := st.pos) (by rw [h0]; decide)
  have hc := choice_dollar atDollar_initial h0 (by simp [h1])
  have hge := le_tagEnd c.src (st.pos + 1)
  have hg (n : Nat) (hn : 0 < n) : ((c.src.drop st.pos).take n).getD 0 0#u8 = 36#u8 := by
    obtain ⟨n, rfl⟩ : ∃ m, n = m + 1 := ⟨n - 1, by omega⟩
    rw [drop_eq_cons hlt, h0]; rfl
  rw [ite_eq_right h2] at hc
  split at hc
  · rw [run_stop (turn_initial s1 hc (by omega) (p := .dolqfailed) rfl)]
    simp only [St.set_yylloc, St.yyless, hg (tagEnd c.src (st.pos + 1) - st.pos) (by omega), s3]
    rfl
  · rw [run_stop (turn_initial s1 hc (by omega) (p := .other) rfl)]
    simp only [St.set_yylloc, hg 1 (by omega), s3]
    rfl

end ScanL.Dollar
