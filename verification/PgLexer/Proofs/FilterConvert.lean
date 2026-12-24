/-
The value of `U&"..."` and `U&'...'` once the escape character is known: what
`Filter::uescape` does then is L284-L319 of parser.c (`convert` in
Spec/Filter.lean).
-/
import PgLexer.Proofs.Uescape
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL.Filter

/-! ### The functions that `uescape` calls -/

theorem saturating_add_eq (x y : Usize) (h : x.val + y.val ≤ Usize.max) :
    (core.num.Usize.saturating_add x y).val = x.val + y.val := by
  have hm : Usize.max < 2 ^ UScalarTy.Usize.numBits := by scalar_tac
  show (BitVec.ofNat _ (Min.min (UScalar.max .Usize) (x.val + y.val))).toNat = _
  rw [BitVec.toNat_ofNat, Nat.min_eq_right (by rw [UScalar.max_USize_eq]; exact h),
    Nat.mod_eq_of_lt (by omega)]

/-- `s.get(a..a + n)`, inside `s` -/
theorem get_range_eq (s : Slice U8) (a e : Usize) (n : Nat) (he : e.val = a.val + n)
    (h : a.val + n ≤ s.val.length) :
    ∃ r : Slice U8, core.slice.Slice.get (core.slice.index.SliceIndexRangeUsizeSlice U8) s
        { start := a, «end» := e } = ok (some r) ∧ r.val = (s.val.drop a.val).take n := by
  simp only [core.slice.Slice.get, core.slice.index.SliceIndexRangeUsizeSlice.get]
  split
  · refine ⟨_, rfl, ?_⟩
    simp [List.slice, he]
  · next h1 => scalar_tac

