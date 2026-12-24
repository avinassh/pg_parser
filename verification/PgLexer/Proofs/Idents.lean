/-
`idents.rs`: identifiers and keywords, quoted identifiers, and `U&` that starts
neither a string nor an identifier.
-/
import PgLexer.Proofs.IdentsFlex
import PgLexer.Proofs.IdentsFold
import PgLexer.Proofs.IdentsQuoted
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

namespace Idents

/-- `ident_cont_end` -/
theorem ident_cont_end_spec (s : Slice U8) (pos : Usize) :
    idents.ident_cont_end_loop s pos
      ⦃ r => r.val = pos.val + span ident_cont.has (s.val.drop pos.val) ⦄ := by
  have hs := s.property
  unfold idents.ident_cont_end_loop
  reads [Classes.is_ident_cont_eq]
  split
  · next hc =>
    have hlt : pos.val < s.val.length := lt_of_byteAt_ne (by
      intro h0; rw [h0] at hc; exact absurd hc (by decide))
    step as ⟨p, hp⟩
    refine WP.spec_mono (ident_cont_end_spec s p) ?_
    intro r hr
    rw [hr, hp, span_drop hlt, hc]
    simp only [ite_true]; omega
  · next hc =>
    rw [WP.spec_ok, span_drop_eq_zero (fun _ => by simpa using hc)]; rfl
termination_by s.val.length - pos.val
decreasing_by scalar_decr_tac

end Idents

open Idents

/-- `Lexer::lex_identifier` -/
theorem lex_identifier_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : PlainIdent (text self) start.val) :
    idents.Lexer.lex_identifier self start sink
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  obtain ⟨-, hlen⟩ := hi
  obtain ⟨hr1, hr2⟩ := hr
  unfold text at *
  have hlt := lt_of_byteAt_ne (start_ne_zero h0.start)
  have hs := (strBytes self.src).property
  unfold idents.Lexer.lex_identifier
  rw [bytes_eq, bind_ok]
  step as ⟨i, hi⟩
  obtain ⟨e, he, hev⟩ := ok_of_spec (ident_cont_end_spec (strBytes self.src) i)
  rw [hi] at hev
  have hle := add_span_le (i := start.val + 1) ident_cont.has (by omega : _ ≤ (strBytes self.src).val.length)
  unfold idents.ident_cont_end
  rw [he, bind_ok]
  obtain ⟨t, ht, hg, hd⟩ := get_range_eq (strBytes self.src) start e (by omega) (by omega)
  rw [hg, bind_ok, hd, bind_ok]
  simp only [keywords.lookup_entry, bind_ok, ht]
  /- The machine's turn. -/
  have hturn : ∀ st, Idle st start.val → step (ctx self) st =
      initialAction (ctx self) { st with pos := e.val } start.val .identifier
        (slice (strBytes self.src).val start.val e.val) := by
    rintro st ⟨h1, h2, h3⟩
    rw [turn_initial h1 (by rw [h2]; exact choice_ident h0) (by omega) (p := .identifier) rfl, h2,
      show start.val + (1 + span ident_cont.has ((strBytes self.src).val.drop (start.val + 1))) =
        e.val by omega, slice,
      show 1 + span ident_cont.has ((strBytes self.src).val.drop (start.val + 1)) =
        e.val - start.val by omega]
  have hsl : (slice (strBytes self.src).val start.val e.val).length = e.val - start.val :=
    slice_length (by omega)
  cases hk : Keywords.lookup (slice (strBytes self.src).val start.val e.val) with
  | some p =>
    obtain ⟨id_, k⟩ := p
    simp only [token_eq, bind_ok, uncurry_apply_pair]
    refine (WP.spec_ok _).2 ⟨Lexes.tok ?_ (by omega) (by omega) (by omega) trivial, rfl⟩
    intro st hst
    refine run_stop ((hturn st hst).trans ?_)
    simp only [initialAction, hk, St.ret, St.set_yylloc, hst.notices, valOf]
  | none =>
    dsimp only
    obtain ⟨⟨r, sink1, back⟩, hv, hvv, hb⟩ := ok_of_spec (identifier_value_spec self start e sink
      (by omega) (by omega) (by omega) (by omega) (by omega))
    simp only [hv, bind_ok, uncurry_apply_pair]
    have hb : back = id := hb
    rw [← hb]
    refine Value.tail hvv (by omega) (by omega) (by omega) (by rw [downcase_length, hsl]) ?_
    intro st hst
    refine ⟨{ st with pos := e.val, yylloc := start.val }, hst.notices, rfl, rfl, ?_⟩
    refine run_step ((hturn st hst).trans ?_)
    simp only [initialAction, hk, St.set_yylloc]

