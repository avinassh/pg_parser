/-
Facts about PostgreSQL's keyword list, and the names of the token codes.
-/
import PgLexer.Spec.Filter
open Aeneas Aeneas.Std Result pg_lexer
set_option linter.auxLemma false

namespace ScanL

/-! ### The keyword list -/

/-- A word that `ScanKeywordLookup` finds is a name in kwlist.h, and what it finds
is that entry. -/
theorem lookup_mem {w : List U8} {n : U16} {kw : keywords.Keyword}
    (h : Keywords.lookup w = some (n, kw)) :
    ∃ e ∈ Kwlist.entries, e.1 = (w.map (·.val)).map Kwlist.fold ∧ kw = Keywords.entry e := by
  unfold Keywords.lookup Kwlist.lookup at h
  rw [Option.map_map] at h
  obtain ⟨⟨e, i⟩, h1, h2⟩ := Option.map_eq_some_iff.1 h
  have h3 := List.mem_of_find?_eq_some h1
  have h4 := List.find?_some h1
  simp only [Function.comp, Prod.mk.injEq] at h2
  exact ⟨e, (List.mem_zipIdx h3).2.2 ▸ List.getElem_mem _, by simpa using h4, h2.2.symm⟩

theorem fold_eq_downcase (w : List U8) :
    (w.map (·.val)).map Kwlist.fold = (downcase w).map (·.val) := by
  unfold downcase
  rw [List.map_map, List.map_map]
  refine List.map_congr_left fun b _ => ?_
  have hb := b.hBounds
  simp only [Kwlist.fold, Function.comp]
  split
  · next h =>
    show _ = (BitVec.ofNat 8 (b.val + 32)).toNat
    rw [BitVec.toNat_ofNat]; omega
  · rfl

theorem val_injective : Function.Injective fun b : U8 => b.val :=
  fun _ _ h => UScalar.eq_of_val_eq h

/-! The scanner's proofs use a model of `keywords::lookup_entry`, whose body is in
the unit `PgKeywords`. What `PgKeywords.lookup_entry_spec` proves of the body holds of
the model too, and it determines the answer. -/

/-- What a row of the Rust table says, in the terms of `Spec/Kwlist.lean`:
`PgKeywords.row`, for this unit's type `Keyword`. -/
def row (k : keywords.Keyword) : Kwlist.Entry :=
  ((Slice.val k.name).map (·.val), k.token.val,
    (match k.category with | .Unreserved => 0 | .ColName => 1 | .TypeFuncName => 2 | .Reserved => 3),
    k.bare_label)

theorem row_injective : Function.Injective row := by
  rintro ⟨n, t, c, b⟩ ⟨n', t', c', b'⟩ h
  simp only [row, Prod.mk.injEq] at h
  obtain ⟨h1, h2, h3, h4⟩ := h
  have hn : n = n' := Slice.ext _ _ (List.map_injective_iff.2 (fun _ _ h => UScalar.eq_of_val_eq h) h1)
  have ht : t = t' := UScalar.eq_of_val_eq h2
  have hc : c = c' := by cases c <;> cases c' <;> first | rfl | exact absurd h3 (by decide)
  rw [hn, ht, hc, h4]

theorem row_entry : ∀ e ∈ Kwlist.entries, row (Keywords.entry e) = e := by
  decide +kernel

/-- `PgKeywords.lookup_entry_spec`, of the model. -/
theorem lookup_entry_spec (word : Slice U8) :
    keywords.lookup_entry word ⦃ r =>
      r.map (fun (i, k) => (i.val, row k)) = Kwlist.lookup (word.val.map (·.val)) ⦄ := by
  refine (WP.spec_ok _).2 ?_
  unfold Keywords.lookup
  cases h : Kwlist.lookup (word.val.map (·.val)) with
  | none => rfl
  | some x =>
    obtain ⟨i, e⟩ := x
    have hm : i < Kwlist.entries.length ∧ e ∈ Kwlist.entries := by
      unfold Kwlist.lookup at h
      obtain ⟨⟨e', i'⟩, h1, h2⟩ := Option.map_eq_some_iff.1 h
      have h3 := List.mem_zipIdx (List.mem_of_find?_eq_some h1)
      simp only [Prod.mk.injEq] at h2
      obtain ⟨rfl, rfl⟩ := h2
      exact ⟨by omega, h3.2.2 ▸ List.getElem_mem _⟩
    have hlen : Kwlist.entries.length = 494 := by decide +kernel
    simp only [Option.map_some, row_entry e hm.2, Option.some.injEq, Prod.mk.injEq, and_true]
    exact Nat.mod_eq_of_lt (show i < 2 ^ 16 by omega)

