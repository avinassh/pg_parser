/-
What flex chooses inside a quoted string: the rules of `<xb>`, `<xh>`, `<xq>`,
`<xus>`, `<xe>` and `<xeu>` (`Continue.lean` has `<xqs>`).
-/
import PgLexer.Proofs.Continue
import PgLexer.Proofs.Literal
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL.Quoted

variable {src : List U8} {i : Nat}

/-- The start condition of a kind of string. -/
def cond : strings.Quote → Start
  | .Standard => .xq
  | .Extended _ => .xe
  | .Unicode => .xus
  | .Bit => .xb
  | .Hex => .xh

/-- Does a backslash begin an escape? -/
def extended : strings.Quote → Bool
  | .Extended _ => true
  | _ => false

/-- Does a doubled quote stand for a quote? -/
def doubling : strings.Quote → Bool
  | .Bit | .Hex => false
  | _ => true

/-- A byte that stands for itself. -/
def plain (ext : Bool) (b : U8) : Bool := b != 39#u8 && !(ext && b == 92#u8)

/-! ### Plain text and quotes -/

/-- The number of the rule for plain text, `xbinside` and the like. -/
def insideRule : strings.Quote → Nat
  | .Bit | .Hex => 0
  | _ => 2

/-- The number of the rule `quote`. -/
def quoteRule : strings.Quote → Nat
  | .Bit | .Hex => 1
  | _ => 0

