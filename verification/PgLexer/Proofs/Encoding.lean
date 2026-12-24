/-
`encoding.rs`: UTF-8, as wchar.c and pg_wchar.h have it.
-/
import PgLexer.Proofs.Token
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-- `encoding::utf8_mblen` -/
theorem utf8_mblen_spec (b : U8) : encoding.utf8_mblen b ⦃ r => r.val = utf_mblen b ⦄ := by
  sorry

/-- `encoding::verify_literal` -/
theorem verify_literal_spec (s : Slice U8) (hs : s.val.length < 2 ^ 32) :
    encoding.verify_literal s ⦃ r => r =
      if utf8_verifystr s.val = s.val.length then .Ok ()
      else .Err (Diag.invalidByteSequence (s.val.drop (utf8_verifystr s.val))) ⦄ := by
  sorry

/-- `encoding::mbcliplen` -/
theorem mbcliplen_spec (s : Slice U8) (limit : Usize) (hs : s.val.length < 2 ^ 32)
    (hl : limit.val < 2 ^ 32) :
    encoding.mbcliplen s limit
      ⦃ r => r.val = min (mbcliplen s.val limit.val) s.val.length ⦄ := by
  sorry

theorem is_valid_codepoint_eq (c : U32) :
    encoding.is_valid_codepoint c = ok (decide (0 < c.val ∧ c.val ≤ 0x10FFFF)) := by
  sorry

theorem is_utf16_surrogate_first_eq (c : U32) :
    encoding.is_utf16_surrogate_first c = ok (is_utf16_surrogate_first c.val) := by
  sorry

theorem is_utf16_surrogate_second_eq (c : U32) :
    encoding.is_utf16_surrogate_second c = ok (is_utf16_surrogate_second c.val) := by
  sorry

theorem surrogate_pair_to_codepoint_spec (a b : U32) :
    encoding.surrogate_pair_to_codepoint a b
      ⦃ r => r.val = surrogate_pair_to_codepoint a.val b.val ⦄ := by
  sorry

/-- `encoding::push_utf8` -/
theorem push_utf8_spec (c : U32) (out : alloc.vec.Vec U8) (hc : c.val ≤ 0x10FFFF)
    (h : out.val.length + 4 < 2 ^ 32) :
    encoding.push_utf8 c out ⦃ r => r.val = out.val ++ unicode_to_utf8 c.val ⦄ := by
  sorry

end ScanL
