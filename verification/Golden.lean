/-
Run the specifications on PostgreSQL's own output.

    lake env lean --run Golden.lean FILE...

The files are golden files, whose expected lines PostgreSQL wrote, and a file's name says
what runs on each of its `INPUT` lines:

* `core_yylex*`: `ScanL.core_yylex` over the whole input, and `base_yylex*`:
  `ScanL.Filter.base_yylex`. The tokens are printed and compared as
  crates/pg-lexer/tests/golden/README.md says.
* `parse*` (crates/pg-parser) and `node_text*` (crates/pg-node-text), whose lines are what
  `raw_parser` gives: `Recognize.recognize`, which is its automaton without its actions. It
  has to accept what `raw_parser` accepts, and to give each error that is not an action's.

It is a test of the specifications, which are written by hand: the Rust code is not run.
-/
import PgLexer.Spec.Filter
import PgLexer.Spec.Scan
import PgDriver.Spec.Recognize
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

def hex (b : Nat) : String :=
  "\\x" ++ (if b < 16 then "0" else "") ++ String.ofList (Nat.toDigits 16 b)

def quoted (s : List U8) : String := Id.run do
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
  else if code < 256 then s!"'{hex code}'"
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

/-! ### Running the scanner -/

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

/-! ### Running the parser -/

/-- The tables that the driver is compiled with. `Pg18.tables` has the same, made by the same
reader, but as definitions that only Lean's kernel evaluates. -/
def tables : IO Yacc.Tables := do
  let path := "../crates/pg-grammar-tables/generated/pg18/tables.rs"
  let f ← match Bison.Read.file (← IO.FS.readFile path) with
    | .ok f => pure f
    | .error e => throw <| .userError s!"{path}: {e}"
  let array (n : String) : IO Bison.Table := match f.arrays.find? (·.name = n) with
    | some a => pure a.table
    | none => throw <| .userError s!"{path}: no {n}"
  let number (n : String) : IO Int := match f.numbers.find? (·.1 = n) with
    | some x => pure x.2.2
    | none => throw <| .userError s!"{path}: no {n}"
  return {
    YYFINAL := ← number "YYFINAL", YYLAST := ← number "YYLAST"
    YYNTOKENS := ← number "YYNTOKENS", YYNSTATES := ← number "YYNSTATES"
    YYMAXUTOK := ← number "YYMAXUTOK"
    YYPACT_NINF := ← number "YYPACT_NINF", YYTABLE_NINF := ← number "YYTABLE_NINF"
    yytranslate := ← array "YYTRANSLATE", yypact := ← array "YYPACT"
    yydefact := ← array "YYDEFACT", yypgoto := ← array "YYPGOTO"
    yydefgoto := ← array "YYDEFGOTO", yytable := ← array "YYTABLE"
    yycheck := ← array "YYCHECK", yyr1 := ← array "YYR1", yyr2 := ← array "YYR2" }

def verdict (T : Yacc.Tables) (cfg : config.LexConfig) (input : List UInt8) : String :=
  let src := cstring (ofBytes input)
  match Recognize.recognize T cfg none src with
  | none => "the specification gives no answer"
  | some (.ok (), _) => "OK"
  | some (.error e, _) => message src "ERROR" e.sqlstate e.message e.detail e.hint e.position

/-- Does `raw_parser`'s line agree with a verdict? An action may raise an error on what the
automaton accepts, and its error is not a syntax error. -/
def agrees (expected verdict : String) : Bool :=
  if expected.startsWith "ERROR " then
    expected = verdict || (verdict = "OK" && !expected.startsWith "ERROR 42601 \"syntax error")
  else verdict = "OK"

/-! ### The files -/

def lines (b : ByteArray) : Array (List UInt8) := Id.run do
  let mut out := #[]
  let mut start := 0
  for i in [0:b.size] do
    if b.get! i = 10 then
      out := out.push (b.extract start i).toList
      start := i + 1
  if start < b.size then out := out.push (b.extract start b.size).toList
  return out

/-- What a file's cases run, and how its lines are compared. -/
def kind (T : Yacc.Tables) (path : System.FilePath) :
    IO ((config.LexConfig → List UInt8 → String) × (String → String → Bool)) := do
  let n := path.fileName.getD ""
  if n.startsWith "core_yylex" then return (dump false, (· = ·))
  if n.startsWith "base_yylex" then return (dump true, (· = ·))
  if n.startsWith "parse" || n.startsWith "node_text" then return (verdict T, agrees)
  throw <| .userError s!"{path}: the name says nothing that runs"

def file (T : Yacc.Tables) (path : System.FilePath) : IO (Nat × Nat) := do
  let (run, same) ← kind T path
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
    let got := run cfg input
    cases := cases + 1
    unless same expected got do
      differences := differences + 1
      IO.println s!"{path}:{i + 1}: {String.fromUTF8! ⟨line.toArray⟩}\n  PostgreSQL    {expected}\n  specification {got}"
  return (cases, differences)

end Golden

def main (args : List String) : IO UInt32 := do
  let T ← Golden.tables
  let mut bad := false
  for arg in args do
    let (cases, differences) ← Golden.file T arg
    IO.println s!"{arg}: {cases} cases, {differences} differ"
    if differences > 0 ∨ cases = 0 then bad := true
  return if bad ∨ args.isEmpty then 1 else 0