/-- Check a fact about every kind of string. -/
macro "each_quote" : tactic =>
  `(tactic| (rintro (_ | b | _ | _ | _) <;> (try cases b) <;> decide +kernel))

/-- The states in plain text. In `<xe>` there are two: `.` can match the first
byte too, unless it is a newline. -/
def insideStates (q : strings.Quote) : List Alive := [(cond q).after [97], (cond q).after [10]]

theorem inside_enters : ∀ q,
    enters (cond q) [] (plain (extended q)) (insideStates q) = true := by each_quote

theorem inside_loops : ∀ q,
    loops (insideStates q) (plain (extended q)) (insideRule q) = true := by each_quote

theorem choice_inside (q : strings.Quote) (hlt : i < src.length)
    (hb : plain (extended q) (byteAt src i) = true) :
    choice (cond q) src i =
      some (insideRule q, 1 + span (plain (extended q)) (src.drop (i + 1))) := by
  rw [choice, scan_byte_in hlt, after_next,
    scan_of_loops (inside_loops q) (mem_of_enters (inside_enters q) hb)]

theorem quote_dies : ∀ q, dies (cond q) [39] (fun b => !(doubling q && b == 39#u8)) = true := by
  each_quote

theorem quote_accept : ∀ q, ((cond q).after [39]).accept = some (quoteRule q) := by each_quote

theorem choice_quote (q : strings.Quote) (hb : byteAt src i = 39#u8)
    (h : doubling q = true → byteAt src (i + 1) ≠ 39#u8) :
    choice (cond q) src i = some (quoteRule q, 1) := by
  rw [choice, scan_byte hb (by decide)]
  rw [show ([] ++ [(39#u8).val] : List Nat) = [39] from rfl, scan_dies (quote_dies q)]
  · rw [quote_accept]; rfl
  · intro _
    cases hd : doubling q
    · rfl
    · simpa [hd] using h hd

theorem double_dies : ∀ q, (!doubling q || dies (cond q) [39, 39] (fun _ => true)) = true := by
  each_quote

theorem double_accept : ∀ q,
    (!doubling q || ((cond q).after [39, 39]).accept == some 1) = true := by
  each_quote

theorem choice_double (q : strings.Quote) (hd : doubling q = true) (h0 : byteAt src i = 39#u8)
    (h1 : byteAt src (i + 1) = 39#u8) : choice (cond q) src i = some (1, 2) := by
  have h2 := double_dies q
  have h3 := double_accept q
  simp only [hd, Bool.not_true, Bool.false_or, beq_iff_eq] at h2 h3
  rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
  rw [show ([] ++ [(39#u8).val] ++ [(39#u8).val] : List Nat) = [39, 39] from rfl,
    scan_dies h2 (fun _ => rfl), h3]
  rfl

/-! ### Escapes -/

/-- A backslash at the end of the input. -/
theorem choice_last (h0 : byteAt src i = 92#u8) (h : src.length ≤ i + 1) :
    choice .xe src i = some (8, 1) := by
  rw [choice, scan_byte h0 (by decide), List.drop_eq_nil_of_le h, scan]
  rw [show ([] ++ [(92#u8).val] : List Nat) = [92] from rfl,
    show (Start.xe.after [92]).accept = some 8 by decide +kernel]
  rfl

/-- Bytes with a rule of their own after the backslash. -/
def special (b : U8) : Bool := octdigit.has b || b == 117#u8 || b == 85#u8 || b == 120#u8

theorem escape_enters : enters .xe [92] (fun b => !special b) [Start.xe.after [92, 39]] = true := by
  decide +kernel
theorem escape_dies : dies .xe [92, 39] (fun _ => true) = true := by decide +kernel
theorem escape_accept : (Start.xe.after [92, 39]).accept = some 5 := by decide +kernel
theorem x_dies : dies .xe [92, 120] (fun b => !hexdigit.has b) = true := by decide +kernel
theorem x_accept : (Start.xe.after [92, 120]).accept = some 5 := by decide +kernel

/-- `{xeescape}` -/
theorem choice_escape (h0 : byteAt src i = 92#u8) (hlt : i + 1 < src.length)
    (h : special (byteAt src (i + 1)) = false ∨
      byteAt src (i + 1) = 120#u8 ∧ hexdigit.has (byteAt src (i + 2)) = false) :
    choice .xe src i = some (5, 2) := by
  rw [choice, scan_byte h0 (by decide)]
  rw [show ([] ++ [(92#u8).val] : List Nat) = [92] from rfl]
  rcases h with h | ⟨h1, h2⟩
  · have h3 := mem_of_enters escape_enters (c := byteAt src (i + 1)) (by simpa using h)
    rw [scan_byte_in hlt, after_next, List.mem_singleton.1 h3,
      scan_dies escape_dies (fun _ => rfl), escape_accept]
    rfl
  · rw [scan_byte h1 (by decide)]
    rw [show ([92] ++ [(120#u8).val] : List Nat) = [92, 120] from rfl,
      scan_dies x_dies (fun _ => by rw [h2]; rfl), x_accept]
    rfl

theorem x_enters : enters .xe [92, 120] hexdigit.has [Start.xe.after [92, 120, 97]] = true := by
  decide +kernel
theorem x1_enters :
    enters .xe [92, 120, 97] hexdigit.has [Start.xe.after [92, 120, 97, 97]] = true := by
  decide +kernel
theorem x1_dies : dies .xe [92, 120, 97] (fun b => !hexdigit.has b) = true := by decide +kernel
theorem x1_accept : (Start.xe.after [92, 120, 97]).accept = some 7 := by decide +kernel
theorem x2_dies : dies .xe [92, 120, 97, 97] (fun _ => true) = true := by decide +kernel
theorem x2_accept : (Start.xe.after [92, 120, 97, 97]).accept = some 7 := by decide +kernel

theorem hex_ne_zero {b : U8} (h : hexdigit.has b = true) : b ≠ 0#u8 := by
  rintro rfl; exact absurd h (by decide)

/-- `{xehexesc}` -/
theorem choice_hex (h0 : byteAt src i = 92#u8) (h1 : byteAt src (i + 1) = 120#u8)
    (h2 : hexdigit.has (byteAt src (i + 2)) = true) :
    choice .xe src i = some (7, if hexdigit.has (byteAt src (i + 3)) then 4 else 3) := by
  have hlt := lt_of_byteAt_ne (hex_ne_zero h2)
  rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
  rw [show ([] ++ [(92#u8).val] ++ [(120#u8).val] : List Nat) = [92, 120] from rfl,
    scan_byte_in hlt, after_next, List.mem_singleton.1 (mem_of_enters x_enters h2)]
  split
  · next h3 =>
    have hlt := lt_of_byteAt_ne (hex_ne_zero h3)
    rw [scan_byte_in hlt, after_next, List.mem_singleton.1 (mem_of_enters x1_enters h3),
      scan_dies x2_dies (fun _ => rfl), x2_accept]
    rfl
  · next h3 =>
    rw [scan_dies x1_dies (fun _ => by simpa using h3), x1_accept]
    rfl

end ScanL.Quoted
