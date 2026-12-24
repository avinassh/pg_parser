/-
Read PostgreSQL's keywords and their token codes.

`kwlist_file "kwlist.h" "gram.y"` reads the two files when Lean compiles the
command, and defines `tokens`, the names of gram.y's `%token` declarations in their
order, and `entries`, the keywords in the order of kwlist.h, each with its token's
code. Bison numbers the tokens from 258 on in the order of their declarations. The
command fails on anything that it does not expect.
-/
module
public meta import Lean
public section
open Lean Elab Command

namespace Kwlist

/-- `text` without its C comments. -/
meta def stripComments (text : String) : String :=
  match text.splitOn "/*" with
  | [] => ""
  | first :: rest =>
    first ++ String.join (rest.map fun part => String.intercalate "*/" ((part.splitOn "*/").drop 1))

/-- The names that gram.y's `%token` declarations give, in their order. -/
meta def tokenNames (gram : String) : List String :=
  let decls := (gram.splitOn "\n%%\n").headD ""
  let decls := ((decls.splitOn "\n%}\n").getD 1 "")
  let parts := ((stripComments decls).splitOn "%token").drop 1
  parts.flatMap fun part =>
    let part := (part.splitOn "%").headD ""
    ((part.splitOn "\n").flatMap (·.splitOn "\t") |>.flatMap (·.splitOn " ")).filter fun w =>
      !w.isEmpty && !w.startsWith "<"

/-- `PG_KEYWORD("name", TOKEN, CATEGORY_KEYWORD, LABEL)` -/
meta def entry (line : String) : Option (String × String × String × String) :=
  match line.splitOn "\"" with
  | ["PG_KEYWORD(", name, rest] =>
    match rest.splitOn ", " with
    | ["", token, category, label] =>
      if label.trimAsciiEnd.toString.endsWith ")" then
        some (name, token, category, (label.trimAsciiEnd.toString.dropEnd 1).toString)
      else none
    | _ => none
  | _ => none

/-- `kwlist_file "kwlist.h" "gram.y"`: see the top of this file. The paths are
relative to the Lean file. -/
syntax (name := kwlistFile) "kwlist_file " str str : command

@[command_elab kwlistFile] meta def elabKwlistFile : CommandElab := fun stx => do
  let some kwlist := stx[1].isStrLit? | throwUnsupportedSyntax
  let some gram := stx[2].isStrLit? | throwUnsupportedSyntax
  let dir := (System.FilePath.mk (← getFileName)).parent.getD "."
  let names := tokenNames (← IO.FS.readFile (dir / gram))
  let mut entries : Array Term := #[]
  for line in (stripComments (← IO.FS.readFile (dir / kwlist))).splitOn "\n" do
    if line.trimAscii.isEmpty then continue
    let some (name, token, category, label) := entry line
      | throwErrorAt stx s!"not a keyword: '{line}'"
    let some code := names.idxOf? token | throwErrorAt stx s!"no token '{token}' in gram.y"
    let category : Nat ← match category with
      | "UNRESERVED_KEYWORD" => pure 0
      | "COL_NAME_KEYWORD" => pure 1
      | "TYPE_FUNC_NAME_KEYWORD" => pure 2
      | "RESERVED_KEYWORD" => pure 3
      | _ => throwErrorAt stx s!"not a category: '{category}'"
    let bare ← match label with
      | "BARE_LABEL" => pure true
      | "AS_LABEL" => pure false
      | _ => throwErrorAt stx s!"not a label: '{label}'"
    let bytes := name.toUTF8.toList.map (·.toNat)
    entries := entries.push (← `(($(quote bytes), $(quote (258 + code)), $(quote category),
      $(quote bare))))
  let tokens : Array Term := (names.map fun n => (quote n : Term)).toArray
  let id := mkIdent `tokens
  elabCommand (← `(command| /-- The tokens that gram.y declares, in its order: the code of
    the first is 258. -/
    def $id:ident : List String := [$tokens,*]))
  let id := mkIdent `entries
  elabCommand (← `(command| /-- The keywords of kwlist.h in its order: the bytes of the name, the
    token's code, the category's number and whether it is a `BARE_LABEL`. -/
    def $id:ident : List (List Nat × Nat × Nat × Bool) := [$entries,*]))

end Kwlist
