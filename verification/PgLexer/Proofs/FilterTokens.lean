/-
What `base_yylex` relies on about the tokens of `core_yylex`: a UIDENT, USCONST or
SCONST has a string value without a NUL, and five keywords have the lengths that
the C writes down. These are facts about scan.l's machine (`Good`), shown by
following what `literalbuf` holds through every action (`Inv`).
-/
import PgLexer.Proofs.Machine
import PgLexer.Proofs.Keywords
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL.Filter

/-- What `base_yylex` relies on about a token that `core_yylex` lexes from `p` on. -/
structure Good (p : Nat) (t : Tok) : Prop where
  sconst : t.code = SCONST → ∃ s, t.val = .str s ∧ NoNul s
  /-- The value is what is between the quotes, or less: `U&`, two quotes and the
  value fit in the token's text. -/
  unicode : t.code = UIDENT ∨ t.code = USCONST →
    ∃ s, t.val = .str s ∧ NoNul s ∧ p ≤ t.yylloc ∧ t.yylloc + 4 + s.length ≤ t.pos ∧
      s.length ≤ maxLiteral
  /-- The lengths of L140-L157. -/
  keyword : (t.code = FORMAT → t.pos = t.yylloc + 6) ∧ (t.code = NOT → t.pos = t.yylloc + 3) ∧
    (t.code = NULLS_P → t.pos = t.yylloc + 5) ∧ (t.code = WITH → t.pos = t.yylloc + 4) ∧
    (t.code = WITHOUT → t.pos = t.yylloc + 7)

/-- The codes that `Good` says something about. -/
def special : List U16 := [UIDENT, SCONST, USCONST, FORMAT, NOT, NULLS_P, WITH, WITHOUT]

theorem Good.of_code {p : Nat} {t : Tok} (h : t.code ∉ special) : Good p t := by
  simp only [special, List.mem_cons, List.not_mem_nil, or_false, not_or] at h
  obtain ⟨h1, h2, h3, h4, h5, h6, h7, h8⟩ := h
  exact ⟨fun h => absurd h h2, fun h => absurd h (by simp [h1, h3]),
    fun h => absurd h h4, fun h => absurd h h5, fun h => absurd h h6, fun h => absurd h h7,
    fun h => absurd h h8⟩

