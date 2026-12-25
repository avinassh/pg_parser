/-
`yyparse`, the parser that Bison 3.8.2 makes of gram.y. It is `data/skeletons/yacc.c` of that
release, which is cited by its lines and its labels, as gram.y configures it: a pure parser
with locations (gram.y L210-L213), its own `YYLLOC_DEFAULT` (L72-L83), and no `%glr`, no LAC,
no push parser and no `error` in a rule.

The functions that `yyparse` calls, which are the scanner, the actions and `yyerror`, are
its parameters (`Calls`). The result of a function here is `none` for what C leaves undefined,
such as a read outside of an array, for a call that does not end, and in the one case that is
left out (`yybackup`).
-/
module
public import PgDriver.Bison.Table
@[expose] public section
open Bison

namespace Yacc

/-- The numbers and the arrays that depend on the grammar. -/
structure Tables where
  YYFINAL : Int
  YYLAST : Int
  YYNTOKENS : Int
  YYNSTATES : Int
  YYMAXUTOK : Int
  YYPACT_NINF : Int
  YYTABLE_NINF : Int
  yytranslate : Table
  yypact : Table
  yydefact : Table
  yypgoto : Table
  yydefgoto : Table
  yytable : Table
  yycheck : Table
  yyr1 : Table
  yyr2 : Table

/-- What `yyerror` is told. -/
inductive Message
  /-- `"syntax error"` -/
  | syntaxError
  /-- `"memory exhausted"` -/
  | memoryExhausted

/-- What `yyparse` calls. `σ` is all that these functions read and write: the scanner, the
actions' trees, the notices. `ν` is the type of the semantic values (`YYSTYPE`), `ε` that of the
errors. An error ends the parse: in PostgreSQL the function that raises one does not return. -/
structure Calls (σ ν ε : Type) where
  /-- `yychar = yylex (&yylval, &yylloc, yyscanner)`: `yychar`, `yylval` and `yylloc`. -/
  yylex : σ → Option (Except ε (Int × ν × Int) × σ)
  /-- The action of rule `yyn` (L1944-L1961): `yyval`, from `$1` to `$n`, from `@1` to `@n`
  and from `@$`. For a rule without an action it is `$1` (L1932). -/
  action (yyn : Int) (yyvs : List ν) (yyls : List Int) (yyloc : Int) :
    σ → Option (Except ε ν × σ)
  /-- `yyerror (&yylloc, yyscanner, message)`: the error that it raises. -/
  yyerror (message : Message) (yylloc : Int) : σ → ε

/-- `c.Reaches s codes rules s'`: from `s` to `s'` lead calls of the scanner that return tokens with
these codes, and of the actions of the rules with these numbers, each in this order. -/
inductive Calls.Reaches {σ ν ε : Type} (c : Calls σ ν ε) (s : σ) : List Int → List Int → σ → Prop
  | start : Reaches c s [] [] s
  | yylex {codes rules s₁ s₂ yychar yylval yylloc} : Reaches c s codes rules s₁ →
      c.yylex s₁ = some (.ok (yychar, yylval, yylloc), s₂) →
      Reaches c s (codes ++ [yychar]) rules s₂
  | action {codes rules s₁ s₂ yyn yyvs yyls yyloc yyval} : Reaches c s codes rules s₁ →
      c.action yyn yyvs yyls yyloc s₁ = some (.ok yyval, s₂) →
      Reaches c s codes (rules ++ [yyn]) s₂

/-- `yyparse`'s variables. A stack has its top first.

SUBTLE: the C's stacks of values and of locations have one more element at the bottom, beside
state 0. It is never read: no rule pops it, and gram.y's `YYLLOC_DEFAULT` does not look below the
right-hand side of a rule. -/
structure St (ν : Type) where
  /-- The state to push next. -/
  yystate : Int := 0
  yyss : List Int := []
  yyvs : List ν := []
  yyls : List Int := []
  yystacksize : Nat
  /-- The code of the lookahead token; `none` is `YYEMPTY`. -/
  yychar : Option Int := none
  yylval : Option ν := none
  yylloc : Int := 0

/-- Where a pass through the automaton ends. -/
inductive Next (σ ν ε : Type)
  /-- `goto yynewstate` -/
  | go (st : St ν) (s : σ)
  /-- `yyparse` returns 0, or an error is raised. -/
  | stop (result : Except ε Unit) (s : σ)

def YYINITDEPTH : Nat := 200
def YYMAXDEPTH : Nat := 10000

/-- The kind of the token that the scanner reports for a character it does not know. -/
def YYSYMBOL_YYUNDEF : Int := 2

/-- The code with which a scanner says that it has reported an error itself. -/
def YYerror : Int := 256

section
variable {σ ν ε : Type} (T : Tables) (c : Calls σ ν ε)

/-- `YYTRANSLATE (yychar)`: the kind of a token. -/
def YYTRANSLATE (yychar : Int) : Option Int :=
  if 0 ≤ yychar ∧ yychar ≤ T.YYMAXUTOK then T.yytranslate.get? yychar else some YYSYMBOL_YYUNDEF

/-- `yytoken` for the lookahead `yychar` (L1846-L1862): every code up to `YYEOF`, which is 0, is the
end of the input, whose kind is 0. -/
def YYTOKEN (yychar : Int) : Option Int := if yychar ≤ 0 then some 0 else YYTRANSLATE T yychar

/-- `0 <= i && i <= YYLAST && yycheck[i] == x ? yytable[i]`, with `none` inside for the other
branch (L1867-L1871, L1970-L1972). -/
def entry (i x : Int) : Option (Option Int) := do
  if 0 ≤ i ∧ i ≤ T.YYLAST then
    if (← T.yycheck.get? i) = x then some (← T.yytable.get? i) else some none
  else some none

