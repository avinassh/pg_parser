/-
The functions that Aeneas has no body for, as FunsExternal_Template.lean lists
them. Everything here is written by hand and trusted.
-/
module
public import Aeneas
public import PgLexer.Spec.Kwlist
public import PgKeywords.Code.Types
@[expose] public section
open Aeneas Aeneas.Std Result

/-- `u16::try_from(x)`, of an `i32` -/
@[rust_fun
  "core::convert::num::{core::convert::TryFrom<u16, i32, core::num::error::TryFromIntError>}::try_from"]
def U16.Insts.CoreConvertTryFromI32TryFromIntError.try_from (x : Std.I32) :
    Result (core.result.Result Std.U16 core.num.error.TryFromIntError) :=
  if 0 ≤ x.val ∧ x.val < 2 ^ 16 then ok (.Ok ⟨BitVec.ofNat _ x.val.toNat⟩) else ok (.Err ())

/-- `usize::try_from(x)`, of an `i32`: a `usize` has 32 bits or 64. -/
@[rust_fun
  "core::convert::num::ptr_try_from_impls::{core::convert::TryFrom<usize, i32, core::num::error::TryFromIntError>}::try_from"]
def Usize.Insts.CoreConvertTryFromI32TryFromIntError.try_from (x : Std.I32) :
    Result (core.result.Result Std.Usize core.num.error.TryFromIntError) :=
  if 0 ≤ x.val then ok (.Ok ⟨BitVec.ofNat _ x.val.toNat⟩) else ok (.Err ())

/-- `Result::ok` -/
@[rust_fun "core::result::{core::result::Result<@T, @E>}::ok"]
def core.result.Result.ok {T : Type _} {E : Type _} (r : core.result.Result T E) :
    Result (Option T) :=
  match r with
  | .Ok v => _root_.Aeneas.Std.Result.ok (some v)
  | .Err _ => _root_.Aeneas.Std.Result.ok none

/-- Aeneas models a `str` as its bytes, so `as_bytes` is the identity. -/
@[rust_fun "core::str::{str}::as_bytes"]
def core.str.Str.as_bytes (s : Str) : Result (Slice Std.U8) := ok s

/-- `<[u8]>::eq_ignore_ascii_case`: equal, once A to Z are in lower case. -/
@[rust_fun "core::slice::ascii::{[u8]}::eq_ignore_ascii_case"]
def core.slice.ascii.SliceU8.eq_ignore_ascii_case (a b : Slice Std.U8) : Result Bool :=
  ok ((a.val.map (·.val)).map Kwlist.fold == (b.val.map (·.val)).map Kwlist.fold)
