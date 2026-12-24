/-
`uescape.rs`, and the small functions that the filter calls: `StrSpan::bytes`,
`contains` and `truncate_identifier`. Each does what `Spec/Filter.lean` says.
-/
import PgLexer.Proofs.Encoding
import PgLexer.Proofs.FilterTokens
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL.Filter

/-! ### Characters and digits -/

theorem strlen_eq {s : List U8} (h : NoNul s) : strlen s = s.length := by
  induction s with
  | nil => rfl
  | cons a s ih =>
    have ha : (a != 0#u8) = true := by simpa using h a List.mem_cons_self
    unfold strlen at ih ⊢
    rw [List.takeWhile_cons, ha]
    simp only [ite_true, List.length_cons, ih fun x hx => h x (List.mem_cons_of_mem _ hx)]

theorem check_uescapechar_eq (b : U8) :
    uescape.check_uescapechar b = ok (check_uescapechar b) := by
  unfold uescape.check_uescapechar
  rw [Classes.is_ascii_hexdigit_eq, Classes.is_space_eq]
  simp only [bind_ok, ok_ite, ok.injEq]
  revert b; each_byte

theorem isxdigit_eq (b : U8) : isxdigit b = hexdigit.has b := by revert b; each_byte

theorem isxdigit_zero : isxdigit 0#u8 = false := by decide

theorem hexval_lt : ∀ {b : U8}, isxdigit b = true → hexval b < 16 :=
  @(forall_u8 (P := fun b => isxdigit b = true → hexval b < 16) (by decide +kernel))

theorem from_u8_val (i : U8) : (core.convert.num.FromU32U8.from i).val = i.val := by
  revert i; each_byte

/-- `numbers::digit_value(b, 16)` -/
theorem digit_value_spec (b : U8) :
    numbers.digit_value b 16#u32 ⦃ o => match o with
      | some d => isxdigit b = true ∧ d.val = hexval b
      | none => isxdigit b = false ⦄ := by
  have hx : isxdigit b = decide (48 ≤ b.val ∧ b.val ≤ 57 ∨ 97 ≤ b.val ∧ b.val ≤ 102 ∨
      65 ≤ b.val ∧ b.val ≤ 70) := rfl
  have hd : hexval b = if 48 ≤ b.val ∧ b.val ≤ 57 then b.val - 48
      else if 97 ≤ b.val ∧ b.val ≤ 102 then b.val - 87
      else if 65 ≤ b.val ∧ b.val ≤ 70 then b.val - 55 else 0 := rfl
  have small : ∀ v : U32, isxdigit b = true → v.val = hexval b →
      (if v < 16#u32 then ok (some v) else ok none : Result (Option U32)) ⦃ o => match o with
        | some d => isxdigit b = true ∧ d.val = hexval b
        | none => isxdigit b = false ⦄ := by
    intro v h1 h2
    have := hexval_lt h1
    rw [ite_eq_left (show v < 16#u32 by scalar_tac), WP.spec_ok]
    exact ⟨h1, h2⟩
  unfold numbers.digit_value
  simp only [lift_eq, bind_ok]
  repeat' split
  all_goals
    first
    | rw [WP.spec_ok]; show isxdigit b = false; rw [hx, decide_eq_false_iff_not]; scalar_tac
    | step as ⟨i, hi⟩
      all_goals
        first
        | scalar_tac
        | exact small _ (by rw [hx, decide_eq_true_eq]; scalar_tac)
            (by rw [from_u8_val, hd]; split_ifs <;> scalar_tac)
        | have hi' := from_u8_val i
          step as ⟨v, hv⟩
          exact small v (by rw [hx, decide_eq_true_eq]; scalar_tac)
            (by rw [hv, hi', hd]; split_ifs <;> scalar_tac)

/-- The `n` hexadecimal digits `f k`, `f (k + 1)`, ..., read after `v`. -/
def hexRun (f : Nat → U8) : Nat → Nat → Nat → Option Nat
  | _, 0, v => some v
  | k, n + 1, v => if isxdigit (f k) then hexRun f (k + 1) n (v * 16 + hexval (f k)) else none

theorem hex_value_loop_spec (n : Nat) : ∀ (s : Slice U8) («from» digits i : Usize) (value : U32),
    i.val + n = digits.val → digits.val ≤ 6 → from.val + 6 < 2 ^ 32 → value.val < 16 ^ i.val →
    strings.hex_value_loop s «from» digits value i
      ⦃ o => o.map (·.val) = hexRun (fun k => byteAt s.val (from.val + k)) i.val n value.val ⦄ := by
  induction n with
  | zero =>
    intro s from_ digits i value h1 _ _ _
    rw [strings.hex_value_loop.eq_def, ite_eq_right (by scalar_tac), WP.spec_ok]
    rfl
  | succ n ih =>
    intro s from_ digits i value h1 h2 h3 h4
    have hp : 16 ^ i.val ≤ 16 ^ 5 := Nat.pow_le_pow_right (by decide) (by omega)
    have hv : value.val < 1048576 := lt_of_lt_of_le h4 (le_trans hp (by decide))
    rw [strings.hex_value_loop.eq_def, ite_eq_left (by scalar_tac)]
    step as ⟨i1, hi1⟩
    step as ⟨i2, hi2⟩
    rw [byte_at_eq, bind_ok]
    step with digit_value_spec as ⟨o, ho⟩
    rw [hexRun, ← hi2]
    cases o with
    | none =>
      simp only at ho
      rw [branch_none, bind_ok, ho]
      simp only [from_residual_none, WP.spec_ok]
      rfl
    | some d =>
      obtain ⟨h5, h6⟩ := ho
      have h7 := hexval_lt h5
      rw [branch_some, bind_ok, h5]
      simp only [lift_eq, bind_ok, ite_true]
      have h8 : (i1 ||| d).val = value.val * 16 + hexval (byteAt s.val i2.val) := by
        have h9 : i1.val = value.val <<< 4 := by
          rw [hi1, Nat.mod_eq_of_lt]
          rw [Nat.shiftLeft_eq]; scalar_tac
        rw [UScalar.val_or, h9, h6, ← Nat.shiftLeft_add_eq_or_of_lt (by omega), Nat.shiftLeft_eq]
      step as ⟨i4, hi4⟩
      refine WP.spec_mono (ih s from_ digits i4 (i1 ||| d) (by omega) h2 h3 ?_) ?_
      · rw [h8, hi4, pow_succ]; omega
      · intro o ho
        rw [ho, h8, hi4]

theorem hex4 (f : Nat → U8) : hexRun f 0 4 0 =
    if isxdigit (f 0) ∧ isxdigit (f 1) ∧ isxdigit (f 2) ∧ isxdigit (f 3) then
      some (hexval (f 0) * 2 ^ 12 + hexval (f 1) * 2 ^ 8 + hexval (f 2) * 2 ^ 4 + hexval (f 3))
    else none := by
  simp only [hexRun]
  split_ifs <;> simp_all
  omega

theorem hex6 (f : Nat → U8) : hexRun f 0 6 0 =
    if isxdigit (f 0) ∧ isxdigit (f 1) ∧ isxdigit (f 2) ∧ isxdigit (f 3) ∧ isxdigit (f 4) ∧
        isxdigit (f 5) then
      some (hexval (f 0) * 2 ^ 20 + hexval (f 1) * 2 ^ 16 + hexval (f 2) * 2 ^ 12 +
        hexval (f 3) * 2 ^ 8 + hexval (f 4) * 2 ^ 4 + hexval (f 5))
    else none := by
  simp only [hexRun]
  split_ifs <;> simp_all
  omega

/-- The order in which `uescape.rs` tries the two forms of an escape. -/
theorem escapeAt_eq (in_ : Nat → U8) : escapeAt in_ =
    match hexRun (fun k => in_ (1 + k)) 0 4 0 with
    | some unicode => some (unicode, 5)
    | none =>
      if in_ 1 = 43#u8 then (hexRun (fun k => in_ (2 + k)) 0 6 0).map (·, 8) else none := by
  rw [hex4, hex6, escapeAt]
  have h43 : (in_ 1).val = 43 ↔ in_ 1 = 43#u8 := by
    rw [← val_eq]; rfl
  simp only [h43, Nat.reduceAdd]
  split_ifs <;> simp_all

/-- `strings::hex_value` of 4 or 6 digits -/
theorem hex_value_spec (s : Slice U8) (i digits : Usize) (h1 : digits.val ≤ 6)
    (h2 : i.val + 6 < 2 ^ 32) :
    strings.hex_value s i digits
      ⦃ o => o.map (·.val) = hexRun (fun k => byteAt s.val (i.val + k)) 0 digits.val 0 ⦄ :=
  hex_value_loop_spec digits.val s i digits 0#usize 0#u32 (by simp) h1 h2 (by simp)

/-! ### Errors -/

/-- `uescape::position`: L410 and L524, which do not leave C's `int`. -/
theorem position_spec (token_start : U32) (offset : Usize)
    (h : token_start.val + offset.val + 3 < 2 ^ 31) :
    uescape.position token_start offset
      ⦃ r => r.val = (offset.val : Int) + token_start.val + 3 ⦄ := by
  unfold uescape.position I64.Insts.CoreConvertFromU32.from
  obtain ⟨i, hi, hi'⟩ := ok_of_spec (UScalar.hcast_inBounds_spec .I64 offset (by scalar_tac))
  obtain ⟨j, hj, hj'⟩ := ok_of_spec (UScalar.hcast_inBounds_spec .I64 token_start (by scalar_tac))
  rw [hi, bind_ok]
  rw [show (ok (UScalar.hcast .I64 token_start) : Result I64) = ok j from hj, bind_ok]
  step as ⟨i2, h2⟩
  step as ⟨i3, h3⟩
  have := IScalar.cast_inBounds_spec .I32 i3 (by scalar_tac)
  rw [lift_eq, WP.spec_ok] at this
  rw [this, h3, h2, hi', hj']

theorem ERRCODE_eq : diag.errcodes.ERRCODE_SYNTAX_ERROR = ERRCODE_SYNTAX_ERROR := by
  unfold diag.errcodes.ERRCODE_SYNTAX_ERROR; rfl

/-- `uescape::located` -/
theorem located_eq (source message : Str) (hint : Option Str) (location : I32) (line : Nat)
    (site : site.Site) (hs : siteAt line = site) :
    uescape.located site source message hint location =
      ok (syntaxError (strBytes source).val line message hint location.val) := by
  unfold uescape.located syntaxError
  rw [as_bytes_eq, bind_ok, diag.errposition, bind_ok]
  cases Diag.errposition (strBytes source).val location.val with
  | Ok position =>
    rw [← ERRCODE_eq]
    cases hint with
    | none =>
      simp only [core.option.Option.map, core.convert.IntoFrom.into,
        alloc.string.String.Insts.CoreConvertFromShared0Str.from, bind_ok, hs, Option.map]
    | some hint =>
      simp only [core.option.Option.map, core.convert.IntoFrom.into,
        uescape.located.closure.Insts.CoreOpsFunctionFnOnceTupleShared3StrString.call_once,
        alloc.string.String.Insts.CoreConvertFromShared0Str.from, bind_ok, bind_tc_ok, hs, Option.map]
  | Err e => rfl

theorem L345_eq : site.table.parser_c.L345 = ok 131#u16 := by
  unfold site.table.parser_c.L345; rfl

theorem L492_eq : site.table.parser_c.L492 = ok 132#u16 := by
  unfold site.table.parser_c.L492; rfl

theorem L521_eq : site.table.parser_c.L521 = ok 133#u16 := by
  unfold site.table.parser_c.L521; rfl

theorem invalid_pair_eq (source : Str) (location : I32) :
    uescape.invalid_pair source location =
      ok (syntaxError (strBytes source).val 521 (toStr "invalid Unicode surrogate pair") none
        location.val) := by
  unfold uescape.invalid_pair
  rw [L521_eq, bind_ok]
  exact located_eq _ _ _ _ 521 _ rfl

theorem invalid_escape_eq (source : Str) (location : I32) :
    uescape.invalid_escape source location =
      ok (syntaxError (strBytes source).val 492 (toStr "invalid Unicode escape")
        (some (toStr "Unicode escapes must be \\XXXX or \\+XXXXXX.")) location.val) := by
  unfold uescape.invalid_escape
  rw [L492_eq, bind_ok]
  exact located_eq _ _ _ _ 492 _ rfl

/-! ### `uescape::str_udeescape` -/

/-- `r` and `out` are what the C returns, `o`: the text is appended to `base`. -/
def Written (base : List U8) (limit : Nat) (o : core.result.Result (List U8) diag.PgError)
    (r : core.result.Result Unit diag.PgError) (out : alloc.vec.Vec U8) : Prop :=
  base <+: out.val ∧
  match r, o with
  | .Ok _, .Ok new => out.val = base ++ new ∧ new.length ≤ limit ∧ NoNul new
  | .Err e, .Err e' => e' = e
  | _, _ => False

/-- What `str_udeescape_loop` does with the code point `c` of an escape of `len`
bytes. The translation has it once for each form of the escape. -/
def codePoint (source : Str) (body : Slice U8) (escape : U8) (token_start : U32)
    (out : alloc.vec.Vec U8) (pair_first : U32) (i : Usize) (at_ : I32) (c : U32) (len : Usize) :
    Result ((core.result.Result Unit diag.PgError) × (alloc.vec.Vec U8)) := do
  let b1 ← encoding.is_valid_codepoint c
  if b1
  then
    if pair_first != 0#u32
    then
      let b2 ← encoding.is_utf16_surrogate_second c
      if b2
      then
        let i5 ← encoding.surrogate_pair_to_codepoint pair_first c
        let out1 ← encoding.push_utf8 i5 out
        let i6 ← i + len
        uescape.str_udeescape_loop source body escape token_start out1 0#u32 i6
      else
        let pe ← uescape.invalid_pair source at_
        ok (core.result.Result.Err pe, out)
    else
      let b2 ← encoding.is_utf16_surrogate_second c
      if b2
      then
        let pe ← uescape.invalid_pair source at_
        ok (core.result.Result.Err pe, out)
      else
        let b3 ← encoding.is_utf16_surrogate_first c
        let (out1, pair_first1) ←
          if b3
          then ok (out, c)
          else
            do
            let out2 ← encoding.push_utf8 c out
            ok (out2, pair_first)
        let i5 ← i + len
        uescape.str_udeescape_loop source body escape token_start out1 pair_first1 i5
  else
    let s ← site.table.parser_c.L345
    let pe ←
      uescape.located s source (toStr "invalid Unicode escape value") none at_
    ok (core.result.Result.Err pe, out)

/-- The loop, with the code of an escape in one place. -/
theorem loop_eq (source : Str) (body : Slice U8) (escape : U8) (token_start : U32)
    (out : alloc.vec.Vec U8) (pair_first : U32) (i : Usize) :
    uescape.str_udeescape_loop source body escape token_start out pair_first i = (do
      let at_ ← uescape.position token_start i
      match body.val[i.val]? with
      | none =>
        if pair_first != 0#u32
        then
          let pe ← uescape.invalid_pair source at_
          ok (core.result.Result.Err pe, out)
        else ok (core.result.Result.Ok (), out)
      | some b =>
        if b != escape
        then
          if pair_first != 0#u32
          then
            let pe ← uescape.invalid_pair source at_
            ok (core.result.Result.Err pe, out)
          else
            let out1 ← alloc.vec.Vec.push out b
            let i2 ← i + 1#usize
            uescape.str_udeescape_loop source body escape token_start out1 pair_first i2
        else
          let i1 ← i + 1#usize
          if byteAt body.val i1.val = escape
          then
            if pair_first != 0#u32
            then
              let pe ← uescape.invalid_pair source at_
              ok (core.result.Result.Err pe, out)
            else
              let out1 ← alloc.vec.Vec.push out b
              let i4 ← i + 2#usize
              uescape.str_udeescape_loop source body escape token_start out1 pair_first i4
          else
            let o1 ← strings.hex_value body i1 4#usize
            match o1 with
            | none =>
              if byteAt body.val i1.val != 43#u8
              then
                let pe ← uescape.invalid_escape source at_
                ok (core.result.Result.Err pe, out)
              else
                let i4 ← i + 2#usize
                let o2 ← strings.hex_value body i4 6#usize
                match o2 with
                | none =>
                  let pe ← uescape.invalid_escape source at_
                  ok (core.result.Result.Err pe, out)
                | some c =>
                  codePoint source body escape token_start out pair_first i at_ c 8#usize
            | some c => codePoint source body escape token_start out pair_first i at_ c 5#usize) := by
  rw [uescape.str_udeescape_loop.eq_def]
  unfold codePoint
  simp only [get_eq, byte_at_eq, bind_ok]
  congr 1
  funext at_
  cases body.val[i.val]? with
  | none => rfl
  | some b =>
    simp only
    cases hb : (b != escape) <;> simp only [ite_true, Bool.false_eq_true, ite_false, bind_ok]
    rfl

theorem utf8_length (c : Nat) : (unicode_to_utf8 c).length ≤ 4 := by
  unfold unicode_to_utf8
  split_ifs <;> simp

theorem pair_pos (a b : Nat) : 0x10000 ≤ surrogate_pair_to_codepoint a b ∧
    surrogate_pair_to_codepoint a b ≤ 0x10FFFF := by
  unfold surrogate_pair_to_codepoint
  omega

theorem Written.mono {base : List U8} {m n : Nat} {o : core.result.Result (List U8) diag.PgError}
    {r : core.result.Result Unit diag.PgError} {out : alloc.vec.Vec U8} (h : Written base m o r out)
    (hmn : m ≤ n) : Written base n o r out := by
  refine ⟨h.1, ?_⟩
  have h := h.2
  cases r <;> cases o <;> simp only at h ⊢
  · exact ⟨h.1, le_trans h.2.1 hmn, h.2.2⟩
  · exact h

/-- The loop does what the C does from every turn after `i`. -/
def Later (source : Str) (body : Slice U8) (escape : U8) (token_start : U32) (base : List U8)
    (i : Nat) : Prop :=
  ∀ (out : alloc.vec.Vec U8) (pair_first : U32) (i' : Usize) (new : List U8),
    i < i'.val → i'.val ≤ body.val.length →
    out.val.length + (body.val.length - i'.val) < 2 ^ 32 → NoNul new → out.val = base ++ new →
    uescape.str_udeescape_loop source body escape token_start out pair_first i'
      ⦃ (r, out') => Written base (new.length + (body.val.length - i'.val))
        (str_udeescape (strBytes source).val body.val escape token_start.val i'.val new
          pair_first.val) r out' ⦄

theorem bne_zero (n : U32) : (n != 0#u32) = decide (n.val ≠ 0) := by
  by_cases h : n = 0#u32
  · subst h; rfl
  · have h0 : n.val ≠ 0 := fun h0 => h (UScalar.eq_of_val_eq h0)
    simp [h, h0]

theorem codePoint_spec {source : Str} {body : Slice U8} {escape : U8} {token_start : U32}
    {out : alloc.vec.Vec U8} {pair_first : U32} {i : Usize} {at_ : I32} {c : U32} {len : Usize}
    {base new : List U8} {location : Int} (hat : at_.val = location)
    (hl : Later source body escape token_start base i.val)
    (h5 : 5 ≤ len.val) (hin : i.val + len.val ≤ body.val.length)
    (hroom : out.val.length + (body.val.length - i.val) < 2 ^ 32) (hnew : NoNul new)
    (hout : out.val = base ++ new) :
    codePoint source body escape token_start out pair_first i at_ c len
      ⦃ (r, out') => Written base (new.length + (body.val.length - i.val))
        (if ¬ (0 < c.val ∧ c.val ≤ 0x10FFFF) then
          .Err (syntaxError (strBytes source).val 345 (toStr "invalid Unicode escape value") none
            location)
        else
          match joinPair pair_first.val c.val with
          | none => .Err (syntaxError (strBytes source).val 521
              (toStr "invalid Unicode surrogate pair") none location)
          | some (unicode, pair_first) =>
            if is_utf16_surrogate_first unicode then
              str_udeescape (strBytes source).val body.val escape token_start.val
                (i.val + len.val) new unicode
            else
              str_udeescape (strBytes source).val body.val escape token_start.val
                (i.val + len.val) (new ++ unicode_to_utf8 unicode) pair_first) r out' ⦄ := by
  have hbase : base <+: out.val := by rw [hout]; exact List.prefix_append ..
  have hmax : 2 ^ 32 - 1 ≤ Usize.max := by scalar_tac
  have h8 := body.property
  -- the text of a code point, and on
  have write : ∀ (u : U32) (p : U32), 0 < u.val → u.val ≤ 0x10FFFF →
      (do
        let out1 ← encoding.push_utf8 u out
        let i6 ← i + len
        uescape.str_udeescape_loop source body escape token_start out1 p i6)
      ⦃ (r, out') => Written base (new.length + (body.val.length - i.val))
        (str_udeescape (strBytes source).val body.val escape token_start.val (i.val + len.val)
          (new ++ unicode_to_utf8 u.val) p.val) r out' ⦄ := by
    intro u p h0 h1
    have h4 := utf8_length u.val
    obtain ⟨out1, ho1, ho1'⟩ := ok_of_spec (push_utf8_spec u out h1 (by omega))
    rw [ho1, bind_ok]
    step as ⟨i6, hi6⟩
    rw [← hi6]
    refine WP.spec_mono (hl out1 p i6 (new ++ unicode_to_utf8 u.val) (by omega) (by omega) ?_
      (noNul_append hnew (noNul_utf8 h0 h1)) (by rw [ho1', hout, List.append_assoc])) ?_
    · rw [ho1', List.length_append]; omega
    · rintro ⟨r, out'⟩ hr
      exact hr.mono (by rw [List.length_append]; omega)
  unfold codePoint
  rw [is_valid_codepoint_eq, bind_ok]
  by_cases hc : 0 < c.val ∧ c.val ≤ 0x10FFFF
  swap
  · have he := located_eq source (toStr "invalid Unicode escape value") none at_ 345 131#u16 rfl
    rw [ite_eq_right (by simpa using hc), ite_eq_left hc, L345_eq, bind_ok, he, bind_ok,
      WP.spec_ok, hat]
    exact ⟨hbase, rfl⟩
  rw [ite_eq_left (by simpa using hc), ite_eq_right (not_not.2 hc), is_utf16_surrogate_second_eq,
    is_utf16_surrogate_first_eq, bne_zero, invalid_pair_eq, hat]
  simp only [bind_ok, decide_eq_true_eq]
  unfold joinPair
  by_cases hp : pair_first.val ≠ 0
  · rw [ite_eq_left hp, ite_eq_left hp]
    cases h2 : is_utf16_surrogate_second c.val with
    | false =>
      simp only [Bool.false_eq_true, ite_false, WP.spec_ok]
      exact ⟨hbase, rfl⟩
    | true =>
      simp only [ite_true]
      have hpos := pair_pos pair_first.val c.val
      rw [ite_eq_right (by unfold is_utf16_surrogate_first; simp; omega)]
      obtain ⟨u, hu, hu'⟩ := ok_of_spec (surrogate_pair_to_codepoint_spec pair_first c)
      rw [hu, bind_ok, ← hu']
      exact write u 0#u32 (by omega) (by omega)
  · rw [ite_eq_right hp, ite_eq_right hp]
    cases h2 : is_utf16_surrogate_second c.val with
    | true =>
      simp only [ite_true, WP.spec_ok]
      exact ⟨hbase, rfl⟩
    | false =>
      simp only [Bool.false_eq_true, ite_false]
      cases h1 : is_utf16_surrogate_first c.val with
      | true =>
        simp only [ite_true, bind_ok]
        step as ⟨i5, hi5⟩
        rw [← hi5]
        refine WP.spec_mono (hl out c i5 new (by omega) (by omega) (by omega) hnew hout) ?_
        rintro ⟨r, out'⟩ hr
        exact hr.mono (by omega)
      | false =>
        simp only [Bool.false_eq_true, ite_false, Std.bind_assoc, bind_ok]
        exact write c pair_first hc.1 hc.2

theorem lt_of_xdigit {l : List U8} {k : Nat} (h : isxdigit (byteAt l k) = true) :
    k < l.length := by
  by_contra hge
  rw [byteAt_of_le (by omega), isxdigit_zero] at h
  cases h

/-- An escape lies inside the text. -/
theorem escapeAt_len {l : List U8} {i unicode len : Nat}
    (h : escapeAt (fun k => byteAt l (i + k)) = some (unicode, len)) :
    5 ≤ len ∧ i + len ≤ l.length := by
  unfold escapeAt at h
  split_ifs at h with h1 h2 <;> simp only [Option.some.injEq, Prod.mk.injEq] at h
  · have := lt_of_xdigit h1.2.2.2; omega
  · have := lt_of_xdigit h2.2.2.2.2.2.2; omega

/-- `uescape::str_udeescape`, from a turn of its loop. -/
theorem str_udeescape_loop_spec (source : Str) (body : Slice U8) (escape : U8) (token_start : U32)
    (base : List U8) (hn : NoNul body.val) (he : escape ≠ 0#u8)
    (hlen : token_start.val + body.val.length + 3 < 2 ^ 31) (n : Nat) :
    ∀ (out : alloc.vec.Vec U8) (pair_first : U32) (i : Usize) (new : List U8),
      body.val.length - i.val = n → i.val ≤ body.val.length →
      out.val.length + (body.val.length - i.val) < 2 ^ 32 → NoNul new → out.val = base ++ new →
      uescape.str_udeescape_loop source body escape token_start out pair_first i
        ⦃ (r, out') => Written base (new.length + (body.val.length - i.val))
          (str_udeescape (strBytes source).val body.val escape token_start.val i.val new
            pair_first.val) r out' ⦄ := by
  induction n using Nat.strong_induction_on with
  | _ n ih =>
    intro out pair_first i new hin hi hroom hnew hout
    have hbase : base <+: out.val := by rw [hout]; exact List.prefix_append ..
    have hl : Later source body escape token_start base i.val := by
      intro out pair_first i' new h1 h2 h3 h4 h5
      exact ih _ (by omega) out pair_first i' new rfl h2 h3 h4 h5
    obtain ⟨at_, hat, hat'⟩ := ok_of_spec (position_spec token_start i (by omega))
    rw [loop_eq, hat, bind_ok, str_udeescape.eq_def]
    dsimp only
    rw [bne_zero, invalid_pair_eq, hat']
    simp only [decide_eq_true_eq, bind_ok]
    have h0 : (body.val.getD (i.val + 0) 0#u8 = 0#u8) ↔ ¬ i.val < body.val.length := by
      rw [Nat.add_zero]; exact (hn.byteAt_eq_zero).trans (by omega)
    have hmax : 2 ^ 32 - 1 ≤ Usize.max := by scalar_tac
    have h8 := body.property
    by_cases hlt : i.val < body.val.length
    swap
    · rw [List.getElem?_eq_none (by omega), dite_eq_left (h0.2 hlt)]
      simp only
      by_cases hp : pair_first.val ≠ 0
      · rw [ite_eq_left hp, ite_eq_left hp, WP.spec_ok]
        exact ⟨hbase, rfl⟩
      · rw [ite_eq_right hp, ite_eq_right hp, WP.spec_ok]
        exact ⟨hbase, hout, by omega, hnew⟩
    rw [getElem?_eq_byteAt hlt, dite_eq_right (by rw [h0]; exact not_not.2 hlt)]
    simp only
    -- a byte that stands for itself, and on
    have write : ∀ (b : U8) (len : Usize), b ≠ 0#u8 → 1 ≤ len.val →
        i.val + len.val ≤ body.val.length →
        (do
          let out1 ← alloc.vec.Vec.push out b
          let i2 ← i + len
          uescape.str_udeescape_loop source body escape token_start out1 pair_first i2)
        ⦃ (r, out') => Written base (new.length + (body.val.length - i.val))
          (str_udeescape (strBytes source).val body.val escape token_start.val (i.val + len.val)
            (new ++ [b]) pair_first.val) r out' ⦄ := by
      intro b len h1 h2 h3
      step as ⟨out1, ho1⟩
      step as ⟨i2, hi2⟩
      rw [← hi2]
      refine WP.spec_mono (hl out1 pair_first i2 (new ++ [b]) (by omega) (by omega) ?_
        (noNul_append hnew (noNul_single h1)) (by rw [ho1, hout, List.append_assoc])) ?_
      · rw [ho1, List.length_append]; simp only [List.length_singleton]; omega
      · rintro ⟨r, out'⟩ hr
        exact hr.mono (by rw [List.length_append]; simp only [List.length_singleton]; omega)
    by_cases hb : byteAt body.val i.val = escape
    swap
    · rw [ite_eq_left (show (byteAt body.val i.val != escape) = true by rw [bne_iff_ne]; exact hb),
        ite_eq_right (show ¬ body.val.getD (i.val + 0) 0#u8 = escape from hb)]
      by_cases hp : pair_first.val ≠ 0
      · rw [ite_eq_left hp, ite_eq_left hp, WP.spec_ok]
        exact ⟨hbase, rfl⟩
      · rw [ite_eq_right hp, ite_eq_right hp]
        exact write (byteAt body.val i.val) 1#usize
          (fun h => by have := hn.byteAt_eq_zero.1 h; omega) (by decide)
          (by show i.val + 1 ≤ _; omega)
    rw [ite_eq_right (show ¬ (byteAt body.val i.val != escape) = true by rw [bne_iff_ne]; exact fun h => h hb),
      ite_eq_left (show body.val.getD (i.val + 0) 0#u8 = escape from hb)]
    step as ⟨i1, hi1⟩
    by_cases hb1 : byteAt body.val i1.val = escape
    · have h2 := hn.lt_of_byteAt (by rw [hb1]; exact he)
      rw [ite_eq_left hb1,
        ite_eq_left (show body.val.getD (i.val + 1) 0#u8 = escape by rw [← hi1]; exact hb1)]
      by_cases hp : pair_first.val ≠ 0
      · rw [ite_eq_left hp, ite_eq_left hp, WP.spec_ok]
        exact ⟨hbase, rfl⟩
      · rw [ite_eq_right hp, ite_eq_right hp, hb]
        exact write escape 2#usize he (by decide) (by show i.val + 2 ≤ _; omega)
    rw [ite_eq_right hb1,
      ite_eq_right (show ¬ body.val.getD (i.val + 1) 0#u8 = escape by rw [← hi1]; exact hb1)]
    obtain ⟨o1, ho1, ho1'⟩ := ok_of_spec (hex_value_spec body i1 4#usize (by decide) (by omega))
    have hesc := escapeAt_eq (fun k => byteAt body.val (i.val + k))
    have h4 : hexRun (fun k => byteAt body.val (i.val + (1 + k))) 0 4 0 = o1.map (·.val) := by
      rw [ho1', hi1]; simp only [Nat.add_assoc]; rfl
    rw [h4] at hesc
    rw [ho1, bind_ok]
    generalize he' : escapeAt (fun k => body.val.getD (i.val + k) 0#u8) = e
    replace he' : escapeAt (fun k => byteAt body.val (i.val + k)) = e := he'
    rw [he'] at hesc
    cases o1 with
    | some c =>
      simp only [Option.map_some] at hesc
      subst hesc
      simp only
      exact codePoint_spec hat' hl (by decide) (escapeAt_len he').2 hroom hnew hout
    | none =>
      simp only [Option.map_none] at hesc
      simp only
      by_cases hplus : byteAt body.val i1.val = 43#u8
      swap
      · rw [ite_eq_right (show ¬ byteAt body.val (i.val + 1) = 43#u8 by rw [← hi1]; exact hplus)]
          at hesc
        subst hesc
        rw [ite_eq_left (by rw [bne_iff_ne]; exact hplus), invalid_escape_eq, bind_ok, WP.spec_ok,
          hat']
        exact ⟨hbase, rfl⟩
      rw [ite_eq_left (show byteAt body.val (i.val + 1) = 43#u8 by rw [← hi1]; exact hplus)] at hesc
      rw [ite_eq_right (by rw [bne_iff_ne]; exact fun h => h hplus)]
      step as ⟨i4, hi4⟩
      obtain ⟨o2, ho2, ho2'⟩ := ok_of_spec (hex_value_spec body i4 6#usize (by decide) (by omega))
      have h6 : hexRun (fun k => byteAt body.val (i.val + (2 + k))) 0 6 0 = o2.map (·.val) := by
        rw [ho2', hi4]; simp only [Nat.add_assoc]; rfl
      rw [h6] at hesc
      rw [ho2, bind_ok]
      cases o2 with
      | some c =>
        simp only [Option.map_some] at hesc
        subst hesc
        simp only
        exact codePoint_spec hat' hl (by decide) (escapeAt_len he').2 hroom hnew hout
      | none =>
        simp only [Option.map_none] at hesc
        subst hesc
        simp only
        rw [invalid_escape_eq, bind_ok, WP.spec_ok, hat']
        exact ⟨hbase, rfl⟩

/-- `uescape::str_udeescape` does what parser.c's `str_udeescape` does. -/
theorem str_udeescape_spec (source : Str) (body : Slice U8) (escape : U8) (token_start : U32)
    (out : alloc.vec.Vec U8) (hn : NoNul body.val) (he : escape ≠ 0#u8)
    (hlen : token_start.val + body.val.length + 3 < 2 ^ 31)
    (hroom : out.val.length + body.val.length < 2 ^ 32) :
    uescape.str_udeescape source body escape token_start out
      ⦃ (r, out') => Written out.val body.val.length
        (str_udeescape (strBytes source).val body.val escape token_start.val) r out' ⦄ := by
  refine WP.spec_mono (str_udeescape_loop_spec source body escape token_start out.val hn he hlen
    body.val.length out 0#u32 0#usize [] (by simp) (by simp) (by simpa using hroom) noNul_nil
    (by simp)) ?_
  rintro ⟨r, out'⟩ hr
  exact hr.mono (by simp)

/-! ### Two facts about parser.c's `str_udeescape` -/

/-- What `str_udeescape` writes is no longer than what it reads, so L396-L401
never make `new` larger. -/
theorem str_udeescape_length {src str : List U8} {escape : U8} {position : Nat} (n : Nat) :
    ∀ (i : Nat) (new : List U8) (pair_first : Nat) (r : List U8), str.length - i = n →
      str_udeescape src str escape position i new pair_first = .Ok r →
      r.length ≤ new.length + (str.length - i) := by
  induction n using Nat.strong_induction_on with
  | _ n ih =>
    intro i new pair_first r hn h
    rw [str_udeescape.eq_def] at h
    dsimp only at h
    split at h
    · split at h
      · cases h
      · cases h; omega
    · next h0 =>
      have hlt : i < str.length := by
        by_contra hge
        exact h0 (List.getD_eq_default _ _ (by omega))
      split at h
      · next ha =>
        split at h
        · next hb =>
          have h1 : i + 1 < str.length := by
            by_contra hge
            exact h0 (by rw [ha, ← hb]; exact List.getD_eq_default _ _ (by omega))
          split at h
          · cases h
          · have := ih _ (by omega) (i + 2) _ _ r rfl h
            rw [List.length_append] at this
            simp only [List.length_singleton] at this
            omega
        · split at h
          · cases h
          · next unicode len he =>
            obtain ⟨h5, h6⟩ := escapeAt_len he
            split at h
            · cases h
            · split at h
              · cases h
              · split at h
                · have := ih _ (by omega) (i + len) _ _ r rfl h
                  omega
                · next u _ _ _ =>
                  have h4 := utf8_length u
                  have := ih _ (by omega) (i + len) _ _ r rfl h
                  rw [List.length_append] at this
                  omega
      · split at h
        · cases h
        · have := ih _ (by omega) (i + 1) _ _ r rfl h
          rw [List.length_append] at this
          simp only [List.length_singleton] at this
          omega

/-- A text without the escape character stands for itself. -/
theorem str_udeescape_plain {src str : List U8} {escape : U8} {position : Nat} (hn : NoNul str)
    (he : escape ∉ str) (n : Nat) : ∀ (i : Nat) (new : List U8), str.length - i = n →
      str_udeescape src str escape position i new 0 = .Ok (new ++ str.drop i) := by
  induction n with
  | zero =>
    intro i new h
    rw [str_udeescape.eq_def]
    dsimp only
    rw [dite_eq_left (List.getD_eq_default _ _ (by omega)), List.drop_eq_nil_of_le (by omega)]
    simp
  | succ n ih =>
    intro i new h
    have hlt : i < str.length := by omega
    have hb : str.getD (i + 0) 0#u8 = str[i] := byteAt_of_lt hlt
    have hm : str[i] ∈ str := List.getElem_mem hlt
    rw [str_udeescape.eq_def]
    dsimp only
    rw [dite_eq_right (by rw [hb]; exact hn _ hm), ite_eq_right (by rw [hb]; exact fun h => he (h ▸ hm)),
      ite_eq_right (by simp), ih (i + 1) _ (by omega), hb, List.append_assoc,
      List.drop_eq_getElem_cons hlt]
    rfl

end ScanL.Filter
