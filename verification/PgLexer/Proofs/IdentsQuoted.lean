/-
`idents.rs`: the text of a quoted identifier, up to the quote that ends it.
-/
import PgLexer.Proofs.IdentsFlex
import PgLexer.Proofs.IdentsFold
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

theorem Holds.prefix_ {src buf0 buf lits : List U8} {lit : lexer.Literal}
    (h : Holds src buf0 lit buf lits) : buf0 <+: buf := by
  cases hb : lit.in_buf with
  | false => rw [(h.source hb).1]
  | true => rw [(h.buffer hb).1]; exact List.prefix_append _ _

namespace Idents

variable {c : Ctx} {st : St} {u : Bool} {start pos : Nat} {lits : List U8}

/-! ### The machine's turns -/

/-- flex is inside the quotes, at `i`, and has read `lits`. -/
structure InBody (u : Bool) (loc : Nat) (st : St) (i : Nat) (lits : List U8) : Prop where
  start : st.start = body u
  pos : st.pos = i
  yylloc : st.yylloc = loc
  literal : st.literal = lits
  notices : st.notices = []

/-- The action of the quote that ends the identifier. -/
def stopped (u : Bool) (c : Ctx) (st : St) : Step :=
  if st.literal.length = 0 then
    yyerror c st (if u then 814 else 804) (toStr "zero-length delimited identifier")
  else if u then st.ret 259#u16 (.str st.literal)
  else truncate_identifier_and_return st st.literal

