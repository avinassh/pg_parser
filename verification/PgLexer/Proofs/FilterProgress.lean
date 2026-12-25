/-
`base_yylex` moves on too, although a call may return a token that was lexed before it, or one that
has no text left to read: `measure` is less after each token but the end of the input, so a parser
that asks for one token after another comes to the end.
-/
import PgLexer.Spec.Filter
import PgLexer.Proofs.Progress
open Aeneas Aeneas.Std Result pg_lexer
set_option linter.auxLemma false

namespace ScanL.Filter

/-- The tokens that are left to come, at most: a token for each two that a byte counts, and the one
that is lexed ahead. -/
def measure (src : List U8) (st : State) : Nat :=
  2 * (src.length - st.pos) + match st.lookahead with
    | some t => if t.code = 0#u16 then 0 else 1
    | none => 0

/-- What the parser relies on about a token of `base_yylex`. -/
def Plain (src : List U8) (t : Tok) : Prop := t.code ≠ 256#u16 ∧ t.yylloc ≤ src.length

/-- `r`, the end of a call that is at `pos` when it has a token of code `code`. -/
def Ahead (src : List U8) (pos : Nat) (r : Ret) : Prop :=
  ∀ t st', r.result = .Ok (t, st') → st'.pos ≤ src.length →
    pos ≤ st'.pos ∧ Plain src t ∧ measure src st' ≤ 2 * (src.length - pos) ∧
      ∀ t', st'.lookahead = some t' → Plain src t'

