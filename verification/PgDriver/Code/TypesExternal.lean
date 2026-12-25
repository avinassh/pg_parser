/-
The types of `Types.lean` that are in another unit: the driver's tokens, errors and notices are
pg-lexer's, in `PgLexer/Code`. scripts/translate.sh takes them out of the driver's `Types.lean`
and checks that they are the same.
-/
module
public import Aeneas
public import PgLexer.Code.Types
