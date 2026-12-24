/-
Read the patterns of a flex file.

`flex_file "path"` reads the file when Lean compiles the command, and makes a
definition of each of its definitions, with the file's own text as its
documentation, and `rules`, the list of its rules in order. The C actions are
not read. It accepts the syntax that PostgreSQL's scan.l uses and fails on
anything else, so a pattern is never read wrongly in silence:

* `"..."`, `[...]`, `[^...]`, `.`, `\n` and the other escapes, `\200`;
* `{name}`, `(...)`, `|`, `*`, `+`, `?`, `{m}` and `{m,n}`;
* `<a,b>pattern`, `<a>{ ... }` around rules, `<<EOF>>`, and the action `|`.
-/
import PgLexer.Flex.Regex
open Lean Elab Command

namespace Flex

/-- The byte `c`. -/
def Re.chr (c : Nat) : Re := .cls false [(c, c)]

/-- `"..."`: these bytes. -/
def Re.str : List Nat → Re
  | [] => .eps
  | [c] => .chr c
  | c :: cs => .seq (.chr c) (.str cs)

/-- `a?` -/
def Re.opt (a : Re) : Re := .alt a .eps

/-- `a+` -/
def Re.plus (a : Re) : Re := .seq a (.star a)

/-- `a{0,k}` -/
def Re.upTo (a : Re) : Nat → Re
  | 0 => .eps
  | k + 1 => .opt (.seq a (.upTo a k))

/-- `a{m,m+k}` -/
def Re.rep (a : Re) (m k : Nat) : Re :=
  match m with
  | 0 => .upTo a k
  | m + 1 => .seq a (.rep a m k)

/-- A rule of a flex file: its line, the start conditions in which it is
active, its pattern as it is written, and the pattern, or `none` for
`<<EOF>>`. -/
structure Rule where
  line : Nat
  starts : List String
  pattern : String
  re : Option Re
  deriving DecidableEq, Repr

namespace File

/-- The characters that are left to read, and the names that the pattern has
used so far. -/
structure St where
  rest : List Char
  refs : List String := []

abbrev P := StateT St (Except String)

def rest : P (List Char) := return (← get).rest
def skip (n : Nat) : P Unit := modify fun s => { s with rest := s.rest.drop n }
def peek : P (Option Char) := return (← rest).head?
def next : P Char := do
  match ← rest with
  | c :: _ => skip 1; return c
  | [] => throw "unexpected end of the pattern"
def expect (c : Char) : P Unit := do
  let d ← next
  unless c = d do throw s!"expected '{c}', found '{d}'"

def byteOf (c : Char) : P Nat :=
  if c.toNat < 128 then return c.toNat else throw s!"not ASCII: {c}"

/-- What follows a backslash. -/
def escape : P Nat := do
  let octal := ((← rest).take 3).takeWhile fun c => '0' ≤ c && c ≤ '7'
  if !octal.isEmpty then
    skip octal.length
    return octal.foldl (fun v c => v * 8 + (c.toNat - '0'.toNat)) 0
  let c ← next
  match c with
    | 'n' => return 10
    | 't' => return 9
    | 'r' => return 13
    | 'f' => return 12
    | 'v' => return 11
    | 'a' => return 7
    | 'b' => return 8
    | 'x' => throw "hexadecimal escapes are not supported"
    | c => byteOf c

/-- The inside of `[...]`, after the `[`: whether it is negated, and its ranges. -/
partial def charClass : P (Bool × List (Nat × Nat)) := do
  let neg := (← peek) = some '^'
  if neg then let _ ← next
  let item : P Nat := do
    let c ← next
    if c = '\\' then escape
    else if c = '[' then throw "'[' inside a class is not supported"
    else byteOf c
  let rec go (acc : List (Nat × Nat)) : P (List (Nat × Nat)) := do
    if (← peek) = some ']' then
      let _ ← next
      return acc.reverse
    let lo ← item
    match ← rest with
    | '-' :: ']' :: _ => go ((lo, lo) :: acc)
    | '-' :: _ =>
      let _ ← next
      let hi ← item
      if hi < lo then throw "a range runs backwards"
      go ((lo, hi) :: acc)
    | _ => go ((lo, lo) :: acc)
  let ranges ← go []
  if ranges.isEmpty then throw "an empty class"
  return (neg, ranges)

