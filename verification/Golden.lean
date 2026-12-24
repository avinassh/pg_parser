/-
Run the specification on PostgreSQL's own output.

    lake env lean --run Golden.lean FILE...

The files are in the format of crates/pg-lexer/tests/golden/README.md. For each
`INPUT` line this runs `ScanL.core_yylex`, or `ScanL.Filter.base_yylex` when the
file's name starts with `base_yylex`, over the whole input, prints the tokens as
that file does, and compares with the expected line, which PostgreSQL wrote. It is
a test of the specification, which is written by hand: the Rust code is not run.
-/
import PgLexer.Spec.Filter
import PgLexer.Spec.Scan
open Aeneas Aeneas.Std pg_lexer ScanL

namespace Golden

def ofBytes (b : List UInt8) : List U8 := b.map fun b => ⟨BitVec.ofNat 8 b.toNat⟩

/-! ### Reading a case -/

/-- `pg_lexer::dump::read_quoted`: the bytes of a quoted string at the start of `s`,
and what follows its closing quote. -/
partial def readQuoted (s : List UInt8) : Option (List UInt8 × List UInt8) :=
  let rec go (s : List UInt8) (acc : Array UInt8) : Option (List UInt8 × List UInt8) :=
    let hex (c : UInt8) : Nat := digitVal ⟨BitVec.ofNat 8 c.toNat⟩
    match s with
    | 34 :: rest => some (acc.toList, rest)                                          -- "
    | 92 :: 110 :: rest => go rest (acc.push 10)                                     -- \n
    | 92 :: 116 :: rest => go rest (acc.push 9)                                      -- \t
    | 92 :: 120 :: a :: b :: rest => go rest (acc.push (UInt8.ofNat (hex a * 16 + hex b)))
    | 92 :: c :: rest => if c = 34 ∨ c = 92 then go rest (acc.push c) else none
    | c :: rest => go rest (acc.push c)
    | [] => none
  match s with
  | 34 :: s => go s #[]
  | _ => none

def setting (cfg : config.LexConfig) (s : String) : Except String config.LexConfig :=
  match s with
  | "" => .ok cfg
  | "standard_conforming_strings=on" => .ok { cfg with standard_conforming_strings := true }
  | "standard_conforming_strings=off" => .ok { cfg with standard_conforming_strings := false }
  | "escape_string_warning=on" => .ok { cfg with escape_string_warning := true }
  | "escape_string_warning=off" => .ok { cfg with escape_string_warning := false }
  | "backslash_quote=on" => .ok { cfg with backslash_quote := .On }
  | "backslash_quote=off" => .ok { cfg with backslash_quote := .Off }
  | "backslash_quote=safe_encoding" => .ok { cfg with backslash_quote := .SafeEncoding }
  | s => .error s!"unknown setting: {s}"

/-- PostgreSQL's defaults -/
def defaults : config.LexConfig :=
  { standard_conforming_strings := true, escape_string_warning := true,
    backslash_quote := .SafeEncoding }

/-! ### Printing a run, as `pg_lexer::dump` does -/

