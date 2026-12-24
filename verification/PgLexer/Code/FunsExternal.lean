/-
Models of the functions that `Funs.lean` calls and Aeneas did not translate.
Everything here is trusted: the proofs hold for the Rust code as far as these
definitions say what the Rust functions do. `FunsExternal_Template.lean` is
Aeneas's list of them; `scripts/translate.sh` rewrites it, so a function that
is new there is a function that needs a model here.

There are no axioms. A function that formats text is an `opaque` function of
its arguments: nothing is assumed about its result but that it depends on
those arguments alone, and that the call returns. (`implemented_by` says what
runs in its place when `Golden.lean` runs the specification. The proofs do not
see it.)
-/
module
public import Aeneas
public import PgLexer.Code.Texts
public import PgLexer.Spec.Kwlist
@[expose] public section
open Aeneas Aeneas.Std Result ControlFlow Error
set_option linter.dupNamespace false
set_option linter.unusedVariables false
open pg_lexer

/-! ### `core` and `alloc` -/

@[rust_fun "core::convert::num::{core::convert::From<i64, u32>}::from"]
def I64.Insts.CoreConvertFromU32.from (x : Std.U32) : Result Std.I64 :=
  ok (UScalar.hcast .I64 x)

/-- `<&[T]>::default()` is the empty slice. -/
@[rust_fun "core::slice::{core::default::Default<&'0 [@T]>}::default"]
def Shared0Slice.Insts.CoreDefaultDefault.default (T : Type _) : Result (Slice T) :=
  ok (Slice.from [] (by simp))

/-- `<[T]>::get_mut(start..)`. This replaces Aeneas's own model
(`Aeneas.Std.core.slice.index.SliceIndexRangeFromUsizeSlice.get_mut`), which
writes the part back as `new ++ s.drop start` where Rust gives
`s.take start ++ new`. It is that library's model of `index_mut(start..)`,
which is right. -/
def pg_lexer.core.slice.index.SliceIndexRangeFromUsizeSlice.get_mut {T : Type _}
    (r : Aeneas.Std.core.ops.range.RangeFrom Std.Usize) (s : Slice T) :
    Result (Option (Slice T) × (Option (Slice T) → Slice T)) :=
  if r.start ≤ s.length then
    ok (some (s.drop r.start), fun s' =>
      match s' with
      | none => s
      | some s' => .from (s.val.setSlice! r.start s') (by simp))
  else ok (none, fun _ => s)

/-- `Funs.lean` is in the namespace `pg_lexer`, so this is the instance that it
uses. -/
@[reducible]
def pg_lexer.core.slice.index.SliceIndexRangeFromUsizeSlice (T : Type _) :
    Aeneas.Std.core.slice.index.SliceIndex (Aeneas.Std.core.ops.range.RangeFrom Std.Usize)
      (Slice T) (Slice T) :=
  { Aeneas.Std.core.slice.index.SliceIndexRangeFromUsizeSlice T with
    get_mut := pg_lexer.core.slice.index.SliceIndexRangeFromUsizeSlice.get_mut }

/-- Aeneas models a `str` as its bytes, so `as_bytes` is the identity. -/
@[rust_fun "core::str::{str}::as_bytes"]
def core.str.Str.as_bytes (s : Str) : Result (Slice Std.U8) := ok s

@[rust_fun "core::str::{str}::get"]
def core.str.Str.get {I : Type _} {Clause0_Output : Type _}
    (inst : core.slice.index.SliceIndex I Str Clause0_Output) (s : Str) (i : I) :
    Result (Option Clause0_Output) :=
  inst.get i s

/-- `str::is_char_boundary`: `i` is the end of `s`, or the offset of a byte that
does not continue a character (`0b10xx_xxxx`). -/
def Str.isCharBoundary (s : Str) (i : Nat) : Bool :=
  match (Slice.val s)[i]? with
  | none => i == (Slice.val s).length
  | some b => !(0x80 ≤ b.val && b.val < 0xC0)

/-- `s.get(..end)`: `None` past the end or inside a character. -/
@[rust_fun
  "core::str::traits::{core::slice::index::SliceIndex<core::ops::range::RangeTo<usize>, str, str>}::get"]
