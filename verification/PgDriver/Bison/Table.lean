/-
The arrays of a parser that Bison made, and the command that reads them.

`bison_tables "tables.rs"` reads the file that `cargo xtask gen-grammar` writes, when
Lean compiles the command, and defines each of its arrays and numbers under their names.
It accepts the syntax of that file and fails on anything else.

An array is one number, so that Lean's kernel looks an entry up with arithmetic on big
numbers, which is fast, and never builds a list of 123,832 entries.
-/
module
public import Lean
public meta import Lean
public section
open Lean Elab Command

namespace Bison

/-- An array of integers as one number: entry `i` is the `width` bits from bit
`width * i` on, less `bias`. -/
structure Table where
  size : Nat
  width : Nat
  bias : Nat
  packed : Nat

/-- The bits of entry `i`. -/
@[expose] def Table.digit (t : Table) (i : Nat) : Nat :=
  (t.packed >>> (t.width * i)) % 2 ^ t.width

@[expose] def Table.entry (t : Table) (i : Nat) : Int := (t.digit i : Int) - t.bias

/-- `t[i]` in C. A read outside of the array, which C leaves undefined, is `none`. -/
@[expose] def Table.get? (t : Table) (i : Int) : Option Int :=
  if 0 ≤ i ∧ i < t.size then some (t.entry i.toNat) else none

/-- The number with the digits `xs[lo..hi]` in base `2 ^ width`. -/
meta partial def pack (width : Nat) (xs : Array Nat) (lo : Nat := 0) (hi : Nat := xs.size) :
    Nat :=
  if hi ≤ lo then 0
  else if hi = lo + 1 then xs[lo]!
  else
    let mid := (lo + hi) / 2
    pack width xs lo mid ||| (pack width xs mid hi <<< (width * (mid - lo)))

namespace Read

/-- `u16` and the like: the width, and the bias that makes every value of the type a
natural number. -/
meta def typeOf? (ty : String) : Option (Nat × Nat) :=
  match ty with
  | "u8" => some (8, 0)
  | "u16" => some (16, 0)
  | "i16" => some (16, 2 ^ 15)
  | "i32" => some (32, 2 ^ 31)
  | _ => none

/-- An array of tables.rs, as it is written. -/
meta structure Arr where
  name : String
  doc : String
  width : Nat
  bias : Nat
  entries : Array Int

/-- What tables.rs holds. -/
meta structure File where
  arrays : Array Arr := #[]
  numbers : Array (String × String × Int) := #[]

/-- The numbers of a line, each with a comma after it. -/
meta def row (line : String) : Option (List Int) :=
  match (line.splitOn ",").reverse with
  | last :: rest =>
    if last.trimAscii.isEmpty then rest.reverse.mapM fun w => w.trimAscii.toString.toInt? else none
  | [] => none

/-- Read tables.rs, line by line. -/
meta def file (text : String) : Except String File := do
  let mut f : File := {}
  let mut current : Option (Arr × Nat) := none
  let mut doc := ""
  for line in text.splitOn "\n" do
    if let some (a, size) := current then
      if line = "];" then
        unless a.entries.size = size do throw s!"{a.name} has {a.entries.size} entries, not {size}"
        unless a.entries.all fun x => 0 ≤ x + a.bias ∧ x + a.bias < 2 ^ a.width do
          throw s!"{a.name} has an entry outside of its type"
        f := { f with arrays := f.arrays.push a }
        current := none
      else
        let some xs := row line | throw s!"not a row of {a.name}: '{line}'"
        current := some ({ a with entries := a.entries ++ xs.toArray }, size)
    else if line.isEmpty then doc := ""
    else if line.startsWith "/// " then doc := doc ++ (if doc.isEmpty then "" else "\n") ++ line.drop 4
    else if line.startsWith "//" then pure ()
    else
      -- `pub static NAME: [i16; 734] = [` or `pub const NAME: u16 = 931;`
      match line.splitOn " " with
      | ["pub", "static", name, ty, size, "=", "["] =>
        let some (width, bias) := typeOf? ((ty.drop 1).dropEnd 1).toString
          | throw s!"not a type: '{line}'"
        let some size := (size.dropEnd 1).toNat? | throw s!"not a size: '{line}'"
        unless ty = "[" ++ ((ty.drop 1).dropEnd 1).toString ++ ";" do throw s!"not an array: '{line}'"
        current := some (⟨(name.dropEnd 1).toString, doc, width, bias, #[]⟩, size)
      | ["pub", "const", name, _, "=", value] =>
        unless value.startsWith "\"" do
          let some n := (value.dropEnd 1).toString.toInt? | throw s!"not a number: '{line}'"
          f := { f with numbers := f.numbers.push ((name.dropEnd 1).toString, doc, n) }
      | "pub" :: "const" :: _ :: "&str" :: _ => pure ()
      | _ => throw s!"not expected: '{line}'"
      doc := ""
  if let some (a, _) := current then throw s!"{a.name} does not end"
  return f

/-- Define `name` as the closed term `value`, with this documentation. There is no code
for it: compiling numbers of a million bits takes Lean minutes. -/
meta def define (name : Name) (type value : Expr) (doc : String) : CommandElabM Unit :=
  liftCoreM do
    addDecl (forceExpose := true) (.defnDecl {
      name, levelParams := [], type, value, hints := .abbrev, safety := .safe })
    modifyEnv (addNoncomputable · name)
    addDocStringCore name doc

meta def Arr.table (a : Arr) : Table :=
  ⟨a.entries.size, a.width, a.bias, pack a.width (a.entries.map fun x => (x + (a.bias : Int)).toNat)⟩

meta def tableExpr (t : Table) : Expr :=
  mkApp4 (.const ``Table.mk []) (mkRawNatLit t.size) (mkRawNatLit t.width) (mkRawNatLit t.bias)
    (mkRawNatLit t.packed)

/-- The path of a string literal of a command, which is relative to the Lean file. -/
meta def path (stx : Syntax) : CommandElabM System.FilePath := do
  let some p := stx.isStrLit? | throwUnsupportedSyntax
  return (System.FilePath.mk (← getFileName)).parent.getD "." / p

end Read

/-- `bison_tables "tables.rs"`: see the top of this file. The path is relative to the
Lean file. -/
syntax (name := bisonTables) "bison_tables " str : command

@[command_elab bisonTables] meta def elabBisonTables : CommandElab := fun stx => do
  let f ← match Read.file (← IO.FS.readFile (← Read.path stx[1])) with
    | .ok f => pure f
    | .error e => throwErrorAt stx e
  let ns ← getCurrNamespace
  for a in f.arrays do
    Read.define (ns ++ Name.mkSimple a.name) (.const ``Table []) (Read.tableExpr a.table) a.doc
  for (name, doc, n) in f.numbers do
    Read.define (ns ++ Name.mkSimple name) (.const ``Int []) (toExpr n) doc

end Bison
