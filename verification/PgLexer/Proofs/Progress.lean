/-
The scanner moves on: a call of `core_yylex` that returns a token other than the
end of the input has read at least one byte (`core_yylex_moves`), so a loop over it
ends.
-/
import PgLexer.Proofs.Comments
import PgLexer.Proofs.FilterTokens
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-- Between two actions of a call that starts at `p`: a string or a comment has
begun after `p`. -/
def Past (p : Nat) (st : St) : Prop := p ≤ st.pos ∧ (st.start ≠ .initial → p < st.pos)

/-- What an action has to show. -/
def Moves (p : Nat) : Step → Prop
  | .go st => Past p st
  | .stop o => ∀ t, o.result = .Ok t → t.code = 0#u16 ∨ p < t.pos

theorem Past.of_lt {p : Nat} {st : St} (h : p < st.pos) : Past p st := ⟨h.le, fun _ => h⟩

section Actions

variable {p : Nat} {c : Ctx} {st : St} {start : Nat} {yytext : List U8} {pat : Pat} {a : Step}

theorem moves_raise {e : diag.PgError} : Moves p (st.raise e) := by intro t ht; cases ht

theorem moves_yyerror {l : Nat} {m : Str} : Moves p (yyerror c st l m) := moves_raise

theorem moves_ereport {l : Nat} {s : diag.SqlState} {m : Str} {d h : Option Str} :
    Moves p (ereport st l s m d h) := moves_raise

theorem moves_ret {code : U16} {val : Val} (h : p < st.pos) : Moves p (st.ret code val) := by
  intro t ht; cases ht; exact .inr h

theorem moves_go (h : p < st.pos) : Moves p (.go st) := Past.of_lt h

theorem moves_addlit {text : List U8} {k : St → Step}
    (h : Moves p (k { st with literal := st.literal ++ text })) : Moves p (addlit st text k) := by
  unfold addlit
  split
  · exact h
  · exact moves_raise

theorem moves_ident {ident : List U8} (h : p < st.pos) :
    Moves p (truncate_identifier_and_return st ident) := by
  unfold truncate_identifier_and_return
  split
  · exact moves_ret h
  · dsimp only
    split
    · exact moves_ret h
    · exact moves_raise

theorem moves_integer {text : List U8} (h : p < st.pos) :
    Moves p (process_integer_literal st text) := by
  unfold process_integer_literal
  split <;> exact moves_ret h

theorem escapeWarning_pos {l : Nat} {m h : Str} : (escapeWarning c st l m h).pos = st.pos := by
  unfold escapeWarning; split <;> rfl

theorem check_escape_warning_pos : (check_escape_warning c st).pos = st.pos := escapeWarning_pos

theorem check_string_escape_warning_pos {b : U8} :
    (check_string_escape_warning c st b).pos = st.pos := by
  unfold check_string_escape_warning
  split
  · exact escapeWarning_pos
  · split
    · exact escapeWarning_pos
    · exact check_escape_warning_pos

/-! An operator is not empty: `--` and `/*` start a comment, not an operator. -/

theorem trimPlusMinus_pos (text : List U8) (n : Nat) (h : 1 < n) : 0 < trimPlusMinus text n := by
  induction n with
  | zero => omega
  | succ n ih =>
    unfold trimPlusMinus
    split
    · next h1 => exact ih h1.1
    · omega

theorem strstr2_zero {a b : Nat} {text : List U8} (h : strstr2 a b text = some 0) :
    ∃ x y rest, text = x :: y :: rest ∧ x.val = a ∧ y.val = b := by
  match text, h with
  | x :: y :: rest, h =>
    simp only [strstr2] at h
    split at h
    · next h1 => exact ⟨x, y, rest, rfl, h1⟩
    · simp at h
  | [], h => simp [strstr2] at h
  | [_], h => simp [strstr2] at h

