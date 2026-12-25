import PgDriver.Cert.Pg18.Data
import PgDriver.Spec.Tables
open Cert

/-- Every rule. -/
theorem Pg18.Cert.rules_ok :
    halves 16 8 data.ruleOk 12 0 YYR1.packed YYR2.packed = true := by
  decide +kernel
