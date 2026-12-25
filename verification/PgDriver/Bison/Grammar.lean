/-
A grammar as Bison reads it, and the command that reads it from a grammar file.

`bison_rules "gram.y"` reads the file when Lean compiles the command, and defines `rules`,
the rules between its two `%%`, in their order. An alternative after a `|` is a rule with
the same left-hand side. Comments, actions and `%prec` are left out: an action does not
change what the grammar derives, and `%prec` only resolves conflicts. The command fails on
anything that it does not expect, such as an action before the end of a rule, for which
Bison makes one more symbol.
-/
module
public import Lean
public meta import Lean
public meta import PgDriver.Bison.Table
public section
open Lean Elab Command

namespace Bison

/-- A rule: the symbol on the left of its colon, and those on the right. A symbol is its
name as the grammar has it, so a literal character has its quotes: `"';'"`. -/
structure Rule where
  lhs : String
  rhs : List String

/-! ### What a grammar derives

`Phrase G A w rs`: from the symbol `A`, the rules `G` derive the tokens `w`, given by their
names. `rs` are the indices in `G` of the rules of the derivation tree in postorder: the rule of
a node comes after those of its children, which go from left to right. -/

mutual
inductive Phrase (G : List Rule) : String → List String → List Nat → Prop
  /-- A token stands for itself. -/
  | token (a : String) : Phrase G a [a] []
  | rule {i : Nat} {r : Rule} {w : List String} {rs : List Nat} :
      G[i]? = some r → Phrases G r.rhs w rs → Phrase G r.lhs w (rs ++ [i])
/-- The same for the symbols of a right-hand side. -/
inductive Phrases (G : List Rule) : List String → List String → List Nat → Prop
  | nil : Phrases G [] [] []
  | cons {A : String} {As v w : List String} {rs ss : List Nat} :
      Phrase G A v rs → Phrases G As w ss → Phrases G (A :: As) (v ++ w) (rs ++ ss)
end

namespace Read

/-- What the rules are made of. -/
meta inductive Piece
  | symbol (name : String)
  | punct (c : Char)
  | directive (name : String)
  | action
  deriving Repr, BEq

/-- Whether a name may have this character. -/
meta def nameChar (c : Char) : Bool := c.isAlphanum || c = '_' || c = '.' || c = '-'

mutual

/-- The rest after the comment `/* ... */` whose start was read. -/
meta partial def comment : List Char → Except String (List Char)
  | '*' :: '/' :: rest => .ok rest
  | _ :: rest => comment rest
  | [] => .error "a comment does not end"

/-- The rest after a string or character of C whose first quote `q` was read. -/
meta partial def quoted (q : Char) : List Char → Except String (List Char)
  | '\\' :: _ :: rest => quoted q rest
  | c :: rest => if c = q then .ok rest else if c = '\n' then .error "a string does not end"
      else quoted q rest
  | [] => .error "a string does not end"

/-- The rest after an action whose first brace was read, `depth` braces deep. -/
meta partial def action (depth : Nat) : List Char → Except String (List Char)
  | '/' :: '*' :: rest => do action depth (← comment rest)
  | '/' :: '/' :: rest => action depth (rest.dropWhile (· != '\n'))
  | '"' :: rest => do action depth (← quoted '"' rest)
  | '\'' :: rest => do action depth (← quoted '\'' rest)
  | '{' :: rest => action (depth + 1) rest
  | '}' :: rest => if depth = 1 then .ok rest else action (depth - 1) rest
  | _ :: rest => action depth rest
  | [] => .error "an action does not end"

/-- The pieces of the rules. -/
meta partial def pieces (acc : Array Piece) : List Char → Except String (Array Piece)
  | [] => .ok acc
  | '/' :: '*' :: rest => do pieces acc (← comment rest)
  | '{' :: rest => do pieces (acc.push .action) (← action 1 rest)
  | '\'' :: c :: '\'' :: rest =>
    if c = '\\' || c = '\'' || c = '\n' then .error "not a literal character"
    else pieces (acc.push (.symbol (String.ofList ['\'', c, '\'']))) rest
  | '%' :: rest =>
    pieces (acc.push (.directive (String.ofList (rest.takeWhile nameChar)))) (rest.dropWhile nameChar)
  | c :: rest =>
    if c.isWhitespace then pieces acc rest
    else if c = ':' || c = '|' || c = ';' then pieces (acc.push (.punct c)) rest
    else if c.isAlpha || c = '_' then
      pieces (acc.push (.symbol (String.ofList (c :: rest.takeWhile nameChar)))) (rest.dropWhile nameChar)
    else .error s!"not expected: '{String.ofList ((c :: rest).take 40)}'"

end

/-- One right-hand side: its symbols, then at most one `%prec` and one action, up to `|` or
`;`. Gives the symbols and what follows. -/
meta partial def rhs (lhs : String) (acc : List String) :
    List Piece → Except String (List String × List Piece)
  | .symbol x :: rest => rhs lhs (x :: acc) rest
  | rest => do
    let rest := match rest with
      | .directive "prec" :: .symbol _ :: rest => rest
      | rest => rest
    let rest := match rest with
      | .action :: rest => rest
      | rest => rest
    match rest with
    | .punct '|' :: _ | .punct ';' :: _ => .ok (acc.reverse, rest)
    | p => .error s!"not the end of a rule of {lhs}: {repr (p.take 3)}"

/-- The rules, from the pieces. -/
meta partial def rules (acc : Array (String × List String)) :
    List Piece → Except String (Array (String × List String))
  | [] => .ok acc
  | .symbol lhs :: .punct ':' :: rest =>
    let rec alternatives (acc : Array (String × List String)) (rest : List Piece) := do
      let (xs, rest) ← rhs lhs [] rest
      let acc := acc.push (lhs, xs)
      match rest with
      | .punct '|' :: rest => alternatives acc rest
      | rest => rules acc (rest.drop 1)
    alternatives acc rest
  | p => .error s!"not the start of a rule: {repr (p.take 3)}"

/-- The rules of a grammar file. -/
meta def grammar (text : String) : Except String (Array (String × List String)) := do
  match text.splitOn "\n%%\n" with
  | [decls, body, _] =>
    unless (decls.splitOn "%start").length = 1 do throw "%start: the first rule's symbol is not the start"
    rules #[] (← pieces #[] body.toList).toList
  | _ => throw "not two lines '%%'"

meta def listExpr (type : Expr) (xs : List Expr) : Expr :=
  xs.foldr (fun x l => mkApp3 (.const ``List.cons [.zero]) type x l) (.app (.const ``List.nil [.zero]) type)

end Read

/-- `bison_rules "gram.y"`: see the top of this file. The path is relative to the Lean
file. -/
syntax (name := bisonRules) "bison_rules " str : command

@[command_elab bisonRules] meta def elabBisonRules : CommandElab := fun stx => do
  let rs ← match Read.grammar (← IO.FS.readFile (← Read.path stx[1])) with
    | .ok rs => pure rs
    | .error e => throwErrorAt stx e
  let string := .const ``String []
  let rule := .const ``Rule []
  Read.define ((← getCurrNamespace) ++ `rules) (.app (.const ``List [.zero]) rule)
    (Read.listExpr rule (rs.toList.map fun (lhs, rhs) =>
      mkApp2 (.const ``Rule.mk []) (mkStrLit lhs) (Read.listExpr string (rhs.map mkStrLit))))
    s!"The {rs.size} rules of the grammar, in their order."

end Bison