theorem Good.of_sconst {p i e : Nat} {s : List U8} (h : NoNul s) :
    Good p ⟨261#u16, .str s, i, e⟩ := by
  refine ⟨fun _ => ⟨s, rfl, h⟩, fun h => absurd h (show ¬ (261#u16 = UIDENT ∨ 261#u16 = USCONST) by
    decide), fun h => ?_, fun h => ?_, fun h => ?_, fun h => ?_, fun h => ?_⟩
  · exact absurd h (show 261#u16 ≠ FORMAT by decide)
  · exact absurd h (show 261#u16 ≠ NOT by decide)
  · exact absurd h (show 261#u16 ≠ NULLS_P by decide)
  · exact absurd h (show 261#u16 ≠ WITH by decide)
  · exact absurd h (show 261#u16 ≠ WITHOUT by decide)

theorem Good.of_unicode {p i e : Nat} {code : U16} {s : List U8}
    (hc : code = UIDENT ∨ code = USCONST) (h1 : NoNul s) (h2 : p ≤ i) (h3 : i + 4 + s.length ≤ e)
    (h4 : s.length ≤ maxLiteral) : Good p ⟨code, .str s, i, e⟩ := by
  have key : ∀ x ∈ [SCONST, FORMAT, NOT, NULLS_P, WITH, WITHOUT], code ≠ x := by
    rcases hc with rfl | rfl <;> decide
  refine ⟨fun h => ?_, fun _ => ⟨s, rfl, h1, h2, h3, h4⟩,
    fun h => ?_, fun h => ?_, fun h => ?_, fun h => ?_, fun h => ?_⟩ <;>
    exact absurd h (key _ (by simp))

/-! ### Lengths of matches, and NULs -/

/-- No match of the pattern is shorter. -/
def minLen : Re → Nat
  | .empty | .eps | .star _ => 0
  | .cls _ _ => 1
  | .seq a b => minLen a + minLen b
  | .alt a b => min (minLen a) (minLen b)

theorem minLen_le {r : Re} {w : List U8} (h : r.Matches w) : minLen r ≤ w.length := by
  induction h with
  | eps | starNil | starCons => simp [minLen]
  | cls => simp [minLen]
  | seq _ _ iha ihb => simp only [minLen, List.length_append]; omega
  | altL _ ih => simp only [minLen]; omega
  | altR _ ih => simp only [minLen]; omega

theorem noNul_append {a b : List U8} (ha : NoNul a) (hb : NoNul b) : NoNul (a ++ b) := by
  intro x hx
  rcases List.mem_append.mp hx with h | h
  · exact ha x h
  · exact hb x h

theorem noNul_nil : NoNul [] := by intro x hx; cases hx

theorem noNul_single {b : U8} (h : b ≠ 0#u8) : NoNul [b] := by
  intro x hx; rw [List.mem_singleton] at hx; rwa [hx]

theorem byte_ne_zero {n : Nat} (h0 : n % 256 ≠ 0) : (⟨BitVec.ofNat 8 n⟩ : U8) ≠ 0#u8 := by
  intro h
  have := congrArg UScalar.val h
  simp [UScalar.val] at this
  omega

/-- The UTF-8 of a code point has no NUL. -/
theorem noNul_utf8 {c : Nat} (h0 : 0 < c) (h1 : c ≤ 0x10FFFF) : NoNul (unicode_to_utf8 c) := by
  unfold unicode_to_utf8
  dsimp only
  split_ifs
  all_goals
    intro x hx
    simp only [List.mem_cons, List.not_mem_nil, or_false] at hx
  · subst hx; exact byte_ne_zero (by omega)
  · rcases hx with rfl | rfl <;> exact byte_ne_zero (by omega)
  · rcases hx with rfl | rfl | rfl <;> exact byte_ne_zero (by omega)
  · rcases hx with rfl | rfl | rfl | rfl <;> exact byte_ne_zero (by omega)

theorem val_ne_zero {b : U8} (h : 0 < b.val) : b ≠ 0#u8 := by
  rintro rfl; simp at h

theorem noNul_islegal {s : List U8} (h : utf8_islegal s = true)
    (h0 : ∀ a l, s = a :: l → a.val ≠ 0) : NoNul s := by
  match s, h, h0 with
  | [], h, _ => cases h
  | [a], _, h0 => exact noNul_single (val_ne_zero (by have := h0 a [] rfl; omega))
  | [a, b], h, _ =>
    simp only [utf8_islegal, decide_eq_true_eq] at h
    intro x hx
    simp only [List.mem_cons, List.not_mem_nil, or_false] at hx
    rcases hx with rfl | rfl <;> exact val_ne_zero (by omega)
  | [a, b, c], h, _ =>
    simp only [utf8_islegal, decide_eq_true_eq] at h
    obtain ⟨h1, -, h2, -, h3, -⟩ := h
    intro x hx
    simp only [List.mem_cons, List.not_mem_nil, or_false] at hx
    rcases hx with rfl | rfl | rfl
    · exact val_ne_zero (by omega)
    · exact val_ne_zero (by split at h2 <;> omega)
    · exact val_ne_zero (by omega)
  | [a, b, c, d], h, _ =>
    simp only [utf8_islegal, decide_eq_true_eq] at h
    obtain ⟨h1, -, h2, -, h3, -, h4, -⟩ := h
    intro x hx
    simp only [List.mem_cons, List.not_mem_nil, or_false] at hx
    rcases hx with rfl | rfl | rfl | rfl
    · exact val_ne_zero (by omega)
    · exact val_ne_zero (by split at h2 <;> omega)
    · exact val_ne_zero (by omega)
    · exact val_ne_zero (by omega)
  | _ :: _ :: _ :: _ :: _ :: _, h, _ => cases h

/-- What `pg_verifymbstr` accepts has no NUL. -/
theorem noNul_verifystr {s : List U8} (h : utf8_verifystr s = s.length) : NoNul s := by
  induction hn : s.length using Nat.strongRecOn generalizing s with
  | _ n ih =>
    subst hn
    rw [utf8_verifystr] at h
    split at h
    · exact List.length_eq_zero_iff.mp h.symm ▸ noNul_nil
    · next l hl =>
      match s with
      | [] => exact noNul_nil
      | lead :: rest =>
        have hpos := utf_mblen_pos lead
        simp only [utf8_verifychar] at hl
        split_ifs at hl with h0 h1
        rw [Option.some.injEq] at hl
        subst hl
        obtain ⟨h1, h2⟩ := h1
        rw [← List.take_append_drop (utf_mblen lead) (lead :: rest)]
        refine noNul_append (noNul_islegal h2 ?_) (ih _ ?_ ?_ rfl)
        · intro a l ha
          rw [List.take_cons hpos] at ha
          obtain ⟨rfl, -⟩ := List.cons.inj ha
          exact h0
        · simp only [List.length_drop]; omega
        · simp only [List.length_drop] at h ⊢; omega

/-! ### What `literalbuf` holds -/

/-- In `xe` a NUL can get into the literal, and is caught at its end. -/
def Clean (st : St) : Prop := st.saw_non_ascii = true ∨ NoNul st.literal

/-- The literal of a `U&` token, `n` bytes of whose text are not in it. -/
structure Uni (p n : Nat) (st : St) : Prop where
  noNul : NoNul st.literal
  start : p ≤ st.yylloc
  len : st.yylloc + n + st.literal.length ≤ st.pos
  max : st.literal.length ≤ maxLiteral

/-- What holds between two actions of a call that starts at `p`. -/
def Inv (p : Nat) (st : St) : Prop :=
  p ≤ st.pos ∧
  match st.start with
  | .initial | .xc | .xb | .xh | .xd => True
  | .xq | .xdolq => NoNul st.literal
  | .xe | .xeu => Clean st
  | .xus | .xui => Uni p 3 st
  | .xqs =>
    match st.state_before_str_stop with
    | .xb | .xh => True
    | .xq => NoNul st.literal
    | .xe => Clean st
    | .xus => Uni p 4 st
    | _ => False

/-- What an action has to show. -/
def Sat (p : Nat) : Step → Prop
  | .go st => Inv p st
  | .stop o => ∀ t, o.result = .Ok t → Good p t

theorem sat_raise {p : Nat} {st : St} {e : diag.PgError} : Sat p (st.raise e) := by
  intro t ht; cases ht

theorem sat_yyerror {p : Nat} {c : Ctx} {st : St} {l : Nat} {m : Str} : Sat p (yyerror c st l m) :=
  sat_raise

theorem sat_ereport {p : Nat} {st : St} {l : Nat} {s : diag.SqlState} {m : Str}
    {d h : Option Str} : Sat p (ereport st l s m d h) := sat_raise

theorem sat_ret {p : Nat} {st : St} {code : U16} {val : Val}
    (h : Good p ⟨code, val, st.yylloc, st.pos⟩) : Sat p (st.ret code val) := by
  intro t ht; cases ht; exact h

theorem sat_ret_code {p : Nat} {st : St} {code : U16} {val : Val} (h : code ∉ special) :
    Sat p (st.ret code val) := sat_ret (.of_code h)

theorem sat_addlit {p : Nat} {st : St} {text : List U8} {k : St → Step}
    (h : st.literal.length + text.length ≤ maxLiteral →
      Sat p (k { st with literal := st.literal ++ text })) : Sat p (addlit st text k) := by
  unfold addlit
  split
  · exact h ‹_›
  · exact sat_raise

theorem char_not_special (b : U8) : (⟨BitVec.ofNat 16 b.val⟩ : U16) ∉ special := by
  revert b; apply forall_u8; decide +kernel

theorem sat_char {p : Nat} {st : St} {yytext : List U8} : Sat p (st.returnChar yytext) :=
  sat_ret_code (char_not_special _)

theorem sat_ident {p : Nat} {st : St} {ident : List U8} :
    Sat p (truncate_identifier_and_return st ident) := by
  unfold truncate_identifier_and_return
  split
  · exact sat_ret_code (by decide)
  · dsimp only
    split
    · exact sat_ret_code (by decide)
    · exact sat_raise

theorem sat_integer {p : Nat} {st : St} {text : List U8} :
    Sat p (process_integer_literal st text) := by
  unfold process_integer_literal
  split <;> exact sat_ret_code (by decide)

theorem escapeWarning_same (c : Ctx) (st : St) (l : Nat) (m h : Str) :
    ∃ w n, escapeWarning c st l m h = { st with warn_on_first_escape := w, notices := n } := by
  unfold escapeWarning
  split
  · exact ⟨_, _, rfl⟩
  · exact ⟨_, _, rfl⟩

theorem check_escape_warning_same (c : Ctx) (st : St) :
    ∃ w n, check_escape_warning c st = { st with warn_on_first_escape := w, notices := n } :=
  escapeWarning_same ..

theorem check_string_escape_warning_same (c : Ctx) (st : St) (b : U8) :
    ∃ w n, check_string_escape_warning c st b =
      { st with warn_on_first_escape := w, notices := n } := by
  unfold check_string_escape_warning
  split
  · exact escapeWarning_same ..
  · split
    · exact escapeWarning_same ..
    · exact check_escape_warning_same ..

/-- A keyword's token. `n` is its length in the input. -/
theorem good_keyword {p i n : Nat} {w : List U8} {num : U16}
    {kw : keywords.Keyword} {val : Val} (h : Keywords.lookup w = some (num, kw))
    (hn : n = w.length ∨ w = (toStr "nchar").val) : Good p ⟨kw.token, val, i, i + n⟩ := by
  have h1 := keyword_no_string h
  have hlen : ∀ {l : List U8} {m : Nat}, downcase w = l → downcase (toStr "nchar").val ≠ l →
      l.length = m → i + n = i + m := by
    intro l m h2 h3 h4
    rcases hn with rfl | rfl
    · rw [← h4, ← h2, downcase, List.length_map]
    · exact absurd h2 h3
  obtain ⟨k1, k2, k3, k4, k5⟩ := keyword_spelled h
  simp only [List.mem_cons, List.not_mem_nil, or_false, not_or] at h1
  refine ⟨fun h => absurd h h1.2.1, fun h => absurd h (by simp [h1.1, h1.2.2]),
    fun h => ?_, fun h => ?_, fun h => ?_, fun h => ?_, fun h => ?_⟩
  · exact hlen (k1 h) (by decide +kernel) (by decide +kernel)
  · exact hlen (k2 h) (by decide +kernel) (by decide +kernel)
  · exact hlen (k3 h) (by decide +kernel) (by decide +kernel)
  · exact hlen (k4 h) (by decide +kernel) (by decide +kernel)
  · exact hlen (k5 h) (by decide +kernel) (by decide +kernel)

/-! ### The actions -/

section Actions

variable {p n : Nat} {c : Ctx} {st : St} {start : Nat} {yytext : List U8} {pat : Pat} {a : Step}

/-- `operatorAction` returns an operator, or one of the tokens of two characters. -/
theorem sat_operator : Sat p (operatorAction c st start yytext) := by
  have hop : ∀ (st : St) (text : List U8) (m : Nat),
      Sat p (if namedatalen ≤ m then yyerror c st 988 (toStr "operator too long")
        else st.ret 265#u16 (.str text)) := by
    intro st text m
    split
    · exact sat_yyerror
    · exact sat_ret_code (by decide)
  unfold operatorAction
  dsimp only
  split
  · split
    · next a h =>
      split
      · refine sat_ret_code ?_
        obtain ⟨b, -, rfl⟩ : ∃ b, b ∈ yytext.take (operatorLen yytext) ∧ b.val = a := by
          have : a ∈ (yytext.take (operatorLen yytext)).map (·.val) := by rw [h]; simp
          simpa using List.mem_map.mp this
        exact char_not_special b
      · exact hop ..
    all_goals first | exact sat_ret_code (by decide) | exact hop ..
  · exact hop ..

theorem sat_initial (hp : p ≤ start) (hs : st.start = .initial)
    (hpos : st.pos = start + yytext.length) (hm : pat.re.Matches yytext)
    (h : initialAction c st start pat yytext = some a) : Sat p a := by
  have hlen := minLen_le hm
  cases pat <;> simp only [initialAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case whitespace => exact ⟨by omega, by rw [hs]; trivial⟩
  case xcstart => exact ⟨by simp only [St.yyless]; omega, trivial⟩
  case xbstart => exact sat_addlit fun _ => ⟨by simp only [St.set_yylloc]; omega, trivial⟩
  case xhstart => exact sat_addlit fun _ => ⟨by simp only [St.set_yylloc]; omega, trivial⟩
  case xnstart =>
    split
    · next h => exact sat_ret (good_keyword h (.inr rfl))
    · exact sat_ret_code (by decide)
  case xqstart =>
    refine ⟨by simp only [St.set_yylloc]; omega, ?_⟩
    cases c.cfg.standard_conforming_strings
    · exact .inr noNul_nil
    · exact noNul_nil
  case xestart => exact ⟨by simp only [St.set_yylloc]; omega, .inr noNul_nil⟩
  case xusstart =>
    split
    · exact sat_ereport
    · replace hlen : 3 ≤ yytext.length := hlen
      refine ⟨by simp only [St.set_yylloc]; omega, noNul_nil, hp, ?_, Nat.zero_le _⟩
      simp only [St.set_yylloc, List.length_nil]; omega
  case dolqdelim => exact ⟨by simp only [St.set_yylloc]; omega, noNul_nil⟩
  case dolqfailed => exact sat_char
  case xdstart => exact ⟨by simp only [St.set_yylloc]; omega, trivial⟩
  case xuistart =>
    replace hlen : 3 ≤ yytext.length := hlen
    refine ⟨by simp only [St.set_yylloc]; omega, noNul_nil, hp, ?_, Nat.zero_le _⟩
    simp only [St.set_yylloc, List.length_nil]; omega
  case xufailed => exact sat_ident
  case self => exact sat_char
  case operator => exact sat_operator
  case param =>
    split
    · exact sat_yyerror
    · exact sat_ret_code (by decide)
  case decinteger => exact sat_integer
  case hexinteger => exact sat_integer
  case octinteger => exact sat_integer
  case bininteger => exact sat_integer
  case numericfail => exact sat_integer
  case identifier =>
    split
    · next h =>
      refine sat_ret ?_
      simp only [St.set_yylloc, hpos]
      exact good_keyword h (.inl rfl)
    · exact sat_ident
  case other => exact sat_char
  all_goals first | exact sat_yyerror | exact sat_ret_code (by decide)

theorem sat_xc (hp : p ≤ start) (hs : st.start = .xc) (hpos : start ≤ st.pos)
    (h : xcAction st start pat = some a) : Sat p a := by
  cases pat <;> simp only [xcAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case xcstart => exact ⟨by simp only [St.yyless]; omega, by simp only [St.yyless, hs]⟩
  case xcstop =>
    split
    · exact ⟨by simp only; omega, trivial⟩
    · exact ⟨by simp only; omega, by simp only [hs]⟩
  all_goals exact ⟨by omega, by rw [hs]; trivial⟩

theorem sat_xb (hp : p ≤ st.pos) (hs : st.start = .xb) (h : xbAction st yytext pat = some a) :
    Sat p a := by
  cases pat <;> simp only [xbAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case xbinside => exact sat_addlit fun _ => ⟨hp, by simp only [hs]⟩
  case quote => exact ⟨hp, by simp only [hs]⟩

theorem sat_xh (hp : p ≤ st.pos) (hs : st.start = .xh) (h : xhAction st yytext pat = some a) :
    Sat p a := by
  cases pat <;> simp only [xhAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case xhinside => exact sat_addlit fun _ => ⟨hp, by simp only [hs]⟩
  case quote => exact ⟨hp, by simp only [hs]⟩

theorem sat_xd (hp : p ≤ st.pos) (hs : st.start = .xd) (h : xdAction c st yytext pat = some a) :
    Sat p a := by
  cases pat <;> simp only [xdAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case xdstop =>
    split
    · exact sat_yyerror
    · exact sat_ident
  case xddouble => exact sat_addlit fun _ => ⟨hp, by simp only [hs]⟩
  case xdinside => exact sat_addlit fun _ => ⟨hp, by simp only [hs]⟩

theorem sat_xq (hp : p ≤ st.pos) (hs : st.start = .xq) (hn : NoNul st.literal)
    (hy : NoNul yytext) (h : xqAction st yytext pat = some a) : Sat p a := by
  cases pat <;> simp only [xqAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case quote => exact ⟨hp, by simp only [hs]; exact hn⟩
  case xqdouble =>
    exact sat_addlit fun _ =>
      ⟨hp, by simp only [hs]; exact noNul_append hn (noNul_single (by decide))⟩
  case xqinside => exact sat_addlit fun _ => ⟨hp, by simp only [hs]; exact noNul_append hn hy⟩

/-- A `U&` token's text grows by at least as much as its literal. -/
theorem Uni.grow {m : Nat} {st' : St} {more : List U8} (h : Uni p m st) (hmore : NoNul more)
    (h1 : st'.literal = st.literal ++ more) (h2 : st'.yylloc = st.yylloc)
    (h3 : st.pos + more.length ≤ st'.pos) (h4 : st.literal.length + more.length ≤ maxLiteral) :
    Uni p m st' := by
  obtain ⟨u1, u2, u3, u4⟩ := h
  refine ⟨by rw [h1]; exact noNul_append u1 hmore, by rw [h2]; exact u2, ?_, ?_⟩ <;>
    rw [h1, List.length_append] <;> omega

theorem sat_xus {st0 : St} (hu : Uni p 3 st0) (hp : p ≤ st0.pos)
    (hst : st = { st0 with pos := st0.pos + yytext.length }) (hs : st0.start = .xus)
    (hy : NoNul yytext) (hm : pat.re.Matches yytext) (h : xqAction st yytext pat = some a) :
    Sat p a := by
  have hlen := minLen_le hm
  subst hst
  cases pat <;> simp only [xqAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case quote =>
    replace hlen : 1 ≤ yytext.length := hlen
    refine ⟨by simp only; omega, ?_⟩
    simp only [hs]
    exact ⟨hu.noNul, hu.start, by have := hu.len; simp only; omega, hu.max⟩
  case xqdouble =>
    replace hlen : 2 ≤ yytext.length := hlen
    refine sat_addlit fun hmax => ⟨by simp only; omega, ?_⟩
    simp only [hs]
    exact hu.grow (noNul_single (by decide)) rfl rfl (by simp only [List.length_singleton]; omega)
      hmax
  case xqinside =>
    refine sat_addlit fun hmax => ⟨by simp only; omega, ?_⟩
    simp only [hs]
    exact hu.grow hy rfl rfl (by simp only; omega) hmax

theorem sat_xui {st0 : St} (hu : Uni p 3 st0) (hp : p ≤ st0.pos)
    (hst : st = { st0 with pos := st0.pos + yytext.length }) (hs : st0.start = .xui)
    (hy : NoNul yytext) (hm : pat.re.Matches yytext) (h : xuiAction c st yytext pat = some a) :
    Sat p a := by
  have hlen := minLen_le hm
  subst hst
  cases pat <;> simp only [xuiAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case dquote =>
    replace hlen : 1 ≤ yytext.length := hlen
    split
    · exact sat_yyerror
    · refine sat_ret (.of_unicode (.inl rfl) hu.noNul hu.start ?_ hu.max)
      have := hu.len; simp only; omega
  case xddouble =>
    replace hlen : 2 ≤ yytext.length := hlen
    refine sat_addlit fun hmax => ⟨by simp only; omega, ?_⟩
    simp only [hs]
    exact hu.grow (noNul_single (by decide)) rfl rfl (by simp only [List.length_singleton]; omega)
      hmax
  case xdinside =>
    refine sat_addlit fun hmax => ⟨by simp only; omega, ?_⟩
    simp only [hs]
    exact hu.grow hy rfl rfl (by simp only; omega) hmax

theorem sat_xdolq (hp : p ≤ start) (hpos : st.pos = start + yytext.length) (hs : st.start = .xdolq)
    (hn : NoNul st.literal) (hy : NoNul yytext) (hm : pat.re.Matches yytext)
    (h : xdolqAction st start yytext pat = some a) : Sat p a := by
  have hlen := minLen_le hm
  cases pat <;> simp only [xdolqAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case dolqdelim =>
    split
    · exact sat_ret (.of_sconst hn)
    · refine sat_addlit fun _ => ⟨by simp only [St.yyless]; omega, ?_⟩
      simp only [St.yyless, hs]
      exact noNul_append hn fun x hx => hy x (List.mem_of_mem_take hx)
  case dot =>
    replace hlen : 1 ≤ yytext.length := hlen
    refine sat_addlit fun _ => ⟨by simp only; omega, ?_⟩
    simp only [hs]
    refine noNul_append hn (noNul_single ?_)
    rw [List.getD_eq_getElem _ _ (by omega)]
    exact hy _ (List.getElem_mem _)
  all_goals
    refine sat_addlit fun _ => ⟨by simp only; omega, ?_⟩
    simp only [hs]
    exact noNul_append hn hy

/-- The end of a string: `yyless(0)` and `BEGIN(INITIAL)`, then the last action of `xqs`. -/
theorem sat_end (h : match st.state_before_str_stop with
      | .xb | .xh => True
      | .xq => NoNul st.literal
      | .xe => Clean st
      | .xus => Uni p 4 st
      | _ => False) (ha : endOfString st = some a) : Sat p a := by
  have hclean : Clean st → Sat p (if st.saw_non_ascii = true then
      pg_verifymbstr st fun st => st.ret 261#u16 (.str st.literal)
      else st.ret 261#u16 (.str st.literal)) := by
    intro hc
    split
    · unfold pg_verifymbstr
      dsimp only
      split
      · next h => exact sat_ret (.of_sconst (noNul_verifystr h))
      · exact sat_raise
    · next hf => exact sat_ret (.of_sconst (hc.resolve_left hf))
  unfold endOfString at ha
  cases hb : st.state_before_str_stop <;> rw [hb] at h ha <;>
    simp only [Option.some.injEq, reduceCtorEq] at ha
  case xb => exact ha ▸ sat_ret_code (by decide)
  case xh => exact ha ▸ sat_ret_code (by decide)
  case xq => exact ha ▸ hclean (.inr h)
  case xe => exact ha ▸ hclean h
  case xus => exact ha ▸ sat_ret (.of_unicode (.inr rfl) h.noNul h.start h.len h.max)

theorem sat_xqs {st0 : St} (hi : Inv p st0) (hst : st = { st0 with pos := st0.pos + yytext.length })
    (hs : st0.start = .xqs) (h : xqsAction st st0.pos pat = some a) : Sat p a := by
  obtain ⟨hp, hi⟩ := hi
  simp only [hs] at hi
  subst hst
  cases pat <;> simp only [xqsAction, Option.some.injEq, reduceCtorEq] at h
  case quotecontinue =>
    subst h
    refine ⟨by simp only; omega, ?_⟩
    cases hb : st0.state_before_str_stop <;> rw [hb] at hi <;> dsimp only
    case xus => exact ⟨hi.noNul, hi.start, by have := hi.len; simp only; omega, hi.max⟩
    all_goals trivial
  all_goals
    refine sat_end ?_ h
    simp only [St.yyless]
    cases hb : st0.state_before_str_stop <;> rw [hb] at hi <;> dsimp only
    case xus => exact ⟨hi.noNul, hi.start, hi.len, hi.max⟩
    all_goals trivial

theorem Clean.grow {st' : St} {more : List U8} (h : Clean st)
    (hmore : st'.saw_non_ascii = true ∨ NoNul more) (h1 : st'.literal = st.literal ++ more)
    (h2 : st.saw_non_ascii = true → st'.saw_non_ascii = true) : Clean st' := by
  rcases h with h | h
  · exact .inl (h2 h)
  · rcases hmore with h3 | h3
    · exact .inl h3
    · exact .inr (by rw [h1]; exact noNul_append h h3)

theorem noNul_of_flag {b : U8} {f : Bool} : (f || nulOrHigh b) = true ∨ NoNul [b] := by
  by_cases h : b = 0#u8
  · subst h; exact .inl (by simp [nulOrHigh])
  · exact .inr (noNul_single h)

theorem sat_addunicode {ch : Nat} {k : St → Step}
    (h : NoNul (unicode_to_utf8 ch) →
      Sat p (k { st with literal := st.literal ++ unicode_to_utf8 ch })) :
    Sat p (addunicode c st ch k) := by
  unfold addunicode
  split
  · next hc => exact sat_addlit fun _ => h (noNul_utf8 hc.1 hc.2)
  · exact sat_yyerror

theorem sat_xe (hp : p ≤ st.pos) (hs : st.start = .xe) (hc : Clean st) (hy : NoNul yytext)
    (hm : pat.re.Matches yytext) (h : xeAction c st start yytext pat = some a) : Sat p a := by
  have hlen := minLen_le hm
  obtain ⟨w, ns, hw⟩ := check_escape_warning_same c st
  cases pat <;> simp only [xeAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case quote => exact ⟨hp, by simp only [hs]; exact hc⟩
  case xqdouble =>
    refine sat_addlit fun _ => ⟨hp, ?_⟩
    simp only [hs]
    exact hc.grow (.inr (noNul_single (by decide))) rfl id
  case xeinside =>
    refine sat_addlit fun _ => ⟨hp, ?_⟩
    simp only [hs]
    exact hc.grow (.inr hy) rfl id
  case xeunicode =>
    rw [hw]
    split
    · exact ⟨hp, hc⟩
    · split
      · exact sat_yyerror
      · refine sat_addunicode fun hn => ⟨hp, ?_⟩
        simp only [St.set_yylloc, hs]
        exact hc.grow (.inr hn) rfl id
  case xeunicodefail => exact sat_ereport
  case xeescape =>
    split
    · exact sat_ereport
    · obtain ⟨w', ns', hw'⟩ := check_string_escape_warning_same c st (yytext.getD 1 0#u8)
      rw [hw']
      refine sat_addlit fun _ => ⟨hp, ?_⟩
      simp only [hs]
      exact hc.grow noNul_of_flag rfl fun h => by simp [h]
  case xeoctesc =>
    rw [hw]
    refine sat_addlit fun _ => ⟨hp, ?_⟩
    simp only [hs]
    exact hc.grow noNul_of_flag rfl fun h => by simp [h]
  case xehexesc =>
    rw [hw]
    refine sat_addlit fun _ => ⟨hp, ?_⟩
    simp only [hs]
    exact hc.grow noNul_of_flag rfl fun h => by simp [h]
  case dot =>
    replace hlen : 1 ≤ yytext.length := hlen
    refine sat_addlit fun _ => ⟨hp, ?_⟩
    simp only [hs]
    refine hc.grow (.inr (noNul_single ?_)) rfl id
    rw [List.getD_eq_getElem _ _ (by omega)]
    exact hy _ (List.getElem_mem _)

theorem sat_xeu (hp : p ≤ st.pos) (hc : Clean st)
    (h : xeuAction c st start yytext pat = some a) : Sat p a := by
  cases pat <;> simp only [xeuAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case xeunicode =>
    split
    · exact sat_yyerror
    · refine sat_addunicode fun hn => ⟨hp, ?_⟩
      simp only [St.set_yylloc]
      exact hc.grow (.inr hn) rfl id
  case xeunicodefail => exact sat_ereport
  all_goals exact sat_yyerror

end Actions

/-! ### Every call -/

theorem sat_eof {p : Nat} {c : Ctx} {st : St} {a : Step} (hi : Inv p st)
    (h : eofAction c st = some a) : Sat p a := by
  obtain ⟨hp, hi⟩ := hi
  unfold eofAction at h
  cases hs : st.start <;> rw [hs] at h hi <;> simp only [Option.some.injEq] at h
  case initial => exact h ▸ sat_ret_code (by decide)
  case xqs => exact sat_end hi h
  all_goals exact h ▸ sat_yyerror

theorem sat_action {p : Nat} {c : Ctx} {st : St} {pat : Pat} {yytext : List U8}
    {a : Step} (hi : Inv p st) (hy : NoNul yytext) (hm : pat.re.Matches yytext)
    (h : action c st pat yytext = some a) : Sat p a := by
  have hi' := hi
  obtain ⟨hp, hi⟩ := hi
  unfold action at h
  dsimp only at h
  have hp' : p ≤ st.pos + yytext.length := by omega
  split at h <;> rename_i hs <;> simp only [hs] at hi
  · refine sat_initial hp ?_ ?_ hm h <;> first | exact hs | rfl
  · refine sat_xb ?_ ?_ h <;> first | exact hp' | exact hs
  · refine sat_xc hp ?_ ?_ h <;> first | exact hs | exact Nat.le_add_right ..
  · refine sat_xd ?_ ?_ h <;> first | exact hp' | exact hs
  · refine sat_xh ?_ ?_ h <;> first | exact hp' | exact hs
  · refine sat_xq ?_ ?_ ?_ hy h <;> first | exact hp' | exact hs | exact hi
  · exact sat_xus hi hp rfl hs hy hm h
  · exact sat_xqs hi' rfl hs h
  · refine sat_xe ?_ ?_ ?_ hy hm h <;> first | exact hp' | exact hs | exact hi
  · refine sat_xdolq hp ?_ ?_ ?_ hy hm h <;> first | rfl | exact hs | exact hi
  · exact sat_xui hi hp rfl hs hy hm h
  · refine sat_xeu ?_ ?_ h <;> first | exact hp' | exact hi

theorem sat_step {p : Nat} {c : Ctx} {st : St} {a : Step} (hn : NoNul c.src)
    (hi : Inv p st) (h : step c st = some a) : Sat p a := by
  unfold step at h
  split at h
  · exact sat_eof hi h
  · split at h
    · cases h
    · next k n hc =>
      obtain ⟨pat, hpat, ha⟩ := Option.bind_eq_some_iff.mp h
      obtain ⟨⟨r, hr, hl⟩, -⟩ := choose_eq_some.mp hc
      rw [List.getElem?_map, hpat, Option.map_some, Option.some.injEq] at hr
      subst hr
      exact sat_action hi
        (fun x hx => hn x (List.mem_of_mem_drop (List.mem_of_mem_take hx))) hl.2.1 ha

theorem run_good {p : Nat} {c : Ctx} (hn : NoNul c.src) :
    ∀ (st : St) (o : Outcome), run c st = some o → Inv p st →
      ∀ t, o.result = .Ok t → Good p t := by
  refine run.partial_correctness c (fun st o => Inv p st → ∀ t, o.result = .Ok t → Good p t) ?_
  intro run' ih st o h hi
  split at h
  · cases h
  · next o' hs =>
    rw [Option.some.injEq] at h
    exact h ▸ sat_step hn hi hs
  · next st' hs => exact ih st' o h (sat_step hn hi hs)

/-- What `base_yylex` relies on holds of every token of `core_yylex`. -/
theorem core_yylex_good {p : Nat} {c : Ctx} {o : Outcome} {t : Tok}
    (hn : NoNul c.src) (h : core_yylex c p = some o) (ht : o.result = .Ok t) : Good p t :=
  run_good hn _ o h ⟨le_refl _, trivial⟩ t ht

end ScanL.Filter
