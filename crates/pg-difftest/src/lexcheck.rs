//! `lexcheck`: compare `pg-lexer` token streams with the oracle's
//! `core_yylex` and `base_yylex`, token by token (code, value, start, end),
//! then the first error and the notices. Comparing both levels localises a
//! bug to the scanner or the filter.
//!
//! New golden cases come from the oracle through the `golden` command, not
//! from here.
//!
//! TODO(M2): also run the exhaustive enumeration of every string up to
//! length 4 over a ~40-symbol alphabet (about 2.6M inputs) here; it nails
//! operator trimming, comment starts, number-fail rules and dollar tags.

pub fn run(args: &[String]) -> super::CmdResult {
    unimplemented!("M2: lexcheck")
}
