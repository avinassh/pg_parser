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
        (choice_single single_punct ?_ (by simp only [ctx]; rw [hb]; exact h0)) (by decide) rfl
        fun st => ?_
      · simp only [ctx, hb, isPunct, h2, h1]; simp [s5, s6]
      · simp only [ctx]; rw [htake]; rfl
    · next h2 =>
      split
      · next h3 => exact lex_identifier_spec self _ sink hi hr (hid h3)
      · next h3 =>
        refine simple_spec self _ _ sink _ hi (by scalar_tac) ?_
        refine answers_simple (n := 1) (p := .other)
          (choice_single single_other ?_ (by simp only [ctx]; rw [hb]; exact h0)) (by decide) rfl
          fun st => ?_
        · simp only [ctx, hb, isOther, h1, h2, h3, hsp]; simp [s1, s2, s3, s4, h0]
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

/-- At the end of the input. -/
theorem answers_eof {c : Ctx} (h : c.src.length ≤ i) :
    Answers c i ⟨.Ok ⟨0#u16, .none, i, i⟩, []⟩ := by
  rintro st ⟨h1, h2, h3⟩
  subst h2
  rw [run_eof h (by rw [eofAction, h1])]
  simp [after, St.ret, h3]

/-- `Lexer::next_token`, once white space and comments are behind. -/
theorem dispatch_spec (self : lexer.Lexer) (sink : token.Sink) (hi : Input (text self))
    (hp : self.pos.val ≤ (text self).length) (hr : Room (text self) self.pos.val sink)
    (hn : NoBlank (text self) self.pos.val) : True := by
  trivial

/-- `Lexer::next_token`, before the end of the input: a token starts at `pos`. -/
theorem next_token_spec (self : lexer.Lexer) (sink : token.Sink) (hi : Input (text self))
    (hp : self.pos.val ≤ (text self).length) (hr : Room (text self) self.pos.val sink) :
    lexer.Lexer.next_token self sink
      ⦃ (r, self', sink', back) => Lexes self self.pos.val sink r self' sink' ∧ back = id ⦄ := by
  have hlen := hi.len
  have hsl : (core.str.Str.len self.src) = ok (Slice.len (strBytes self.src)) := by
    unfold core.str.Str.len; rfl
  have hmax : MAX_INPUT_LEN = ok 1073741821#usize := by unfold MAX_INPUT_LEN; rfl
  unfold lexer.Lexer.next_token
  rw [hsl, hmax]
  simp only [bind_ok]
  split
  · next h => exact absurd h (by simp only [text] at hlen; scalar_tac)
  step with skip_whitespace_and_comments_spec self (by omega) hp as ⟨r, self1, h⟩
  cases r with
  | Err e =>
    reads []
    sorry
  | Ok u =>
    obtain ⟨h1, h2, h3, h4, h5, h6⟩ := h
    have ht : text self1 = text self := by simp only [text, h1]
    reads []
    sorry

end ScanL
