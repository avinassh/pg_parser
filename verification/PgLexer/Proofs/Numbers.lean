/-
`numbers.rs`: the fourteen rules for numbers, and `pg_strtoint32_safe`.

`NumbersChoice.lean` has the automaton's states at a number, `NumbersScan.lean`
the match that it takes, `NumbersValue.lean` `integer_value`, and
`NumbersRun.lean` `longest_number`. Here: the actions.
-/
import PgLexer.Proofs.NumbersRun
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL
namespace Numbers

/-! ### A piece of the source -/

theorem byteAt_slice {l : List U8} {i e j : Nat} (h : i + j < e) (he : e ≤ l.length) :
    byteAt (slice l i e) j = byteAt l (i + j) := by
  unfold byteAt
  rw [List.getD_eq_getElem?_getD, slice_getElem? h he]; rfl

theorem sepEnd_slice {p : U8 → Bool} (h0 : p 0#u8 = false) {l : List U8} {i e : Nat}
    (he : e ≤ l.length) (q : Nat) :
    ∀ j, i + j = q → q ≤ e → sepEnd p l q = e → sepEnd p (slice l i e) j = e - i := by
  induction q using sepEnd_induct (src := l) h0 with
  | digit q hq h heq ih =>
    intro j hj hle hs
    rw [heq] at hs
    have := le_sepEnd p l (q + 1)
    rw [sepEnd_eq h0, byteAt_slice (by omega) he, hj, ite_eq_left h]
    exact ih (j + 1) (by omega) (by omega) hs
  | under q hq h h1 h2 heq ih =>
    intro j hj hle hs
    rw [heq] at hs
    have := le_sepEnd p l (q + 2)
    rw [sepEnd_eq h0, byteAt_slice (by omega) he, byteAt_slice (by omega) he, hj,
      ite_eq_right (by simp [h]), show i + (j + 1) = q + 1 by omega, ite_eq_left ⟨h1, h2⟩]
    exact ih (j + 2) (by omega) (by omega) hs
  | stop q h1 h2 heq =>
    intro j hj hle hs
    rw [heq] at hs
    have hl := slice_length (i := i) he
    rw [sepEnd_eq h0, byteAt_of_le (by omega), ite_eq_right (by simp [h0]),
      ite_eq_right (by rintro ⟨h, -⟩; exact absurd h (by decide))]
    omega

theorem isDecimal_slice {l : List U8} {i e : Nat} (hd : decdigit.has (byteAt l i) = true)
    (h : e = sepEnd decdigit.has l (i + 1)) (he : e ≤ l.length) :
    IsDecimal (slice l i e) := by
  have := le_sepEnd decdigit.has l (i + 1)
  refine ⟨?_, ?_⟩
  · rw [byteAt_slice (by omega) he]; exact hd
  · rw [sepEnd_slice dec_zero he (i + 1) 1 rfl (by omega) h.symm, slice_length he]

theorem isRadix_slice {l : List U8} {i e : Nat} {r : Radix} (h0 : byteAt l i = 48#u8)
    (h1 : radixOf (byteAt l (i + 1)) = some r) (h2 : i + 2 < e) (h3 : e = sepEnd r.digit l (i + 2))
    (he : e ≤ l.length) : IsRadix r (slice l i e) := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [byteAt_slice (by omega) he]; exact h0
  · rw [byteAt_slice (by omega) he]; exact h1
  · rw [slice_length he]; omega
  · rw [sepEnd_slice r.digit_zero he (i + 2) 2 rfl (by omega) h3.symm, slice_length he]

/-- `s.get(a..b).unwrap_or_default()` -/
theorem get_range (s : Slice U8) (a b : Usize) (h : a.val ≤ b.val) (hb : b.val ≤ s.val.length) :
    ∃ o t, core.slice.Slice.get (core.slice.index.SliceIndexRangeUsizeSlice U8) s
        { start := a, «end» := b } = ok o ∧
      core.option.Option.unwrap_or_default (Shared0Slice.Insts.CoreDefaultDefault U8) o = ok t ∧
      t.val = slice s.val a.val b.val := by
  have hget : core.slice.Slice.get (core.slice.index.SliceIndexRangeUsizeSlice U8) s
      { start := a, «end» := b } =
      core.slice.index.SliceIndexRangeUsizeSlice.get { start := a, «end» := b } s := rfl
  rw [hget, core.slice.index.SliceIndexRangeUsizeSlice.get, ite_eq_left ⟨h, hb⟩]
  exact ⟨_, _, rfl, rfl, by rw [Slice.from_val]; rfl⟩

/-! ### The machine at a number -/

def patOf : numbers.Rule → Pat
  | .Decinteger => .decinteger
  | .Hexinteger => .hexinteger
  | .Octinteger => .octinteger
  | .Bininteger => .bininteger
  | .Hexfail => .hexfail
  | .Octfail => .octfail
  | .Binfail => .binfail
  | .Numeric => .numeric
  | .Numericfail => .numericfail
  | .Real => .real
  | .Realfail => .realfail
  | .IntegerJunk => .integer_junk
  | .NumericJunk => .numeric_junk
  | .RealJunk => .real_junk

theorem pats_ruleNo (r : numbers.Rule) : Start.initial.pats[ruleNo r]? = some (patOf r) := by
  cases r <;> rfl

/-- When flex takes a rule from `i` to `e`, the call ends as its action does. -/
theorem answers {c : Ctx} {i e k : Nat} {p : Pat} {o : Outcome}
    (hch : choice .initial c.src i = some (k, e - i)) (hp : Start.initial.pats[k]? = some p)
    (hlt : i < e)
    (h : ∀ st : St, st.pos = e → st.notices = [] →
      initialAction c st i p (slice c.src i e) = some (.stop o)) : Answers c i o := by
  rintro st ⟨h1, h2, h3⟩
  subst h2
  have ht := turn_initial h1 hch (by omega) hp
  rw [show (c.src.drop st.pos).take (e - st.pos) = slice c.src st.pos e from rfl,
    h { st with pos := st.pos + (e - st.pos) } (by simp only; omega) h3] at ht
  exact run_stop ht

/-- What `process_integer_literal` returns for a token from `i` to `e`. -/
def intTok (i e : Nat) (w : List U8) : Tok :=
  match strtoint32 w with
  | some v => ⟨266#u16, .int v, i, e⟩
  | none => ⟨260#u16, .str w, i, e⟩

theorem process_integer_literal_eq {st : St} {i e : Nat} (w : List U8) (hp : st.pos = e)
    (hy : st.yylloc = i) (hn : st.notices = []) :
    ScanL.process_integer_literal st w = .stop ⟨.Ok (intTok i e w), []⟩ := by
  unfold ScanL.process_integer_literal intTok St.ret
  rw [hn, hp, hy]
  cases strtoint32 w <;> rfl

theorem ICONST_eq : pg_grammar_tables.pg18.tok.ICONST = 266#u16 := by
  unfold pg_grammar_tables.pg18.tok.ICONST; rfl

theorem FCONST_eq : pg_grammar_tables.pg18.tok.FCONST = 260#u16 := by
  unfold pg_grammar_tables.pg18.tok.FCONST; rfl

theorem L1028_eq : site.table.scan_l.L1028 = ok 114#u16 := by unfold site.table.scan_l.L1028; rfl
theorem L1032_eq : site.table.scan_l.L1032 = ok 115#u16 := by unfold site.table.scan_l.L1032; rfl
theorem L1036_eq : site.table.scan_l.L1036 = ok 116#u16 := by unfold site.table.scan_l.L1036; rfl
theorem L1056_eq : site.table.scan_l.L1056 = ok 117#u16 := by unfold site.table.scan_l.L1056; rfl
theorem L1060_eq : site.table.scan_l.L1060 = ok 118#u16 := by unfold site.table.scan_l.L1060; rfl
theorem L1064_eq : site.table.scan_l.L1064 = ok 119#u16 := by unfold site.table.scan_l.L1064; rfl
theorem L1068_eq : site.table.scan_l.L1068 = ok 120#u16 := by unfold site.table.scan_l.L1068; rfl

/-! ### The Rust actions -/

/-- `numbers::integer_value` -/
theorem integer_value_spec (s : Slice U8) (h : IsDecimal s.val ∨ ∃ r, IsRadix r s.val) :
    numbers.integer_value s ⦃ r => r.map (·.val) = strtoint32 s.val ⦄ := by
  rcases h with h | ⟨r, h⟩
  · exact integer_value_dec s h
  · exact integer_value_radix s h

/-- `Lexer::process_integer_literal` -/
theorem process_integer_literal_spec (self : lexer.Lexer) (start e : Usize) (sink : token.Sink)
    (hlen : (strBytes self.src).val.length ≤ 2 ^ 30) (hs : start.val ≤ e.val)
    (he : e.val ≤ (strBytes self.src).val.length)
    (hv : IsDecimal (slice (strBytes self.src).val start.val e.val) ∨
      ∃ r, IsRadix r (slice (strBytes self.src).val start.val e.val))
    (ha : Answers (ctx self) start.val
      ⟨.Ok (intTok start.val e.val (slice (strBytes self.src).val start.val e.val)), []⟩) :
    (do
      let (t, self1) ← numbers.Lexer.process_integer_literal self start e
      ok (core.result.Result.Ok t, self1) : Result _)
      ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
  unfold numbers.Lexer.process_integer_literal
  obtain ⟨o, t, h1, h2, h3⟩ := get_range (strBytes self.src) start e hs he
  rw [← h3] at hv ha
  obtain ⟨v, hv1, hv2⟩ := ok_of_spec (integer_value_spec t hv)
  simp only [bytes_eq, bind_ok, h1, h2, hv1]
  unfold intTok at ha
  rw [← hv2] at ha
  cases v with
  | none =>
    simp only [numbers.source_span, lift_eq, bind_ok, Std.bind_assoc]
    step as ⟨l, hl⟩
    obtain ⟨g1, g2⟩ := valOf_source (buf := sink.buf.val) hlen hs he (l := l) (by omega)
    refine Lexes.tok_spec ?_ hlen hs he g2
    rw [g1, FCONST_eq]
    rw [h3] at ha; exact ha
  | some v =>
    refine Lexes.tok_spec ?_ hlen hs he trivial
    rw [ICONST_eq]; exact ha

end Numbers

/-- `Lexer::lex_number` -/
theorem lex_number_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self))
    (h0 : decdigit.has (byteAt (text self) start.val) = true ∨
      byteAt (text self) start.val = 46#u8 ∧
        decdigit.has (byteAt (text self) (start.val + 1)) = true) :
    numbers.Lexer.lex_number self start
      ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
  unfold text at *
  have hlen := hi.len
  unfold numbers.Lexer.lex_number
  rw [bytes_eq, bind_ok]
  step with Numbers.longest_number_spec (strBytes self.src) start h0 as ⟨best, hch, h1, h2, hsh⟩
  obtain ⟨e, r⟩ := best
  simp only at hch h1 h2 hsh ⊢
  have hle : (strBytes self.src).val.length ≤ 2 ^ 30 := by omega
  have ans : ∀ {o : Outcome}, (∀ st : St, st.pos = e.val → st.notices = [] →
      initialAction (ctx self) st start.val (Numbers.patOf r)
        (slice (strBytes self.src).val start.val e.val) = some (.stop o)) →
      Answers (ctx self) start.val o := fun h =>
    Numbers.answers (c := ctx self) hch (Numbers.pats_ruleNo r) h1 h
  -- An integer
  have int : (Numbers.IsDecimal (slice (strBytes self.src).val start.val e.val) ∨
        ∃ r, Numbers.IsRadix r (slice (strBytes self.src).val start.val e.val)) →
      (∀ st : St, initialAction (ctx self) st start.val (Numbers.patOf r)
        (slice (strBytes self.src).val start.val e.val) =
        some (process_integer_literal (st.set_yylloc start.val)
          (slice (strBytes self.src).val start.val e.val))) →
      (do
        let (t, self1) ← numbers.Lexer.process_integer_literal self start e
        ok (core.result.Result.Ok t, self1) : Result _)
        ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
    intro hv ha
    refine Numbers.process_integer_literal_spec self start e sink hle (by omega) h2 hv (ans ?_)
    intro st hp hn
    rw [ha, Numbers.process_integer_literal_eq (st := st.set_yylloc start.val) (i := start.val)
      (e := e.val) _ hp rfl hn]
  -- Text for the grammar to read
  have num : (∀ st : St, initialAction (ctx self) st start.val (Numbers.patOf r)
        (slice (strBytes self.src).val start.val e.val) =
        some ((st.set_yylloc start.val).ret 260#u16
          (.str (slice (strBytes self.src).val start.val e.val)))) →
      (do
        let ss ← numbers.source_span start e
        let (t, self1) ← lexer.Lexer.token self pg_grammar_tables.pg18.tok.FCONST start e
          (token.TokenValue.Str ss)
        ok (core.result.Result.Ok t, self1) : Result _)
        ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
    intro ha
    simp only [numbers.source_span, lift_eq, bind_ok, Std.bind_assoc]
    step as ⟨l, hl⟩
    obtain ⟨g1, g2⟩ := valOf_source (buf := sink.buf.val) hle (by omega) h2 (l := l) (by omega)
    refine Lexes.tok_spec (ans ?_) hle (by omega) h2 g2
    intro st hp hn
    rw [ha, g1, Numbers.FCONST_eq, St.ret]
    simp only [St.set_yylloc, hp, hn]; rfl
  -- An error
  have err : ∀ {line : Nat} {site : Result site.Site} {m : Str}, site = ok (siteAt line) →
      (∀ st : St, initialAction (ctx self) st start.val (Numbers.patOf r)
        (slice (strBytes self.src).val start.val e.val) =
        some (yyerror (ctx self) (st.set_yylloc start.val) line m)) →
      (do
        let s ← site
        let pe ← lexer.Lexer.yyerror self s m start e
        ok (core.result.Result.Err pe, self) : Result _)
        ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
    intro line site m hs ha
    rw [hs, bind_ok, Lexer.yyerror_eq _ _ _ _ _ (by omega) (by omega), bind_ok, WP.spec_ok]
    refine Lexes.err (ans ?_)
    intro st hp hn
    rw [ha, yyerror, St.raise]
    simp only [St.set_yylloc, hp, hn]
  cases r with
  | Decinteger =>
    obtain ⟨d1, d2⟩ := hsh.dec rfl
    exact int (.inl (Numbers.isDecimal_slice d1 d2 h2)) (fun _ => rfl)
  | Hexinteger =>
    obtain ⟨d1, d2, d3, d4⟩ := hsh.radix .hex rfl
    exact int (.inr ⟨_, Numbers.isRadix_slice d1 d2 d3 d4 h2⟩) (fun _ => rfl)
  | Octinteger =>
    obtain ⟨d1, d2, d3, d4⟩ := hsh.radix .oct rfl
    exact int (.inr ⟨_, Numbers.isRadix_slice d1 d2 d3 d4 h2⟩) (fun _ => rfl)
  | Bininteger =>
    obtain ⟨d1, d2, d3, d4⟩ := hsh.radix .bin rfl
    exact int (.inr ⟨_, Numbers.isRadix_slice d1 d2 d3 d4 h2⟩) (fun _ => rfl)
  | Hexfail => exact err (line := 1028) Numbers.L1028_eq (fun _ => rfl)
  | Octfail => exact err (line := 1032) Numbers.L1032_eq (fun _ => rfl)
  | Binfail => exact err (line := 1036) Numbers.L1036_eq (fun _ => rfl)
  | Numeric => exact num (fun _ => rfl)
  | Real => exact num (fun _ => rfl)
  | Numericfail =>
    -- `1..`: throw back the `..`, and treat it as an integer
    obtain ⟨d1, d2⟩ := hsh.dots rfl
    have := Numbers.le_sepEnd decdigit.has (strBytes self.src).val (start.val + 1)
    step as ⟨e', he'⟩
    refine Numbers.process_integer_literal_spec self start e' sink hle (by omega) (by omega)
      (.inl (Numbers.isDecimal_slice d1 (by omega) (by omega))) (ans ?_)
    intro st hp hn
    show some (process_integer_literal ((st.yyless start.val
      ((slice (strBytes self.src).val start.val e.val).length - 2)).set_yylloc start.val)
      ((slice (strBytes self.src).val start.val e.val).take
        ((slice (strBytes self.src).val start.val e.val).length - 2))) = _
    rw [slice_length h2, slice_take (by omega),
      show start.val + (e.val - start.val - 2) = e'.val by omega,
      Numbers.process_integer_literal_eq
        (st := (st.yyless start.val (e.val - start.val - 2)).set_yylloc start.val) (i := start.val)
        (e := e'.val) _ (by simp only [St.yyless, St.set_yylloc]; omega) rfl hn]
  | Realfail => exact err (line := 1056) Numbers.L1056_eq (fun _ => rfl)
  | IntegerJunk => exact err (line := 1060) Numbers.L1060_eq (fun _ => rfl)
  | NumericJunk => exact err (line := 1064) Numbers.L1064_eq (fun _ => rfl)
  | RealJunk => exact err (line := 1068) Numbers.L1068_eq (fun _ => rfl)

end ScanL
