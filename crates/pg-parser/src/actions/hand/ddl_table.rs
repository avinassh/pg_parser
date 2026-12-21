//! CREATE TABLE (gram.y L3612), `OptTemp` (L3749), columns and constraints
//! (`SplitColQualList`, `processCASbits`), partitioning (`PartitionSpec`
//! L4611, `parsePartitionStrategy`), ALTER TABLE (L2094), CREATE INDEX
//! (L8195).
//!
//! Verified (`tests/golden/pg18/parse.txt`): `PARTITION BY FOO (a)` gives 22023
//! "unrecognized partitioning strategy \"foo\"", cursor 42 (at `FOO`; the
//! name is shown downcased).
//!
//! `OptTemp: GLOBAL TEMPORARY | GLOBAL TEMP` raise a **WARNING** "GLOBAL is
//! deprecated in temporary table creation" at `@1` with no explicit errcode
//! (so SQLSTATE 01000, `ERRCODE_WARNING`) and continue; the statement is
//! accepted (`CREATE GLOBAL TEMP TABLE t (a int)` gives `OK`). Same text at
//! L13168/L13176 for `OptTempTableName`.
//!
//! Every action here is translated (the generator's `UNPORTED.txt` is
//! empty). `pg-difftest check` compares these statements with the oracle
//! at L0-L3 and in the notices, class by class, and finds no difference
//! (M3's gate).