/-- `Lexer::lex_xufailed` -/
theorem lex_xufailed_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : byteAt (text self) start.val ∈ [117#u8, 85#u8])
    (h1 : byteAt (text self) (start.val + 1) = 38#u8)
    (h2 : byteAt (text self) (start.val + 2) ≠ 39#u8)
    (h3 : byteAt (text self) (start.val + 2) ≠ 34#u8) :
    idents.Lexer.lex_xufailed self start sink
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  obtain ⟨-, hlen⟩ := hi
  obtain ⟨hr1, hr2⟩ := hr
  unfold text at *
  have hlt := lt_of_byteAt_ne (show byteAt (strBytes self.src).val (start.val + 1) ≠ 0#u8 by
    rw [h1]; decide)
  have hs := (strBytes self.src).property
  unfold idents.Lexer.lex_xufailed
  step as ⟨e, he⟩
  obtain ⟨⟨r, sink1, back⟩, hv, hvv, hb⟩ := ok_of_spec (identifier_value_spec self start e sink
    (by omega) (by omega) (by omega) (by omega) (by omega))
  simp only [hv, bind_ok, uncurry_apply_pair]
  have hb : back = id := hb
  rw [← hb]
  have hsl : (slice (strBytes self.src).val start.val e.val).length = e.val - start.val :=
    slice_length (by omega)
  refine Value.tail hvv (by omega) (by omega) (by omega) (by rw [downcase_length, hsl]) ?_
  rintro st ⟨g1, g2, g3⟩
  refine ⟨{ st with pos := e.val, yylloc := start.val }, g3, rfl, rfl, ?_⟩
  refine run_step ((turn_initial g1 (by rw [g2]; exact choice_xufailed h0 h1 h2 h3) (by decide)
    (p := .xufailed) rfl).trans ?_)
  simp only [initialAction, St.set_yylloc, St.yyless, g2, List.take_take, slice, he,
    Nat.add_sub_cancel_left]
  rfl

/-- Where the text of a quoted identifier starts: after `"`, or `U&"`. -/
def OpensIdent (src : List U8) (i body : Nat) (unicode : Bool) : Prop :=
  if unicode then byteAt src i ∈ [117#u8, 85#u8] ∧ byteAt src (i + 1) = 38#u8 ∧
    byteAt src (i + 2) = 34#u8 ∧ body = i + 3
  else byteAt src i = 34#u8 ∧ body = i + 1

/-- `Lexer::lex_quoted_identifier` -/
theorem lex_quoted_identifier_spec (self : lexer.Lexer) (start body : Usize) (unicode : Bool)
    (sink : token.Sink) (hi : Input (text self)) (hr : Room (text self) start.val sink)
    (h0 : OpensIdent (text self) start.val body.val unicode) :
    idents.Lexer.lex_quoted_identifier self start body unicode sink
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  obtain ⟨-, hlen⟩ := hi
  obtain ⟨hr1, hr2⟩ := hr
  /- The opening quote. -/
  have hopen : start.val < body.val ∧ body.val ≤ (text self).length ∧
      ∀ st, Idle st start.val → ∃ st', InBody unicode start.val st' body.val [] ∧
        run (ctx self) st = run (ctx self) st' := by
    cases unicode with
    | false =>
      obtain ⟨g1, g2⟩ := h0
      have hlt := lt_of_byteAt_ne (show byteAt (text self) start.val ≠ 0#u8 by rw [g1]; decide)
      refine ⟨by omega, by omega, fun st hst =>
        ⟨{ st with pos := body.val, yylloc := start.val, start := .xd, literal := [] },
          ⟨rfl, rfl, rfl, rfl, hst.notices⟩, ?_⟩⟩
      refine run_go ((turn_initial hst.start (by rw [hst.pos]; exact choice_xdstart g1)
        (by decide) (p := .xdstart) rfl).trans ?_)
      simp only [initialAction, St.set_yylloc, hst.pos, g2]
    | true =>
      obtain ⟨g1, g2, g3, g4⟩ := h0
      have hlt := lt_of_byteAt_ne (show byteAt (text self) (start.val + 2) ≠ 0#u8 by
        rw [g3]; decide)
      refine ⟨by omega, by omega, fun st hst =>
        ⟨{ st with pos := body.val, yylloc := start.val, start := .xui, literal := [] },
          ⟨rfl, rfl, rfl, rfl, hst.notices⟩, ?_⟩⟩
      refine run_go ((turn_initial hst.start (by rw [hst.pos]; exact choice_xuistart g1 g2 g3)
        (by decide) (p := .xuistart) rfl).trans ?_)
      simp only [initialAction, St.set_yylloc, hst.pos, g4]
  obtain ⟨h1, h2, hopen⟩ := hopen
  unfold text at *
  have hs := (strBytes self.src).property
  unfold idents.Lexer.lex_quoted_identifier
  obtain ⟨lit, hl, hlv⟩ := ok_of_spec (Literal.new_spec (buf0 := sink.buf.val) body h2)
  obtain ⟨r, lit1, v, hb, hbv⟩ : ∃ r lit1 v,
      idents.delimited_body_loop body (strBytes self.src) start lit sink.buf = ok (r, lit1, v) ∧
        Body (ctx self) unicode sink.buf.val start.val body.val [] r lit1 v.val := by
    obtain ⟨⟨r, lit1, v⟩, hb, hbv⟩ := ok_of_spec (delimited_body_spec (ctx self) (strBytes self.src)
      rfl unicode sink.buf.val start body lit sink.buf [] (by omega) (by omega) h2 hlv
      (by rw [List.length_nil]; omega))
    exact ⟨r, lit1, v, hb, hbv⟩
  simp only [bytes_eq, bind_ok, hl, idents.delimited_body, hb, uncurry_apply_pair]
  cases r with
  | Err e =>
    obtain ⟨g1, g2⟩ := hbv
    rw [branch_Err, bind_ok]
    dsimp only
    rw [from_residual_Err, bind_ok]
    refine (WP.spec_ok _).2 ⟨⟨⟨.Err e, []⟩, fun st hst => ?_,
      { src := rfl, cfg := rfl, notices := by simp, buf := g1, result := rfl }⟩, rfl⟩
    obtain ⟨st', g3, g4⟩ := hopen st hst
    rw [g4]; exact g2 st' g3
  | Ok e =>
    obtain ⟨lits, g1, g2, g3, g4⟩ := hbv
    have g2 : e.val ≤ (strBytes self.src).val.length := g2
    rw [List.length_nil] at g3
    have hbl := g1.buf_length
    have hsp : Spans (strBytes self.src).val v.val lit1 lits := g1.spans
    /- The machine, up to the last quote. -/
    have hrun : ∀ st, Idle st start.val → ∃ st', st'.pos = e.val ∧ st'.yylloc = start.val ∧
        st'.literal = lits ∧ st'.notices = [] ∧
        run (ctx self) st = after (ctx self) (stopped unicode (ctx self) st') := by
      intro st hst
      obtain ⟨st1, g5, g6⟩ := hopen st hst
      obtain ⟨st2, g7, g8, g9, g10, g11⟩ := g4 st1 g5
      exact ⟨st2, g7, g8, g9, g10, by rw [g6, g11]⟩
    rw [branch_Ok, bind_ok]
    dsimp only
    rw [Literal.len_eq, bind_ok]
    have hln := hsp.length
    have hnd := NAMEDATALEN_val
    split
    · next hz =>
      have hz : lits = [] := List.eq_nil_of_length_eq_zero (by rw [hln, hz]; rfl)
      have hsite : idents.zero_length_site unicode =
          ok (if unicode then 109#u16 else 108#u16) := by
        cases unicode
        · exact L804_eq
        · exact L814_eq
      rw [hsite, bind_ok, Lexer.yyerror_eq _ _ _ _ _ (by omega) (by omega), bind_ok]
      refine (WP.spec_ok _).2 ⟨⟨⟨.Err _, []⟩, fun st hst => ?_,
        { src := rfl, cfg := rfl, notices := by simp, buf := g1.prefix_, result := rfl }⟩, rfl⟩
      obtain ⟨st1, g5, g6, g7, g8, g9⟩ := hrun st hst
      rw [g9, stopped_zero (g7.trans hz) g8, g5, g6]
    · next hz =>
      have hz : lits ≠ [] := by
        rintro rfl; exact hz (UScalar.eq_of_val_eq hln.symm)
      split
      · next hu =>
        subst hu
        obtain ⟨sp, h3, h4, h5⟩ := ok_of_spec (Literal.span_spec hsp (by omega) (by omega))
        simp only [h3, bind_ok, token_eq, uncurry_apply_pair, UIDENT_eq]
        refine (WP.spec_ok _).2 ⟨Lexes.str (notices := []) (fun st hst => ?_) (by omega) (by omega)
          g2 (by simp) (by simp) g1.prefix_ (by show v.val.length + _ ≤ _; omega) h4 h5, rfl⟩
        obtain ⟨st1, g5, g6, g7, g8, g9⟩ := hrun st hst
        rw [g9, stopped_unicode (by rw [g7]; exact hz) g8, g5, g6, g7]
      · next hu =>
        have hu : unicode = false := by simpa using hu
        subst hu
        have hrun : ∀ st, Idle st start.val → ∃ st', st'.pos = e.val ∧ st'.yylloc = start.val ∧
            st'.notices = [] ∧ run (ctx self) st =
              after (ctx self) (truncate_identifier_and_return st' lits) := by
          intro st hst
          obtain ⟨st1, g5, g6, g7, g8, g9⟩ := hrun st hst
          exact ⟨st1, g5, g6, g8, by rw [g9, stopped_plain (by rw [g7]; exact hz), g7]⟩
        split
        · next hle =>
          have hdv : (alloc.vec.Vec.deref v).val = v.val := by simp [alloc.vec.Vec.deref]
          obtain ⟨t, h3, h4⟩ := ok_of_spec (Literal.bytes_spec (src := strBytes self.src)
            (buf := alloc.vec.Vec.deref v) (by rw [hdv]; exact hsp))
          obtain ⟨r1, v1, h5, h6⟩ : ∃ r1 v1,
              idents.truncate_identifier t true sink.notices = ok (r1, v1) ∧
                Cut lits sink.notices.val r1 v1.val := by
            obtain ⟨⟨r1, v1⟩, h5, h6⟩ := ok_of_spec (truncate_identifier_spec t sink.notices
              (by rw [h4]; omega) (by omega))
            exact ⟨r1, v1, h5, by rw [← h4]; exact h6⟩
          obtain ⟨notices, h7, h8, h9⟩ := h6.answer
          simp only [h3, h5, bind_ok, uncurry_apply_pair]
          cases r1 with
          | Ok n =>
            rw [branch_Ok, bind_ok]
            dsimp only
            obtain ⟨lit2, h10, h11⟩ := ok_of_spec (Literal.truncate_spec n hsp)
            obtain ⟨sp, h12, h13, h14⟩ := ok_of_spec (Literal.span_spec h11 (by omega) (by omega))
            simp only [h10, h12, bind_ok, token_eq, uncurry_apply_pair, IDENT_eq]
            refine (WP.spec_ok _).2 ⟨Lexes.str (fun st hst => ?_) (by omega) (by omega)
              g2 h7 h8 g1.prefix_ (by show v.val.length + _ ≤ _; omega) h13 h14, rfl⟩
            obtain ⟨st1, g5, g6, g7, g8⟩ := hrun st hst
            rw [g8, h9 _ _ g7]
            simp only [identOutcome, cutText, g5, g6]
          | Err e' =>
            rw [branch_Err, bind_ok]
            dsimp only
            rw [from_residual_Err, bind_ok]
            refine (WP.spec_ok _).2 ⟨⟨⟨.Err e', notices⟩, fun st hst => ?_,
              { src := rfl, cfg := rfl, notices := h7, buf := g1.prefix_, result := rfl }⟩, rfl⟩
            obtain ⟨st1, g5, g6, g7, g8⟩ := hrun st hst
            rw [g8, h9 _ _ g7]
            simp only [identOutcome, cutText]
        · next hle =>
          have hle : lits.length < namedatalen := by scalar_tac
          obtain ⟨sp, h3, h4, h5⟩ := ok_of_spec (Literal.span_spec hsp (by omega) (by omega))
          simp only [h3, bind_ok, token_eq, uncurry_apply_pair, IDENT_eq]
          refine (WP.spec_ok _).2 ⟨Lexes.str (notices := []) (fun st hst => ?_) (by omega)
            (by omega) g2 (by simp) (by simp) g1.prefix_ (by show v.val.length + _ ≤ _; omega)
            h4 h5, rfl⟩
          obtain ⟨st1, g5, g6, g7, g8⟩ := hrun st hst
          rw [g8, truncate_identifier_and_return, ite_eq_left hle, St.ret, after, g5, g6, g7]

end ScanL
