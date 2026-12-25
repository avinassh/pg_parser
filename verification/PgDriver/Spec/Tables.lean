/-
The tables that Bison 3.8.2 makes of PostgreSQL 18's gram.y, read when Lean compiles this
file from the one that the driver is compiled with.
-/
module
public import PgDriver.Bison.Table
public import PgDriver.Spec.Yyparse
@[expose] public section

namespace Pg18

bison_tables "../../../crates/pg-grammar-tables/generated/pg18/tables.rs"

/-- The tables of `base_yyparse`. -/
noncomputable def tables : Yacc.Tables where
  YYFINAL := YYFINAL
  YYLAST := YYLAST
  YYNTOKENS := YYNTOKENS
  YYNSTATES := YYNSTATES
  YYMAXUTOK := YYMAXUTOK
  YYPACT_NINF := YYPACT_NINF
  YYTABLE_NINF := YYTABLE_NINF
  yytranslate := YYTRANSLATE
  yypact := YYPACT
  yydefact := YYDEFACT
  yypgoto := YYPGOTO
  yydefgoto := YYDEFGOTO
  yytable := YYTABLE
  yycheck := YYCHECK
  yyr1 := YYR1
  yyr2 := YYR2

end Pg18
