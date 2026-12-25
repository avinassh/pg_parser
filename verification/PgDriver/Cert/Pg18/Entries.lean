import PgDriver.Cert.Pg18.Data
import PgDriver.Spec.Tables
open Cert

/-- Every entry of `yytable`. The kernel takes about 15 seconds and 3 GB. -/
theorem Pg18.Cert.entries_ok :
    halves 1024 1024 data.entriesOk 11 0 YYCHECK.packed YYTABLE.packed = true := by
  decide +kernel
