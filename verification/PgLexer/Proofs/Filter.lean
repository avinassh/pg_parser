/-
`filter.rs` is `base_yylex` of parser.c: each call of `Filter::next_token`
returns the token, or the error, and the notices that Spec/Filter.lean gives.

The scanner under it is taken as proved (`NextTokenSpec`, which is
`next_token_spec` of Proofs/NextToken.lean).
-/
import PgLexer.Proofs.FilterConvert
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL.Filter

/-- What Proofs/NextToken.lean proves of the scanner. -/
def NextTokenSpec : Prop :=
  ∀ (self : lexer.Lexer) (sink : token.Sink), Input (text self) →
    self.pos.val ≤ (text self).length → Room (text self) self.pos.val sink →
    lexer.Lexer.next_token self sink
      ⦃ (r, self', sink', back) => Lexes self self.pos.val sink r self' sink' ∧ back = id ⦄

/-! ### What a call may assume, and what it leaves -/

/-- What is known of a token until `base_yylex` returns it. -/
def Fine (src : List U8) (t : Tok) : Prop := Good 0 t ∧ t.pos ≤ src.length

/-- How much a call may still write for a token that was lexed ahead: the value of
`U&"..."`, without its escapes. -/
def held : Option Tok → Nat
  | some ⟨code, .str s, _, _⟩ => if code = UIDENT ∨ code = USCONST then s.length else 0
  | _ => 0

/-- Room in the caller's buffer and list for the rest of the input, so that the
offsets of texts fit in a `u32`. The filter writes the value of `U&"..."` a second
time, without its escapes, so the text counts twice. `h` is what tokens that are
lexed already may still add. -/
structure Enough (src : List U8) (sink : token.Sink) (pos h : Nat) : Prop where
  buf : sink.buf.val.length + h + 2 * (src.length - pos) < 2 ^ 32
  notices : sink.notices.val.length + h + 2 * (src.length - pos) < 2 ^ 32

/-- The port's filter is in the state `st` of the C: flex is at the same place,
and the same token was lexed ahead. -/
structure Is (self : filter.Filter) (sink : token.Sink) (st : State) : Prop where
  pos : st.pos = self.core.pos.val
  inside : self.core.pos.val ≤ (text self.core).length
  lookahead : match self.lookahead, st.lookahead with
    | none, none => True
    | some t, some t' => Same (text self.core) sink.buf.val t t' ∧ Fine (text self.core) t'
    | _, _ => False
  room : Enough (text self.core) sink st.pos (held st.lookahead)

