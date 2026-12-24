/-
`Lexer::next_token`: the dispatch on the first byte, and the tokens that need no
function of their own.
-/
import PgLexer.Proofs.Comments
import PgLexer.Proofs.Operators
import PgLexer.Proofs.Dollar
import PgLexer.Proofs.Idents
import PgLexer.Proofs.Strings
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-! ### Tokens of one or two bytes -/

variable {src : List U8} {i : Nat}

/-- `{self}` without an operator character, `:` and `.` apart. -/
def isPunct (b : U8) : Bool :=
  self.has b && !op_chars.has b && b != 58#u8 && b != 46#u8

/-- After the byte, a rule matches it alone, whatever comes next. -/
def single (p : U8 → Bool) (k : Nat) : Bool :=
  (List.range 256).all fun n => !p ⟨BitVec.ofNat 8 n⟩ ||
    ((Start.initial.after [n]).accept == some k && dies .initial [n] fun _ => true)

theorem choice_single {p : U8 → Bool} {k : Nat} (h : single p k = true)
    (hb : p (byteAt src i) = true) (h0 : byteAt src i ≠ 0#u8) :
    choice .initial src i = some (k, 1) := by
  simp only [single, List.all_eq_true] at h
  have h := h (byteAt src i).val (by simp [List.mem_range]; scalar_tac)
  simp only [Classes.ofNat_val, hb, Bool.not_true, Bool.false_or, Bool.and_eq_true, beq_iff_eq] at h
  rw [choice, scan_byte rfl h0, List.nil_append, scan_dies h.2 (fun _ => rfl), h.1]; rfl

theorem single_punct : single isPunct 21 = true := by decide +kernel

/-- A byte that starts nothing else. -/
def isOther (b : U8) : Bool :=
  b != 0#u8 && !space.has b && !op_chars.has b && !self.has b && !ident_start.has b &&
    !decdigit.has b && b != 34#u8 && b != 36#u8 && b != 39#u8

theorem single_other : single isOther 40 = true := by decide +kernel

/-- Two bytes that are a token, whatever comes next. -/
theorem choice_pair {a b : U8} {k : Nat}
    (h : ((Start.initial.after [a.val, b.val]).accept == some k &&
      dies .initial [a.val, b.val] fun _ => true) = true)
    (h0 : byteAt src i = a) (h1 : byteAt src (i + 1) = b) (ha : a ≠ 0#u8) (hb : b ≠ 0#u8) :
    choice .initial src i = some (k, 2) := by
  simp only [Bool.and_eq_true, beq_iff_eq] at h
  rw [choice, scan_byte h0 ha, scan_byte h1 hb]
  simp only [List.nil_append, List.cons_append]
  rw [scan_dies h.2 (fun _ => rfl), h.1]; rfl

/-- A colon or a dot alone. -/
theorem choice_colon (h0 : byteAt src i = 58#u8) (h1 : byteAt src (i + 1) ≠ 58#u8)
    (h2 : byteAt src (i + 1) ≠ 61#u8) : choice .initial src i = some (21, 1) := by
  rw [choice, scan_byte h0 (by decide), List.nil_append,
    scan_dies (p := fun b => b ≠ 58#u8 && b ≠ 61#u8) (by decide +kernel)
      (fun _ => by simp [h1, h2])]
  decide +kernel

theorem choice_dot (h0 : byteAt src i = 46#u8) (h1 : byteAt src (i + 1) ≠ 46#u8)
    (h2 : decdigit.has (byteAt src (i + 1)) = false) :
    choice .initial src i = some (21, 1) := by
  rw [choice, scan_byte h0 (by decide), List.nil_append,
    scan_dies (p := fun b => b ≠ 46#u8 && !decdigit.has b) (by decide +kernel)
      (fun _ => by simp [h1, h2])]
  decide +kernel

/-- A token of `n` bytes without a value. -/
theorem answers_simple {c : Ctx} {k n : Nat} {p : Pat} {code : U16}
    (h : choice .initial c.src i = some (k, n)) (hn : 0 < n)
    (hp : Start.initial.pats[k]? = some p)
    (ha : ∀ st, initialAction c st i p ((c.src.drop i).take n) =
      some ((st.set_yylloc i).ret code .none)) :
    Answers c i ⟨.Ok ⟨code, .none, i, i + n⟩, []⟩ := by
  rintro st ⟨h1, h2, h3⟩
  subst h2
  rw [run_stop (turn_initial h1 h hn hp |>.trans (ha _))]
  simp [St.set_yylloc, h3]

/-- A function that leaves the sink alone, as `next_token` calls it. -/
theorem Lexes.same_sink {self : lexer.Lexer} {start : Nat} {sink : token.Sink}
    {m : Result (core.result.Result token.Token diag.PgError × lexer.Lexer)}
    (h : m ⦃ (r, self') => Lexes self start sink r self' sink ⦄) :
    (do
      let (r1, self2) ← m
      ok (r1, self2, sink, fun (sink1 : token.Sink) => sink1))
      ⦃ (r, self', sink', back) => Lexes self start sink r self' sink' ∧ back = id ⦄ := by
  obtain ⟨⟨r, self'⟩, hm, h⟩ := ok_of_spec h
  rw [hm, bind_ok]
  exact (WP.spec_ok _).2 ⟨h, rfl⟩

/-- `Lexer::simple` -/
theorem simple_spec (self : lexer.Lexer) (start len : Usize) (sink : token.Sink) (code : U16)
    (hi : Input (text self)) (hle : start.val + len.val ≤ (text self).length)
    (h : Answers (ctx self) start.val ⟨.Ok ⟨code, .none, start.val, start.val + len.val⟩, []⟩) :
    (do
      let (t, self1) ← lexer.Lexer.simple self code start len
      ok (core.result.Result.Ok t, self1, sink, fun (sink1 : token.Sink) => sink1))
      ⦃ (r, self', sink', back) => Lexes self start.val sink r self' sink' ∧ back = id ⦄ := by
  unfold text at *
  have hlen := hi.len
  unfold lexer.Lexer.simple
  rw [Std.bind_assoc]
  step as ⟨e, he⟩
  rw [token_eq, bind_ok]
  rw [← he] at h hle
  exact (WP.spec_ok _).2 ⟨Lexes.tok h (by omega) (by omega) (by omega) trivial, rfl⟩

theorem take_one (h : i < src.length) : (src.drop i).take 1 = [byteAt src i] := by
  rw [drop_eq_cons h]; rfl

theorem digit_iff (b : U8) : decdigit.has b = true ↔ 48#u8 ≤ b ∧ b ≤ 57#u8 := by
  have h : ∀ b : U8, decdigit.has b = decide (48 ≤ b.val ∧ b.val ≤ 57) :=
    forall_u8 (by decide +kernel)
  rw [h, decide_eq_true_iff]; scalar_tac

/-- What `next_token` does with a byte that starts none of the tokens that have
their own arm. -/
theorem tail_spec (self : lexer.Lexer) (sink : token.Sink) (b : U8) (hi : Input (text self))
    (hr : Room (text self) self.pos.val sink) (hb : byteAt (text self) self.pos.val = b)
    (h0 : b ≠ 0#u8) (hn : NoBlank (text self) self.pos.val)
    (hs : (!decdigit.has b && b != 34#u8 && b != 36#u8 && b != 39#u8 && b != 46#u8 &&
      b != 58#u8) = true)
    (hid : ident_start.has b = true → PlainIdent (text self) self.pos.val) :
    (do
      let b1 ← classes.is_op_char b
      if b1 then
        let (r1, self2) ← operators.Lexer.lex_operator self self.pos
        ok (r1, self2, sink, fun (sink1 : token.Sink) => sink1)
      else
        let b2 ← classes.is_self b
        if b2 then
          let i3 ← lift (core.convert.num.FromU16U8.from b)
          let (t, self2) ← lexer.Lexer.simple self i3 self.pos 1#usize
          ok (core.result.Result.Ok t, self2, sink, fun (sink1 : token.Sink) => sink1)
        else
          let b3 ← classes.is_ident_start b
          if b3 then idents.Lexer.lex_identifier self self.pos sink
          else
            let i3 ← lift (core.convert.num.FromU16U8.from b)
            let (t, self2) ← lexer.Lexer.simple self i3 self.pos 1#usize
            ok (core.result.Result.Ok t, self2, sink, fun (sink1 : token.Sink) => sink1))
      ⦃ (r, self', sink', back) => Lexes self self.pos.val sink r self' sink' ∧ back = id ⦄ := by
  have hlt := lt_of_byteAt_ne (by rw [hb]; exact h0)
  simp only [Bool.and_eq_true, Bool.not_eq_true', bne_iff_ne, ne_eq] at hs
  obtain ⟨⟨⟨⟨⟨s1, s2⟩, s3⟩, s4⟩, s5⟩, s6⟩ := hs
  have hsp := hn.space
  rw [hb] at hsp
  have htake : ((text self).drop self.pos.val).take 1 = [b] := by
    rw [drop_eq_cons hlt, hb]; rfl
  reads [Classes.is_op_char_eq, Classes.is_self_eq, Classes.is_ident_start_eq, char_code]
  split
  · next h1 => exact Lexes.same_sink (lex_operator_spec self _ sink hi (by rw [hb]; exact h1) hn)
  · next h1 =>
    split
    · next h2 =>
      refine simple_spec self _ _ sink _ hi (by scalar_tac) ?_
      refine answers_simple (n := 1) (p := .self)
        (choice_single single_punct ?_ (by simp only; rw [hb]; exact h0)) (by decide) rfl
        fun st => ?_
      · simp only [hb, isPunct, h2, h1]; simp [s5, s6]
      · simp only [ctx]; rw [htake]; rfl
    · next h2 =>
      split
      · next h3 => exact lex_identifier_spec self _ sink hi hr (hid h3)
      · next h3 =>
        refine simple_spec self _ _ sink _ hi (by scalar_tac) ?_
        refine answers_simple (n := 1) (p := .other)
          (choice_single single_other ?_ (by simp only; rw [hb]; exact h0)) (by decide) rfl
          fun st => ?_
        · simp only [hb, isOther, h1, h2, h3, hsp]; simp [s1, s2, s3, s4, h0]
        · simp only [ctx]; rw [htake]; rfl

/-- What comes before the token does not change what it is. -/
theorem Lexes.skip {self self1 self' : lexer.Lexer} {start start1 : Nat} {sink sink' : token.Sink}
    {r : core.result.Result token.Token diag.PgError} (h1 : self1.src = self.src)
    (h2 : self1.cfg = self.cfg) (hle : start ≤ start1)
    (ha : ∀ o, Answers (ctx self) start1 o → Answers (ctx self) start o)
    (h : Lexes self1 start1 sink r self' sink') : Lexes self start sink r self' sink' := by
  obtain ⟨⟨res, notices⟩, ho, m1, m2, m3, m4, m5⟩ := h
  have hc : ctx self1 = ctx self := by simp only [ctx, text, h1, h2]
  rw [hc] at ho
  refine ⟨_, ha _ ho, m1.trans h1, m2.trans h2, m3, m4, ?_⟩
  unfold text at *
  rw [h1] at m5
  match r, res, m5 with
  | .Ok t, .Ok t', m5 =>
    obtain ⟨a1, a2, a3, a4, a5, a6, a7, a8, a9⟩ := m5
    exact ⟨a1, a2, a3, a4, a5, a6, a7, by omega, by omega⟩
  | .Err e, .Err e', m5 => exact m5

/-- `Lexer::byte` -/
theorem Lexer.byte_eq (self : lexer.Lexer) (i : Usize) :
    lexer.Lexer.byte self i = ok (byteAt (text self) i.val) := by
  have h := byte_at_eq (strBytes self.src) i
  unfold classes.byte_at at h
  unfold lexer.Lexer.byte
  rw [as_bytes_eq, bind_ok]
  exact h

/-- At the end of the input. -/
theorem answers_eof {c : Ctx} (h : c.src.length ≤ i) :
    Answers c i ⟨.Ok ⟨0#u16, .none, i, i⟩, []⟩ := by
  rintro st ⟨h1, h2, h3⟩
  subst h2
  rw [run_eof h (by rw [eofAction, h1])]
  simp [after, St.ret, h3]

/-- `{xnstart}`: `n` and a quote -/
theorem choice_xnstart {b : U8} (h : byteAt src i = b) (hb : b = 110#u8 ∨ b = 78#u8)
    (h1 : byteAt src (i + 1) = 39#u8) : choice .initial src i = some (4, 2) := by
  rcases hb with rfl | rfl <;>
    exact choice_pair (by decide +kernel) h h1 (by decide) (by decide)

/-- PostgreSQL's keyword list has `nchar`. -/
theorem nchar_is_keyword :
    ∃ n k, Keywords.lookup [110#u8, 99#u8, 104#u8, 97#u8, 114#u8] = some (n, k) := by
  sorry

theorem nchar_eq : (toStr "nchar").val = [110#u8, 99#u8, 104#u8, 97#u8, 114#u8] := by
  decide +kernel

theorem answers_xnstart {c : Ctx} {b : U8} {n : U16} {k : keywords.Keyword}
    (hk : Keywords.lookup [110#u8, 99#u8, 104#u8, 97#u8, 114#u8] = some (n, k))
    (hb : byteAt c.src i = b) (h : b = 110#u8 ∨ b = 78#u8) (h1 : byteAt c.src (i + 1) = 39#u8) :
    Answers c i ⟨.Ok ⟨k.token, .keyword n, i, i + 1⟩, []⟩ := by
  rintro st ⟨h3, h4, h5⟩
  subst h4
  rw [run_stop (o := ⟨.Ok ⟨k.token, .keyword n, st.pos, st.pos + 1⟩, []⟩)
    ((turn_initial h3 (choice_xnstart hb h h1) (by decide) (p := .xnstart) rfl).trans ?_)]
  simp only [initialAction, nchar_eq, hk]
  simp [St.set_yylloc, St.yyless, St.ret, h5]

/-- `Lexer::lex_xnstart` -/
theorem lex_xnstart_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink) (b : U8)
    (hi : Input (text self)) (hb : byteAt (text self) start.val = b)
    (h : b = 110#u8 ∨ b = 78#u8) (h1 : byteAt (text self) (start.val + 1) = 39#u8) :
    lexer.Lexer.lex_xnstart self start
      ⦃ (t, self') => Lexes self start.val sink (.Ok t) self' sink ⦄ := by
  obtain ⟨n, k, hk⟩ := nchar_is_keyword
  have hlt := lt_of_byteAt_ne (l := text self) (i := start.val + 1) (by rw [h1]; decide)
  have hlen := hi.len
  unfold text at hlt hlen
  have hans := answers_xnstart (c := ctx self) hk hb h h1
  unfold lexer.Lexer.lex_xnstart keywords.lookup_entry
  simp only [lift_eq, bind_ok]
  rw [show (Array.to_slice (Array.make 5#usize [110#u8, 99#u8, 104#u8, 97#u8, 114#u8])).val =
    [110#u8, 99#u8, 104#u8, 97#u8, 114#u8] from rfl, hk]
  dsimp only
  step as ⟨e, he⟩
  rw [token_eq, WP.spec_ok]
  rw [← he] at hans
  exact Lexes.tok hans (by omega) (by omega) (by omega) trivial

theorem pair_codes :
    pg_grammar_tables.pg18.tok.TYPECAST = 268#u16 ∧
    pg_grammar_tables.pg18.tok.DOT_DOT = 269#u16 ∧
    pg_grammar_tables.pg18.tok.COLON_EQUALS = 270#u16 := by
  unfold pg_grammar_tables.pg18.tok.TYPECAST pg_grammar_tables.pg18.tok.DOT_DOT
    pg_grammar_tables.pg18.tok.COLON_EQUALS
  exact ⟨rfl, rfl, rfl⟩

theorem not_in {b : U8} {l : List U8} {p : Prop} (h : b ∉ l) : b ∈ l → p := fun h' => absurd h' h

/-- `Lexer::next_token` -/
theorem next_token_spec (self : lexer.Lexer) (sink : token.Sink) (hi : Input (text self))
    (hp : self.pos.val ≤ (text self).length) (hr : Room (text self) self.pos.val sink) :
    lexer.Lexer.next_token self sink
      ⦃ (r, self', sink', back) => Lexes self self.pos.val sink r self' sink' ∧ back = id ⦄ := by
  have hlen := hi.len
  have hsl : (core.str.Str.len self.src) = ok (Slice.len (strBytes self.src)) := by
    unfold core.str.Str.len; rw [as_bytes_eq, bind_ok]
  obtain ⟨m, hmax, hm⟩ : ∃ m : Usize, MAX_INPUT_LEN = ok m ∧ m.val = 2 ^ 30 - 3 := by
    refine ok_of_spec (p := fun m : Usize => m.val = 2 ^ 30 - 3) ?_
    unfold MAX_INPUT_LEN MAX_ALLOC_SIZE
    step as ⟨m, hm⟩
    rw [hm]; rfl
  unfold lexer.Lexer.next_token
  rw [hsl, hmax]
  simp only [bind_ok]
  split
  · next h => exact absurd h (by simp only [text] at hlen; scalar_tac)
  step with skip_whitespace_and_comments_spec self (by omega) hp as ⟨r, self1, h⟩
  cases r with
  | Err e =>
    rw [branch_Err, bind_ok]
    simp only [from_residual_Err, bind_ok, WP.spec_ok]
    obtain ⟨h1, h2⟩ := h
    subst h1
    exact ⟨Lexes.err h2, rfl⟩
  | Ok u =>
    obtain ⟨h1, h2, h3, h4, h5, h6⟩ := h
    have ht : text self1 = text self := by simp only [text, h1]
    rw [branch_Ok, bind_ok]
    dsimp only
    rw [← ht] at h5
    have hi1 : Input (text self1) := by rw [ht]; exact hi
    have hp1 : self1.pos.val ≤ (text self1).length := by rw [ht]; exact h4
    have hr1 : Room (text self1) self1.pos.val sink := by
      rw [ht]; exact ⟨by have := hr.buf; omega, by have := hr.notices; omega⟩
    suffices key : ∀ {m : Result (core.result.Result token.Token diag.PgError × lexer.Lexer ×
        token.Sink × (token.Sink → token.Sink))},
        m ⦃ (r, self', sink', back) =>
          Lexes self1 self1.pos.val sink r self' sink' ∧ back = id ⦄ →
        m ⦃ (r, self', sink', back) =>
          Lexes self self.pos.val sink r self' sink' ∧ back = id ⦄ by
      refine key ?_
      clear key h6 h3 h2 h1 hr hp hlen hsl hmax ht hi
      generalize self1 = self at *
      have hlen := hi1.len
      unfold text at hp1 hlen
      simp only [as_bytes_eq, bind_ok, get_eq]
      by_cases hlt : (strBytes self.src).val.length ≤ self.pos.val
      · rw [List.getElem?_eq_none hlt]
        dsimp only
        rw [token_eq, bind_ok]
        have h := answers_eof (c := ctx self) hlt
        exact (WP.spec_ok _).2 ⟨Lexes.tok h (by omega) (by omega) (by omega) trivial, rfl⟩
      rw [getElem?_eq_byteAt (by omega)]
      dsimp only
      step as ⟨i2, hi2⟩
      rw [Lexer.byte_eq, bind_ok, hi2]
      generalize hb : byteAt (strBytes self.src).val self.pos.val = b
      have hb : byteAt (text self) self.pos.val = b := hb
      have h0 : b ≠ 0#u8 := by
        rw [← hb]; exact fun h => absurd (hi1.noNul.byteAt_eq_zero.1 h) hlt
      have letter := fun (b : U8) (hb : byteAt (text self) self.pos.val = b) (h0 : b ≠ 0#u8) h1
          (h2 : b ∈ [98#u8, 66#u8, 120#u8, 88#u8, 101#u8, 69#u8, 110#u8, 78#u8] →
            byteAt (text self) (self.pos.val + 1) ≠ 39#u8)
          (h3 : b ∈ [117#u8, 85#u8] → byteAt (text self) (self.pos.val + 1) ≠ 38#u8) =>
        tail_spec self sink b hi1 hr1 hb h0 h5 h1 fun h =>
          ⟨by rw [hb]; exact h, by rw [hb]; exact h2, by rw [hb]; exact h3⟩
      split
      · -- `'`
        unfold config.LexConfig.standard_strings
        cases hc : self.cfg.standard_conforming_strings <;>
          simp only [Bool.false_eq_true, reduceIte, bind_ok]
        · exact lex_quoted_spec self _ _ _ sink hi1 hr1 (by rw [hi2]; exact .plain hb hc)
        · exact lex_quoted_spec self _ _ _ sink hi1 hr1 (by rw [hi2]; exact .standard hb hc)
      · -- `"`
        exact lex_quoted_identifier_spec self _ _ false sink hi1 hr1 ⟨hb, hi2⟩
      · -- `$`
        exact Lexes.same_sink (lex_dollar_spec self _ sink hi1 hb)
      · -- `b`
        split
        · next h =>
          step as ⟨i3, hi3⟩
          exact lex_quoted_spec self _ _ _ sink hi1 hr1
            (by rw [hi3]; exact .bit (by rw [hb]; decide) h)
        · next h => exact letter _ hb (by decide) (by decide) (fun _ => h) (not_in (by decide))
      · -- `B`
        split
        · next h =>
          step as ⟨i3, hi3⟩
          exact lex_quoted_spec self _ _ _ sink hi1 hr1
            (by rw [hi3]; exact .bit (by rw [hb]; decide) h)
        · next h => exact letter _ hb (by decide) (by decide) (fun _ => h) (not_in (by decide))
      · -- `x`
        split
        · next h =>
          step as ⟨i3, hi3⟩
          exact lex_quoted_spec self _ _ _ sink hi1 hr1
            (by rw [hi3]; exact .hex (by rw [hb]; decide) h)
        · next h => exact letter _ hb (by decide) (by decide) (fun _ => h) (not_in (by decide))
      · -- `X`
        split
        · next h =>
          step as ⟨i3, hi3⟩
          exact lex_quoted_spec self _ _ _ sink hi1 hr1
            (by rw [hi3]; exact .hex (by rw [hb]; decide) h)
        · next h => exact letter _ hb (by decide) (by decide) (fun _ => h) (not_in (by decide))
      · -- `e`
        split
        · next h =>
          step as ⟨i3, hi3⟩
          exact lex_quoted_spec self _ _ _ sink hi1 hr1
            (by rw [hi3]; exact .extended (by rw [hb]; decide) h)
        · next h => exact letter _ hb (by decide) (by decide) (fun _ => h) (not_in (by decide))
      · -- `E`
        split
        · next h =>
          step as ⟨i3, hi3⟩
          exact lex_quoted_spec self _ _ _ sink hi1 hr1
            (by rw [hi3]; exact .extended (by rw [hb]; decide) h)
        · next h => exact letter _ hb (by decide) (by decide) (fun _ => h) (not_in (by decide))
      · -- `n`
        split
        · next h =>
          obtain ⟨⟨t, self'⟩, h1, h2⟩ := ok_of_spec (lex_xnstart_spec self _ sink _ hi1 hb (by decide) h)
          rw [h1, bind_ok]
          exact (WP.spec_ok _).2 ⟨h2, rfl⟩
        · next h => exact letter _ hb (by decide) (by decide) (fun _ => h) (not_in (by decide))
      · -- `N`
        split
        · next h =>
          obtain ⟨⟨t, self'⟩, h1, h2⟩ := ok_of_spec (lex_xnstart_spec self _ sink _ hi1 hb (by decide) h)
          rw [h1, bind_ok]
          exact (WP.spec_ok _).2 ⟨h2, rfl⟩
        · next h => exact letter _ hb (by decide) (by decide) (fun _ => h) (not_in (by decide))
      · -- `u`
        split
        · next h =>
          step as ⟨i3, hi3⟩
          rw [Lexer.byte_eq, bind_ok, hi3]
          have hu : byteAt (text self) self.pos.val ∈ [117#u8, 85#u8] := by rw [hb]; decide
          split
          · next h2 => exact lex_unicode_string_spec self _ sink hi1 hr1 hu h h2
          · next h2 =>
            step as ⟨i5, hi5⟩
            exact lex_quoted_identifier_spec self _ _ true sink hi1 hr1 ⟨hu, h, h2, hi5⟩
          · next h2 h3 =>
            exact lex_xufailed_spec self _ sink hi1 hr1 hu h (fun h => h2 h) (fun h => h3 h)
        · next h => exact letter _ hb (by decide) (by decide) (not_in (by decide)) (fun _ => h)
      · -- `U`
        split
        · next h =>
          step as ⟨i3, hi3⟩
          rw [Lexer.byte_eq, bind_ok, hi3]
          have hu : byteAt (text self) self.pos.val ∈ [117#u8, 85#u8] := by rw [hb]; decide
          split
          · next h2 => exact lex_unicode_string_spec self _ sink hi1 hr1 hu h h2
          · next h2 =>
            step as ⟨i5, hi5⟩
            exact lex_quoted_identifier_spec self _ _ true sink hi1 hr1 ⟨hu, h, h2, hi5⟩
          · next h2 h3 =>
            exact lex_xufailed_spec self _ sink hi1 hr1 hu h (fun h => h2 h) (fun h => h3 h)
        · next h => exact letter _ hb (by decide) (by decide) (not_in (by decide)) (fun _ => h)
      · -- `.`
        have dot : byteAt (text self) (self.pos.val + 1) ≠ 46#u8 →
            decdigit.has (byteAt (text self) (self.pos.val + 1)) = false →
            Answers (ctx self) self.pos.val
              ⟨.Ok ⟨46#u16, .none, self.pos.val, self.pos.val + 1⟩, []⟩ := fun h1 h2 =>
          answers_simple (n := 1) (p := .self) (choice_dot hb h1 h2) (by decide) rfl fun st => by
            rw [show (ctx self).src = text self from rfl, take_one (by unfold text; omega), hb]; rfl
        have dots : byteAt (text self) (self.pos.val + 1) = 46#u8 →
            Answers (ctx self) self.pos.val
              ⟨.Ok ⟨pg_grammar_tables.pg18.tok.DOT_DOT, .none, self.pos.val, self.pos.val + 2⟩, []⟩ :=
          fun h1 => answers_simple (n := 2) (p := .dot_dot) (choice_pair (k := 14)
            (by decide +kernel) hb h1 (by decide) (by decide)) (by decide) rfl
              fun st => by rw [pair_codes.2.1]; rfl
        have h2le : byteAt (text self) (self.pos.val + 1) = 46#u8 →
            self.pos.val + 2 ≤ (text self).length := fun h => by
          have := lt_of_byteAt_ne (l := text self) (i := self.pos.val + 1) (by rw [h]; decide)
          omega
        have h1le : self.pos.val + 1 ≤ (text self).length := by unfold text; omega
        have single : byteAt (text self) (self.pos.val + 1) ≠ 46#u8 →
            decdigit.has (byteAt (text self) (self.pos.val + 1)) = false → _ :=
          fun h1 h2 => simple_spec self self.pos 1#usize sink 46#u16 hi1 h1le (dot h1 h2)
        split
        · next h1 =>
          split
          · next h2 =>
            exact Lexes.same_sink (lex_number_spec self _ sink hi1
              (.inr ⟨hb, (digit_iff _).2 ⟨h1, h2⟩⟩))
          · next h2 =>
            have hd : decdigit.has (byteAt (text self) (self.pos.val + 1)) = false := by
              rw [← Bool.not_eq_true, digit_iff]; exact fun h => h2 h.2
            split
            · next h3 => exact simple_spec self _ 2#usize sink _ hi1 (h2le h3) (dots h3)
            · next h3 =>
              simp only [char_code, lift_eq, bind_ok]
              exact single (fun h => h3 h) hd
        · next h1 =>
          have hd : decdigit.has (byteAt (text self) (self.pos.val + 1)) = false := by
            rw [← Bool.not_eq_true, digit_iff]; exact fun h => h1 h.1
          split
          · next h3 => exact simple_spec self _ 2#usize sink _ hi1 (h2le h3) (dots h3)
          · next h3 =>
            simp only [char_code, lift_eq, bind_ok]
            exact single (fun h => h3 h) hd
      · -- `:`
        have h2le : ∀ {b}, byteAt (text self) (self.pos.val + 1) = b → b ≠ 0#u8 →
            self.pos.val + 2 ≤ (text self).length := fun h h' => by
          have := lt_of_byteAt_ne (l := text self) (i := self.pos.val + 1) (by rw [h]; exact h')
          omega
        have h1le : self.pos.val + 1 ≤ (text self).length := by unfold text; omega
        split
        · next h1 =>
          refine simple_spec self _ 2#usize sink _ hi1 (h2le h1 (by decide)) ?_
          exact answers_simple (n := 2) (p := .typecast) (choice_pair (k := 13)
            (by decide +kernel) hb h1 (by decide) (by decide)) (by decide) rfl
              fun st => by rw [pair_codes.1]; rfl
        · next h1 =>
          refine simple_spec self _ 2#usize sink _ hi1 (h2le h1 (by decide)) ?_
          exact answers_simple (n := 2) (p := .colon_equals) (choice_pair (k := 15)
            (by decide +kernel) hb h1 (by decide) (by decide)) (by decide) rfl
              fun st => by rw [pair_codes.2.2]; rfl
        · next h1 h2 =>
          simp only [char_code, lift_eq, bind_ok]
          refine simple_spec self _ 1#usize sink _ hi1 h1le ?_
          exact answers_simple (n := 1) (p := .self)
            (choice_colon hb (fun h => h1 h) (fun h => h2 h)) (by decide) rfl fun st => by
              rw [show (ctx self).src = text self from rfl, take_one (by unfold text; omega), hb]
              rfl
      · -- the rest
        next n1 n2 n3 n4 n5 n6 n7 n8 n9 n10 n11 n12 n13 n14 n15 =>
        have rest : decdigit.has b = false → _ := fun hd =>
          letter b hb h0 (by
            have n1 : b ≠ 39#u8 := n1
            have n2 : b ≠ 34#u8 := n2
            have n3 : b ≠ 36#u8 := n3
            have n14 : b ≠ 46#u8 := n14
            have n15 : b ≠ 58#u8 := n15
            simp [hd, n1, n2, n3, n14, n15])
            (not_in (by
              simp only [List.mem_cons, List.not_mem_nil, or_false, not_or]
              exact ⟨n4, n5, n6, n7, n8, n9, n10, n11⟩))
            (not_in (by
              simp only [List.mem_cons, List.not_mem_nil, or_false, not_or]
              exact ⟨n12, n13⟩))
        split
        · next h1 =>
          split
          · next h2 =>
            exact Lexes.same_sink (lex_number_spec self _ sink hi1
              (.inl (by rw [hb]; exact (digit_iff _).2 ⟨h1, h2⟩)))
          · next h2 =>
            exact rest (by rw [← Bool.not_eq_true, digit_iff]; exact fun h => h2 h.2)
        · next h1 =>
          exact rest (by rw [← Bool.not_eq_true, digit_iff]; exact fun h => h1 h.1)
    intro m hm
    exact WP.spec_mono hm fun ⟨r, self', sink', back⟩ ⟨h7, h8⟩ => ⟨h7.skip h1 h2 h3 h6, h8⟩

end ScanL
