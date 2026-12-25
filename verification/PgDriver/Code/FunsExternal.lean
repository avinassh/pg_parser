/-
Models of the functions and constants that `Funs.lean` uses and Aeneas did not translate.
Everything here is trusted: the proofs hold for the Rust code as far as these definitions
say what the Rust says. `FunsExternal_Template.lean` is Aeneas's list of them;
`scripts/translate.sh` rewrites it, so what is new there needs a model here. There are no axioms.

Some of the list are in `PgLexer/Code`: `str::as_bytes`, `scanner_yyerror`, `input_too_long`,
`Site::at` and `MAX_INPUT_LEN`.
-/
module
public import Aeneas
public import PgDriver.Code.Types
public import PgDriver.Spec.Tables
public import PgLexer.Code.Funs
@[expose] public section
open Aeneas Aeneas.Std Result ControlFlow Error
set_option linter.dupNamespace false
set_option linter.unusedVariables false
open pg_parser

/-! ### `core` and `alloc` -/

@[rust_fun "core::convert::num::{core::convert::From<i32, u16>}::from"]
def I32.Insts.CoreConvertFromU16.from (x : Std.U16) : Result Std.I32 :=
  ok (UScalar.hcast .I32 x)

@[rust_fun "core::str::{str}::len"]
def core.str.Str.len (s : Str) : Result Std.Usize := ok (Slice.len s)

/-- A `Box` is what is in it. -/
@[rust_fun "alloc::boxed::convert::{core::convert::From<Box<@T>, @T>}::from"]
def Box.Insts.CoreConvertFrom.from {T : Type _} (x : T) : Result T := ok x

@[rust_fun "alloc::vec::{alloc::vec::Vec<@T>}::clear"]
def alloc.vec.Vec.clear {T : Type _} (A : Type _) (v : alloc.vec.Vec T) :
    Result (alloc.vec.Vec T) :=
  ok (alloc.vec.Vec.new T)

@[rust_fun "alloc::vec::{core::default::Default<alloc::vec::Vec<@T>>}::default"]
def alloc.vec.Vec.Insts.CoreDefaultDefault.default (T : Type _) : Result (alloc.vec.Vec T) :=
  ok (alloc.vec.Vec.new T)

/-! ### `pg_lexer` -/

/-- `PgLexer/Code/FunsExternal.lean` has the model. -/
@[reducible, rust_fun "pg_lexer::diag::scanner_yyerror"]
def pg_lexer.diag.scanner_yyerror (site : pg_lexer.site.Site) (source : Slice Std.U8)
    (message : Str) (location match_end : Std.U32) : Result pg_lexer.diag.PgError :=
  _root_.diag.scanner_yyerror site source message location match_end

/-- `PgLexer/Code/FunsExternal.lean` has the model. -/
@[reducible, rust_fun "pg_lexer::diag::input_too_long"]
def pg_lexer.diag.input_too_long (len : Std.Usize) : Result pg_lexer.diag.PgError :=
  _root_.diag.input_too_long len

/-! ### `pg_grammar_tables` -/

namespace Tables

/-- A static of tables.rs with unsigned elements: `PgDriver/Spec/Tables.lean` has its entries. -/
def unsigned (ty : UScalarTy) (t : Bison.Table) (n : Std.Usize) (h : t.size = n.val) :
    Array (UScalar ty) n :=
  .from ((List.range t.size).map fun i => ⟨BitVec.ofInt _ (t.entry i)⟩) (by simp [h])

/-- One with signed elements. -/
def signed (ty : IScalarTy) (t : Bison.Table) (n : Std.Usize) (h : t.size = n.val) :
    Array (IScalar ty) n :=
  .from ((List.range t.size).map fun i => ⟨BitVec.ofInt _ (t.entry i)⟩) (by simp [h])

end Tables

namespace pg_parser.pg_grammar_tables.pg18

@[rust_const "pg_grammar_tables::pg18::tables::YYTRANSLATE"]
noncomputable def tables.YYTRANSLATE : Result (Array Std.U16 780#usize) :=
  ok (Tables.unsigned .U16 Pg18.YYTRANSLATE _ rfl)

@[rust_const "pg_grammar_tables::pg18::tables::YYPACT"]
noncomputable def tables.YYPACT : Result (Array Std.I32 6502#usize) :=
  ok (Tables.signed .I32 Pg18.YYPACT _ rfl)

@[rust_const "pg_grammar_tables::pg18::tables::YYDEFACT"]
noncomputable def tables.YYDEFACT : Result (Array Std.U16 6502#usize) :=
  ok (Tables.unsigned .U16 Pg18.YYDEFACT _ rfl)

@[rust_const "pg_grammar_tables::pg18::tables::YYPGOTO"]
noncomputable def tables.YYPGOTO : Result (Array Std.I16 734#usize) :=
  ok (Tables.signed .I16 Pg18.YYPGOTO _ rfl)

@[rust_const "pg_grammar_tables::pg18::tables::YYDEFGOTO"]
noncomputable def tables.YYDEFGOTO : Result (Array Std.U16 734#usize) :=
  ok (Tables.unsigned .U16 Pg18.YYDEFGOTO _ rfl)

@[rust_const "pg_grammar_tables::pg18::tables::YYTABLE"]
noncomputable def tables.YYTABLE : Result (Array Std.I16 123832#usize) :=
  ok (Tables.signed .I16 Pg18.YYTABLE _ rfl)

@[rust_const "pg_grammar_tables::pg18::tables::YYCHECK"]
noncomputable def tables.YYCHECK : Result (Array Std.I16 123832#usize) :=
  ok (Tables.signed .I16 Pg18.YYCHECK _ rfl)

@[rust_const "pg_grammar_tables::pg18::tables::YYR1"]
noncomputable def tables.YYR1 : Result (Array Std.U16 3436#usize) :=
  ok (Tables.unsigned .U16 Pg18.YYR1 _ rfl)

@[rust_const "pg_grammar_tables::pg18::tables::YYR2"]
noncomputable def tables.YYR2 : Result (Array Std.U8 3436#usize) :=
  ok (Tables.unsigned .U8 Pg18.YYR2 _ rfl)

/-! The names of symbols and rules, which the driver does not use. Nothing is known about them. -/

@[rust_fun
  "pg_grammar_tables::pg18::{pg_grammar_tables::grammar::Grammar<pg_grammar_tables::pg18::Pg18>}::rule_line"]
opaque Pg18.Insts.Pg_grammar_tablesGrammarGrammar.rule_line : Std.U16 → Result Std.U32

@[rust_fun
  "pg_grammar_tables::pg18::{pg_grammar_tables::grammar::Grammar<pg_grammar_tables::pg18::Pg18>}::rule_signature"]
opaque Pg18.Insts.Pg_grammar_tablesGrammarGrammar.rule_signature : Std.U16 → Result Str

@[rust_fun
  "pg_grammar_tables::pg18::{pg_grammar_tables::grammar::Grammar<pg_grammar_tables::pg18::Pg18>}::symbol_name"]
opaque Pg18.Insts.Pg_grammar_tablesGrammarGrammar.symbol_name : Std.U16 → Result Str

end pg_parser.pg_grammar_tables.pg18
