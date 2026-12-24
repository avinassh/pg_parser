/-
Inside a quoted string the port and flex go together: `Body` says how the
port's variables and flex's state agree, and each function here keeps that.
-/
import PgLexer.Proofs.StringsDigits
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL.Quoted

variable {src : List U8} {sink0 sink sink' : token.Sink} {start pos : Nat} {q : strings.Quote}
  {lit lit' : lexer.Literal} {esc esc' : strings.Escapes} {st : St} {c : Ctx}

/-- `st` is flex's state in a string of the kind `q` that began at `start`, when
the port is at `pos`. `sink0` is the caller's sink as it was before the string. -/
structure Body (src : List U8) (sink0 : token.Sink) (start : Nat) (q : strings.Quote) (pos : Nat)
    (lit : lexer.Literal) (esc : strings.Escapes) (sink : token.Sink) (st : St) : Prop where
  cond : st.start = cond q
  here : st.pos = pos
  yylloc : st.yylloc = start
  begins : esc.start.val = start
  literal : Holds src sink0.buf.val lit sink.buf.val st.literal
  notices : sink.notices.val = sink0.notices.val ++ st.notices
  warn : extended q = true → esc.warn_on_first_escape = st.warn_on_first_escape
  saw : q = .Standard ∨ extended q = true → esc.saw_non_ascii = st.saw_non_ascii
  /-- No more is written than is read. -/
  lits : st.literal.length + start ≤ pos
  count : st.notices.length + start ≤ pos
  le : pos ≤ src.length

/-- The earlier texts stay where they are. -/
theorem _root_.ScanL.Holds.prefix {src buf0 buf lits : List U8} {lit : lexer.Literal}
    (h : Holds src buf0 lit buf lits) : buf0 <+: buf := by
  cases hb : lit.in_buf
  · rw [(h.source hb).1]
  · rw [(h.buffer hb).1]; exact List.prefix_append _ _

/-- Reading on without adding to the literal. Flex's other fields do not matter. -/
theorem Body.advance (h : Body src sink0 start q pos lit esc sink st) {pos' : Nat}
    (h1 : pos ≤ pos') (h2 : pos' ≤ src.length) {st' : St} (hp : st'.pos = pos')
    (hs : st'.start = st.start) (hy : st'.yylloc = st.yylloc) (hl : st'.literal = st.literal)
    (hn : st'.notices = st.notices) (hw : st'.warn_on_first_escape = st.warn_on_first_escape)
    (ha : st'.saw_non_ascii = st.saw_non_ascii) :
    Body src sink0 start q pos' lit esc sink st' := by
  have h3 := h.lits
  have h4 := h.count
  exact ⟨hs.trans h.cond, hp, hy.trans h.yylloc, h.begins, by rw [hl]; exact h.literal,
    by rw [hn]; exact h.notices, by rw [hw]; exact h.warn, by rw [ha]; exact h.saw,
    by rw [hl]; omega, by rw [hn]; omega, h2⟩

/-- What the port did at `pos` is what flex does, whose run from there ends in
`out`: they go on to states further on that agree, or fail with the same error
after the same notices. -/
def Goes (c : Ctx) (sink0 : token.Sink) (start : Nat) (q : strings.Quote) (pos : Nat)
    (out : Option Outcome) (r : core.result.Result Usize diag.PgError) (lit' : lexer.Literal)
    (esc' : strings.Escapes) (sink' : token.Sink) : Prop :=
  match r with
  | .Ok p => pos < p.val ∧
      ∃ st', out = run c st' ∧ Body c.src sink0 start q p.val lit' esc' sink' st'
  | .Err e => ∃ ns, out = some ⟨.Err e, ns⟩ ∧ sink'.notices.val = sink0.notices.val ++ ns ∧
      sink0.buf.val <+: sink'.buf.val

/-! ### The WARNING of the first escape -/

theorem L1429_eq : site.table.scan_l.L1429 = ok 125#u16 := by unfold site.table.scan_l.L1429; rfl
theorem L1439_eq : site.table.scan_l.L1439 = ok 126#u16 := by unfold site.table.scan_l.L1439; rfl
theorem L1454_eq : site.table.scan_l.L1454 = ok 127#u16 := by unfold site.table.scan_l.L1454; rfl

theorem code_eq : diag.errcodes.ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER =
    ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER := by
  unfold diag.errcodes.ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER; rfl

theorem into_string (s : Str) : core.convert.IntoFrom.into
    alloc.string.String.Insts.CoreConvertFromShared0Str s = ok (Str.toText s) := rfl

theorem cast_eq_u32 (n : Usize) : UScalar.cast .U32 n = u32 n.val := by
  apply UScalar.eq_of_val_eq
  rw [UScalar.cast_val_eq]
  show _ = (BitVec.ofNat 32 n.val).toNat
  rw [BitVec.toNat_ofNat]; rfl

theorem escape_warning_literal (c : Ctx) (st : St) (l : Nat) (m h : Str) :
    (escapeWarning c st l m h).literal = st.literal := by
  unfold escapeWarning; split <;> rfl

/-- `strings::escape_warning` -/
theorem escape_warning_spec (site : site.Site) (line : Nat) (hsite : site = siteAt line)
    (m hint : Str) (h : Body c.src sink0 start q pos lit esc sink st) (hq : extended q = true)
    {pos' : Nat} (h1 : pos < pos') (h2 : pos' ≤ c.src.length)
    (hroom : sink.notices.val.length + 1 < 2 ^ 32) :
    strings.escape_warning c.cfg site m hint esc sink ⦃ (esc', sink', back) => back = id ∧
      Body c.src sink0 start q pos' lit esc' sink'
        (escapeWarning c { st with pos := pos' } line m hint) ⦄ := by
  have hw := h.warn hq
  have hlits := h.lits
  have hcount := h.count
  have hm := usize_max
  unfold strings.escape_warning escapeWarning
  by_cases h3 : esc.warn_on_first_escape = true
  · rw [ite_eq_left h3]
    rw [hw] at h3
    split
    · next h4 =>
      rw [ite_eq_left ⟨h3, h4⟩]
      simp only [into_string, bind_ok, lift_eq]
      step with alloc.vec.Vec.push_spec as ⟨v, hv⟩
      refine ⟨rfl, ⟨h.cond, rfl, h.yylloc, h.begins, h.literal, ?_, fun _ => rfl, h.saw, ?_, ?_, h2⟩⟩
      · simp only
        rw [hv, h.notices, List.append_assoc, code_eq, cast_eq_u32, h.begins, h.yylloc, hsite]
      · simp only; omega
      · simp only [List.length_append, List.length_singleton]; omega
    · next h4 =>
      rw [ite_eq_right (fun h => h4 h.2), WP.spec_ok]
      exact ⟨rfl, ⟨h.cond, rfl, h.yylloc, h.begins, h.literal, h.notices, fun _ => rfl, h.saw,
        by simp only; omega, by simp only; omega, h2⟩⟩
  · rw [ite_eq_right h3, WP.spec_ok]
    have h4 : st.warn_on_first_escape = false := by rw [← hw]; simpa using h3
    rw [ite_eq_right (fun h => by rw [h4] at h; cases h.1)]
    exact ⟨rfl, ⟨h.cond, rfl, h.yylloc, h.begins, h.literal, h.notices,
      fun _ => by rw [hw]; exact h4, h.saw, by simp only; omega, by simp only; omega, h2⟩⟩

/-- `strings::check_escape_warning` -/
theorem check_escape_warning_spec (h : Body c.src sink0 start q pos lit esc sink st)
    (hq : extended q = true) {pos' : Nat} (h1 : pos < pos') (h2 : pos' ≤ c.src.length)
    (hroom : sink.notices.val.length + 1 < 2 ^ 32) :
    strings.check_escape_warning c.cfg esc sink ⦃ (esc', sink', back) => back = id ∧
      Body c.src sink0 start q pos' lit esc' sink'
        (check_escape_warning c { st with pos := pos' }) ∧
      (check_escape_warning c { st with pos := pos' }).literal = st.literal ⦄ := by
  unfold strings.check_escape_warning
  rw [L1454_eq, bind_ok]
  exact WP.spec_mono (escape_warning_spec 127#u16 1454 rfl _ _ h hq h1 h2 hroom)
    fun _ ⟨h3, h4⟩ => ⟨h3, h4, escape_warning_literal _ _ _ _ _⟩

/-- `strings::check_string_escape_warning` -/
theorem check_string_escape_warning_spec (b : U8)
    (h : Body c.src sink0 start q pos lit esc sink st)
    (hq : extended q = true) {pos' : Nat} (h1 : pos < pos') (h2 : pos' ≤ c.src.length)
    (hroom : sink.notices.val.length + 1 < 2 ^ 32) :
    strings.check_string_escape_warning c.cfg b esc sink ⦃ (esc', sink', back) => back = id ∧
      Body c.src sink0 start q pos' lit esc' sink'
        (check_string_escape_warning c { st with pos := pos' } b) ∧
      (check_string_escape_warning c { st with pos := pos' } b).literal = st.literal ⦄ := by
  unfold strings.check_string_escape_warning check_string_escape_warning
  split
  · next hb =>
    rw [L1429_eq, bind_ok]
    exact WP.spec_mono (escape_warning_spec 125#u16 1429 rfl _ _ h hq h1 h2 hroom)
      fun _ ⟨h3, h4⟩ => ⟨h3, h4, escape_warning_literal _ _ _ _ _⟩
  · split
    · rw [L1439_eq, bind_ok]
      exact WP.spec_mono (escape_warning_spec 126#u16 1439 rfl _ _ h hq h1 h2 hroom)
        fun _ ⟨h3, h4⟩ => ⟨h3, h4, escape_warning_literal _ _ _ _ _⟩
    · exact check_escape_warning_spec h hq h1 h2 hroom

/-! ### Adding to the literal -/

theorem unescape_eq (b : U8) :
    strings.unescape_single_char b = ok (unescape_single_char b) := by
  have h : ∀ b : U8, (b = 98#u8 ∨ b = 102#u8 ∨ b = 110#u8 ∨ b = 114#u8 ∨ b = 116#u8 ∨ b = 118#u8) ∨
      unescape_single_char b = b := by each_byte
  unfold strings.unescape_single_char
  split
  any_goals rfl
  next h1 h2 h3 h4 h5 h6 =>
    rcases h b with (h | h | h | h | h | h) | h
    · exact (h1 h).elim
    · exact (h2 h).elim
    · exact (h3 h).elim
    · exact (h4 h).elim
    · exact (h5 h).elim
    · exact (h6 h).elim
    · rw [h]

/-- `addlitchar` with nothing hidden. -/
theorem addlitchar_eq (st : St) (b : U8) (k : St → Step) :
    addlitchar st b k = if st.literal.length + 1 ≤ maxLiteral then
      k { st with literal := st.literal ++ [b] } else st.raise Diag.literalTooLong := rfl

/-- The room that is left when the port is at `pos`. -/
theorem Body.room (h : Body src sink0 start q pos lit esc sink st) (hr : Room src start sink0) :
    sink0.buf.val.length + st.literal.length + (src.length - pos) < 2 ^ 32 ∧
    sink.notices.val.length + (src.length - pos) < 2 ^ 32 := by
  have h1 := h.lits
  have h2 := h.count
  have h3 := h.le
  have h4 := hr.buf
  have h5 := hr.notices
  have h6 : sink.notices.val.length = sink0.notices.val.length + st.notices.length := by
    rw [h.notices, List.length_append]
  omega

/-- `strings::add_escaped_byte` -/
theorem add_escaped_byte_spec (s : Slice U8) (b : U8)
    (h : Body s.val sink0 start q pos lit esc sink st)
    (h1 : st.literal.length + 1 + start ≤ pos)
    (hroom : sink0.buf.val.length + st.literal.length + 1 < 2 ^ 32) :
    strings.add_escaped_byte s b lit esc sink ⦃ (r, lit', esc', sink', back) => back = id ∧
      if st.literal.length + 1 ≤ maxLiteral then
        r = .Ok () ∧ Body s.val sink0 start q pos lit' esc' sink'
          { st with literal := st.literal ++ [b], saw_non_ascii := st.saw_non_ascii || nulOrHigh b }
      else r = .Err Diag.literalTooLong ∧ sink'.notices = sink.notices ∧
        sink0.buf.val <+: sink'.buf.val ⦄ := by
  unfold strings.add_escaped_byte
  step with Literal.add_byte_spec b h.literal hroom as ⟨r, lit1, v, h2⟩
  unfold Added at h2
  split at h2
  · next hle =>
    obtain ⟨rfl, h3⟩ := h2
    have hle : st.literal.length + 1 ≤ maxLiteral := hle
    rw [branch_Ok, bind_ok]
    dsimp only
    simp only [ite_eq_left hle]
    have hb : ∀ esc2 : strings.Escapes, esc2.start = esc.start →
        esc2.warn_on_first_escape = esc.warn_on_first_escape →
        esc2.saw_non_ascii = (esc.saw_non_ascii || nulOrHigh b) →
        Body s.val sink0 start q pos lit1 esc2 { sink with buf := v }
          { st with literal := st.literal ++ [b],
                    saw_non_ascii := st.saw_non_ascii || nulOrHigh b } := by
      intro esc2 h4 h5 h6
      exact ⟨h.cond, h.here, h.yylloc, by rw [h4]; exact h.begins, h3, h.notices,
        fun hq => by rw [h5]; exact h.warn hq, fun hq => by rw [h6, h.saw hq],
        by simp only [List.length_append, List.length_singleton]; omega, h.count, h.le⟩
    split
    · next h0 =>
      rw [WP.spec_ok]
      exact ⟨rfl, rfl, hb _ rfl rfl (by rw [h0]; simp [nulOrHigh])⟩
    · next h0 =>
      split
      · next h128 =>
        rw [WP.spec_ok]
        have : nulOrHigh b = true := by
          simp only [nulOrHigh, Bool.or_eq_true, decide_eq_true_eq]; right; scalar_tac
        exact ⟨rfl, rfl, hb _ rfl rfl (by rw [this]; simp)⟩
      · next h128 =>
        rw [WP.spec_ok]
        have : nulOrHigh b = false := by
          simp only [nulOrHigh, Bool.or_eq_false_iff, decide_eq_false_iff_not]
          exact ⟨fun h => h0 (val_eq.1 h), by scalar_tac⟩
        exact ⟨rfl, rfl, hb _ rfl rfl (by rw [this]; simp)⟩
  · next hle =>
    obtain ⟨rfl, h3⟩ := h2
    have hle : ¬ st.literal.length + 1 ≤ maxLiteral := hle
    rw [branch_Err, bind_ok]
    simp only [from_residual_Err, bind_ok, WP.spec_ok, ite_eq_right hle]
    exact ⟨rfl, rfl, rfl, h3.prefix⟩

/-! ### Turns in `<xe>` and `<xeu>` -/

theorem take_drop_eq (l : List U8) (i n : Nat) : (l.drop i).take n = slice l i (i + n) := by
  unfold slice; congr 1; omega

theorem slice_drop (l : List U8) (i e k : Nat) : (slice l i e).drop k = slice l (i + k) e := by
  unfold slice; rw [List.drop_take, List.drop_drop]; congr 1; omega

theorem slice_getD {l : List U8} {i e : Nat} (k : Nat) (h : i + k < e) (he : e ≤ l.length) :
    (slice l i e).getD k 0#u8 = byteAt l (i + k) := by
  rw [List.getD_eq_getElem?_getD, slice_getElem? h he]; rfl

theorem turn_xe {k n : Nat} {p : Pat} (hs : st.start = .xe)
    (h : choice .xe c.src st.pos = some (k, n)) (hn : 0 < n) (hp : Start.xe.pats[k]? = some p) :
    step c st = xeAction c { st with pos := st.pos + n } st.pos
      (slice c.src st.pos (st.pos + n)) p := by
  obtain ⟨h1, h2, -⟩ := turn (c := c) (st := st) (by rw [hs]; exact h) hn (by rw [hs]; exact hp)
  rw [h1, action, h2, hs, take_drop_eq]

theorem turn_xeu {k n : Nat} {p : Pat} (hs : st.start = .xeu)
    (h : choice .xeu c.src st.pos = some (k, n)) (hn : 0 < n) (hp : Start.xeu.pats[k]? = some p) :
    step c st = xeuAction c { st with pos := st.pos + n } st.pos
      (slice c.src st.pos (st.pos + n)) p := by
  obtain ⟨h1, h2, -⟩ := turn (c := c) (st := st) (by rw [hs]; exact h) hn (by rw [hs]; exact hp)
  rw [h1, action, h2, hs, take_drop_eq]

end ScanL.Quoted
