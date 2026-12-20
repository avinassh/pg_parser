//! All other DDL: functions and procedures (`CreateFunctionStmt` L8360,
//! `mergeTableFuncParameters`, `extractArgTypes`), types, domains, views
//! (`makeRecursiveViewSelect`), sequences, schemas, publications
//! (`preprocess_pubobj_list`), subscriptions, extensions, foreign data,
//! triggers, rules, policies, statistics, roles (CREATE ROLE ... SYSID is
//! an `Iconst` only: `SYSID 2147483648` is a syntax error at the FCONST,
//! verified).
//!
//! TODO(M3): every action here is translated (the generator's
//! `UNPORTED.txt` is empty); what is left is equality with the oracle at
//! L2 and L3 for this class (`pg-difftest check`).