def ranges (rs : List (Nat × Nat)) : CommandElabM Term := do
  let rs ← rs.mapM fun (a, b) => `(($(quote a), $(quote b)))
  `([$(rs.toArray),*])

/-- A decimal number. -/
def number : P Nat := do
  let digits := (← rest).takeWhile (·.isDigit)
  if digits.isEmpty then throw "expected a number"
  skip digits.length
  return digits.foldl (fun v c => v * 10 + (c.toNat - '0'.toNat)) 0

/-- The text up to `}`. -/
def refName : P String := do
  let chars := (← rest).takeWhile fun c => c.isAlphanum || c = '_'
  skip chars.length
  expect '}'
  let n := String.ofList chars
  modify fun s => { s with refs := n :: s.refs }
  return n

mutual

/-- `a|b` -/
partial def alt : P (CommandElabM Term) := do
  let a ← seq
  if (← peek) = some '|' then
    let _ ← next
    let b ← alt
    return do `(Re.alt $(← a) $(← b))
  return a

/-- `ab` -/
partial def seq : P (CommandElabM Term) := do
  let a ← suffixed
  match ← peek with
  | none | some '|' | some ')' => return a
  | _ =>
    let b ← seq
    return do `(Re.seq $(← a) $(← b))

/-- `a*`, `a+`, `a?`, `a{m}`, `a{m,n}` -/
partial def suffixed : P (CommandElabM Term) := do
  let rec go (a : CommandElabM Term) : P (CommandElabM Term) := do
    match ← rest with
    | '*' :: _ => let _ ← next; go do `(Re.star $(← a))
    | '+' :: _ => let _ ← next; go do `(Re.plus $(← a))
    | '?' :: _ => let _ ← next; go do `(Re.opt $(← a))
    | '{' :: d :: _ =>
      if d.isDigit then
        let _ ← next
        let m ← number
        let n ← if (← peek) = some ',' then let _ ← next; number else pure m
        expect '}'
        if n < m then throw "a repetition runs backwards"
        go do `(Re.rep $(← a) $(quote m) $(quote (n - m)))
      else return a
    | _ => return a
  go (← atom)

partial def atom : P (CommandElabM Term) := do
  let chr (n : Nat) : CommandElabM Term := do `(Re.chr $(quote n))
  let c ← next
  match c with
  | '(' => let a ← alt; expect ')'; return a
  | '[' =>
    let (neg, rs) ← charClass
    return do `(Re.cls $(quote neg) $(← ranges rs))
  | '.' => return do `(Re.cls true [(10, 10)])
  | '"' =>
    let rec go (acc : List Nat) : P (List Nat) := do
      let c ← next
      if c = '"' then return acc.reverse
      go ((← if c = '\\' then escape else byteOf c) :: acc)
    let bytes ← go []
    return do `(Re.str $(quote bytes))
  | '\\' => let n ← escape; return chr n
  | '{' => let n ← refName; return do `($(mkIdent (.mkSimple n)))
  | '*' | '+' | '?' | ')' | '|' | '}' | ']' | '^' | '$' | '/' | '<' | '>' | ' ' | '\t' =>
    throw s!"unexpected '{c}'"
  | c => let n ← byteOf c; return chr n

end

/-- Read a whole pattern: its term, and the names it uses. -/
def pattern (text : String) : Except String (CommandElabM Term × List String) := do
  match ← alt.run { rest := text.toList } with
  | (t, { rest := [], refs }) => return (t, refs)
  | (_, { rest, .. }) => throw s!"'{String.ofList rest}' is left over"

/-- Split a rule's line where its pattern ends: at the first white space
outside quotes and classes. -/
def splitRule (line : String) : String × String :=
  let rec go (acc : List Char) (inStr inCls : Bool) : List Char → List Char × List Char
    | '\\' :: c :: cs => go (c :: '\\' :: acc) inStr inCls cs
    | c :: cs =>
      if !inStr && !inCls && (c = ' ' || c = '\t') then (acc.reverse, c :: cs)
      else go (c :: acc) (if c = '"' && !inCls then !inStr else inStr)
        (if inStr then inCls else if c = '[' then true else if c = ']' then false else inCls) cs
    | [] => (acc.reverse, [])
  let (a, b) := go [] false false line.toList
  (String.ofList a, (String.ofList b).trimAscii.toString)

/-- `<a,b>rest`: the start conditions, and the rest. -/
def splitStarts (text : String) : Except String (Option (List String) × String) := do
  if text.startsWith "<<" || !text.startsWith "<" then return (none, text)
  let text := (text.drop 1).toString
  match text.splitOn ">" with
  | starts :: rest => return (some (starts.splitOn ","), String.intercalate ">" rest)
  | [] => throw "unreachable"

/-- Define `defn` in the current namespace. -/
def define (defn : String) (value type : Term) (doc : String) : CommandElabM Unit := do
  let id := mkIdent (.mkSimple defn)
  elabCommand (← `(command| def $id:ident : $type := $value))
  let declName := (← getCurrNamespace) ++ .mkSimple defn
  liftCoreM (addDocStringCore declName doc)

