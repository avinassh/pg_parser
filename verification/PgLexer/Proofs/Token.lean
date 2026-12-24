/-
Returning a token or an error: `Lexer::token`, `Lexer::simple` and `yyerror`,
and what is left to show about the machine for each.
-/
import PgLexer.Proofs.Machine
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL

/-! ### `matches!(b, ...)` -/

set_option linter.auxLemma false

open Lean in
/-- `byte_match thm : m n = f` proves as `thm` that the translation's `match`
on a byte `m`, with `n` constants, is the test `f`. -/
macro "byte_match " thm:ident " : " m:ident n:num " = " f:term : command => do
  let yes ← (Array.replicate n.getNat ()).mapM fun _ => `(fun _ => Result.ok true)
  let yes' ← (Array.replicate n.getNat ()).mapM fun _ => `(fun _ => true)
  `(theorem $thm (b : U8) :
        $m (fun _ => Result Bool) b $yes* (fun _ => Result.ok false) = Result.ok ($f b) := by
      have h : $m (fun _ => Result Bool) b $yes* (fun _ => Result.ok false) =
          Result.ok ($m (fun _ => Bool) b $yes'* (fun _ => false)) := by split <;> rfl
      rw [h]; clear h; apply congrArg; revert b; each_byte)

/-- No white space and no comment starts at `i`. -/
structure NoBlank (src : List U8) (i : Nat) : Prop where
  space : space.has (byteAt src i) = false
  line : ¬ (byteAt src i = 45#u8 ∧ byteAt src (i + 1) = 45#u8)
  comment : ¬ (byteAt src i = 47#u8 ∧ byteAt src (i + 1) = 42#u8)

theorem cast_u32 {n : Usize} (h : n.val < 2 ^ 32) : (UScalar.cast .U32 n).val = n.val := by
  rw [UScalar.cast_val_eq]; exact Nat.mod_eq_of_lt h

/-! ### Errors -/

theorem yyerror_eq (s : Slice U8) (site : site.Site) (m : Str) (loc e : Usize)
    (h1 : loc.val < 2 ^ 32) (h2 : e.val < 2 ^ 32) :
    lexer.yyerror s site m loc e = ok (Diag.yyerror site s.val m loc.val e.val) := by
  simp only [lexer.yyerror, diag.scanner_yyerror, lift_eq, bind_ok, cast_u32 h1, cast_u32 h2]

theorem Lexer.yyerror_eq (self : lexer.Lexer) (site : site.Site) (m : Str) (loc e : Usize)
    (h1 : loc.val < 2 ^ 32) (h2 : e.val < 2 ^ 32) :
    lexer.Lexer.yyerror self site m loc e =
      ok (Diag.yyerror site (text self) m loc.val e.val) := by
  unfold lexer.Lexer.yyerror
  rw [as_bytes_eq, bind_ok]
  exact ScanL.yyerror_eq _ _ _ _ _ h1 h2

/-! The numbers of the calls that raise the errors (`siteAt`). -/

theorem L483_eq : site.table.scan_l.L483 = ok 96#u16 := by unfold site.table.scan_l.L483; rfl
theorem L787_eq : site.table.scan_l.L787 = ok 107#u16 := by unfold site.table.scan_l.L787; rfl
theorem L988_eq : site.table.scan_l.L988 = ok 111#u16 := by unfold site.table.scan_l.L988; rfl
theorem L1001_eq : site.table.scan_l.L1001 = ok 112#u16 := by unfold site.table.scan_l.L1001; rfl
theorem L1007_eq : site.table.scan_l.L1007 = ok 113#u16 := by unfold site.table.scan_l.L1007; rfl

/-- The Rust function raises the error that the machine raises, and no notice. -/
theorem Lexes.err {self : lexer.Lexer} {start : Nat} {sink : token.Sink} {e : diag.PgError}
    (h : Answers (ctx self) start ⟨.Err e, []⟩) : Lexes self start sink (.Err e) self sink :=
  ⟨_, h, { src := rfl, cfg := rfl, notices := by simp, buf := List.prefix_refl _, result := rfl }⟩

/-! ### Tokens -/

theorem token_eq (self : lexer.Lexer) (code : U16) (start e : Usize) (v : token.TokenValue) :
    lexer.Lexer.token self code start e v =
      ok ({ code, start := UScalar.cast .U32 start, «end» := UScalar.cast .U32 e, value := v },
        { self with pos := e }) := by
  simp only [lexer.Lexer.token, lift_eq, bind_ok]

/-- The Rust function returns the token that the machine returns, and writes
nothing to the sink. -/
theorem Lexes.tok {self : lexer.Lexer} {start e : Usize} {sink : token.Sink} {code : U16}
    {v : token.TokenValue}
    (h : Answers (ctx self) start.val
      ⟨.Ok ⟨code, valOf (strBytes self.src).val sink.buf.val v, start.val, e.val⟩, []⟩)
    (hlen : (strBytes self.src).val.length ≤ 2 ^ 30) (hs : start.val ≤ e.val)
    (he : e.val ≤ (strBytes self.src).val.length)
    (hv : spanOk (strBytes self.src).val sink.buf.val v) :
    Lexes self start.val sink
      (.Ok { code, start := UScalar.cast .U32 start, «end» := UScalar.cast .U32 e, value := v })
      { self with pos := e } sink := by
  refine ⟨_, h, { src := rfl, cfg := rfl, notices := by simp, buf := List.prefix_refl _, result := ?_ }⟩
  have h1 := cast_u32 (n := start) (by omega)
  have h2 := cast_u32 (n := e) (by omega)
  exact ⟨rfl, h1.symm, h2.symm, h2.symm, by rw [h2]; exact he, rfl, hv, by rw [h2]; omega,
    by rw [h2]; simpa using hs⟩

theorem Lexes.tok_spec {self : lexer.Lexer} {start e : Usize} {sink : token.Sink} {code : U16}
    {v : token.TokenValue}
    (h : Answers (ctx self) start.val
      ⟨.Ok ⟨code, valOf (strBytes self.src).val sink.buf.val v, start.val, e.val⟩, []⟩)
    (hlen : (strBytes self.src).val.length ≤ 2 ^ 30) (hs : start.val ≤ e.val)
    (he : e.val ≤ (strBytes self.src).val.length)
    (hv : spanOk (strBytes self.src).val sink.buf.val v) :
    (do
      let (t, self1) ← lexer.Lexer.token self code start e v
      ok (core.result.Result.Ok t, self1) : Result _)
      ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
  rw [token_eq, bind_ok]
  exact (WP.spec_ok _).2 (Lexes.tok h hlen hs he hv)

/-- A token with the text `start..end` of the source as its value. -/
theorem valOf_source {src buf : List U8} {start e : Usize} (hlen : src.length ≤ 2 ^ 30)
    (hs : start.val ≤ e.val) (he : e.val ≤ src.length) {l : Usize} (hl : l.val = e.val - start.val) :
    valOf src buf (.Str (.Source (UScalar.cast .U32 start) (UScalar.cast .U32 l))) =
        .str ((src.drop start.val).take (e.val - start.val)) ∧
      spanOk src buf (.Str (.Source (UScalar.cast .U32 start) (UScalar.cast .U32 l))) := by
  have h1 := cast_u32 (n := start) (by omega)
  have h2 := cast_u32 (n := l) (by omega)
  simp only [valOf, spanOk, h1, h2, hl, true_and]; omega

end ScanL
