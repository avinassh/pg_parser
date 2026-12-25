import PgDriver.Cert.Pg18.Data
import PgDriver.Spec.Tables
open Cert

/-- Every state. The kernel takes about 15 seconds and 3 GB. -/
theorem Pg18.Cert.states_ok :
    halves 32 16 data.stateOk 13 0 YYPACT.packed YYDEFACT.packed = true := by
  decide +kernel
