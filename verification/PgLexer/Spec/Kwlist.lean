/-
PostgreSQL 18's keywords, read from the vendored files when Lean compiles this
one.
-/
module
public import PgLexer.Flex.Kwlist
@[expose] public section

namespace Kwlist

kwlist_file "../../../vendor/postgres/pg18/src/include/parser/kwlist.h"
  "../../../vendor/postgres/pg18/src/backend/parser/gram.y"

end Kwlist
