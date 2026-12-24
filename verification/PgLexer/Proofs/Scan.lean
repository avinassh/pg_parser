/-
`pg_lexer::scan`: the whole of an input. It ends, and gives the tokens that the
loop over PostgreSQL's `core_yylex` gives (`scan_tokens`), or its error, with the
same notices.
-/
import PgLexer.Proofs.New
import PgLexer.Proofs.NextToken
import PgLexer.Proofs.Progress
import PgLexer.Proofs.FilterConvert
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

open _root_.ScanL.Filter (Same)

/-- The tokens `ts` of the port are the tokens `ts'` of the C, one by one, when the
port's texts lie in `src` and `buf`. -/
abbrev SameTokens (src buf : List U8) (ts : List token.Token) (ts' : List Tok) : Prop :=
  List.Forall₂ (Same src buf) ts ts'

/-- The loop, from any point between two tokens. -/
theorem push_tokens_loop_spec (l : lexer.Lexer) (tokens : alloc.vec.Vec token.Token)
    (buf : alloc.vec.Vec U8) (notices : alloc.vec.Vec diag.Notice)
    (hi : Input (text l)) (hp : l.pos.val ≤ (text l).length)
    (hr : Room (text l) l.pos.val { buf, notices })
    (ht : tokens.val.length + ((text l).length - l.pos.val) < 2 ^ 32) :
    scan.push_tokens_loop l tokens buf notices ⦃ (r, _, tokens', buf', notices') =>
      ∃ o, scan_tokens (ctx l) l.pos.val = some o ∧
        notices'.val = notices.val ++ o.notices ∧ buf.val <+: buf'.val ∧
        match r, o.result with
        | .Ok _, .Ok ts => ∃ more, tokens'.val = tokens.val ++ more ∧
            SameTokens (text l) buf'.val more ts
        | .Err e, .Err e' => e' = e
        | _, _ => False ⦄ := by
  rw [scan.push_tokens_loop.eq_def]
  refine WP.spec_bind (next_token_spec l { buf, notices } hi hp hr) ?_
  rintro ⟨r, l', sink', back⟩ ⟨⟨o, hans, hm⟩, rfl⟩
  have hcore : core_yylex (ctx l) l.pos.val = some o := hans _ ⟨rfl, rfl, rfl⟩
  obtain ⟨hsrc, hcfg, hn, hb, hres⟩ := id hm
  obtain ⟨res, more⟩ := o
  have htext : text l' = text l := by unfold text; rw [hsrc]
  have hctx : ctx l' = ctx l := by unfold ctx; rw [hcfg, htext]
  cases r with
  | Err e =>
    simp only [uncurry_apply_pair, id]
    rw [branch_Err, bind_ok]
    dsimp only
    rw [from_residual_Err, bind_ok]
    refine (WP.spec_ok _).2 ?_
    cases res with
    | Ok t => exact absurd hres id
    | Err e' =>
      refine ⟨⟨.Err e', more⟩, ?_, hn, hb, hres⟩
      rw [scan_tokens.eq_def, hcore]
  | Ok t =>
    simp only [uncurry_apply_pair, id]
    rw [branch_Ok, bind_ok]
    dsimp only
    cases res with
    | Err e' => exact absurd hres id
    | Ok t' =>
      have hroom := hm.room hr
      obtain ⟨h1, h2, h3, h4, h5, h6, h7, h8, h9⟩ := hres
      split
      · next h0 =>
        refine (WP.spec_ok _).2 ⟨⟨.Ok [], more⟩, ?_, hn, hb, [], by simp, .nil⟩
        rw [scan_tokens.eq_def, hcore]
        simp only [h1, h0, ite_true]
      · next h0 =>
        have h0' : t'.code ≠ 0#u16 := by rw [h1]; exact h0
        have hmove : l.pos.val < l'.pos.val := by
          have := (core_yylex_moves hcore rfl).resolve_left h0'
          omega
        refine WP.spec_bind (alloc.vec.Vec.push_spec tokens t (by scalar_tac)) fun tokens1 ht1 => ?_
        refine WP.spec_mono (push_tokens_loop_spec l' tokens1 sink'.buf sink'.notices
          (by rw [htext]; exact hi) (by rw [htext]; omega) (by rw [h4]; exact hroom)
          (by rw [ht1, htext, List.length_append, List.length_singleton]; omega)) ?_
        rintro ⟨r, l2, tokens2, buf2, notices2⟩ ⟨o2, k1, k2, k3, k4⟩
        refine ⟨o2.cons t' more, ?_, ?_, hb.trans k3, ?_⟩
        · rw [scan_tokens.eq_def, hcore]
          simp only [h0', ite_false]
          rw [h3, ← h4, ← hctx, k1]; rfl
        · have : (o2.cons t' more).notices = more ++ o2.notices := by
            obtain ⟨res2, more2⟩ := o2; cases res2 <;> rfl
          rw [this, k2, hn, List.append_assoc]
        · obtain ⟨res2, more2⟩ := o2
          cases r with
          | Err e =>
            cases res2 with
            | Err e' => exact k4
            | Ok ts => exact k4.elim
          | Ok u =>
            cases res2 with
            | Err e' => exact k4.elim
            | Ok ts =>
              obtain ⟨rest, k5, k6⟩ := k4
              rw [htext] at k6
              refine ⟨t :: rest, by rw [k5, ht1]; simp, .cons ?_ k6⟩
              exact (Filter.Same.mk h1 h2 h3 h6 h7).mono k3
termination_by (text l).length - l.pos.val
decreasing_by rw [htext]; omega

/-- How the answer `r` of the port is the answer `o` of the C, for the text `src`. -/
def ScanAnswers (src : List U8) (r : core.result.Result scan.Scan scan.ScanFailure)
    (o : Tokens) : Prop :=
  match r, o.result with
  | .Ok s, .Ok ts => (strBytes s.source).val = src ∧ SameTokens src s.buf.val s.tokens.val ts ∧
      s.notices.val = o.notices
  | .Err f, .Err e => f.error = e ∧ f.notices.val = o.notices
  | _, _ => False

/-- `pg_lexer::scan`, of any text that PostgreSQL's scanner can hold (it allocates
two bytes more than the text, and refuses 2^30). It ends without a panic. Its
answer is what the loop over `core_yylex` gives: the same tokens, with the same
codes, places and values, or the same error; and the same notices. -/
theorem scan_spec (src : Str) (cfg : config.LexConfig) (hs : Fits (strBytes src).val)
    (hlen : (cstring (strBytes src).val).length ≤ 2 ^ 30 - 3) :
    scan.scan src cfg ⦃ r => ∃ o, scan_tokens ⟨cfg, cstring (strBytes src).val⟩ 0 = some o ∧
      ScanAnswers (cstring (strBytes src).val) r o ⦄ := by
  unfold scan.scan
  refine WP.spec_bind (new_spec src cfg hs) fun l hl => ?_
  obtain ⟨h1, h2, h3⟩ := hl
  have hctx : ctx l = ⟨cfg, cstring (strBytes src).val⟩ := by unfold ctx; rw [h1, h3]
  have hi : Input (text l) := by rw [h1]; exact ⟨noNul_cstring _, hlen⟩
  simp only [lexer.Lexer.source, bind_ok, scan.push_tokens]
  have h := push_tokens_loop_spec l (alloc.vec.Vec.new token.Token) (alloc.vec.Vec.new U8)
    (alloc.vec.Vec.new diag.Notice) hi (by omega)
    ⟨by have := hi.len; simp; omega, by have := hi.len; simp; omega⟩
    (by have := hi.len; simp; omega)
  obtain ⟨⟨r, l', tokens, buf, notices⟩, hx, o, k1, k2, -, k4⟩ := ok_of_spec h
  rw [hx, bind_ok]
  rw [h2, hctx] at k1
  simp only [uncurry_apply_pair, bind_ok]
  rw [h1] at k4
  have k2' : notices.val = o.notices := by rw [k2]; rfl
  obtain ⟨res, more⟩ := o
  cases r with
  | Err e =>
    refine (WP.spec_ok _).2 ⟨_, k1, ?_⟩
    cases res with
    | Err e' => exact ⟨k4.symm, k2'⟩
    | Ok ts => exact k4.elim
  | Ok u =>
    refine (WP.spec_ok _).2 ⟨_, k1, ?_⟩
    cases res with
    | Err e' => exact k4.elim
    | Ok ts =>
      obtain ⟨rest, k5, k6⟩ := k4
      have k5' : tokens.val = rest := by rw [k5]; rfl
      exact ⟨h1, by rw [k5']; exact k6, k2'⟩

/-! ### A text that is too long -/

/-- C's `scanner_init` allocates two bytes more than the text (scan.l L1274), and
`palloc` refuses 2^30 bytes or more. The port says so at the first token. -/
theorem next_token_too_long (self : lexer.Lexer) (sink : token.Sink)
    (h : 2 ^ 30 - 3 < (text self).length) :
    lexer.Lexer.next_token self sink =
      ok (.Err (Diag.inputTooLong (text self).length), self, sink, id) := by
  obtain ⟨m, hmax, hm⟩ := max_input_len
  have hsl : core.str.Str.len self.src = ok (Slice.len (strBytes self.src)) := by
    unfold core.str.Str.len; rw [as_bytes_eq, bind_ok]
  have hgt : Slice.len (strBytes self.src) > m := by
    have : (Slice.len (strBytes self.src)).val = (text self).length := rfl
    scalar_tac
  unfold lexer.Lexer.next_token
  rw [hsl, bind_ok, hmax, bind_ok, ite_eq_left hgt]
  simp only [diag.input_too_long, bind_ok]
  rfl

/-- `pg_lexer::scan`, of a longer text. -/
theorem scan_too_long (src : Str) (cfg : config.LexConfig) (hs : Fits (strBytes src).val)
    (hlen : 2 ^ 30 - 3 < (cstring (strBytes src).val).length) :
    scan.scan src cfg ⦃ r => ScanAnswers (cstring (strBytes src).val) r
      ⟨.Err (Diag.inputTooLong (cstring (strBytes src).val).length), []⟩ ⦄ := by
  unfold scan.scan
  refine WP.spec_bind (new_spec src cfg hs) fun l hl => ?_
  obtain ⟨h1, -, -⟩ := hl
  simp only [lexer.Lexer.source, bind_ok, scan.push_tokens]
  rw [scan.push_tokens_loop.eq_def, next_token_too_long l _ (by rw [h1]; exact hlen), bind_ok]
  simp only [uncurry_apply_pair, id, branch_Err, bind_ok, from_residual_Err]
  exact (WP.spec_ok _).2 ⟨by rw [h1], rfl⟩

/-- Whatever the text and the settings, `scan` ends without a panic. -/
theorem scan_total (src : Str) (cfg : config.LexConfig) (hs : Fits (strBytes src).val) :
    ∃ r, scan.scan src cfg = ok r := by
  by_cases hlen : (cstring (strBytes src).val).length ≤ 2 ^ 30 - 3
  · obtain ⟨r, h, -⟩ := ok_of_spec (scan_spec src cfg hs hlen)
    exact ⟨r, h⟩
  · obtain ⟨r, h, -⟩ := ok_of_spec (scan_too_long src cfg hs (by omega))
    exact ⟨r, h⟩

end ScanL
