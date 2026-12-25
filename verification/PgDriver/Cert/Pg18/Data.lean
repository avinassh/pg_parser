/-
The certificate for the tables of PostgreSQL 18's gram.y, computed from them when Lean compiles
this file.
-/
import PgDriver.Cert.Compute

namespace Pg18.Cert

bison_certificate "../../../../crates/pg-grammar-tables/generated/pg18/tables.rs"
  "../../../../crates/pg-grammar-tables/generated/pg18/symbols.rs"
  "../../../../vendor/postgres/pg18/src/backend/parser/gram.y"

end Pg18.Cert