/-- gram.y L72-L83, on the locations of a right-hand side from left to right. -/
def YYLLOC_DEFAULT (rhs : List Int) : Int := (rhs.find? (0 ≤ ·)).getD (-1)

/-- The state to go to from `below` with the left-hand side of rule `yyn` (L1967-L1973). -/
def goto (yyn below : Int) : Option Int := do
  let yylhs := (← T.yyr1.get? yyn) - T.YYNTOKENS
  let yyi := (← T.yypgoto.get? yylhs) + below
  match ← entry T yyi below with
  | some yystate => some yystate
  | none => T.yydefgoto.get? yylhs

/-- yyreduce (L1916-L1976): reduce by rule `yyn`. -/
def yyreduce (st : St ν) (s : σ) (yyn : Int) : Option (Next σ ν ε) := do
  let yylen := (← T.yyr2.get? yyn).toNat
  if st.yyvs.length < yylen then none   -- `yyvsp[1-yylen]`, which L1932 reads, is not a value
  let yyvs := (st.yyvs.take yylen).reverse
  let yyls := (st.yyls.take yylen).reverse
  let yyloc := YYLLOC_DEFAULT yyls
  match ← c.action yyn yyvs yyls yyloc s with
  | (.error e, s) => some (.stop (.error e) s)
  | (.ok yyval, s) =>
    -- `YYPOPSTACK (yylen)`, and `*yyssp` after it
    let below ← st.yyss[yylen]?
    let yystate ← goto T yyn below
    some (.go { st with
      yystate
      yyss := st.yyss.drop yylen
      yyvs := yyval :: st.yyvs.drop yylen
      yyls := yyloc :: st.yyls.drop yylen } s)

/-- yyerrlab (L1986-L1998): `yyerror`, which does not return. -/
def yyerrlab (st : St ν) (s : σ) : Next σ ν ε :=
  .stop (.error (c.yyerror .syntaxError st.yylloc s)) s

/-- yydefault (L1906-L1910) -/
def yydefault (st : St ν) (s : σ) : Option (Next σ ν ε) := do
  let yyn ← T.yydefact.get? st.yystate
  if yyn = 0 then some (yyerrlab c st s) else yyreduce T c st s yyn

/-- yybackup from L1839 on: the lookahead's code is `yychar`, and `yyn` is the state's entry of
`yypact`.

What is left out is a scanner that returns `YYerror`. It asks for error recovery
(yyerrlab1), which pops all the states, for gram.y has no rule with `error`, and lets `yyparse`
return 1. PostgreSQL's scanner raises its errors, and never returns that code. -/
def yybackup' (st : St ν) (s : σ) (yyn yychar : Int) : Option (Next σ ν ε) := do
  if yychar = YYerror then none
  let yytoken ← YYTOKEN T yychar
  let st := { st with yychar := some (max yychar 0) }
  match ← entry T (yyn + yytoken) yytoken with
  | none => yydefault T c st s
  | some yyn =>
    if yyn ≤ 0 then
      if yyn = T.YYTABLE_NINF then some (yyerrlab c st s) else yyreduce T c st s (-yyn)
    else
      -- Shift the lookahead token.
      some (.go { st with
        yystate := yyn
        yyvs := (← st.yylval) :: st.yyvs
        yyls := st.yylloc :: st.yyls
        yychar := none } s)

/-- yybackup (L1805-L1899) -/
def yybackup (st : St ν) (s : σ) : Option (Next σ ν ε) := do
  let yyn ← T.yypact.get? st.yystate
  if yyn = T.YYPACT_NINF then yydefault T c st s
  else
    match st.yychar with
    | some yychar => yybackup' T c st s yyn yychar
    | none =>
      match ← c.yylex s with
      | (.error e, s) => some (.stop (.error e) s)
      | (.ok (yychar, yylval, yylloc), s) =>
        yybackup' T c { st with yylval := some yylval, yylloc } s yyn yychar

/-- yynewstate and yysetstate (L1710-L1799): push `yystate`, enlarge full stacks, and stop in the
final state. The stacks are palloc'd (gram.y L85-L91), so there is no failure to handle. -/
def yysetstate (st : St ν) (s : σ) : Option (Next σ ν ε) :=
  if ¬ (0 ≤ st.yystate ∧ st.yystate < T.YYNSTATES) then none else   -- `YY_ASSERT`, L1722
  let yyss := st.yystate :: st.yyss
  if ¬ yyss.length ≤ st.yystacksize then none else   -- `*yyssp = yystate` is inside the array
  if st.yystacksize ≤ yyss.length then
    if YYMAXDEPTH ≤ st.yystacksize then
      -- yyexhaustedlab (L2157)
      some (.stop (.error (c.yyerror .memoryExhausted st.yylloc s)) s)
    else
      let yystacksize := min (2 * st.yystacksize) YYMAXDEPTH
      if yystacksize ≤ yyss.length then none else   -- `YYABORT`, L1787
      if st.yystate = T.YYFINAL then some (.stop (.ok ()) s)
      else yybackup T c { st with yyss, yystacksize } s
  else if st.yystate = T.YYFINAL then some (.stop (.ok ()) s)
  else yybackup T c { st with yyss } s

/-- `yyparse`, from yynewstate on. -/
def run (st : St ν) (s : σ) : Option (Except ε Unit × σ) := do
  match ← yysetstate T c st s with
  | .go st s => run st s
  | .stop result s => some (result, s)
partial_fixpoint

/-- `yyparse (yyscanner)`: it returns 0, or it raises an error. -/
def yyparse (s : σ) : Option (Except ε Unit × σ) :=
  run T c { yystacksize := YYINITDEPTH } s

end
end Yacc
