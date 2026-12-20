# Oracle baselines

`pg-difftest baseline` writes one file per (PostgreSQL version, corpus) here:
the oracle's L0-L3 outcome for every statement, so pull-request CI can run the
Rust side without building PostgreSQL. A nightly job rebuilds the oracle from
the pin and regenerates them; any change must be explained in the commit.

Empty until milestone M1. Format: TODO(M1), JSON lines with `corpus`,
`blob`, `line`, `verdict`, `sqlstate`, `message`, `cursor`, `detail`, `hint`,
`notices`, `node_text_sha256`, `stmts`.
