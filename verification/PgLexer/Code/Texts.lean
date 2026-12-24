/-
The texts of PostgreSQL's errors and notices, for running the specification.

In the proofs the functions of `pg_lexer::diag` are opaque: `FunsExternal.lean`
declares them, and nothing is known of what they return. `Golden.lean` runs the
specification and compares it with PostgreSQL's output, where the texts matter, so
there the functions below run in their place (`implemented_by`). The kernel does not
look at them, so no theorem depends on them.

`mbutils.c`, `mcxt.c` and `scansup.c` are those of vendor/postgres/pg18.
-/
module
public import Aeneas
public import PgLexer.Code.Types
public section
open Aeneas Aeneas.Std pg_lexer

namespace Diag.Run

def bytes (s : List U8) : ByteArray := ⟨(s.map fun b => UInt8.ofNat b.val).toArray⟩

/-- `pg_utf_mblen` (wchar.c L556-L577) -/
def mblen (lead : Nat) : Nat :=
  if lead < 0x80 then 1 else if lead / 0x20 = 0b110 then 2 else if lead / 0x10 = 0b1110 then 3
  else if lead / 0x08 = 0b11110 then 4 else 1

/-- The text of bytes that need not be UTF-8: U+FFFD for a byte that starts no
character. -/
def lossy : List U8 → String
  | [] => ""
  | b :: rest =>
    let n := mblen b.val
    match String.fromUTF8? (bytes ((b :: rest).take n)) with
    | some c => c ++ lossy (rest.drop (n - 1))
    | none => "\uFFFD" ++ lossy rest
termination_by s => s.length

def sqlstate (s : String) : diag.SqlState :=
  Std.Array.make 5#usize
    ((s.toUTF8.toList.map fun b => (⟨BitVec.ofNat 8 b.toNat⟩ : U8)).take 5 ++
      List.replicate (5 - min 5 s.toUTF8.toList.length) 0#u8)
    (by simp)

def error (code message : String) : diag.PgError := ⟨sqlstate code, message, none, none, none, 0#u16⟩

/-- `report_invalid_encoding_int(PG_UTF8, mbstr, mblen, len)` (mbutils.c) -/
def invalidEncoding (mbstr : List U8) (mblen : Nat) : diag.PgError :=
  let hex (b : U8) : String :=
    let digits := String.ofList (Nat.toDigits 16 b.val)
    "0x" ++ (if b.val < 16 then "0" else "") ++ digits
  error "22021" ("invalid byte sequence for encoding \"UTF8\": " ++
    String.intercalate " " ((mbstr.take (min mblen 8)).map hex))

def invalidByteSequence (rest : List U8) : diag.PgError :=
  invalidEncoding rest (match rest with | [] => rest.length | b :: _ => mblen b.val)

/-- `scanner_errposition(location)` (scan.l L1137-L1148): `pg_mbstrlen_with_len`
(mbutils.c L1183-L1198) walks the characters up to `location`, and `pg_mblen_with_len`
(L1106-L1121) raises an error for one that goes on after it. -/
def errposition (source : List U8) (location : Int) :
    core.result.Result (Option U32) diag.PgError :=
  if location < 0 then .Ok none
  else
    let rec walk (rest : List U8) (limit fuel : Nat) : Option diag.PgError :=
      match rest, fuel with
      | b :: _, fuel + 1 =>
        if limit = 0 then none
        else if mblen b.val > limit then some (invalidEncoding (rest.take limit) (mblen b.val))
        else walk (rest.drop (mblen b.val)) (limit - mblen b.val) fuel
      | _, _ => none
    match walk source location.toNat source.length with
    | none => .Ok (some ⟨BitVec.ofNat 32 location.toNat⟩)
    | some e => .Err e

/-- `scanner_yyerror(message, yyscanner)` (scan.l L1222-L1243) -/
def yyerror (site : site.Site) (source : List U8) (message : Str) (location match_end : Nat) :
    diag.PgError :=
  let loc := (source.take match_end).drop location
  let text := lossy (Slice.val message) ++
    if loc.isEmpty then " at end of input" else " at or near \"" ++ lossy loc ++ "\""
  match errposition source location with
  | .Ok position => ⟨sqlstate "42601", text, none, none, position, site⟩
  | .Err e => e

/-- `MemoryContextSizeFailure` (mcxt.c L1178-L1181) -/
def sizeFailure (size : Nat) : diag.PgError :=
  error "XX000" s!"invalid memory alloc request size {size}"

/-- `palloc(slen + 2)` (scan.l L1272) -/
def inputTooLong (len : Nat) : diag.PgError := sizeFailure (len + 2)

/-- `repalloc` of `literalbuf` (scan.l L1310-L1338) -/
def literalTooLong : diag.PgError := sizeFailure (2 ^ 30)

/-- The NOTICE of `truncate_identifier` (scansup.c L99-L103) -/
def truncationNotice (text : List U8) (len : Nat) : core.result.Result diag.Notice diag.PgError :=
  .Ok ⟨.Notice, sqlstate "42622",
    s!"identifier \"{lossy text}\" will be truncated to \"{lossy (text.take len)}\"", none, none,
    none, 0#u16⟩

end Diag.Run