def core.ops.range.RangeToUsize.Insts.CoreSliceIndexSliceIndexStrStr.get
    (r : core.ops.range.RangeTo Std.Usize) (s : Str) : Result (Option Str) :=
  if Str.isCharBoundary s r.end.val then
    ok (some (Slice.from ((Slice.val s).take r.end.val)
      (by have := Slice.property s; simp only [List.length_take]; scalar_tac)))
  else ok none

/-! The other methods of `SliceIndex<str> for RangeTo<usize>` come with the trait
and are never called. -/

@[rust_fun
  "core::str::traits::{core::slice::index::SliceIndex<core::ops::range::RangeTo<usize>, str, str>}::index_mut"]
opaque core.ops.range.RangeToUsize.Insts.CoreSliceIndexSliceIndexStrStr.index_mut :
  core.ops.range.RangeTo Std.Usize → Str → Result (Str × (Str → Str))

@[rust_fun
  "core::str::traits::{core::slice::index::SliceIndex<core::ops::range::RangeTo<usize>, str, str>}::index"]
opaque core.ops.range.RangeToUsize.Insts.CoreSliceIndexSliceIndexStrStr.index :
  core.ops.range.RangeTo Std.Usize → Str → Result Str

@[rust_fun
  "core::str::traits::{core::slice::index::SliceIndex<core::ops::range::RangeTo<usize>, str, str>}::get_unchecked_mut"]
opaque core.ops.range.RangeToUsize.Insts.CoreSliceIndexSliceIndexStrStr.get_unchecked_mut :
  core.ops.range.RangeTo Std.Usize → MutRawPtr Str → Result (MutRawPtr Str)

@[rust_fun
  "core::str::traits::{core::slice::index::SliceIndex<core::ops::range::RangeTo<usize>, str, str>}::get_unchecked"]
opaque core.ops.range.RangeToUsize.Insts.CoreSliceIndexSliceIndexStrStr.get_unchecked :
  core.ops.range.RangeTo Std.Usize → ConstRawPtr Str → Result (ConstRawPtr Str)

@[rust_fun
  "core::str::traits::{core::slice::index::SliceIndex<core::ops::range::RangeTo<usize>, str, str>}::get_mut"]
opaque core.ops.range.RangeToUsize.Insts.CoreSliceIndexSliceIndexStrStr.get_mut :
  core.ops.range.RangeTo Std.Usize → Str → Result ((Option Str) × (Option Str → Str))

/-- The text of a `str` as Lean's own string. A Rust `str` is valid UTF-8, so
the replacement text is never taken. -/
def Str.toText (s : Str) : String :=
  let bytes := (Slice.val s).map (fun b => UInt8.ofNat b.val)
  (String.fromUTF8? ⟨bytes.toArray⟩).getD ""

@[rust_fun
  "alloc::string::{core::convert::From<alloc::string::String, &'0 str>}::from"]
def alloc.string.String.Insts.CoreConvertFromShared0Str.from (s : Str) : Result String :=
  ok (Str.toText s)

@[rust_fun "alloc::vec::{alloc::vec::Vec<@T>}::truncate"]
def alloc.vec.Vec.truncate {T : Type _} (A : Type _) (v : alloc.vec.Vec T) (len : Std.Usize) :
    Result (alloc.vec.Vec T) :=
  ok (alloc.vec.Vec.from (v.val.take len.val)
    (by have := v.property; simp only [List.length_take]; scalar_tac))

/-! ### Errors and notices (`pg_lexer::diag`)

`crates/pg-lexer/src/diag.rs` builds the texts that PostgreSQL's elog.c
builds. A proof that the scanner raises the right error is a proof that it
calls the right one of these with the right arguments. -/

instance : Inhabited diag.PgError :=
  ⟨⟨Std.Array.make 5#usize (List.replicate 5 0#u8), "", none, none, none, 0#u16⟩⟩

instance : Inhabited diag.Notice :=
  ⟨⟨.Notice, Std.Array.make 5#usize (List.replicate 5 0#u8), "", none, none, none, 0#u16⟩⟩

instance {α : Type} : Inhabited (core.result.Result α diag.PgError) := ⟨.Err default⟩