theorem operatorLen_pos (h0 : 0 < yytext.length) (h1 : strstr2 47 42 yytext ≠ some 0)
    (h2 : strstr2 45 45 yytext ≠ some 0) : 0 < operatorLen yytext := by
  have key : ∀ (n : Nat) (q : Bool), 0 < n →
      0 < if 1 < n ∧ (yytext[n - 1]?.any isPlusMinus) ∧ q then trimPlusMinus yytext n else n := by
    intro n q h
    split
    · next h3 => exact trimPlusMinus_pos _ _ h3.1
    · exact h
  have pos : ∀ {a b n : Nat}, strstr2 a b yytext ≠ some 0 → strstr2 a b yytext = some n →
      0 < n := by
    intro a b n h h'
    exact Nat.pos_of_ne_zero fun h0 => h (by rw [h', h0])
  unfold operatorLen
  dsimp only
  split
  · next a b h3 h4 => exact key _ _ (Nat.lt_min.2 ⟨pos h1 h3, pos h2 h4⟩)
  · next a h3 _ => exact key _ _ (pos h1 h3)
  · next b _ h4 => exact key _ _ (pos h2 h4)
  · exact key _ _ h0

theorem moves_operator (hp : p ≤ start) (h : 0 < operatorLen yytext) :
    Moves p (operatorAction c st start yytext) := by
  have hlt : p < start + operatorLen yytext := by omega
  have hop : ∀ (st : St) (text : List U8) (m : Nat), p < st.pos →
      Moves p (if namedatalen ≤ m then yyerror c st 988 (toStr "operator too long")
        else st.ret 265#u16 (.str text)) := by
    intro st text m h
    split
    · exact moves_yyerror
    · exact moves_ret h
  unfold operatorAction
  dsimp only
  split
  · split
    · split
      · exact moves_ret hlt
      · exact hop _ _ _ hlt
    all_goals first | exact moves_ret hlt | exact hop _ _ _ hlt
  · exact hop _ _ _ hlt

theorem moves_initial (hp : p ≤ start) (hs : st.start = .initial)
    (hpos : st.pos = start + yytext.length) (hm : pat.re.Matches yytext)
    (hop : pat = .operator → 0 < operatorLen yytext)
    (h : initialAction c st start pat yytext = some a) : Moves p a := by
  have hlen := Filter.minLen_le hm
  have h1 : ∀ n, 0 < n → n ≤ Filter.minLen pat.re → p < st.pos := by intro n h2 h3; omega
  cases pat <;> simp only [initialAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
  case whitespace => exact ⟨by omega, fun h => absurd hs h⟩
  case operator => exact moves_operator hp (hop rfl)
  case xcstart => exact moves_go (by simp only [St.yyless]; omega)
  case xbstart | xhstart =>
    exact moves_addlit (moves_go (h1 2 (by omega) (by decide +kernel)))
  case xnstart =>
    split <;> exact moves_ret (by simp only [St.yyless]; omega)
  case xqstart | xestart | xdstart | xuistart | dolqdelim =>
    exact moves_go (h1 1 (by omega) (by decide +kernel))
  case xusstart =>
    split
    · exact moves_ereport
    · exact moves_go (h1 1 (by omega) (by decide +kernel))
  case dolqfailed => exact moves_ret (by simp only [St.yyless]; omega)
  case xufailed => exact moves_ident (by simp only [St.yyless]; omega)
  case typecast | dot_dot | colon_equals | equals_greater | less_equals | greater_equals
      | less_greater | not_equals | self | numeric | real | other =>
    exact moves_ret (h1 1 (by omega) (by decide +kernel))
  case param =>
    split
    · exact moves_yyerror
    · exact moves_ret (h1 1 (by omega) (by decide +kernel))
  case decinteger | hexinteger | octinteger | bininteger =>
    exact moves_integer (h1 1 (by omega) (by decide +kernel))
  case numericfail =>
    have : 3 ≤ Filter.minLen Pat.numericfail.re := by decide +kernel
    exact moves_integer (by simp only [St.yyless, St.set_yylloc]; omega)
  case identifier =>
    split
    · exact moves_ret (h1 1 (by omega) (by decide +kernel))
    · exact moves_ident (h1 1 (by omega) (by decide +kernel))
  all_goals exact moves_yyerror

theorem moves_quote (h : p < st.pos) : Moves p (quoteAction st) := moves_go h

theorem moves_end (h : p < st.pos) (ha : endOfString st = some a) : Moves p a := by
  unfold endOfString at ha
  split at ha <;> simp only [Option.some.injEq, reduceCtorEq] at ha <;> subst ha
  · exact moves_ret h
  · exact moves_ret h
  · split
    · unfold pg_verifymbstr
      dsimp only
      split
      · exact moves_ret h
      · exact moves_raise
    · exact moves_ret h
  · split
    · unfold pg_verifymbstr
      dsimp only
      split
      · exact moves_ret h
      · exact moves_raise
    · exact moves_ret h
  · exact moves_ret h

theorem moves_addunicode {ch : Nat} {k : St → Step}
    (h : Moves p (k { st with literal := st.literal ++ unicode_to_utf8 ch })) :
    Moves p (addunicode c st ch k) := by
  unfold addunicode
  split
  · exact moves_addlit h
  · exact moves_yyerror

/-- In a string or a comment, that began after `p`, an action moves on or stays. -/
theorem moves_action (hp : Past p st) (hm : pat.re.Matches yytext)
    (hop : st.start = .initial → pat = .operator → 0 < operatorLen yytext)
    (h : action c st pat yytext = some a) : Moves p a := by
  obtain ⟨h1, h2⟩ := hp
  unfold action at h
  dsimp only at h
  split at h <;> rename_i hs
  · exact moves_initial (st := { st with pos := st.pos + yytext.length }) h1 hs rfl hm (hop hs) h
  all_goals
    replace h2 : p < st.pos := h2 (by rw [hs]; decide)
    have h3 : p < st.pos + yytext.length := by omega
  · cases pat <;> simp only [xbAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
    · exact moves_addlit (moves_go h3)
    · exact moves_quote h3
  · cases pat <;> simp only [xcAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
    · exact moves_go (by simp only [St.yyless]; omega)
    · split <;> exact moves_go h3
    all_goals exact moves_go h3
  · cases pat <;> simp only [xdAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
    · split
      · exact moves_yyerror
      · exact moves_ident h3
    all_goals exact moves_addlit (moves_go h3)
  · cases pat <;> simp only [xhAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
    · exact moves_addlit (moves_go h3)
    · exact moves_quote h3
  · cases pat <;>
      simp only [xqAction, addlitchar, Option.some.injEq, reduceCtorEq] at h <;> subst h
    · exact moves_quote h3
    all_goals exact moves_addlit (moves_go h3)
  · cases pat <;>
      simp only [xqAction, addlitchar, Option.some.injEq, reduceCtorEq] at h <;> subst h
    · exact moves_quote h3
    all_goals exact moves_addlit (moves_go h3)
  · cases pat <;> simp only [xqsAction, Option.some.injEq, reduceCtorEq] at h
    · subst h; exact moves_go h3
    all_goals exact moves_end (by simp only [St.yyless]; omega) h
  · cases pat <;>
      simp only [xeAction, addlitchar, Option.some.injEq, reduceCtorEq] at h <;> subst h
    case quote => exact moves_quote h3
    case xqdouble | xeinside | dot => exact moves_addlit (moves_go h3)
    case xeunicode =>
      split
      · exact moves_go (by simpa only [St.set_yylloc, check_escape_warning_pos] using h3)
      · split
        · exact moves_yyerror
        · exact moves_addunicode
            (moves_go (by simpa only [St.set_yylloc, check_escape_warning_pos] using h3))
    case xeunicodefail => exact moves_ereport
    case xeescape =>
      split
      · exact moves_ereport
      · exact moves_addlit
          (moves_go (by simpa only [check_string_escape_warning_pos] using h3))
    case xeoctesc | xehexesc =>
      exact moves_addlit (moves_go (by simpa only [check_escape_warning_pos] using h3))
  · cases pat <;>
      simp only [xdolqAction, addlitchar, Option.some.injEq, reduceCtorEq] at h <;> subst h
    case dolqdelim =>
      split
      · exact moves_ret h3
      · exact moves_addlit (moves_go (by simp only [St.yyless]; omega))
    all_goals exact moves_addlit (moves_go h3)
  · cases pat <;>
      simp only [xuiAction, addlitchar, Option.some.injEq, reduceCtorEq] at h <;> subst h
    case dquote =>
      split
      · exact moves_yyerror
      · exact moves_ret h3
    all_goals exact moves_addlit (moves_go h3)
  · cases pat <;> simp only [xeuAction, Option.some.injEq, reduceCtorEq] at h <;> subst h
    case xeunicode =>
      split
      · exact moves_yyerror
      · exact moves_addunicode (moves_go h3)
    case xeunicodefail => exact moves_ereport
    all_goals exact moves_yyerror

theorem moves_eof (hp : Past p st) (h : eofAction c st = some a) : Moves p a := by
  obtain ⟨-, h2⟩ := hp
  unfold eofAction at h
  split at h <;> rename_i hs
  case h_1 =>
    simp only [Option.some.injEq] at h; subst h
    intro t ht; cases ht; exact .inl rfl
  case h_8 => exact moves_end (h2 (by rw [hs]; decide)) h
  all_goals
    simp only [Option.some.injEq] at h; subst h; exact moves_yyerror

end Actions

/-! ### A call -/

/-- flex does not choose the rule of the operators at `--` or `/*`. -/
theorem operator_not_comment {src : List U8} {i k n : Nat} (hn : 0 < n)
    (h : choice .initial src i = some (k, n)) (hk : Start.initial.pats[k]? = some .operator) :
    0 < operatorLen ((src.drop i).take n) := by
  have h2 := choice_le h
  have k0 : k ≠ 0 := by rintro rfl; exact absurd hk (by decide)
  have k1 : k ≠ 1 := by rintro rfl; exact absurd hk (by decide)
  have key : ∀ {a b : Nat}, strstr2 a b ((src.drop i).take n) = some 0 →
      (byteAt src i).val = a ∧ (byteAt src (i + 1)).val = b := by
    intro a b h
    obtain ⟨x, y, rest, h3, h4, h5⟩ := strstr2_zero h
    have g0 : ((src.drop i).take n)[0]? = some x := by rw [h3]; rfl
    have g1 : ((src.drop i).take n)[1]? = some y := by rw [h3]; rfl
    have hn2 : 1 < n := by
      have := congrArg List.length h3
      simp only [List.length_take, List.length_cons] at this
      omega
    rw [List.getElem?_take_of_lt (by omega), List.getElem?_drop] at g0 g1
    constructor
    · rw [byteAt, List.getD_eq_getElem?_getD, ← h4]
      rw [Nat.add_zero] at g0; rw [g0]; rfl
    · rw [byteAt, List.getD_eq_getElem?_getD, g1, ← h5]; rfl
  refine operatorLen_pos (by simp only [List.length_take, List.length_drop]; omega) ?_ ?_
  · intro h3
    obtain ⟨h4, h5⟩ := key h3
    have := h.symm.trans (choice_xcstart (UScalar.eq_of_val_eq h4) (UScalar.eq_of_val_eq h5))
    simp only [Option.some.injEq, Prod.mk.injEq] at this
    exact k1 this.1
  · intro h3
    obtain ⟨h4, h5⟩ := key h3
    have := h.symm.trans (choice_line_comment (UScalar.eq_of_val_eq h4) (UScalar.eq_of_val_eq h5))
    simp only [Option.some.injEq, Prod.mk.injEq] at this
    exact k0 this.1

theorem moves_step {p : Nat} {c : Ctx} {st : St} {a : Step} (hp : Past p st)
    (h : step c st = some a) : Moves p a := by
  unfold step at h
  split at h
  · exact moves_eof hp h
  · split at h
    · cases h
    · next k n hc =>
      obtain ⟨pat, hpat, ha⟩ := Option.bind_eq_some_iff.mp h
      have hc' := hc
      obtain ⟨⟨r, hr, hl⟩, -⟩ := choose_eq_some.mp hc
      rw [List.getElem?_map, hpat, Option.map_some, Option.some.injEq] at hr
      subst hr
      refine moves_action hp hl.2.1 (fun hs he => ?_) ha
      subst he
      have hn : 0 < n := by
        have h1 : 0 < Filter.minLen Pat.operator.re := by decide +kernel
        have h2 := Filter.minLen_le hl.2.1
        rw [List.length_take] at h2
        omega
      rw [hs] at hc' hpat
      exact operator_not_comment hn (by rw [choice, ← choose_eq]; exact hc') hpat

theorem run_moves {p : Nat} {c : Ctx} :
    ∀ (st : St) (o : Outcome), run c st = some o → Past p st →
      ∀ t, o.result = .Ok t → t.code = 0#u16 ∨ p < t.pos := by
  refine run.partial_correctness c
    (fun st o => Past p st → ∀ t, o.result = .Ok t → t.code = 0#u16 ∨ p < t.pos) ?_
  intro run' ih st o h hi
  split at h
  · cases h
  · next o' hs =>
    rw [Option.some.injEq] at h
    exact h ▸ moves_step hi hs
  · next st' hs => exact ih st' o h (moves_step hi hs)

/-- A token other than the end of the input is not empty. -/
theorem core_yylex_moves {p : Nat} {c : Ctx} {o : Outcome} {t : Tok}
    (h : core_yylex c p = some o) (ht : o.result = .Ok t) : t.code = 0#u16 ∨ p < t.pos :=
  run_moves _ o h ⟨le_refl _, fun h => absurd rfl h⟩ t ht

end ScanL