/-- `StrSpan::bytes` is the text that the span stands for. -/
theorem bytes_spec (span : token.StrSpan) (source : Str) (buf : Slice U8)
    (hs : spanOk (strBytes source).val buf.val (.Str span)) :
    ∃ r, token.StrSpan.bytes span source buf = ok r ∧
      valOf (strBytes source).val buf.val (.Str span) = .str r.val := by
  have main : ∀ (base : Slice U8) (s l : U32), s.val + l.val ≤ base.val.length →
      ∃ r, (do
        let start1 ← lift (UScalar.cast .Usize s)
        let i ← lift (UScalar.cast .Usize l)
        let i1 ← lift (core.num.Usize.saturating_add start1 i)
        let o ← core.slice.Slice.get (core.slice.index.SliceIndexRangeUsizeSlice U8) base
          { start := start1, «end» := i1 }
        let s ← lift (Array.to_slice (Std.Array.empty Std.U8))
        ok (core.option.Option.unwrap_or o s)) = ok r ∧
      Val.str ((base.val.drop s.val).take l.val) = .str r.val := by
    intro base s l h
    have hb := base.property
    have h1 : (UScalar.cast .Usize s : Usize).val = s.val := by simp
    have h2 : (UScalar.cast .Usize l : Usize).val = l.val := by simp
    have h3 := saturating_add_eq (UScalar.cast .Usize s) (UScalar.cast .Usize l) (by omega)
    obtain ⟨r, hr, hr'⟩ := get_range_eq base (UScalar.cast .Usize s) _ l.val (by rw [h3, h2])
      (by rw [h1]; exact h)
    refine ⟨r, ?_, by rw [hr', h1]⟩
    simp only [lift_eq, bind_ok, hr]
    rfl
  unfold token.StrSpan.bytes
  cases span with
  | Source s l =>
    simp only [as_bytes_eq, bind_ok]
    exact main (strBytes source) s l hs
  | Buffer s l =>
    simp only [bind_ok]
    exact main buf s l hs

theorem contains_eq (s : Slice U8) (x : U8) :
    core.slice.Slice.contains core.cmp.PartialEqU8 s x = ok (decide (x ∈ s.val)) := by
  unfold core.slice.Slice.contains
  generalize s.val = l
  induction l with
  | nil => simp [List.anyM]; rfl
  | cons a l ih =>
    rw [List.anyM_cons, ih]
    show (ok (decide (x = a)) >>= _) = _
    rw [bind_tc_ok]
    by_cases h : x = a
    · simp [h]; rfl
    · simp [h]

theorem to_vec_eq (s : Slice U8) :
    ∃ v, alloc.slice.Slice.to_vec core.clone.CloneU8 s = ok v ∧ v.val = s.val := by
  obtain ⟨v, hv, hv'⟩ := ok_of_spec (alloc.slice.Slice.to_vec_spec core.clone.CloneU8 s
    (by intro x _; rfl))
  exact ⟨v, hv, by rw [hv']; rfl⟩

theorem deref_val (v : alloc.vec.Vec U8) : (alloc.vec.Vec.deref v).val = v.val := by
  simp [alloc.vec.Vec.deref]

theorem NAMEDATALEN_val : NAMEDATALEN.val = namedatalen := by unfold NAMEDATALEN; rfl

/-- `idents::truncate_identifier` is scansup.c's. -/
theorem truncate_identifier_spec (s : Slice U8) (notices : alloc.vec.Vec diag.Notice)
    (h0 : NoNul s.val) (h : s.val.length < 2 ^ 32)
    (hn : notices.val.length + s.val.length < 2 ^ 32) :
    idents.truncate_identifier s true notices ⦃ (r, notices') =>
      ∃ more, notices'.val = notices.val ++ more ∧ more.length ≤ s.val.length ∧
        match r with
        | .Ok n => n.val ≤ s.val.length ∧
            truncate_identifier s.val = (.Ok (s.val.take n.val), more)
        | .Err e => truncate_identifier s.val = (.Err e, more) ⦄ := by
  have hd := NAMEDATALEN_val
  have hnd : namedatalen = 64 := rfl
  have hm : 2 ^ 32 - 1 ≤ Usize.max := by scalar_tac
  have hls : (Slice.len s).val = s.val.length := by simp
  unfold idents.truncate_identifier truncate_identifier
  rw [strlen_eq h0]
  dsimp only
  split
  · next h1 =>
    rw [ite_eq_left (show s.val.length < namedatalen by scalar_tac)]
    refine (WP.spec_ok _).2 ⟨[], by simp, by simp, by omega, ?_⟩
    rw [hls, List.take_length]
  · next h1 =>
    have h1 : ¬ s.val.length < namedatalen := by scalar_tac
    rw [ite_eq_right h1]
    step as ⟨i1, hi1⟩
    have hi1 : i1.val = namedatalen - 1 := by rw [hi1, hd]
    obtain ⟨len, hlen, hlv⟩ := ok_of_spec (mbcliplen_spec s i1 h (by omega))
    have hle := Enc.mbcliplen_le s.val (namedatalen - 1)
    rw [hi1, Nat.min_eq_left (by omega)] at hlv
    rw [hlen, bind_ok]
    simp only [diag.truncation_notice, bind_ok, hlv, ite_true]
    cases ht : Diag.truncationNotice s.val (mbcliplen s.val (namedatalen - 1)) with
    | Ok notice =>
      rw [branch_Ok, bind_ok]
      dsimp only
      obtain ⟨v, hv, hvv⟩ := ok_of_spec (alloc.vec.Vec.push_spec notices notice (by omega))
      rw [hv, bind_ok]
      refine (WP.spec_ok _).2 ⟨[notice], hvv, by simp only [List.length_singleton]; omega,
        by omega, ?_⟩
      rw [hlv]
    | Err e =>
      rw [branch_Err, bind_ok]
      dsimp only
      rw [from_residual_Err, bind_ok]
      exact (WP.spec_ok _).2 ⟨[], by simp, by simp, rfl⟩

/-! ### Tokens -/

/-- The token `t` of the port is the token `t'` of the C, when the texts of the
port's tokens lie in `src` and `buf`. -/
structure Same (src buf : List U8) (t : token.Token) (t' : Tok) : Prop where
  code : t'.code = t.code
  start : t'.yylloc = t.start.val
  stop : t'.pos = t.end.val
  val : t'.val = valOf src buf t.value
  span : spanOk src buf t.value

/-- The texts stay where they are when the buffer grows. -/
theorem Same.mono {src buf buf' : List U8} {t : token.Token} {t' : Tok} (h : Same src buf t t')
    (hb : buf <+: buf') : Same src buf' t t' := by
  obtain ⟨h1, h2, h3, h4, h5⟩ := h
  obtain ⟨more, rfl⟩ := hb
  obtain ⟨code, start, stop, value⟩ := t
  refine ⟨h1, h2, h3, ?_, ?_⟩
  · rw [h4]
    match value, h5 with
    | .None, _ | .Int _, _ | .Keyword _, _ | .Str (.Source _ _), _ => rfl
    | .Str (.Buffer s l), h5 =>
      have h5 : s.val + l.val ≤ buf.length := h5
      show Val.str _ = Val.str _
      rw [List.drop_append_of_le_length (by omega), List.take_append_of_le_length
        (by rw [List.length_drop]; omega)]
  · match value, h5 with
    | .None, _ | .Int _, _ | .Keyword _, _ => trivial
    | .Str (.Source _ _), h5 => exact h5
    | .Str (.Buffer s l), h5 =>
      have h5 : s.val + l.val ≤ buf.length := h5
      show s.val + l.val ≤ (buf ++ more).length
      rw [List.length_append]; omega

/-- What `uescape` answers: the result, the filter, the sink, and how the sink
goes back to the caller. -/
abbrev Answer := (core.result.Result token.Token diag.PgError) × filter.Filter × token.Sink ×
  (token.Sink → token.Sink)

/-- The port's conversion of the token `cur` is the C's, whatever state it leaves
and whatever notices came before. It leaves the filter `self`, and puts at most
`limit` bytes and `limit` notices into the sink. -/
def Converts (src : List U8) (cur : Tok) (escape : U8) (limit : Nat) (self : filter.Filter)
    (back : token.Sink → token.Sink) (sink : token.Sink) (x : Answer) : Prop :=
  x.2.1 = self ∧ x.2.2.2 = back ∧ sink.buf.val <+: x.2.2.1.buf.val ∧
  ∃ more, x.2.2.1.notices.val = sink.notices.val ++ more ∧ more.length ≤ limit ∧
    match x.1 with
    | .Ok t => x.2.2.1.buf.val.length ≤ sink.buf.val.length + limit ∧
        ∃ t', Same src x.2.2.1.buf.val t t' ∧ ∀ st notices,
        convert src cur escape st notices = some ⟨.Ok (t', st), notices ++ more⟩
    | .Err e => ∀ st notices, convert src cur escape st notices = some ⟨.Err e, notices ++ more⟩

/-! ### The conversion

The translation has this code four times. `uescape_backslash` and `uescape_third` in
Proofs/Filter.lean find these definitions in it. -/

/-- After `str_udeescape`, which wrote `v` from `out_start` on. -/
def afterEscapes (source : Str) (code : U16) (start stop : U32) (self : filter.Filter)
    (back : token.Sink → token.Sink) (notices : alloc.vec.Vec diag.Notice) (out_start : Usize)
    (r1 : core.result.Result Unit diag.PgError) (v : alloc.vec.Vec U8) : Result Answer := do
  let cf1 ← core.result.Result.Insts.CoreOpsTry.branch r1
  match cf1 with
  | core.ops.control_flow.ControlFlow.Continue _ =>
    let start1 ← lift (UScalar.cast .U32 out_start)
    let i1 := alloc.vec.Vec.len v
    let i2 ← i1 - out_start
    let i3 ← lift (UScalar.cast .U32 i2)
    if code = pg_grammar_tables.pg18.tok.UIDENT
    then
      let s5 := alloc.vec.Vec.deref v
      let s6 ← token.StrSpan.bytes (token.StrSpan.Buffer start1 i3) source s5
      let (r2, v1) ← idents.truncate_identifier s6 true notices
      let cf2 ← core.result.Result.Insts.CoreOpsTry.branch r2
      match cf2 with
      | core.ops.control_flow.ControlFlow.Continue val1 =>
        let i4 ← lift (UScalar.cast .U32 val1)
        ok (core.result.Result.Ok
          { code := pg_grammar_tables.pg18.tok.IDENT, start := start, «end» := stop,
            value := (token.TokenValue.Str (token.StrSpan.Buffer start1 i4)) }, self,
          { buf := v, notices := v1 }, back)
      | core.ops.control_flow.ControlFlow.Break residual =>
        let r3 ← core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
          token.Token (core.convert.FromSame diag.PgError) residual
        ok (r3, self, { buf := v, notices := v1 }, back)
    else
      ok (core.result.Result.Ok
        { code := pg_grammar_tables.pg18.tok.SCONST, start := start, «end» := stop,
          value := (token.TokenValue.Str (token.StrSpan.Buffer start1 i3)) }, self,
        { buf := v, notices := notices }, back)
  | core.ops.control_flow.ControlFlow.Break residual =>
    let r2 ← core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
      token.Token (core.convert.FromSame diag.PgError) residual
    ok (r2, self, { buf := v, notices := notices }, back)

theorem UIDENT_eq : pg_grammar_tables.pg18.tok.UIDENT = UIDENT := by
  unfold pg_grammar_tables.pg18.tok.UIDENT; rfl

theorem IDENT_eq : pg_grammar_tables.pg18.tok.IDENT = IDENT := by
  unfold pg_grammar_tables.pg18.tok.IDENT; rfl

theorem SCONST_eq : pg_grammar_tables.pg18.tok.SCONST = SCONST := by
  unfold pg_grammar_tables.pg18.tok.SCONST; rfl

theorem cast_u32_eq (n : Usize) (h : n.val < 2 ^ 32) : (UScalar.cast .U32 n : U32).val = n.val :=
  cast_u32 h

theorem afterEscapes_spec {source : Str} {code : U16} {start stop : U32} {self : filter.Filter}
    {back : token.Sink → token.Sink} {sink : token.Sink}
    {r1 : core.result.Result Unit diag.PgError} {v : alloc.vec.Vec U8} {escape : U8}
    {str : List U8}
    (hroom : sink.buf.val.length + str.length < 2 ^ 32)
    (hn : sink.notices.val.length + str.length < 2 ^ 32)
    (hw : Written sink.buf.val str.length
      (str_udeescape (strBytes source).val str escape start.val) r1 v) :
    afterEscapes source code start stop self back sink.notices (alloc.vec.Vec.len sink.buf) r1 v
      ⦃ x => Converts (strBytes source).val ⟨code, .str str, start.val, stop.val⟩ escape str.length
        self back sink x ⦄ := by
  obtain ⟨hpre, hw⟩ := hw
  have hconv : ∀ st notices, convert (strBytes source).val ⟨code, .str str, start.val, stop.val⟩
      escape st notices = match str_udeescape (strBytes source).val str escape start.val with
        | .Err e => some ⟨.Err e, notices⟩
        | .Ok new =>
          if code = UIDENT then
            match truncate_identifier new with
            | (.Ok ident, more) => some ⟨.Ok (⟨IDENT, .str ident, start.val, stop.val⟩, st),
                notices ++ more⟩
            | (.Err e, more) => some ⟨.Err e, notices ++ more⟩
          else some ⟨.Ok (⟨SCONST, .str new, start.val, stop.val⟩, st), notices⟩ := fun _ _ => rfl
  generalize str_udeescape (strBytes source).val str escape start.val = res at hw hconv
  unfold afterEscapes
  cases r1 with
  | Err e =>
    cases res with
    | Ok _ => exact hw.elim
    | Err e' =>
      simp only at hw
      subst hw
      rw [branch_Err, bind_ok]
      dsimp only
      rw [from_residual_Err, bind_ok, WP.spec_ok]
      exact ⟨rfl, rfl, hpre, [], by simp, by simp, fun st notices => by
        rw [hconv, List.append_nil]⟩
  | Ok u =>
    cases res with
    | Err _ => exact hw.elim
    | Ok new =>
      obtain ⟨hv, hle, hnn⟩ := hw
      have hlen : (alloc.vec.Vec.len sink.buf).val = sink.buf.val.length := by simp
      have hlv : (alloc.vec.Vec.len v).val = sink.buf.val.length + new.length := by simp [hv]
      have hvl : v.val.length = sink.buf.val.length + new.length := by rw [hv, List.length_append]
      rw [branch_Ok, bind_ok]
      dsimp only
      simp only [lift_eq, bind_ok]
      step as ⟨i2, hi2⟩
      have h1 := cast_u32 (n := alloc.vec.Vec.len sink.buf) (by omega)
      have h3 := cast_u32 (n := i2) (by omega)
      generalize (UScalar.cast .U32 (alloc.vec.Vec.len sink.buf) : U32) = start1 at h1 ⊢
      generalize (UScalar.cast .U32 i2 : U32) = i3 at h3 ⊢
      have hval : ∀ (code : U16) (n : U32), n.val ≤ new.length → Same (strBytes source).val v.val
          ⟨code, start, stop, .Str (.Buffer start1 n)⟩
          ⟨code, .str (new.take n.val), start.val, stop.val⟩ := by
        intro code n hn
        refine ⟨rfl, rfl, rfl, ?_, ?_⟩
        · show _ = Val.str ((v.val.drop start1.val).take n.val)
          rw [h1, hlen, hv, List.drop_left]
        · show start1.val + n.val ≤ v.val.length
          omega
      have hbound : v.val.length ≤ sink.buf.val.length + str.length := by omega
      by_cases hc : code = UIDENT
      swap
      · rw [ite_eq_right (by rw [UIDENT_eq]; exact hc), WP.spec_ok]
        refine ⟨rfl, rfl, hpre, [], by simp, by simp, hbound,
          ⟨SCONST, .str (new.take i3.val), start.val, stop.val⟩, ?_, ?_⟩
        · rw [SCONST_eq]; exact hval _ i3 (by omega)
        · intro st notices
          rw [hconv]
          simp only [hc, ite_false, List.append_nil]
          rw [List.take_of_length_le (by omega)]
      rw [ite_eq_left (by rw [UIDENT_eq]; exact hc)]
      obtain ⟨s6, hs6, hs6'⟩ := bytes_spec (.Buffer start1 i3) source (alloc.vec.Vec.deref v)
        (by rw [deref_val]; exact (hval code i3 (by omega)).span)
      rw [deref_val] at hs6'
      have hs : s6.val = new := by
        have := hs6'.symm.trans (hval code i3 (by omega)).val.symm
        injection this with this
        rw [this, List.take_of_length_le (by omega)]
      rw [hs6, bind_ok]
      obtain ⟨⟨r2, v1⟩, ht, more, hm1, hm2, hm3⟩ := ok_of_spec (truncate_identifier_spec s6
        sink.notices (by rw [hs]; exact hnn) (by rw [hs]; omega) (by rw [hs]; omega))
      rw [hs] at hm2 hm3
      rw [ht, bind_ok]
      cases r2 with
      | Err e =>
        rw [uncurry_apply_pair, branch_Err, bind_ok]
        dsimp only
        rw [from_residual_Err, bind_ok, WP.spec_ok]
        exact ⟨rfl, rfl, hpre, more, hm1, by omega, fun st notices => by
          rw [hconv]; simp only [hc, ite_true]; rw [hm3]⟩
      | Ok n =>
        obtain ⟨h5, h6⟩ := hm3
        have h7 := cast_u32 (n := n) (by omega)
        rw [uncurry_apply_pair, branch_Ok, bind_ok]
        dsimp only
        rw [WP.spec_ok]
        refine ⟨rfl, rfl, hpre, more, hm1, by omega, hbound,
          ⟨IDENT, .str (new.take (UScalar.cast .U32 n : U32).val), start.val, stop.val⟩, ?_, ?_⟩
        · rw [IDENT_eq]; exact hval _ _ (by omega)
        · intro st notices
          rw [hconv]
          simp only [hc, ite_true]
          rw [h6, h7]

/-- When the value has no escape character in it: it stays where it is. -/
def asIs (source : Str) (code : U16) (start stop : U32) (self : filter.Filter)
    (back : token.Sink → token.Sink) (sink : token.Sink) (span : token.StrSpan) :
    Result Answer := do
  if code = pg_grammar_tables.pg18.tok.UIDENT
  then
    let s3 := alloc.vec.Vec.deref sink.buf
    let s4 ← token.StrSpan.bytes span source s3
    let (r1, v) ← idents.truncate_identifier s4 true sink.notices
    let cf1 ← core.result.Result.Insts.CoreOpsTry.branch r1
    match cf1 with
    | core.ops.control_flow.ControlFlow.Continue val1 =>
      match span with
      | token.StrSpan.Source start1 _ =>
        let i1 ← lift (UScalar.cast .U32 val1)
        ok (core.result.Result.Ok
          { code := pg_grammar_tables.pg18.tok.IDENT, start := start, «end» := stop,
            value := (token.TokenValue.Str (token.StrSpan.Source start1 i1)) }, self,
          { buf := sink.buf, notices := v }, back)
      | token.StrSpan.Buffer start1 _ =>
        let i1 ← lift (UScalar.cast .U32 val1)
        ok (core.result.Result.Ok
          { code := pg_grammar_tables.pg18.tok.IDENT, start := start, «end» := stop,
            value := (token.TokenValue.Str (token.StrSpan.Buffer start1 i1)) }, self,
          { buf := sink.buf, notices := v }, back)
    | core.ops.control_flow.ControlFlow.Break residual =>
      let r2 ← core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
        token.Token (core.convert.FromSame diag.PgError) residual
      ok (r2, self, { buf := sink.buf, notices := v }, back)
  else
    ok (core.result.Result.Ok
      { code := pg_grammar_tables.pg18.tok.SCONST, start := start, «end» := stop,
        value := token.TokenValue.Str span }, self, sink, back)

theorem asIs_spec {source : Str} {code : U16} {start stop : U32} {self : filter.Filter}
    {back : token.Sink → token.Sink} {sink : token.Sink} {span : token.StrSpan} {escape : U8}
    {str : List U8}
    (hs : Same (strBytes source).val sink.buf.val ⟨code, start, stop, .Str span⟩
      ⟨code, .str str, start.val, stop.val⟩)
    (h0 : NoNul str) (he : escape ∉ str) (hlen : str.length < 2 ^ 32)
    (hn : sink.notices.val.length + str.length < 2 ^ 32) :
    asIs source code start stop self back sink span
      ⦃ x => Converts (strBytes source).val ⟨code, .str str, start.val, stop.val⟩ escape str.length
        self back sink x ⦄ := by
  have hconv : ∀ st notices, convert (strBytes source).val ⟨code, .str str, start.val, stop.val⟩
      escape st notices =
        if code = UIDENT then
          match truncate_identifier str with
          | (.Ok ident, more) => some ⟨.Ok (⟨IDENT, .str ident, start.val, stop.val⟩, st),
              notices ++ more⟩
          | (.Err e, more) => some ⟨.Err e, notices ++ more⟩
        else some ⟨.Ok (⟨SCONST, .str str, start.val, stop.val⟩, st), notices⟩ := by
    intro st notices
    unfold convert
    simp only
    rw [str_udeescape_plain h0 he _ 0 [] rfl]
    simp only [List.nil_append, List.drop_zero]
    rfl
  unfold asIs
  by_cases hc : code = UIDENT
  swap
  · rw [ite_eq_right (by rw [UIDENT_eq]; exact hc), WP.spec_ok]
    refine ⟨rfl, rfl, List.prefix_rfl, [], by simp, by simp, by simp,
      ⟨SCONST, .str str, start.val, stop.val⟩, ⟨SCONST_eq.symm, rfl, rfl, hs.val, hs.span⟩, ?_⟩
    intro st notices
    rw [hconv, ite_eq_right hc, List.append_nil]
  rw [ite_eq_left (by rw [UIDENT_eq]; exact hc)]
  obtain ⟨s4, hs4, hs4'⟩ := bytes_spec span source (alloc.vec.Vec.deref sink.buf)
    (by rw [deref_val]; exact hs.span)
  rw [deref_val] at hs4'
  have hstr : s4.val = str := by
    have := hs4'.symm.trans hs.val.symm
    injection this
  dsimp only
  rw [hs4, bind_ok]
  obtain ⟨⟨r1, v⟩, ht, more, hm1, hm2, hm3⟩ := ok_of_spec (truncate_identifier_spec s4
    sink.notices (by rw [hstr]; exact h0) (by rw [hstr]; omega) (by rw [hstr]; exact hn))
  rw [hstr] at hm2 hm3
  rw [ht, bind_ok]
  cases r1 with
  | Err e =>
    rw [uncurry_apply_pair, branch_Err, bind_ok]
    dsimp only
    rw [from_residual_Err, bind_ok, WP.spec_ok]
    exact ⟨rfl, rfl, List.prefix_rfl, more, hm1, hm2, fun st notices => by
      rw [hconv, ite_eq_left hc, hm3]⟩
  | Ok n =>
    obtain ⟨h5, h6⟩ := hm3
    have h7 := cast_u32 (n := n) (by omega)
    rw [uncurry_apply_pair, branch_Ok, bind_ok]
    cases span with
    | Source start1 len =>
      have h8 : Val.str str = .str (((strBytes source).val.drop start1.val).take len.val) := hs.val
      have h9 : start1.val + len.val ≤ (strBytes source).val.length := hs.span
      injection h8 with h8
      have h10 : n.val ≤ len.val := by
        have := congrArg List.length h8
        rw [List.length_take] at this; omega
      dsimp only
      rw [lift_eq, bind_ok, WP.spec_ok]
      refine ⟨rfl, rfl, List.prefix_rfl, more, hm1, hm2, by simp,
        ⟨IDENT, .str (str.take n.val), start.val, stop.val⟩,
        ⟨IDENT_eq.symm, rfl, rfl, ?_, ?_⟩, ?_⟩
      · show Val.str _ = Val.str ((List.drop _ _).take _)
        rw [h7, h8, List.take_take, Nat.min_eq_left h10]
      · show _ + _ ≤ _
        rw [h7]; omega
      · intro st notices
        rw [hconv, ite_eq_left hc, h6]
    | Buffer start1 len =>
      have h8 : Val.str str = .str ((sink.buf.val.drop start1.val).take len.val) := hs.val
      have h9 : start1.val + len.val ≤ sink.buf.val.length := hs.span
      injection h8 with h8
      have h10 : n.val ≤ len.val := by
        have := congrArg List.length h8
        rw [List.length_take] at this; omega
      dsimp only
      rw [lift_eq, bind_ok, WP.spec_ok]
      refine ⟨rfl, rfl, List.prefix_rfl, more, hm1, hm2, by simp,
        ⟨IDENT, .str (str.take n.val), start.val, stop.val⟩,
        ⟨IDENT_eq.symm, rfl, rfl, ?_, ?_⟩, ?_⟩
      · show Val.str _ = Val.str ((List.drop _ _).take _)
        rw [h7, h8, List.take_take, Nat.min_eq_left h10]
      · show start1.val + _ ≤ sink.buf.val.length
        rw [h7]; omega
      · intro st notices
        rw [hconv, ite_eq_left hc, h6]

/-- All of it, for the value `span`. -/
def convertSpan (source : Str) (code : U16) (start stop : U32) (self : filter.Filter)
    (back : token.Sink → token.Sink) (sink : token.Sink) (span : token.StrSpan) (escape : U8) :
    Result Answer := do
  let s1 := alloc.vec.Vec.deref sink.buf
  let s2 ← token.StrSpan.bytes span source s1
  let b1 ← core.slice.Slice.contains core.cmp.PartialEqU8 s2 escape
  if b1
  then
    let out_start := alloc.vec.Vec.len sink.buf
    match span with
    | token.StrSpan.Source _ _ =>
      let s3 ← lift (Array.to_slice (Std.Array.empty Std.U8))
      let s4 ← token.StrSpan.bytes span source s3
      let (r1, v) ← uescape.str_udeescape source s4 escape start sink.buf
      afterEscapes source code start stop self back sink.notices out_start r1 v
    | token.StrSpan.Buffer _ _ =>
      let s3 := alloc.vec.Vec.deref sink.buf
      let s4 ← token.StrSpan.bytes span source s3
      let body ← alloc.slice.Slice.to_vec core.clone.CloneU8 s4
      let s5 := alloc.vec.Vec.deref body
      let (r1, v) ← uescape.str_udeescape source s5 escape start sink.buf
      afterEscapes source code start stop self back sink.notices out_start r1 v
  else asIs source code start stop self back sink span

theorem convertSpan_spec {source : Str} {code : U16} {start stop : U32} {self : filter.Filter}
    {back : token.Sink → token.Sink} {sink : token.Sink} {span : token.StrSpan} {escape : U8}
    {str : List U8}
    (hs : Same (strBytes source).val sink.buf.val ⟨code, start, stop, .Str span⟩
      ⟨code, .str str, start.val, stop.val⟩)
    (h0 : NoNul str) (he : escape ≠ 0#u8) (hlen : start.val + str.length + 3 < 2 ^ 31)
    (hroom : sink.buf.val.length + str.length < 2 ^ 32)
    (hn : sink.notices.val.length + str.length < 2 ^ 32) :
    convertSpan source code start stop self back sink span escape
      ⦃ x => Converts (strBytes source).val ⟨code, .str str, start.val, stop.val⟩ escape str.length
        self back sink x ⦄ := by
  obtain ⟨s2, hs2, hs2'⟩ := bytes_spec span source (alloc.vec.Vec.deref sink.buf)
    (by rw [deref_val]; exact hs.span)
  rw [deref_val] at hs2'
  have hstr : s2.val = str := by
    have := hs2'.symm.trans hs.val.symm
    injection this
  unfold convertSpan
  dsimp only
  rw [hs2, bind_ok, contains_eq, hstr, bind_ok]
  by_cases hm : escape ∈ str
  swap
  · rw [ite_eq_right (by simpa using hm)]
    exact asIs_spec hs h0 hm (by omega) hn
  rw [ite_eq_left (by simpa using hm)]
  have main : ∀ s : Slice U8, s.val = str →
      (do
        let (r1, v) ← uescape.str_udeescape source s escape start sink.buf
        afterEscapes source code start stop self back sink.notices (alloc.vec.Vec.len sink.buf) r1 v)
      ⦃ x => Converts (strBytes source).val ⟨code, .str str, start.val, stop.val⟩ escape str.length
        self back sink x ⦄ := by
    intro s h
    obtain ⟨⟨r1, v⟩, hr, hw⟩ := ok_of_spec (str_udeescape_spec source s escape start sink.buf
      (by rw [h]; exact h0) he (by rw [h]; exact hlen) (by rw [h]; exact hroom))
    rw [hr, bind_ok, uncurry_apply_pair]
    rw [h] at hw
    exact afterEscapes_spec hroom hn hw
  cases span with
  | Source a b =>
    dsimp only
    rw [lift_eq, bind_ok]
    obtain ⟨s4, hs4, hs4'⟩ := bytes_spec (.Source a b) source
      (Array.to_slice (Std.Array.empty Std.U8)) hs.span
    rw [hs4, bind_ok]
    apply main
    have := hs4'.symm.trans hs.val.symm
    injection this
  | Buffer a b =>
    dsimp only
    rw [bind_ok]
    obtain ⟨v, hv, hv'⟩ := to_vec_eq s2
    rw [hv, bind_ok]
    exact main _ (by rw [deref_val, hv', hstr])

end ScanL.Filter
