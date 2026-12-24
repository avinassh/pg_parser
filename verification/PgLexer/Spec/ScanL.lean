/-
The patterns and the rules of PostgreSQL 18's scan.l, read from the vendored
file when Lean compiles this one.
-/
import PgLexer.Flex.File

namespace ScanL
open Flex

flex_file "../../../vendor/postgres/pg18/src/backend/parser/scan.l"

end ScanL