/-- PostgreSQL's keyword list has `nchar`. -/
theorem nchar_is_keyword :
    ∃ n k, Keywords.lookup [110#u8, 99#u8, 104#u8, 97#u8, 114#u8] = some (n, k) := by
  have h : (Keywords.lookup [110#u8, 99#u8, 104#u8, 97#u8, 114#u8]).isSome = true := by
    unfold Keywords.lookup Kwlist.lookup; decide +kernel
  exact ⟨_, _, (Option.some_get h).symm⟩

/-- What the filter relies on: how the keywords are spelled whose lengths
`base_yylex` has as numbers (parser.c L140-L157), and that no keyword has the code
of a string token. -/
theorem entry_facts : ∀ e ∈ Kwlist.entries, e.2.1 < 2 ^ 16 ∧
    (e.2.1 = 430 → e.1 = [102, 111, 114, 109, 97, 116]) ∧ (e.2.1 = 548 → e.1 = [110, 111, 116]) ∧
    (e.2.1 = 555 → e.1 = [110, 117, 108, 108, 115]) ∧
    (e.2.1 = 748 → e.1 = [119, 105, 116, 104]) ∧
    (e.2.1 = 750 → e.1 = [119, 105, 116, 104, 111, 117, 116]) ∧
    e.2.1 ≠ 259 ∧ e.2.1 ≠ 261 ∧ e.2.1 ≠ 262 := by
  decide +kernel

theorem entry_token {e : Kwlist.Entry} (h : e.2.1 < 2 ^ 16) :
    (Keywords.entry e).token.val = e.2.1 := by
  show (BitVec.ofNat 16 e.2.1).toNat = _
  rw [BitVec.toNat_ofNat, Nat.mod_eq_of_lt h]

theorem spelled {w l : List U8} {e : Kwlist.Entry} {code : U16}
    (h1 : e.1 = (w.map (·.val)).map Kwlist.fold) (hlt : e.2.1 < 2 ^ 16)
    (h : e.2.1 = code.val → e.1 = l.map (·.val)) (hc : (Keywords.entry e).token = code) :
    downcase w = l := by
  have h2 := h (by rw [← hc, entry_token hlt])
  rw [h1, fold_eq_downcase] at h2
  exact List.map_injective_iff.2 val_injective h2

/-- How the keywords are spelled that `base_yylex` looks behind. -/
theorem keyword_spelled {w : List U8} {n : U16} {kw : keywords.Keyword}
    (h : Keywords.lookup w = some (n, kw)) :
    (kw.token = Filter.FORMAT → downcase w = (toStr "format").val) ∧
    (kw.token = Filter.NOT → downcase w = (toStr "not").val) ∧
    (kw.token = Filter.NULLS_P → downcase w = (toStr "nulls").val) ∧
    (kw.token = Filter.WITH → downcase w = (toStr "with").val) ∧
    (kw.token = Filter.WITHOUT → downcase w = (toStr "without").val) := by
  obtain ⟨e, he, h1, rfl⟩ := lookup_mem h
  obtain ⟨hlt, k1, k2, k3, k4, k5, -⟩ := entry_facts e he
  exact ⟨spelled h1 hlt fun g => (k1 g).trans (by decide +kernel),
    spelled h1 hlt fun g => (k2 g).trans (by decide +kernel),
    spelled h1 hlt fun g => (k3 g).trans (by decide +kernel),
    spelled h1 hlt fun g => (k4 g).trans (by decide +kernel),
    spelled h1 hlt fun g => (k5 g).trans (by decide +kernel)⟩

/-- No keyword has the code of a string token. -/
theorem keyword_no_string {w : List U8} {n : U16} {kw : keywords.Keyword}
    (h : Keywords.lookup w = some (n, kw)) :
    kw.token ∉ [Filter.UIDENT, Filter.SCONST, Filter.USCONST] := by
  obtain ⟨e, he, -, rfl⟩ := lookup_mem h
  obtain ⟨hlt, -, -, -, -, -, k1, k2, k3⟩ := entry_facts e he
  have h1 := entry_token hlt
  simp only [List.mem_cons, List.not_mem_nil, or_false, not_or]
  refine ⟨fun g => k1 ?_, fun g => k2 ?_, fun g => k3 ?_⟩ <;> rw [← h1, g] <;> rfl

/-! ### The token codes -/

/-- The codes that the specifications write as numbers are those that Bison gives
these tokens of gram.y. -/
theorem codes_are_gram_y : ∀ t ∈ [
    ("IDENT", 258), ("UIDENT", Filter.UIDENT.val), ("FCONST", 260), ("SCONST", Filter.SCONST.val),
    ("USCONST", Filter.USCONST.val), ("BCONST", 263), ("XCONST", 264), ("Op", 265),
    ("ICONST", 266), ("PARAM", 267), ("TYPECAST", 268), ("DOT_DOT", 269), ("COLON_EQUALS", 270),
    ("EQUALS_GREATER", 271), ("LESS_EQUALS", 272), ("GREATER_EQUALS", 273), ("NOT_EQUALS", 274),
    ("IDENT", Filter.IDENT.val), ("BETWEEN", Filter.BETWEEN.val), ("FIRST_P", Filter.FIRST_P.val),
    ("FORMAT", Filter.FORMAT.val), ("ILIKE", Filter.ILIKE.val), ("IN_P", Filter.IN_P.val),
    ("JSON", Filter.JSON.val), ("LAST_P", Filter.LAST_P.val), ("LIKE", Filter.LIKE.val),
    ("NOT", Filter.NOT.val), ("NULLS_P", Filter.NULLS_P.val),
    ("ORDINALITY", Filter.ORDINALITY.val), ("SIMILAR", Filter.SIMILAR.val),
    ("TIME", Filter.TIME.val), ("UESCAPE", Filter.UESCAPE.val), ("WITH", Filter.WITH.val),
    ("WITHOUT", Filter.WITHOUT.val), ("FORMAT_LA", Filter.FORMAT_LA.val),
    ("NOT_LA", Filter.NOT_LA.val), ("NULLS_LA", Filter.NULLS_LA.val),
    ("WITH_LA", Filter.WITH_LA.val), ("WITHOUT_LA", Filter.WITHOUT_LA.val)],
    Kwlist.tokens[t.2 - 258]? = some t.1 := by
  decide +kernel

end ScanL
