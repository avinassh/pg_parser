//! All other DDL: functions and procedures (`CreateFunctionStmt` L8360,
//! `mergeTableFuncParameters`, `extractArgTypes`), types, domains, views
//! (`makeRecursiveViewSelect`), sequences, schemas, publications
//! (`preprocess_pubobj_list`), subscriptions, extensions, foreign data,
//! triggers, rules, policies, statistics, roles (CREATE ROLE ... SYSID is
//! an `Iconst` only: `SYSID 2147483648` is a syntax error at the FCONST,
//! verified).
//!
//! Every action here is translated (the generator's `UNPORTED.txt` is
//! empty). `pg-difftest check` compares these statements with the oracle
//! at L0-L3 and in the notices, class by class, and finds no difference
//! (M3's gate).