/-- `flex_file "path"`: see the top of this file. The path is relative to the
Lean file. -/
syntax (name := flexFile) "flex_file " str : command

@[command_elab flexFile] def elabFlexFile : CommandElab := fun stx => do
  let some path := stx[1].isStrLit? | throwUnsupportedSyntax
  let dir := (System.FilePath.mk (← getFileName)).parent.getD "."
  let text ← IO.FS.readFile (dir / path)
  let lines := (text.splitOn "\n").toArray
  let fail {α} (i : Nat) (msg : String) : CommandElabM α :=
    throwErrorAt stx s!"{path}:{i + 1}: {msg}"
  -- The definitions, up to the first `%%`.
  let mut i := 0
  let mut exclusive : List String := []
  let mut defs : List (Nat × String × String × CommandElabM Term × List String) := []
  while lines[i]! ≠ "%%" do
    let line := lines[i]!
    if line.startsWith "/*" then
      while !(lines[i]!.contains "*/") do i := i + 1
    else if line = "%top{" || line = "%{" then
      while lines[i]! ≠ "%}" do i := i + 1
    else if line.startsWith "%x " then
      exclusive := exclusive ++ [((line.drop 3).trimAscii).toString]
    else if line.startsWith "%option" || line.trimAscii.isEmpty then pure ()
    else
      let some c := line.toList.head? | fail i "unreachable"
      unless c.isAlpha do fail i "not a definition"
      let defn := (line.takeWhile fun c => c.isAlphanum || c = '_').toString
      let body := ((line.drop defn.length).trimAscii).toString
      match pattern body with
      | .error e => fail i e
      | .ok (term, refs) => defs := defs ++ [(i, defn, body, term, refs)]
    i := i + 1
  -- A definition may use a later one, so take them in an order that defines
  -- each before its uses.
  while !defs.isEmpty do
    let waiting := defs.map (·.2.1)
    let (ready, blocked) := defs.partition fun d => d.2.2.2.2.all (!waiting.contains ·)
    if ready.isEmpty then fail defs.head!.1 "a definition uses itself"
    for (at_, defn, body, term, _) in ready do
      define defn (← term) (mkCIdent ``Re) s!"L{at_ + 1}: `{body}`"
    defs := blocked
  -- The rules, up to the second.
  i := i + 1
  let mut scope : Option (List String) := none
  let mut rules : Array Term := #[]
  while lines[i]! ≠ "%%" do
    let line := lines[i]!
    let some c := line.toList.head? | i := i + 1; continue
    if c = ' ' || c = '\t' then i := i + 1; continue
    if c = '}' then
      if scope.isNone then fail i "nothing to close"
      scope := none
      i := i + 1; continue
    let (starts, rest) ← match splitStarts line with
      | .error e => fail i e
      | .ok r => pure r
    if rest = "{" then
      if starts.isNone || scope.isSome then fail i "not a scope"
      scope := starts
      i := i + 1; continue
    let (pat, action) := splitRule rest
    unless action = "|" || action.startsWith "{" do fail i s!"not an action: '{action}'"
    let starts := (starts.orElse fun _ => scope).getD ["INITIAL"]
    for s in starts do
      unless s = "INITIAL" || exclusive.contains s do fail i s!"unknown start condition '{s}'"
    let re ← if pat = "<<EOF>>" then `(none) else
      match pattern pat with
      | .error e => fail i e
      | .ok (term, _) => `(some $(← term))
    rules := rules.push (← `(Rule.mk $(quote (i + 1)) $(quote starts) $(quote pat) $re))
    i := i + 1
  define "rules" (← `([$rules,*])) (← `(List $(mkCIdent ``Rule))) "The rules, in the file's order."

end File
end Flex