theorem replace_code {cur next : U16} (h : cur ≠ 256#u16) : replace cur next ≠ 256#u16 := by
  unfold replace
  split_ifs <;> first | exact h | decide

theorem convert_ahead {src : List U8} {cur : Tok} {escape : U8} {pos : Nat} {st : State}
    {notices : List diag.Notice} {r : Ret} (hcur : pos ≤ src.length → Plain src cur)
    (hst : st.pos ≤ src.length → pos ≤ st.pos ∧ measure src st ≤ 2 * (src.length - pos) ∧
      ∀ t', st.lookahead = some t' → Plain src t')
    (h : convert src cur escape st notices = some r) : Ahead src pos r := by
  unfold convert at h
  split at h
  · split at h
    · cases h; intro t st' ht; cases ht
    · split at h
      · split at h <;> cases h
        · intro t st' ht hle
          cases ht
          obtain ⟨h1, h2, h3⟩ := hst hle
          exact ⟨h1, ⟨by show IDENT ≠ _; decide, (hcur (h1.trans hle)).2⟩, h2, h3⟩
        · intro t st' ht; cases ht
      · cases h
        intro t st' ht hle
        cases ht
        obtain ⟨h1, h2, h3⟩ := hst hle
        exact ⟨h1, ⟨by show SCONST ≠ _; decide, (hcur (h1.trans hle)).2⟩, h2, h3⟩
  · cases h

theorem lex_ok {core : Nat → Option Outcome} {pos : Nat} {before : List diag.Notice}
    {k : Tok → List diag.Notice → Option Ret} {r : Ret} (h : lex core pos before k = some r) :
    (∃ e notices, r = ⟨.Err e, notices⟩) ∨
    ∃ t notices, core pos = some ⟨.Ok t, notices⟩ ∧ k t (before ++ notices) = some r := by
  unfold lex at h
  split at h
  · cases h
  · cases h; exact .inl ⟨_, _, rfl⟩
  · next t notices hc => exact .inr ⟨t, notices, hc, h⟩

variable {src : List U8} {core : Nat → Option Outcome}

/-- After a token that has been lexed, the call returns it or one made of it. -/
theorem with_cur_token_ahead
    (hcore : ∀ p o t, core p = some o → o.result = .Ok t → Lexed p t) {cur : Tok} {pos : Nat}
    {notices : List diag.Notice} {r : Ret} (hcur : pos ≤ src.length → Plain src cur)
    (h : with_cur_token src core cur pos notices = some r) : Ahead src pos r := by
  unfold with_cur_token at h
  split at h
  · cases h
    intro t st' ht hle
    cases ht
    exact ⟨le_refl _, hcur hle, by simp [measure], by intro t' ht'; cases ht'⟩
  · dsimp only at h
    rcases lex_ok h with ⟨e, n, rfl⟩ | ⟨next, n, hc, h⟩
    · intro t st' ht; cases ht
    have hn := hcore _ _ _ hc rfl
    -- The state that has `next` for the next call.
    have hst : (⟨next.pos, some next⟩ : State).pos ≤ src.length →
        pos ≤ next.pos ∧ measure src ⟨next.pos, some next⟩ ≤ 2 * (src.length - pos) ∧
          ∀ t', some next = some t' → Plain src t' := by
      intro hle
      dsimp only at hle
      have h1 := hn.le
      refine ⟨h1, ?_, by intro t' ht'; cases ht'; exact ⟨hn.code, hn.start.trans hle⟩⟩
      simp only [measure]
      split
      · omega
      · next h0 =>
        have := hn.moves.resolve_left h0
        omega
    split at h
    · split at h
      · next hu =>
        rcases lex_ok h with ⟨e, n, rfl⟩ | ⟨third, n, hc3, h⟩
        · intro t st' ht; cases ht
        have h3 := hcore _ _ _ hc3 rfl
        split at h
        · cases h; intro t st' ht; cases ht
        · split at h
          · split at h
            · cases h; intro t st' ht; cases ht
            · refine convert_ahead ?_ (fun hle => ?_) h
              · exact fun h => ⟨(hcur h).1, (hcur h).2⟩
              · have h1 := hn.le
                have h2 := h3.le
                exact ⟨h1.trans h2, by simp only [measure]; omega, by intro t' ht'; cases ht'⟩
          · cases h
      · refine convert_ahead ?_ hst h
        exact fun h => ⟨(hcur h).1, (hcur h).2⟩
    · cases h
      intro t st' ht hle
      cases ht
      obtain ⟨h1, h2, h3⟩ := hst hle
      have hc := hcur (h1.trans hle)
      exact ⟨h1, ⟨replace_code hc.1, hc.2⟩, h2, h3⟩

/-- The end of the input is returned at once. -/
theorem with_cur_token_end {cur : Tok} {pos : Nat} {notices : List diag.Notice} {r : Ret}
    {t : Tok} {st : State} (h0 : cur.code = 0#u16)
    (h : with_cur_token src core cur pos notices = some r) (hr : r.result = .Ok (t, st)) :
    t.code = 0#u16 := by
  have hl : cur_token_length src cur = none := by
    unfold cur_token_length
    rw [h0]
    rfl
  unfold with_cur_token at h
  rw [hl] at h
  cases h
  cases hr
  exact h0

/-- `base_yylex` from the state `st`. -/
theorem base_yylex_moves
    (hcore : ∀ p o t, core p = some o → o.result = .Ok t → Lexed p t) {st st' : State} {t : Tok}
    {r : Ret} (hst : ∀ t, st.lookahead = some t → Plain src t)
    (h : base_yylex src core st = some r) (hr : r.result = .Ok (t, st'))
    (hle : st'.pos ≤ src.length) :
    Plain src t ∧ (∀ t', st'.lookahead = some t' → Plain src t') ∧
      (t.code ≠ 0#u16 → measure src st' < measure src st) := by
  unfold base_yylex at h
  split at h
  · next cur hl =>
    obtain ⟨h1, h2, h3, h4⟩ := with_cur_token_ahead hcore (fun _ => hst cur hl) h t st' hr hle
    refine ⟨h2, h4, fun h0 => h3.trans_lt ?_⟩
    simp only [measure, hl]
    rw [ite_eq_right fun hc => h0 (with_cur_token_end hc h hr)]
    omega
  · next hl =>
    rcases lex_ok h with ⟨e, n, rfl⟩ | ⟨cur, n, hc, h⟩
    · cases hr
    have hn := hcore _ _ _ hc rfl
    obtain ⟨h1, h2, h3, h4⟩ :=
      with_cur_token_ahead hcore (fun h => ⟨hn.code, hn.start.trans h⟩) h t st' hr hle
    refine ⟨h2, h4, fun h0 => h3.trans_lt ?_⟩
    have h5 := hn.moves.resolve_left fun hc => h0 (with_cur_token_end hc h hr)
    simp only [measure, hl]
    omega

end ScanL.Filter