/-- Two quotes stand for one. -/
theorem turn_double (h : InBody u start st pos lits) (h0 : byteAt c.src pos = 34#u8)
    (h1 : byteAt c.src (pos + 1) = 34#u8) :
    step c st = some (addlit { st with pos := pos + 2 } [34#u8] .go) := by
  have hc := choice_double (u := u) (src := c.src) (i := st.pos) (by rw [h.pos]; exact h0)
    (by rw [h.pos]; exact h1)
  obtain ⟨g1, g2, -⟩ := turn (c := c) (st := st) (p := .xddouble) (by rw [h.start]; exact hc)
    (by decide) (by rw [h.start]; cases u <;> rfl)
  rw [g1, action, g2, h.start, h.pos]
  cases u <;> rfl

/-- The text up to the next quote. -/
theorem turn_inside (h : InBody u start st pos lits) (hlt : pos < c.src.length)
    (h0 : byteAt c.src pos ≠ 34#u8) :
    step c st = some (addlit { st with pos := pos + 1 + span noQuote (c.src.drop (pos + 1)) }
      (slice c.src pos (pos + 1 + span noQuote (c.src.drop (pos + 1)))) .go) := by
  have hc := choice_inside (u := u) (src := c.src) (i := st.pos) (by rw [h.pos]; exact hlt)
    (by rw [h.pos]; exact h0)
  obtain ⟨g1, g2, -⟩ := turn (c := c) (st := st) (p := .xdinside) (by rw [h.start]; exact hc)
    (by omega) (by rw [h.start]; cases u <;> rfl)
  rw [g1, action, g2, h.start, h.pos, slice,
    show pos + 1 + span noQuote (c.src.drop (pos + 1)) - pos =
      1 + span noQuote (c.src.drop (pos + 1)) by omega, Nat.add_assoc]
  cases u <;> rfl

/-- The quote that ends the identifier. -/
theorem turn_stop (h : InBody u start st pos lits) (h0 : byteAt c.src pos = 34#u8)
    (h1 : byteAt c.src (pos + 1) ≠ 34#u8) :
    step c st = some (stopped u c { st with pos := pos + 1, start := .initial }) := by
  have hc := choice_stop (u := u) (src := c.src) (i := st.pos) (by rw [h.pos]; exact h0)
    (by rw [h.pos]; exact h1)
  cases u
  · obtain ⟨g1, g2, -⟩ := turn (c := c) (st := st) (p := .xdstop) (by rw [h.start]; exact hc)
      (by decide) (by rw [h.start]; rfl)
    rw [g1, action, g2, h.start, h.pos]; rfl
  · obtain ⟨g1, g2, -⟩ := turn (c := c) (st := st) (p := .dquote) (by rw [h.start]; exact hc)
      (by decide) (by rw [h.start]; rfl)
    rw [g1, action, g2, h.start, h.pos]; rfl

/-- The end of the input. -/
theorem run_unterminated (h : InBody u start st pos lits) (hlt : c.src.length ≤ pos) :
    run c st = some
      ⟨.Err (Diag.yyerror 110#u16 c.src (toStr "unterminated quoted identifier") start pos), []⟩ := by
  rw [run_eof (a := yyerror c st 825 (toStr "unterminated quoted identifier"))
    (by rw [h.pos]; exact hlt) (by unfold eofAction; rw [h.start]; cases u <;> rfl)]
  rw [yyerror, St.raise, after, h.pos, h.yylloc, h.notices]; rfl

/-- What `addlit` leaves to do. -/
theorem after_addlit_ok {text : List U8} (hl : st.literal.length + text.length ≤ maxLiteral) :
    after c (addlit st text .go) = run c { st with literal := st.literal ++ text } := by
  rw [addlit, ite_eq_left hl, after]

theorem after_addlit_err {text : List U8} (hl : ¬ st.literal.length + text.length ≤ maxLiteral)
    (hn : st.notices = []) :
    after c (addlit st text .go) = some ⟨.Err Diag.literalTooLong, []⟩ := by
  rw [addlit, ite_eq_right hl, St.raise, after, hn]

/-! ### The action of the last quote -/

theorem stopped_zero (h : st.literal = []) (hn : st.notices = []) :
    after c (stopped u c st) = some ⟨.Err (Diag.yyerror (if u then 109#u16 else 108#u16) c.src
      (toStr "zero-length delimited identifier") st.yylloc st.pos), []⟩ := by
  unfold stopped
  rw [ite_eq_left (by rw [h]; rfl), yyerror, St.raise, after, hn]
  cases u <;> rfl

theorem stopped_unicode (h : st.literal ≠ []) (hn : st.notices = []) :
    after c (stopped true c st) =
      some ⟨.Ok ⟨259#u16, .str st.literal, st.yylloc, st.pos⟩, []⟩ := by
  unfold stopped
  rw [ite_eq_right (by simpa using h), ite_eq_left rfl, St.ret, after, hn]

theorem stopped_plain (h : st.literal ≠ []) :
    stopped false c st = truncate_identifier_and_return st st.literal := by
  unfold stopped
  rw [ite_eq_right (by simpa using h), ite_eq_right (by decide)]

/-- The Rust function returns the token that the machine returns, whose value is
a string. -/
theorem _root_.ScanL.Lexes.str {self : lexer.Lexer} {start e : Usize} {sink sink' : token.Sink}
    {code : U16} {sp : token.StrSpan} {x : List U8} {notices : List diag.Notice}
    (h : Answers (ctx self) start.val ⟨.Ok ⟨code, .str x, start.val, e.val⟩, notices⟩)
    (hlen : (strBytes self.src).val.length ≤ 2 ^ 30) (hs : start.val < e.val)
    (he : e.val ≤ (strBytes self.src).val.length)
    (hn : sink'.notices.val = sink.notices.val ++ notices) (hn1 : notices.length ≤ 1)
    (hb : sink.buf.val <+: sink'.buf.val)
    (hb1 : sink'.buf.val.length + start.val ≤ sink.buf.val.length + e.val)
    (hv : valOf (strBytes self.src).val sink'.buf.val (.Str sp) = .str x)
    (hsp : spanOk (strBytes self.src).val sink'.buf.val (.Str sp)) :
    Lexes self start.val sink
      (.Ok { code, start := UScalar.cast .U32 start, «end» := UScalar.cast .U32 e,
             value := .Str sp })
      { self with pos := e } sink' := by
  have c1 := cast_u32 (n := start) (by omega)
  have c2 := cast_u32 (n := e) (by omega)
  refine ⟨_, h, { src := rfl, cfg := rfl, notices := hn, buf := hb, result := ?_ }⟩
  exact ⟨rfl, c1.symm, c2.symm, c2.symm, by rw [c2]; exact he, hv.symm, hsp,
    by rw [c2]; omega, by rw [c2]; show notices.length + _ ≤ _; omega⟩

/-! ### `delimited_body` -/

theorem L825_eq : site.table.scan_l.L825 = ok 110#u16 := by unfold site.table.scan_l.L825; rfl
theorem L814_eq : site.table.scan_l.L814 = ok 109#u16 := by unfold site.table.scan_l.L814; rfl
theorem L804_eq : site.table.scan_l.L804 = ok 108#u16 := by unfold site.table.scan_l.L804; rfl

theorem noQuote_eq (b : U8) : noQuote b = !decide (b = 34#u8) := by
  unfold noQuote; cases h : decide (b = 34#u8) <;> simp_all

/-- `dquote_at` -/
theorem dquote_at_spec (s : Slice U8) (pos : Usize) :
    idents.dquote_at_loop pos s
      ⦃ r => r.val = pos.val + span noQuote (s.val.drop pos.val) ⦄ := by
  have hs := s.property
  unfold idents.dquote_at_loop
  rw [get_eq, bind_ok]
  by_cases hlt : pos.val < s.val.length
  · rw [getElem?_eq_byteAt hlt]
    dsimp only
    split
    · next hc =>
      rw [WP.spec_ok, span_drop_eq_zero (fun _ => by rw [hc]; rfl)]; rfl
    · next hc =>
      step as ⟨p, hp⟩
      refine WP.spec_mono (dquote_at_spec s p) ?_
      intro r hr
      rw [hr, hp, span_drop hlt, ite_eq_left (by rw [noQuote_eq]; simpa using hc)]
      omega
  · rw [List.getElem?_eq_none (by omega)]
    dsimp only
    rw [WP.spec_ok, List.drop_eq_nil_of_le (by omega)]; rfl
termination_by s.val.length - pos.val
decreasing_by scalar_decr_tac

/-- `delimited_body`: flex reads the same text up to the quote that ends the
identifier, or fails with the same error. -/
def Body (c : Ctx) (u : Bool) (buf0 : List U8) (start pos : Nat) (lits : List U8)
    (r : core.result.Result Usize diag.PgError) (lit' : lexer.Literal) (buf' : List U8) : Prop :=
  match r with
  | .Ok e => ∃ lits', Holds c.src buf0 lit' buf' lits' ∧ e.val ≤ c.src.length ∧
      lits'.length + pos + 1 ≤ lits.length + e.val ∧
      ∀ st, InBody u start st pos lits → ∃ st', st'.pos = e.val ∧
        st'.yylloc = start ∧ st'.literal = lits' ∧ st'.notices = [] ∧
        run c st = after c (stopped u c st')
  | .Err e => buf0 <+: buf' ∧
      ∀ st, InBody u start st pos lits → run c st = some ⟨.Err e, []⟩

/-- A turn that adds to the literal, then the rest. -/
theorem Body.turn {buf0 buf' lits' : List U8} {start pos pos' : Nat}
    {r : core.result.Result Usize diag.PgError} {lit' : lexer.Literal}
    (h : Body c u buf0 start pos' lits' r lit' buf')
    (hl : lits'.length + pos ≤ lits.length + pos')
    (hrun : ∀ st, InBody u start st pos lits →
      ∃ st', InBody u start st' pos' lits' ∧ run c st = run c st') :
    Body c u buf0 start pos lits r lit' buf' := by
  cases r with
  | Ok e =>
    obtain ⟨lits2, h1, h2, h3, h4⟩ := h
    refine ⟨lits2, h1, h2, by omega, fun st hst => ?_⟩
    obtain ⟨st1, g1, g2⟩ := hrun st hst
    rw [g2]; exact h4 st1 g1
  | Err e =>
    obtain ⟨h1, h2⟩ := h
    refine ⟨h1, fun st hst => ?_⟩
    obtain ⟨st1, g1, g2⟩ := hrun st hst
    rw [g2]; exact h2 st1 g1

theorem delimited_body_spec (c : Ctx) (s : Slice U8) (hs : s.val = c.src) (u : Bool)
    (buf0 : List U8) (start pos : Usize) (lit : lexer.Literal) (buf : alloc.vec.Vec U8)
    (lits : List U8) (hlen : s.val.length ≤ 2 ^ 30) (hst : start.val ≤ s.val.length)
    (hpos : pos.val ≤ s.val.length) (h : Holds s.val buf0 lit buf.val lits)
    (hroom : buf0.length + lits.length + (s.val.length - pos.val) < 2 ^ 32) :
    idents.delimited_body_loop pos s start lit buf ⦃ (r, lit', buf') =>
      Body c u buf0 start.val pos.val lits r lit' buf'.val ⦄ := by
  have hsp := s.property
  have hm := usize_max
  unfold idents.delimited_body_loop
  rw [get_eq, bind_ok]
  by_cases hlt : pos.val < s.val.length
  · rw [getElem?_eq_byteAt hlt]
    dsimp only
    split
    · next hc =>
      have hc : byteAt s.val pos.val ≠ 34#u8 := bne_iff_ne.mp hc
      step as ⟨i, hi⟩
      obtain ⟨e, he, hev⟩ := ok_of_spec (dquote_at_spec s i)
      rw [hi] at hev
      have hle := add_span_le (i := pos.val + 1) noQuote (by omega : _ ≤ s.val.length)
      unfold idents.dquote_at
      rw [he, bind_ok]
      obtain ⟨r, lit1, buf1, ha, hav⟩ : ∃ r lit1 buf1,
          lexer.Literal.add_src lit s pos e buf = ok (r, lit1, buf1) ∧
            Added s.val buf0 lits (slice s.val pos.val e.val) r lit1 buf1.val := by
        obtain ⟨⟨r, lit1, buf1⟩, ha, hav⟩ := ok_of_spec (Literal.add_src_spec pos e h (by omega)
          (by omega) (by omega))
        exact ⟨r, lit1, buf1, ha, hav⟩
      have hsl : (slice s.val pos.val e.val).length = e.val - pos.val := slice_length (by omega)
      have hturn : ∀ st, InBody u start.val st pos.val lits → step c st =
          some (addlit { st with pos := e.val } (slice s.val pos.val e.val) .go) := by
        intro st hst
        rw [turn_inside hst (by rw [← hs]; exact hlt) (by rw [← hs]; exact hc), ← hs, ← hev]
      simp only [ha, bind_ok, uncurry_apply_pair]
      unfold Added at hav
      split at hav
      · next hm1 =>
        obtain ⟨rfl, hav⟩ := hav
        rw [branch_Ok, bind_ok]
        dsimp only
        refine WP.spec_mono (delimited_body_spec c s hs u buf0 start e lit1 buf1 _ hlen hst
          (by omega) hav (by rw [List.length_append, hsl]; omega)) ?_
        rintro ⟨r, lit2, buf2⟩ hr
        refine Body.turn (pos' := e.val) hr (by rw [List.length_append, hsl]; omega) fun st hst => ?_
        refine ⟨{ st with pos := e.val, literal := lits ++ slice s.val pos.val e.val },
          ⟨hst.start, rfl, hst.yylloc, rfl, hst.notices⟩, ?_⟩
        rw [run_step (hturn st hst), after_addlit_ok (by simpa only [hst.literal] using hm1)]
        simp only [hst.literal]
      · next hm1 =>
        obtain ⟨rfl, hav⟩ := hav
        rw [branch_Err, bind_ok]
        dsimp only
        rw [from_residual_Err, bind_ok]
        refine (WP.spec_ok _).2 ⟨hav.prefix_, fun st hst => ?_⟩
        rw [run_step (hturn st hst)]
        exact after_addlit_err (by simpa only [hst.literal] using hm1) hst.notices
    · next hc =>
      have hc : byteAt s.val pos.val = 34#u8 := by
        by_contra h1; exact hc (bne_iff_ne.mpr h1)
      step as ⟨i, hi⟩
      rw [byte_at_eq, bind_ok, hi]
      split
      · next hd =>
        have hlt1 := lt_of_byteAt_ne (show byteAt s.val (pos.val + 1) ≠ 0#u8 by rw [hd]; decide)
        obtain ⟨r, lit1, buf1, ha, hav⟩ : ∃ r lit1 buf1,
            lexer.Literal.add_byte lit s 34#u8 buf = ok (r, lit1, buf1) ∧
              Added s.val buf0 lits [34#u8] r lit1 buf1.val := by
          obtain ⟨⟨r, lit1, buf1⟩, ha, hav⟩ := ok_of_spec (Literal.add_byte_spec 34#u8 h (by omega))
          exact ⟨r, lit1, buf1, ha, hav⟩
        have hturn : ∀ st, InBody u start.val st pos.val lits → step c st =
            some (addlit { st with pos := pos.val + 2 } [34#u8] .go) := fun st hst =>
          turn_double hst (by rw [← hs]; exact hc) (by rw [← hs]; exact hd)
        simp only [ha, bind_ok, uncurry_apply_pair]
        unfold Added at hav
        split at hav
        · next hm1 =>
          obtain ⟨rfl, hav⟩ := hav
          rw [branch_Ok, bind_ok]
          dsimp only
          step as ⟨p, hp⟩
          refine WP.spec_mono (delimited_body_spec c s hs u buf0 start p lit1 buf1 _ hlen hst
            (by omega) hav (by rw [List.length_append, List.length_singleton]; omega)) ?_
          rintro ⟨r, lit2, buf2⟩ hr
          refine Body.turn (pos' := p.val) hr
            (by rw [List.length_append, List.length_singleton]; omega) fun st hst => ?_
          refine ⟨{ st with pos := p.val, literal := lits ++ [34#u8] },
            ⟨hst.start, rfl, hst.yylloc, rfl, hst.notices⟩, ?_⟩
          rw [run_step (hturn st hst), after_addlit_ok (by simpa only [hst.literal] using hm1), hp]
          simp only [hst.literal]
        · next hm1 =>
          obtain ⟨rfl, hav⟩ := hav
          rw [branch_Err, bind_ok]
          dsimp only
          rw [from_residual_Err, bind_ok]
          refine (WP.spec_ok _).2 ⟨hav.prefix_, fun st hst => ?_⟩
          rw [run_step (hturn st hst)]
          exact after_addlit_err (by simpa only [hst.literal] using hm1) hst.notices
      · next hd =>
        refine (WP.spec_ok _).2 ⟨lits, by rw [← hs]; exact h, by rw [← hs]; omega, by omega,
          fun st hst => ⟨{ st with pos := i.val, start := .initial }, rfl, hst.yylloc, hst.literal,
            hst.notices, ?_⟩⟩
        rw [run_step (turn_stop hst (by rw [← hs]; exact hc) (by rw [← hs]; exact hd)), hi]
  · rw [List.getElem?_eq_none (by omega)]
    have hls : (Slice.len s).val = s.val.length := by simp
    simp only [L825_eq, bind_ok]
    rw [ScanL.yyerror_eq _ _ _ _ _ (by omega) (by omega), bind_ok]
    refine (WP.spec_ok _).2 ⟨h.prefix_, fun st hst => ?_⟩
    rw [run_unterminated hst (by rw [← hs]; omega), hls, ← hs,
      show pos.val = s.val.length by omega]

termination_by s.val.length - pos.val
decreasing_by all_goals scalar_decr_tac

end Idents

end ScanL