def quoted (s : List U8) : String := Id.run do
  let hex (b : Nat) : String := "\\x" ++ (if b < 16 then "0" else "") ++ String.ofList (Nat.toDigits 16 b)
  let mut out := "\""
  let mut rest := s
  while !rest.isEmpty do
    let b := (rest.headD 0#u8).val
    let n := Diag.Run.mblen b
    match String.fromUTF8? (Diag.Run.bytes (rest.take n)) with
    | some c =>
      out := out ++ (if b = 34 then "\\\"" else if b = 92 then "\\\\" else if b = 10 then "\\n"
        else if b = 9 then "\\t" else if b < 0x20 ∨ b = 0x7f then hex b else c)
      rest := rest.drop n
    | none =>
      out := out ++ hex b
      rest := rest.drop 1
  return out ++ "\""

def tokenName (code : Nat) : String :=
  if code = 0 then "EOF"
  else if 0x20 < code ∧ code < 0x7f then s!"'{Char.ofNat code}'"
  else if code < 256 then "'\\x" ++ String.ofList (Nat.toDigits 16 code) ++ "'"
  else (Kwlist.tokens[code - 258]?).getD "?"

def token (t : Tok) : String :=
  s!"{tokenName t.code.val}@{t.yylloc}..{t.pos}" ++
  match t.val with
  | .none => ""
  | .int i => s!" i={i}"
  | .str s => " s=" ++ quoted s
  | .keyword id =>
    " k=" ++ quoted (((Kwlist.entries[id.val]?).getD ([], 0, 0, false)).1.map
      fun b => ⟨BitVec.ofNat 8 b⟩)

/-- The number of the character at a byte offset, from 1; 0 without one. -/
def cursor (src : List U8) : Option U32 → Nat
  | none => 0
  | some p => ((src.take p.val).filter fun b => b.val / 0x40 ≠ 0b10).length + 1

def text (s : String) : String := quoted (ofBytes s.toUTF8.toList)

def message (src : List U8) (level : String) (code : diag.SqlState) (msg : String)
    (detail hint : Option String) (position : Option U32) : String :=
  level ++ " " ++ Diag.Run.lossy code.val ++ " " ++ text msg ++ s!" cursor={cursor src position}" ++
    ((detail.map fun d => " detail=" ++ text d).getD "") ++
    ((hint.map fun h => " hint=" ++ text h).getD "")

/-! ### Running a case -/

/-- What is printed of a run: its tokens and its error, and its notices. -/
structure Run where
  items : Array String := #[]
  notices : Array diag.Notice := #[]

def Run.item (r : Run) (s : String) : Run := { r with items := r.items.push s }

def Run.error (r : Run) (src : List U8) (e : diag.PgError) : Run :=
  r.item (message src "ERROR" e.sqlstate e.message e.detail e.hint e.position)

partial def core (c : Ctx) (pos : Nat) (r : Run) : Option Run := do
  let o ← core_yylex c pos
  let r := { r with notices := r.notices ++ o.notices.toArray }
  match o.result with
  | .Err e => some (r.error c.src e)
  | .Ok t =>
    if t.code.val = 0 then some (r.item (token t)) else core c t.pos (r.item (token t))

partial def filtered (c : Ctx) (st : Filter.State) (r : Run) : Option Run := do
  let o ← Filter.base_yylex c.src (core_yylex c) st
  let r := { r with notices := r.notices ++ o.notices.toArray }
  match o.result with
  | .Err e => some (r.error c.src e)
  | .Ok (t, st) =>
    if t.code.val = 0 then some (r.item (token t)) else filtered c st (r.item (token t))

def dump (base : Bool) (cfg : config.LexConfig) (input : List UInt8) : String :=
  let c : Ctx := ⟨cfg, cstring (ofBytes input)⟩
  match if base then filtered c (Filter.State.init none) {} else core c 0 {} with
  | none => "the specification gives no answer"
  | some r => " ".intercalate (r.items ++ r.notices.map fun n =>
      message c.src (match n.severity with | .Notice => "NOTICE" | .Warning => "WARNING")
        n.sqlstate n.message n.detail n.hint n.position).toList

def lines (b : ByteArray) : Array (List UInt8) := Id.run do
  let mut out := #[]
  let mut start := 0
  for i in [0:b.size] do
    if b.get! i = 10 then
      out := out.push (b.extract start i).toList
      start := i + 1
  if start < b.size then out := out.push (b.extract start b.size).toList
  return out

def file (path : System.FilePath) : IO (Nat × Nat) := do
  let base := (path.fileName.getD "").startsWith "base_yylex"
  let ls := lines (← IO.FS.readBinFile path)
  let mut cases := 0
  let mut differences := 0
  for i in [0:ls.size] do
    let line := ls[i]!
    unless "INPUT ".toUTF8.toList.isPrefixOf line do continue
    let some (input, rest) := readQuoted (line.drop 6)
      | throw <| .userError s!"{path}:{i + 1}: not a quoted input"
    let mut cfg := defaults
    for s in (String.fromUTF8! ⟨rest.toArray⟩).splitOn " " do
      match setting cfg s with
      | .ok c => cfg := c
      | .error e => throw <| .userError s!"{path}:{i + 1}: {e}"
    let expected := String.fromUTF8! ⟨((ls[i + 1]?.getD []).drop 2).toArray⟩
    let got := dump base cfg input
    cases := cases + 1
    if got ≠ expected then
      differences := differences + 1
      IO.println s!"{path}:{i + 1}: {String.fromUTF8! ⟨line.toArray⟩}\n  PostgreSQL    {expected}\n  specification {got}"
  return (cases, differences)

end Golden

def main (args : List String) : IO UInt32 := do
  let mut bad := false
  for arg in args do
    let (cases, differences) ← Golden.file arg
    IO.println s!"{arg}: {cases} cases, {differences} differ"
    if differences > 0 ∨ cases = 0 then bad := true
  return if bad ∨ args.isEmpty then 1 else 0