/-- `scanner_yyerror(site, source, message, location, match_end)`: scan.l's
`yyerror(message)` with `yylloc` at `location` and yytext's end at `match_end`. -/
@[implemented_by Diag.Run.yyerror]
opaque Diag.yyerror (site : site.Site) (source : List Std.U8) (message : Str)
  (location match_end : Nat) : diag.PgError

def diag.scanner_yyerror (site : site.Site) (source : Slice Std.U8) (message : Str)
    (location match_end : Std.U32) : Result diag.PgError :=
  ok (Diag.yyerror site source.val message location.val match_end.val)

/-- `errposition(source, location)`: the position for an error at `location`, or
the encoding error that computing it raises. -/
@[implemented_by Diag.Run.errposition]
opaque Diag.errposition (source : List Std.U8) (location : Int) :
  core.result.Result (Option Std.U32) diag.PgError

def diag.errposition (source : Slice Std.U8) (location : Std.I32) :
    Result (core.result.Result (Option Std.U32) diag.PgError) :=
  ok (Diag.errposition source.val location.val)

/-- `input_too_long(len)`: "invalid memory alloc request size", `len` + 2. -/
@[implemented_by Diag.Run.inputTooLong]
opaque Diag.inputTooLong (len : Nat) : diag.PgError

def diag.input_too_long (len : Std.Usize) : Result diag.PgError :=
  ok (Diag.inputTooLong len.val)

/-- `literal_too_long()`: "invalid memory alloc request size 1073741824". -/
@[implemented_by Diag.Run.literalTooLong]
opaque Diag.literalTooLong : diag.PgError

def diag.literal_too_long : Result diag.PgError := ok Diag.literalTooLong

/-- `truncation_notice(text, len)`: the NOTICE of scansup.c's
`truncate_identifier`, or the error that building it raises. -/
@[implemented_by Diag.Run.truncationNotice]
opaque Diag.truncationNotice (text : List Std.U8) (len : Nat) :
  core.result.Result diag.Notice diag.PgError

def diag.truncation_notice (text : Slice Std.U8) (len : Std.Usize) :
    Result (core.result.Result diag.Notice diag.PgError) :=
  ok (Diag.truncationNotice text.val len.val)

/-- `error_at(site, code, message, location)` only puts its arguments together. -/
def diag.error_at {T0 : Type _} (inst : core.convert.Into T0 String) (site : site.Site)
    (code : diag.SqlState) (message : T0) (location : Option Std.U32) : Result diag.PgError := do
  let message ← inst.into message
  ok { sqlstate := code, message, detail := none, hint := none, position := location, site }

/-- `invalid_byte_sequence(rest)`: 22021, which lists the first bytes of `rest`. -/
@[implemented_by Diag.Run.invalidByteSequence]
opaque Diag.invalidByteSequence (rest : List Std.U8) : diag.PgError

def encoding.invalid_byte_sequence (rest : Slice Std.U8) : Result diag.PgError :=
  ok (Diag.invalidByteSequence rest.val)

/-! ### Keywords -/

/-- The Rust table's entry for one of kwlist.h (`Spec/Kwlist.lean`). -/
def Keywords.entry (e : Kwlist.Entry) : keywords.Keyword where
  «name» := Slice.from ((e.1.map fun b => ⟨BitVec.ofNat 8 b⟩).take 63)
    (Nat.le_trans (List.length_take_le _ _) (by scalar_tac))
  token := ⟨BitVec.ofNat 16 e.2.1⟩
  category := match e.2.2.1 with
    | 0 => .Unreserved
    | 1 => .ColName
    | 2 => .TypeFuncName
    | _ => .Reserved
  bare_label := e.2.2.2

/-- The keyword that `word` spells, and its index in kwlist.h. -/
def Keywords.lookup (word : List Std.U8) : Option (Std.U16 × keywords.Keyword) :=
  (Kwlist.lookup (word.map (·.val))).map fun e => (⟨BitVec.ofNat 16 e.1⟩, Keywords.entry e.2)

/-- `keywords::lookup_entry(word)`. Its body is a unit of its own, `PgKeywords`,
whose theorem `lookup_entry_spec` says this of it. -/
def keywords.lookup_entry (word : Slice Std.U8) :
    Result (Option (Std.U16 × keywords.Keyword)) :=
  ok (Keywords.lookup word.val)