/-- The port's answer `x` is `o`, what the C's call gives: the same token with the
same value, or the same error, after the same notices, and the filter is in the
state of the C, ready for the next call. The scanner was `l` before the call, and
`notices` and `buf` were in the sink. -/
structure Returns (l : lexer.Lexer) (notices : List diag.Notice) (buf : List U8) (o : Ret)
    (x : Answer) : Prop where
  src : x.2.1.core.src = l.src
  cfg : x.2.1.core.cfg = l.cfg
  notices : x.2.2.1.notices.val = notices ++ o.notices
  /-- The texts of earlier tokens stay where they are. -/
  buf : buf <+: x.2.2.1.buf.val
  back : x.2.2.2 = id
  result : match x.1, o.result with
    | .Ok t, .Ok (t', st) => Same (text l) x.2.2.1.buf.val t t' ∧ Is x.2.1 x.2.2.1 st
    | .Err e, .Err e' => e' = e
    | _, _ => False

/-! ### A call of the scanner -/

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

theorem Good.weaken {p : Nat} {t : Tok} (h : Good p t) : Good 0 t :=
  ⟨h.sconst, fun hc => by
    obtain ⟨s, h1, h2, -, h4, h5⟩ := h.unicode hc
    exact ⟨s, h1, h2, Nat.zero_le _, h4, h5⟩, h.keyword⟩

theorem held_le {p : Nat} {t : Tok} (h : Good p t) (hp : p ≤ t.pos) : held (some t) + p ≤ t.pos := by
  unfold held
  split
  · next code s i e heq =>
    cases heq
    split
    · next hc =>
      obtain ⟨s', h1, -, h3, h4, -⟩ := h.unicode hc
      cases h1
      simp only at h3 h4 hp ⊢
      omega
    · omega
  · omega

/-- One call of `core_yylex`, in both. -/
theorem core_step (hcore : NextTokenSpec) (l : lexer.Lexer)
    (sink : token.Sink) (h : Nat) (hi : Input (text l)) (hp : l.pos.val ≤ (text l).length)
    (hr : Enough (text l) sink l.pos.val h) :
    ∃ r l' sink' notices, lexer.Lexer.next_token l sink = ok (r, l', sink', id) ∧
      l'.src = l.src ∧ l'.cfg = l.cfg ∧ sink.buf.val <+: sink'.buf.val ∧
      sink'.notices.val = sink.notices.val ++ notices ∧
      match r with
      | .Err e => ∀ before k,
          lex (core_yylex (ctx l)) l.pos.val before k = some ⟨.Err e, before ++ notices⟩
      | .Ok t => l'.pos.val = t.end.val ∧ ∃ t', Same (text l) sink'.buf.val t t' ∧
          Fine (text l) t' ∧ Enough (text l) sink' t.end.val (h + held (some t')) ∧
          ∀ before k, lex (core_yylex (ctx l)) l.pos.val before k = k t' (before ++ notices) := by
  obtain ⟨⟨r, l', sink', back⟩, hn, ⟨o, ho, hm⟩, hb⟩ := ok_of_spec (hcore l sink hi hp
    ⟨by have := hr.buf; omega, by have := hr.notices; omega⟩)
  obtain ⟨h1, h2, h3, h4, h5⟩ := hm
  subst hb
  have hy : core_yylex (ctx l) l.pos.val = some o := ho _ ⟨rfl, rfl, rfl⟩
  have hgood := fun t => core_yylex_good (t := t) hi.noNul hy
  obtain ⟨res, notices⟩ := o
  refine ⟨r, l', sink', notices, hn, h1, h2, h4, h3, ?_⟩
  cases r with
  | Err e =>
    cases res with
    | Ok _ => exact h5.elim
    | Err e' =>
      simp only at h5
      subst h5
      intro before k
      unfold lex; rw [hy]
  | Ok t =>
    cases res with
    | Err _ => exact h5.elim
    | Ok t' =>
      obtain ⟨g1, g2, g3, g4, g5, g6, g7, g8, g9⟩ := h5
      have hg := hgood t' rfl
      have hle := h4.length_le
      have hheld := held_le hg (by rw [g3]; omega)
      refine ⟨g4, t', ⟨g1, g2, g3, g6, g7⟩, ⟨hg.weaken, by rw [g3]; exact g5⟩, ⟨?_, ?_⟩, ?_⟩
      · have := hr.buf; omega
      · have := hr.notices
        simp only at h3 g9
        rw [h3, List.length_append]; omega
      · intro before k
        unfold lex; rw [hy]

/-! ### `Filter::uescape`, in terms of `convertSpan` -/

theorem UESCAPE_eq : pg_grammar_tables.pg18.tok.UESCAPE = UESCAPE := by
  unfold pg_grammar_tables.pg18.tok.UESCAPE; rfl

theorem L273_eq : site.table.parser_c.L273 = ok 128#u16 := by
  unfold site.table.parser_c.L273; rfl

theorem L278_eq : site.table.parser_c.L278 = ok 129#u16 := by
  unfold site.table.parser_c.L278; rfl

/-- Without UESCAPE -/
theorem uescape_backslash {self : filter.Filter} {code : U16} {start stop : U32}
    {span : token.StrSpan} {next : token.Token} {sink : token.Sink} (h : next.code ≠ UESCAPE) :
    filter.Filter.uescape self ⟨code, start, stop, .Str span⟩ next sink =
      convertSpan self.core.src code start stop self (fun s => s) sink span 92#u8 := by
  unfold filter.Filter.uescape lexer.Lexer.source
  rw [bind_ok, ite_eq_right (by rw [UESCAPE_eq]; exact h)]
  rfl

/-- The errors of L273 and L278, at the third token `t`. -/
def badThird (self : filter.Filter) (l : lexer.Lexer) (t : token.Token) (sink : token.Sink)
    (back : token.Sink → token.Sink) (site : Result site.Site) (message : Str) :
    Result Answer := do
  let s ← site
  let pe ← lexer.Lexer.yyerror l s message (UScalar.cast .Usize t.start)
    (UScalar.cast .Usize t.end)
  ok (core.result.Result.Err pe, { self with core := l }, sink, back)

/-- After UESCAPE, when the scanner has answered `r` for the third token. -/
def afterThird (self : filter.Filter) (code : U16) (start : U32) (span : token.StrSpan)
    (r : core.result.Result token.Token diag.PgError) (l : lexer.Lexer) (sink : token.Sink)
    (back : token.Sink → token.Sink) : Result Answer :=
  match r with
  | .Err e => ok (.Err e, { self with core := l }, sink, back)
  | .Ok t =>
    match t.value with
    | .Str span1 =>
      if t.code = pg_grammar_tables.pg18.tok.SCONST then do
        let escstr ← token.StrSpan.bytes span1 self.core.src (alloc.vec.Vec.deref sink.buf)
        let escape ← classes.byte_at escstr 0#usize
        if Slice.len escstr != 1#usize then
          badThird self l t sink back site.table.parser_c.L278
            (toStr "invalid Unicode escape character")
        else
          let b ← uescape.check_uescapechar escape
          if b then
            convertSpan self.core.src code start t.end { core := l, lookahead := none } back
              sink span escape
          else
            badThird self l t sink back site.table.parser_c.L278
              (toStr "invalid Unicode escape character")
      else badThird self l t sink back site.table.parser_c.L273
        (toStr "UESCAPE must be followed by a simple string literal")
    | _ => badThird self l t sink back site.table.parser_c.L273
        (toStr "UESCAPE must be followed by a simple string literal")

/-- With UESCAPE -/
theorem uescape_third {self : filter.Filter} {code : U16} {start stop : U32}
    {span : token.StrSpan} {next : token.Token} {sink : token.Sink} (h : next.code = UESCAPE)
    {r : core.result.Result token.Token diag.PgError} {l : lexer.Lexer} {sink1 : token.Sink}
    {back : token.Sink → token.Sink}
    (hn : lexer.Lexer.next_token self.core sink = ok (r, l, sink1, back)) :
    filter.Filter.uescape self ⟨code, start, stop, .Str span⟩ next sink =
      afterThird self code start span r l sink1 back := by
  unfold filter.Filter.uescape lexer.Lexer.source afterThird
  rw [bind_ok, ite_eq_left (by rw [UESCAPE_eq]; exact h), hn, bind_ok, uncurry_apply_pair,
    uncurry_apply_pair, uncurry_apply_pair]
  cases r with
  | Err e =>
    rw [branch_Err, bind_ok]
    dsimp only
    rw [from_residual_Err, bind_ok]
  | Ok t =>
    obtain ⟨tcode, tstart, tstop, tvalue⟩ := t
    rw [branch_Ok, bind_ok]
    dsimp only
    rw [lift_eq, bind_ok, lift_eq, bind_ok]
    cases tvalue <;> rfl

/-! ### `Filter::uescape` against L262-L319 -/

/-- `with_cur_token` for a UIDENT or USCONST `cur`, once `next` is lexed. -/
def unicodeToken (src : List U8) (core : Nat → Option Outcome) (cur next : Tok)
    (notices : List diag.Notice) : Option Ret :=
  if next.code = UESCAPE then
    lex core next.pos notices fun third notices =>
      if third.code ≠ SCONST then
        some ⟨.Err (scanner_yyerror src third 273
          (toStr "UESCAPE must be followed by a simple string literal")), notices⟩
      else
        match third.val with
        | .str escstr =>
          if strlen escstr ≠ 1 ∨ check_uescapechar (escstr.getD 0 0#u8) = false then
            some ⟨.Err (scanner_yyerror src third 278
              (toStr "invalid Unicode escape character")), notices⟩
          else
            convert src { cur with pos := third.pos } (escstr.getD 0 0#u8) ⟨third.pos, none⟩ notices
        | _ => none
  else convert src cur 92#u8 ⟨next.pos, some next⟩ notices

theorem with_cur_token_eq {src : List U8} {core : Nat → Option Outcome} {cur : Tok} {pos n : Nat}
    {notices : List diag.Notice} (h : cur_token_length src cur = some n) :
    with_cur_token src core cur pos notices = lex core pos notices fun next notices =>
      if cur.code = UIDENT ∨ cur.code = USCONST then
        unicodeToken src core { cur with pos := cur.yylloc + n } next notices
      else some ⟨.Ok ({ cur with pos := cur.yylloc + n, code := replace cur.code next.code },
        ⟨next.pos, some next⟩), notices⟩ := by
  unfold with_cur_token
  rw [h]
  rfl

/-- What becomes of a conversion in the state `st`, which `self'` is in. -/
theorem Converts.returns {l : lexer.Lexer} {notices0 notices : List diag.Notice} {buf0 : List U8}
    {cur : Tok} {escape : U8} {limit : Nat} {self' : filter.Filter} {sink : token.Sink}
    {x : Answer} {st : State}
    (h : Converts (text l) cur escape limit self' id sink x)
    (hsrc : self'.core.src = l.src) (hcfg : self'.core.cfg = l.cfg)
    (hpos : st.pos = self'.core.pos.val) (hin : self'.core.pos.val ≤ (text l).length)
    (hla : match self'.lookahead, st.lookahead with
      | none, none => True
      | some t, some t' => Same (text l) sink.buf.val t t' ∧ Fine (text l) t'
      | _, _ => False)
    (hr : Enough (text l) sink st.pos (limit + held st.lookahead))
    (hb0 : buf0 <+: sink.buf.val) (hn0 : sink.notices.val = notices0 ++ notices) :
    ∃ o, convert (text l) cur escape st notices = some o ∧ Returns l notices0 buf0 o x := by
  obtain ⟨r, self1, sink1, back⟩ := x
  obtain ⟨h1, h2, h3, more, h4, h5, h6⟩ := h
  simp only at h1 h2 h3 h4 h6
  subst h1
  have ht : text self1.core = text l := by unfold text; rw [hsrc]
  cases r with
  | Err e =>
    refine ⟨_, h6 st notices, ⟨hsrc, hcfg, ?_, hb0.trans h3, h2, rfl⟩⟩
    show sink1.notices.val = _
    rw [h4, hn0, List.append_assoc]
  | Ok t =>
    obtain ⟨h7, t', h8, h9⟩ := h6
    refine ⟨_, h9 st notices, ⟨hsrc, hcfg, ?_, hb0.trans h3, h2, h8, ⟨hpos, ?_, ?_, ?_⟩⟩⟩
    · show sink1.notices.val = _
      rw [h4, hn0, List.append_assoc]
    · rw [ht]; exact hin
    · simp only
      rw [ht]
      cases h10 : self1.lookahead <;> cases h11 : st.lookahead <;> rw [h10, h11] at hla
      · trivial
      · exact hla.elim
      · exact hla.elim
      · exact ⟨hla.1.mono h3, hla.2⟩
    · rw [ht]
      constructor
      · have := hr.buf; simp only; omega
      · have := hr.notices
        simp only
        rw [h4, List.length_append]; omega

/-- `Filter::uescape`, when the scanner has just lexed `next`. -/
theorem uescape_spec (hcore : NextTokenSpec) {l : lexer.Lexer}
    {cur next : token.Token} {cur' next' : Tok} {sink : token.Sink}
    {notices0 notices : List diag.Notice} {buf0 : List U8}
    (hi : Input (text l)) (hp : l.pos.val ≤ (text l).length)
    (hcode : cur'.code = UIDENT ∨ cur'.code = USCONST)
    (hs : Same (text l) sink.buf.val cur cur') (hf : Fine (text l) cur')
    (hs2 : Same (text l) sink.buf.val next next') (hf2 : Fine (text l) next')
    (hnext : l.pos.val = next.end.val)
    (hr : Enough (text l) sink l.pos.val (held (some cur') + held (some next')))
    (hb0 : buf0 <+: sink.buf.val) (hn0 : sink.notices.val = notices0 ++ notices) :
    filter.Filter.uescape { core := l, lookahead := some next } cur next sink
      ⦃ x => ∃ o, unicodeToken (text l) (core_yylex (ctx l)) cur' next' notices = some o ∧
        Returns l notices0 buf0 o x ⦄ := by
  obtain ⟨s, hval, hnn, -, h4, -⟩ := hf.1.unicode hcode
  have hinside := hf.2
  have hmax := hi.len
  obtain ⟨code, start, stop, value⟩ := cur
  obtain ⟨code', val', i', e'⟩ := cur'
  obtain ⟨q1, q2, q3, q4, q5⟩ := hs
  simp only at q1 q2 q3 q4 q5 hval h4 hinside hcode
  subst q1 q2 q3 hval
  have hheld : held (some ⟨code', .str s, start.val, stop.val⟩) = s.length := by
    unfold held; exact ite_eq_left hcode
  rw [hheld] at hr
  cases value with
  | None => cases q4
  | Int _ => cases q4
  | Keyword _ => cases q4
  | Str span =>
  have hroom := hr.buf
  have hnotices := hr.notices
  have hsame : ∀ buf : List U8, sink.buf.val <+: buf → ∀ e : U32, Same (strBytes l.src).val buf
      ⟨code', start, e, .Str span⟩ ⟨code', .str s, start.val, e.val⟩ := by
    intro buf hb e
    exact Same.mono ⟨rfl, rfl, rfl, q4, q5⟩ hb
  by_cases hu : next.code = UESCAPE
  swap
  · rw [uescape_backslash hu]
    unfold unicodeToken
    rw [ite_eq_right (by rw [hs2.code]; exact hu)]
    refine WP.spec_mono (convertSpan_spec (hsame _ List.prefix_rfl stop) hnn (by decide) (by omega)
      (by omega) (by omega)) ?_
    intro x hx
    exact Converts.returns (st := ⟨next'.pos, some next'⟩) hx rfl rfl (hs2.stop.trans hnext.symm)
      hp ⟨hs2, hf2⟩ (by rw [show (⟨next'.pos, some next'⟩ : State).pos = l.pos.val from
        hs2.stop.trans hnext.symm]; exact hr) hb0 hn0
  obtain ⟨r, l2, sink2, more, hn, hsrc2, hcfg2, hb2, hm2, hres⟩ := core_step hcore l sink
    (s.length + held (some next')) hi hp hr
  have hbuf2 := hb0.trans hb2
  have hnot2 : sink2.notices.val = notices0 ++ (notices ++ more) := by
    rw [hm2, hn0, List.append_assoc]
  have ht2 : text l2 = text l := by unfold text; rw [hsrc2]
  rw [uescape_third hu hn]
  unfold unicodeToken
  rw [ite_eq_left (show next'.code = UESCAPE from hs2.code.trans hu),
    show next'.pos = l.pos.val from hs2.stop.trans hnext.symm]
  cases r with
  | Err e =>
    simp only at hres
    rw [hres]
    unfold afterThird
    rw [WP.spec_ok]
    exact ⟨_, rfl, ⟨hsrc2, hcfg2, hnot2, hbuf2, rfl, rfl⟩⟩
  | Ok t =>
  obtain ⟨hend, t', hs3, hf3, hr3, hlex⟩ := hres
  rw [hlex]
  have bad : ∀ (line : Nat) (site : Result site.Site) (message : Str), site = ok (siteAt line) →
      badThird { core := l, lookahead := some next } l2 t sink2 id site message
        ⦃ x => ∃ o, some (⟨.Err (scanner_yyerror (text l) t' line message), notices ++ more⟩ : Ret)
          = some o ∧ Returns l notices0 buf0 o x ⦄ := by
    intro line site message h
    have hc1 : (UScalar.cast .Usize t.start : Usize).val = t.start.val := by simp
    have hc2 : (UScalar.cast .Usize t.end : Usize).val = t.end.val := by simp
    unfold badThird
    rw [h, bind_ok, Lexer.yyerror_eq _ _ _ _ _ (by scalar_tac) (by scalar_tac), bind_ok,
      WP.spec_ok]
    refine ⟨_, rfl, ⟨hsrc2, hcfg2, hnot2, hbuf2, rfl, ?_⟩⟩
    show scanner_yyerror _ _ _ _ = _
    unfold scanner_yyerror
    rw [hc1, hc2, hs3.start, hs3.stop, ht2]
  have hval3 := hs3.val
  have hspan3 := hs3.span
  have hcode3 := hs3.code
  unfold afterThird
  dsimp only
  by_cases hsc : t'.code = SCONST
  swap
  · rw [ite_eq_left hsc]
    cases t.value with
    | Str span1 =>
      dsimp only
      rw [ite_eq_right (by rw [SCONST_eq, ← hcode3]; exact hsc)]
      exact bad 273 _ _ L273_eq
    | None => exact bad 273 _ _ L273_eq
    | Int _ => exact bad 273 _ _ L273_eq
    | Keyword _ => exact bad 273 _ _ L273_eq
  obtain ⟨escstr, he1, he2⟩ := hf3.1.sconst hsc
  rw [ite_eq_right (not_not.2 hsc), he1]
  rw [he1] at hval3
  cases hv3 : t.value with
  | None => rw [hv3] at hval3; cases hval3
  | Int _ => rw [hv3] at hval3; cases hval3
  | Keyword _ => rw [hv3] at hval3; cases hval3
  | Str span1 =>
  rw [hv3] at hval3 hspan3
  dsimp only
  rw [ite_eq_left (by rw [SCONST_eq, ← hcode3]; exact hsc)]
  obtain ⟨b, hb, hb'⟩ := bytes_spec span1 l.src (alloc.vec.Vec.deref sink2.buf)
    (by rw [deref_val]; exact hspan3)
  rw [deref_val] at hb'
  have hbe : b.val = escstr := by
    have := hb'.symm.trans hval3.symm
    injection this
  rw [hb, bind_ok, byte_at_eq, bind_ok,
    show byteAt b.val (0#usize).val = escstr.getD 0 0#u8 by rw [hbe]; rfl, strlen_eq he2]
  have hbl : (Slice.len b).val = escstr.length := by rw [← hbe]; simp
  by_cases h1 : escstr.length = 1
  swap
  · rw [ite_eq_left (by rw [bne_iff_ne]; intro h; exact h1 (by rw [← hbl, h]; rfl)),
      ite_eq_left (.inl h1)]
    exact bad 278 _ _ L278_eq
  rw [ite_eq_right (by rw [bne_iff_ne]; exact not_not.2 (UScalar.eq_of_val_eq (hbl.trans h1))),
    check_uescapechar_eq, bind_ok]
  cases hc : check_uescapechar (escstr.getD 0 0#u8) with
  | false =>
    rw [ite_eq_right (by decide), ite_eq_left (.inr rfl)]
    exact bad 278 _ _ L278_eq
  | true =>
    rw [ite_eq_left rfl, ite_eq_right (by simp [h1])]
    have hbuf3 := hr3.buf
    have hnot3 := hr3.notices
    refine WP.spec_mono (convertSpan_spec (hsame _ hb2 t.end) hnn ?_ (by omega) (by omega)
      (by omega)) ?_
    · have : byteAt escstr 0 ≠ 0#u8 := fun h => by
        have := he2.byteAt_eq_zero.1 h; omega
      exact this
    · intro x hx
      rw [hs3.stop]
      exact Converts.returns (l := l) (st := ⟨t.end.val, none⟩) hx hsrc2 hcfg2 hend.symm
        (by show l2.pos.val ≤ _; rw [hend, ← hs3.stop]; exact hf3.2) trivial
        ⟨by show _ + (s.length + 0) + 2 * ((text l).length - t.end.val) < _; omega,
          by show _ + (s.length + 0) + 2 * ((text l).length - t.end.val) < _; omega⟩
        hbuf2 hnot2

/-! ### `Filter::peek` against L168-L319 -/

theorem LA_eq : pg_grammar_tables.pg18.tok.FORMAT_LA = FORMAT_LA ∧
    pg_grammar_tables.pg18.tok.NOT_LA = NOT_LA ∧ pg_grammar_tables.pg18.tok.NULLS_LA = NULLS_LA ∧
    pg_grammar_tables.pg18.tok.WITH_LA = WITH_LA ∧
    pg_grammar_tables.pg18.tok.WITHOUT_LA = WITHOUT_LA := by
  unfold pg_grammar_tables.pg18.tok.FORMAT_LA pg_grammar_tables.pg18.tok.NOT_LA
    pg_grammar_tables.pg18.tok.NULLS_LA pg_grammar_tables.pg18.tok.WITH_LA
    pg_grammar_tables.pg18.tok.WITHOUT_LA
  exact ⟨rfl, rfl, rfl, rfl, rfl⟩

/-! `replace` leaves the other pairs alone. -/

theorem replace_format {n : U16} (h : n ≠ JSON) : replace FORMAT n = FORMAT := by
  unfold replace
  rw [ite_eq_right fun x => h x.2, ite_eq_right fun x => absurd x.1 (by decide),
    ite_eq_right fun x => absurd x.1 (by decide), ite_eq_right fun x => absurd x.1 (by decide),
    ite_eq_right fun x => absurd x.1 (by decide)]

theorem replace_not {n : U16} (h : n ∉ [BETWEEN, IN_P, LIKE, ILIKE, SIMILAR]) :
    replace NOT n = NOT := by
  unfold replace
  rw [ite_eq_right fun x => absurd x.1 (by decide), ite_eq_right fun x => h x.2,
    ite_eq_right fun x => absurd x.1 (by decide), ite_eq_right fun x => absurd x.1 (by decide),
    ite_eq_right fun x => absurd x.1 (by decide)]

theorem replace_nulls {n : U16} (h : n ∉ [FIRST_P, LAST_P]) : replace NULLS_P n = NULLS_P := by
  unfold replace
  rw [ite_eq_right fun x => absurd x.1 (by decide), ite_eq_right fun x => absurd x.1 (by decide),
    ite_eq_right fun x => h x.2, ite_eq_right fun x => absurd x.1 (by decide),
    ite_eq_right fun x => absurd x.1 (by decide)]

theorem replace_with {n : U16} (h : n ∉ [TIME, ORDINALITY]) : replace WITH n = WITH := by
  unfold replace
  rw [ite_eq_right fun x => absurd x.1 (by decide), ite_eq_right fun x => absurd x.1 (by decide),
    ite_eq_right fun x => absurd x.1 (by decide), ite_eq_right fun x => h x.2,
    ite_eq_right fun x => absurd x.1 (by decide)]

theorem replace_without {n : U16} (h : n ≠ TIME) : replace WITHOUT n = WITHOUT := by
  unfold replace
  rw [ite_eq_right fun x => absurd x.1 (by decide), ite_eq_right fun x => absurd x.1 (by decide),
    ite_eq_right fun x => absurd x.1 (by decide), ite_eq_right fun x => absurd x.1 (by decide),
    ite_eq_right fun x => h x.2]

theorem replace_other {c n : U16} (h : c ∉ [FORMAT, NOT, NULLS_P, WITH, WITHOUT]) :
    replace c n = c := by
  simp only [List.mem_cons, List.not_mem_nil, or_false, not_or] at h
  unfold replace
  rw [ite_eq_right fun x => h.1 x.1, ite_eq_right fun x => h.2.1 x.1,
    ite_eq_right fun x => h.2.2.1 x.1, ite_eq_right fun x => h.2.2.2.1 x.1,
    ite_eq_right fun x => h.2.2.2.2 x.1]

theorem answer_code {c c' : U16} (h : c' = c) {start stop : U32} {value : token.TokenValue}
    {self : filter.Filter} {sink : token.Sink} {back : token.Sink → token.Sink} :
    (ok (.Ok ⟨c, start, stop, value⟩, self, sink, back) : Result Answer) =
      ok (.Ok ⟨c', start, stop, value⟩, self, sink, back) := by rw [h]

/-- `Filter::peek`, when the scanner has answered `r` for the next token. -/
def afterPeek (self : filter.Filter) (cur : token.Token)
    (r : core.result.Result token.Token diag.PgError) (l : lexer.Lexer) (sink : token.Sink)
    (back : token.Sink → token.Sink) : Result Answer :=
  match r with
  | .Err e => ok (.Err e, { self with core := l }, sink, back)
  | .Ok next =>
    if cur.code = UIDENT ∨ cur.code = USCONST then do
      let (r1, self1, sink1, uescape_back) ←
        filter.Filter.uescape { core := l, lookahead := some next } cur next sink
      ok (r1, self1, sink1, fun s => back (uescape_back s))
    else
      ok (.Ok { cur with code := replace cur.code next.code },
        { core := l, lookahead := some next }, sink, back)

theorem peek_eq {self : filter.Filter} {cur : token.Token} {sink : token.Sink}
    {r : core.result.Result token.Token diag.PgError} {l : lexer.Lexer} {sink1 : token.Sink}
    {back : token.Sink → token.Sink}
    (hn : lexer.Lexer.next_token self.core sink = ok (r, l, sink1, back)) :
    filter.Filter.peek self cur sink = afterPeek self cur r l sink1 back := by
  unfold filter.Filter.peek afterPeek
  rw [hn, bind_ok, uncurry_apply_pair, uncurry_apply_pair, uncurry_apply_pair]
  cases r with
  | Err e =>
    rw [branch_Err, bind_ok]
    dsimp only
    rw [from_residual_Err, bind_ok]
  | Ok next =>
    obtain ⟨code, start, stop, value⟩ := cur
    rw [branch_Ok, bind_ok]
    dsimp only
    obtain ⟨l1, l2, l3, l4, l5⟩ := LA_eq
    split
    · rw [ite_eq_right (by decide)]
      generalize next.code = n
      split
      · rw [l1]; rfl
      · next h => exact answer_code (replace_format h)
    · rw [ite_eq_right (by decide)]
      generalize next.code = n
      split
      · rw [l2]; rfl
      · rw [l2]; rfl
      · rw [l2]; rfl
      · rw [l2]; rfl
      · rw [l2]; rfl
      · next h1 h2 h3 h4 h5 =>
        exact answer_code (replace_not (by
          simp only [List.mem_cons, List.not_mem_nil, or_false, not_or]
          exact ⟨h1, h2, h3, h4, h5⟩))
    · rw [ite_eq_right (by decide)]
      generalize next.code = n
      split
      · rw [l3]; rfl
      · rw [l3]; rfl
      · next h1 h2 =>
        exact answer_code (replace_nulls (by
          simp only [List.mem_cons, List.not_mem_nil, or_false, not_or]
          exact ⟨h1, h2⟩))
    · rw [ite_eq_right (by decide)]
      generalize next.code = n
      split
      · rw [l4]; rfl
      · rw [l4]; rfl
      · next h1 h2 =>
        exact answer_code (replace_with (by
          simp only [List.mem_cons, List.not_mem_nil, or_false, not_or]
          exact ⟨h1, h2⟩))
    · rw [ite_eq_right (by decide)]
      generalize next.code = n
      split
      · rw [l5]; rfl
      · next h => exact answer_code (replace_without h)
    · rw [ite_eq_left (by decide)]
    · rw [ite_eq_left (by decide)]
    · next h1 h2 h3 h4 h5 h6 h7 =>
      rw [ite_eq_right (show ¬ (code = UIDENT ∨ code = USCONST) from not_or.2 ⟨h6, h7⟩)]
      exact answer_code (replace_other (by
        simp only [List.mem_cons, List.not_mem_nil, or_false, not_or]
        exact ⟨h1, h2, h3, h4, h5⟩))

/-- `cur_token_length` gives the length that the token has. -/
theorem cur_token_length_spec {src : List U8} {cur : Tok} (hn : NoNul src) (hf : Fine src cur) :
    (cur_token_length src cur = none ∧
      cur.code ∉ [FORMAT, NOT, NULLS_P, WITH, WITHOUT, UIDENT, USCONST]) ∨
    ∃ n, cur_token_length src cur = some n ∧ cur.yylloc + n = cur.pos ∧
      cur.code ∈ [FORMAT, NOT, NULLS_P, WITH, WITHOUT, UIDENT, USCONST] := by
  obtain ⟨⟨-, h2, k1, k2, k3, k4, k5⟩, h3⟩ := hf
  unfold cur_token_length
  by_cases c1 : cur.code = FORMAT
  · exact .inr ⟨6, by rw [ite_eq_left c1], (k1 c1).symm, by simp [c1]⟩
  by_cases c2 : cur.code = NOT
  · exact .inr ⟨3, by rw [ite_eq_right c1, ite_eq_left c2], (k2 c2).symm, by simp [c2]⟩
  by_cases c3 : cur.code = NULLS_P
  · exact .inr ⟨5, by rw [ite_eq_right c1, ite_eq_right c2, ite_eq_left c3], (k3 c3).symm,
      by simp [c3]⟩
  by_cases c4 : cur.code = WITH
  · exact .inr ⟨4, by rw [ite_eq_right c1, ite_eq_right c2, ite_eq_right c3, ite_eq_left c4],
      (k4 c4).symm, by simp [c4]⟩
  by_cases c5 : cur.code = UIDENT ∨ cur.code = USCONST
  · obtain ⟨s, -, -, -, h4, -⟩ := h2 c5
    refine .inr ⟨_, by rw [ite_eq_right c1, ite_eq_right c2, ite_eq_right c3, ite_eq_right c4,
      ite_eq_left c5], ?_, by rcases c5 with h | h <;> simp [h]⟩
    rw [strlen_eq fun x hx => hn x (List.mem_of_mem_take (List.mem_of_mem_drop hx)),
      List.length_drop, List.length_take]
    omega
  by_cases c6 : cur.code = WITHOUT
  · exact .inr ⟨7, by rw [ite_eq_right c1, ite_eq_right c2, ite_eq_right c3, ite_eq_right c4,
      ite_eq_right c5, ite_eq_left c6], (k5 c6).symm, by simp [c6]⟩
  · refine .inl ⟨by rw [ite_eq_right c1, ite_eq_right c2, ite_eq_right c3, ite_eq_right c4,
      ite_eq_right c5, ite_eq_right c6], ?_⟩
    rw [not_or] at c5
    simp only [List.mem_cons, List.not_mem_nil, or_false, not_or]
    exact ⟨c1, c2, c3, c4, c6, c5.1, c5.2⟩

theorem Returns.of_src {l l' : lexer.Lexer} {notices : List diag.Notice} {buf : List U8} {o : Ret}
    {x : Answer} (h : Returns l notices buf o x) (hsrc : l.src = l'.src) (hcfg : l.cfg = l'.cfg) :
    Returns l' notices buf o x := by
  obtain ⟨h1, h2, h3, h4, h5, h6⟩ := h
  refine ⟨h1.trans hsrc, h2.trans hcfg, h3, h4, h5, ?_⟩
  have ht : text l = text l' := by unfold text; rw [hsrc]
  rw [← ht]
  exact h6

/-- `Filter::peek`, for a token `cur` that needs a look at the next one. -/
theorem peek_spec (hcore : NextTokenSpec) {self : filter.Filter}
    {cur : token.Token} {cur' : Tok} {sink : token.Sink} {n : Nat}
    {notices0 notices : List diag.Notice} {buf0 : List U8}
    (hi : Input (text self.core)) (hp : self.core.pos.val ≤ (text self.core).length)
    (hs : Same (text self.core) sink.buf.val cur cur') (hf : Fine (text self.core) cur')
    (hlen : cur_token_length (text self.core) cur' = some n) (hpos : cur'.yylloc + n = cur'.pos)
    (hr : Enough (text self.core) sink self.core.pos.val (held (some cur')))
    (hb0 : buf0 <+: sink.buf.val) (hn0 : sink.notices.val = notices0 ++ notices) :
    filter.Filter.peek self cur sink ⦃ x => ∃ o,
      with_cur_token (text self.core) (core_yylex (ctx self.core)) cur' self.core.pos.val notices =
        some o ∧ Returns self.core notices0 buf0 o x ⦄ := by
  obtain ⟨r, l, sink1, more, hn, hsrc, hcfg, hb, hm, hres⟩ :=
    core_step hcore self.core sink _ hi hp hr
  have ht : text l = text self.core := by unfold text; rw [hsrc]
  have hc : ctx l = ctx self.core := by unfold ctx; rw [hcfg, ht]
  have hnot : sink1.notices.val = notices0 ++ (notices ++ more) := by
    rw [hm, hn0, List.append_assoc]
  rw [peek_eq hn, with_cur_token_eq hlen, hpos]
  unfold afterPeek
  cases r with
  | Err e =>
    simp only at hres
    rw [hres]
    dsimp only
    rw [WP.spec_ok]
    exact ⟨_, rfl, ⟨hsrc, hcfg, hnot, hb0.trans hb, rfl, rfl⟩⟩
  | Ok next =>
    obtain ⟨hend, next', hs2, hf2, hr2, hlex⟩ := hres
    have hs1 := hs.mono hb
    have hinside : next.end.val ≤ (text self.core).length := by rw [← hs2.stop]; exact hf2.2
    rw [hlex, hs.code]
    dsimp only
    by_cases hu : cur.code = UIDENT ∨ cur.code = USCONST
    · rw [ite_eq_left hu, ite_eq_left hu]
      have h := uescape_spec hcore (l := l) (cur := cur) (next := next) (cur' := cur')
        (next' := next') (sink := sink1) (notices0 := notices0) (notices := notices ++ more)
        (buf0 := buf0) (by rw [ht]; exact hi) (by rw [ht, hend]; exact hinside)
        (by rw [hs.code]; exact hu) (by rw [ht]; exact hs1) (by rw [ht]; exact hf)
        (by rw [ht]; exact hs2) (by rw [ht]; exact hf2) hend (by rw [ht, hend]; exact hr2)
        (hb0.trans hb) hnot
      rw [ht, hc] at h
      obtain ⟨⟨r1, self1, sink2, b⟩, hx, o, ho, hret⟩ := ok_of_spec h
      rw [hx, bind_ok, uncurry_apply_pair, uncurry_apply_pair, uncurry_apply_pair, WP.spec_ok]
      refine ⟨o, by rw [← hs.code]; exact ho, ?_⟩
      have hback : b = id := hret.back
      rw [hback]
      have := hret.of_src hsrc hcfg
      rw [hback] at this
      exact this
    · rw [ite_eq_right hu, ite_eq_right hu, WP.spec_ok]
      refine ⟨_, rfl, ⟨hsrc, hcfg, hnot, hb0.trans hb, rfl, ⟨?_, ?_⟩⟩⟩
      · rw [hs2.code]
        exact ⟨rfl, hs1.start, hs1.stop, hs1.val, hs1.span⟩
      · refine ⟨hs2.stop.trans hend.symm, ?_, ?_, ?_⟩
        · show l.pos.val ≤ (text l).length
          rw [ht, hend]; exact hinside
        · show Same (text l) _ _ _ ∧ Fine (text l) _
          rw [ht]; exact ⟨hs2, hf2⟩
        · show Enough (text l) sink1 next'.pos (held (some next'))
          rw [ht, hs2.stop]
          exact ⟨by have := hr2.buf; omega, by have := hr2.notices; omega⟩

/-! ### `Filter::next_token` is `base_yylex` -/

/-- `Filter::next_token` from the token `cur` on. -/
def afterCur (self : filter.Filter) (cur : token.Token) (sink : token.Sink) : Result Answer :=
  if cur.code ∈ [FORMAT, NOT, NULLS_P, WITH, WITHOUT, UIDENT, USCONST] then do
    let (r, self1, sink1, back) ← filter.Filter.peek self cur sink
    ok (r, self1, sink1, fun s => back s)
  else ok (.Ok cur, self, sink, id)

theorem next_token_eq {self self1 : filter.Filter} {cur : token.Token} {sink sink1 : token.Sink}
    (h : filter.Filter.lookahead_or_next self sink = ok (.Ok cur, self1, sink1, id)) :
    filter.Filter.next_token self sink = afterCur self1 cur sink1 := by
  unfold filter.Filter.next_token afterCur
  rw [h, bind_ok, uncurry_apply_pair, uncurry_apply_pair, uncurry_apply_pair]
  dsimp only
  split
  case h_8 h1 h2 h3 h4 h5 h6 h7 =>
    rw [bind_ok, uncurry_apply_pair, ite_eq_right (by decide), ite_eq_right (by
      simp only [List.mem_cons, List.not_mem_nil, or_false, not_or]
      exact ⟨h1, h2, h3, h4, h5, h6, h7⟩)]
  all_goals
    next hc =>
    rw [bind_ok, uncurry_apply_pair, ite_eq_left rfl, ite_eq_left (by rw [hc]; decide)]
    rfl

/-- A call from the token `cur` on, wherever it comes from. -/
theorem afterCur_spec (hcore : NextTokenSpec) {l0 : lexer.Lexer}
    {self : filter.Filter} {cur : token.Token} {cur' : Tok} {sink : token.Sink}
    {notices0 notices : List diag.Notice} {buf0 : List U8}
    (hsrc : self.core.src = l0.src) (hcfg : self.core.cfg = l0.cfg) (hnone : self.lookahead = none)
    (hi : Input (text l0)) (hp : self.core.pos.val ≤ (text l0).length)
    (hs : Same (text l0) sink.buf.val cur cur') (hf : Fine (text l0) cur')
    (hr : Enough (text l0) sink self.core.pos.val (held (some cur')))
    (hb0 : buf0 <+: sink.buf.val) (hn0 : sink.notices.val = notices0 ++ notices) :
    afterCur self cur sink ⦃ x => ∃ o,
      with_cur_token (text l0) (core_yylex (ctx l0)) cur' self.core.pos.val notices = some o ∧
        Returns l0 notices0 buf0 o x ⦄ := by
  have ht : text self.core = text l0 := by unfold text; rw [hsrc]
  have hc : ctx self.core = ctx l0 := by unfold ctx; rw [hcfg, ht]
  unfold afterCur
  rcases cur_token_length_spec hi.noNul hf with ⟨h1, h2⟩ | ⟨n, h1, h2, h3⟩
  · rw [ite_eq_right (by rw [← hs.code]; exact h2), WP.spec_ok]
    unfold with_cur_token
    rw [h1]
    refine ⟨_, rfl, ⟨hsrc, hcfg, hn0, hb0, rfl, hs, ⟨rfl, ?_, ?_, ?_⟩⟩⟩
    · show self.core.pos.val ≤ (text self.core).length
      rw [ht]; exact hp
    · dsimp only
      rw [hnone]; trivial
    · show Enough (text self.core) sink self.core.pos.val (held none)
      rw [ht]
      exact ⟨by have := hr.buf; show _ + 0 + _ < _; omega,
        by have := hr.notices; show _ + 0 + _ < _; omega⟩
  · rw [ite_eq_left (by rw [← hs.code]; exact h3)]
    have h := peek_spec hcore (self := self) (cur := cur) (cur' := cur') (sink := sink) (n := n)
      (notices0 := notices0) (notices := notices) (buf0 := buf0) (by rw [ht]; exact hi)
      (by rw [ht]; exact hp) (by rw [ht]; exact hs) (by rw [ht]; exact hf) (by rw [ht]; exact h1)
      h2 (by rw [ht]; exact hr) hb0 hn0
    rw [ht, hc] at h
    obtain ⟨⟨r1, self1, sink1, b⟩, hx, o, ho, hret⟩ := ok_of_spec h
    rw [hx, bind_ok, uncurry_apply_pair, uncurry_apply_pair, uncurry_apply_pair, WP.spec_ok]
    exact ⟨o, ho, hret.of_src hsrc hcfg⟩

/-- `filter::Filter::next_token` does what `base_yylex` does: from a filter `self`
that is in the state `st` of the C, it ends in the same token, value, text and
position, or in the same error, after the same notices, and leaves the filter in
the state that the C leaves. -/
theorem next_token_spec (hcore : NextTokenSpec) (self : filter.Filter)
    (sink : token.Sink) (st : State) (hi : Input (text self.core)) (hs : Is self sink st) :
    filter.Filter.next_token self sink ⦃ x => ∃ o,
      base_yylex (text self.core) (core_yylex (ctx self.core)) st = some o ∧
      Returns self.core sink.notices.val sink.buf.val o x ⦄ := by
  obtain ⟨hpos, hin, hla, hr⟩ := hs
  obtain ⟨scan, ahead⟩ := self
  obtain ⟨pos, ahead'⟩ := st
  simp only at hpos hin hla hr
  subst hpos
  unfold base_yylex
  dsimp only
  cases ahead with
  | some cur =>
    cases ahead' with
    | none => exact hla.elim
    | some cur' =>
      rw [next_token_eq (self1 := ⟨scan, none⟩) (cur := cur) (sink1 := sink) rfl]
      exact afterCur_spec hcore rfl rfl rfl hi hin hla.1 hla.2 hr List.prefix_rfl (by simp)
  | none =>
    cases ahead' with
    | some _ => exact hla.elim
    | none =>
      obtain ⟨r, l, sink1, more, hn, hsrc, hcfg, hb, hm, hres⟩ :=
        core_step hcore scan sink _ hi hin hr
      have hl : filter.Filter.lookahead_or_next ⟨scan, none⟩ sink = ok (r, ⟨l, none⟩, sink1, id) := by
        unfold filter.Filter.lookahead_or_next
        dsimp only [core.option.Option.take]
        rw [uncurry_apply_pair]
        dsimp only
        rw [hn, bind_ok, uncurry_apply_pair, uncurry_apply_pair, uncurry_apply_pair]
      cases r with
      | Err e =>
        simp only at hres
        rw [hres]
        unfold filter.Filter.next_token
        rw [hl, bind_ok, uncurry_apply_pair, uncurry_apply_pair, uncurry_apply_pair]
        dsimp only
        rw [WP.spec_ok]
        exact ⟨_, rfl, ⟨hsrc, hcfg, by simpa using hm, hb, rfl, rfl⟩⟩
      | Ok cur =>
        obtain ⟨hend, cur', hs1, hf1, hr1, hlex⟩ := hres
        rw [hlex, next_token_eq hl, hs1.stop, ← hend]
        exact afterCur_spec hcore hsrc hcfg rfl hi (by
          show l.pos.val ≤ _
          rw [hend, ← hs1.stop]; exact hf1.2) hs1 hf1
          (by
            show Enough _ _ l.pos.val _
            rw [hend]
            exact ⟨by have := hr1.buf; omega, by have := hr1.notices; omega⟩)
          hb (by simpa using hm)

/-! ### The start of a parse -/

/-- `Filter::new`, over a scanner at the start of the input, is in the state in which
`raw_parser` calls `base_yylex` first in RAW_PARSE_DEFAULT. -/
theorem new_spec (core : lexer.Lexer) (sink : token.Sink) (hpos : core.pos.val = 0)
    (hr : Enough (text core) sink 0 0) :
    ∃ self, filter.Filter.new core = ok self ∧ self.core = core ∧
      Is self sink (State.init none) :=
  ⟨⟨core, none⟩, rfl, rfl, ⟨hpos.symm, by show core.pos.val ≤ _; omega, trivial, hr⟩⟩

/-- `Filter::with_mode_token` is in the state in which it does so in another parse
mode. The mode's token is none of those that the C looks at. -/
theorem with_mode_token_spec (core : lexer.Lexer) (sink : token.Sink) (mode_token : U16)
    (hmode : mode_token ∉ special) (hpos : core.pos.val = 0) (hr : Enough (text core) sink 0 0) :
    ∃ self, filter.Filter.with_mode_token core mode_token = ok self ∧ self.core = core ∧
      Is self sink (State.init (some mode_token)) :=
  ⟨⟨core, some ⟨mode_token, 0#u32, 0#u32, .None⟩⟩, rfl, rfl,
    ⟨hpos.symm, by show core.pos.val ≤ _; omega,
      ⟨⟨rfl, rfl, rfl, rfl, trivial⟩, Good.of_code hmode, Nat.zero_le _⟩, hr⟩⟩

/-- The five of them, `MODE_TYPE_NAME` to `MODE_PLPGSQL_ASSIGN3` (gram.y L817-L821;
`tok::MODE_TYPE_NAME` and the four after it, which the scanner does not use, so that
Code/Funs.lean has no names for them). -/
theorem mode_tokens_not_special : ∀ code ∈ [774#u16, 775#u16, 776#u16, 777#u16, 778#u16],
    code ∉ special := by
  decide

end ScanL.Filter
