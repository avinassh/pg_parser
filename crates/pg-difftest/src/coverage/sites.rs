//! The second counter of the coverage gate: the error sites of the
//! parser's C ([`pg_lexer::site::SITES`]) that an input hits with the
//! error or notice PostgreSQL gives, site included (decision D65).
//!
//! Every [`PgError`] and [`Notice`] of the port names its site, and the
//! oracle reports where PostgreSQL raised each message, as elog.c records
//! it (`pg_oracle::Message::filename` and `lineno`). An input whose parse
//! raises anything is parsed by the oracle too, and each message is
//! compared:
//!
//! ```text
//! ours rendered == PostgreSQL's rendered     (SQLSTATE, text, detail, hint, cursor)
//!   and ours.site.via(text) == (filename, lineno)
//!       -> hit: ours.site, and the scanner_yyerror ereport it went through
//! ours rendered == PostgreSQL's rendered, another site
//!       -> WRONG SITE: the port names the wrong call (fails the run)
//! ours rendered != PostgreSQL's rendered
//!       -> a difference, which `check` reports and fails on; no hit
//! ```
//!
//! A yyerror-style site reports through `scanner_yyerror`'s `ereport`
//! (`Site::via`), which is the site PostgreSQL names; both count as hit.

use pg_lexer::dump::{write_error, write_notice};
use pg_lexer::site::Site;
use pg_lexer::{Notice, PgError};
use pg_oracle::{Message, ParseVerdict};

use crate::check::inputs::Input;
use crate::golden::render_message;
use crate::pool::Oracle;

/// What one input showed of the error sites.
#[derive(Default)]
pub struct Seen {
    /// Sites hit with PostgreSQL's message and site.
    pub hit: Vec<Site>,
    /// Messages equal to PostgreSQL's from another site: the port names
    /// the wrong call.
    pub wrong: Vec<String>,
    /// Messages that differ from PostgreSQL's, which `check` fails on.
    pub differs: Vec<String>,
}

/// Compare our error and notices for `input` with the oracle's. Asks the
/// oracle only when the parse raised something; an input the oracle
/// cannot answer for (it crashed) shows nothing.
pub fn compare(
    oracle: &mut Oracle,
    input: &Input,
    error: Option<&PgError>,
    notices: &[Notice],
) -> Seen {
    let mut seen = Seen::default();
    if error.is_none() && notices.is_empty() {
        return seen;
    }
    // Like the oracle, the parser stops at the first NUL (decision D6).
    let source = input.sql.split('\0').next().unwrap_or("");
    let Ok(verdict) = oracle.parse(&input.sql, input.mode.oracle(), input.gucs) else {
        return seen;
    };
    let (their_error, their_notices) = match &verdict {
        ParseVerdict::Accept { notices, .. } => (None, notices),
        ParseVerdict::Reject { error, notices } => (Some(error), notices),
    };
    if their_notices.len() == notices.len() {
        for (ours, theirs) in notices.iter().zip(their_notices) {
            let mut line = String::new();
            write_notice(&mut line, ours, source);
            seen.message(input, ours.site, &ours.message, line, theirs);
        }
    } else {
        seen.differs.push(format!(
            "{} {}: {} notice(s), PostgreSQL {}",
            input.set,
            input.label,
            notices.len(),
            their_notices.len()
        ));
    }
    match (error, their_error) {
        (Some(ours), Some(theirs)) => {
            let mut line = String::new();
            write_error(&mut line, ours, source);
            seen.message(input, ours.site, &ours.message, line, theirs);
        }
        (Some(ours), None) => seen.differs.push(format!(
            "{} {}: ours rejects ({}), PostgreSQL accepts",
            input.set, input.label, ours.site
        )),
        _ => {}
    }
    seen
}

impl Seen {
    /// One message of ours, `line` as rendered, against PostgreSQL's.
    fn message(&mut self, input: &Input, site: Site, text: &str, line: String, theirs: &Message) {
        let mut expected = String::new();
        render_message(&mut expected, theirs);
        if line != expected {
            self.differs.push(format!(
                "{} {}: at {site}\n  ours:       {line}\n  PostgreSQL: {expected}",
                input.set, input.label
            ));
            return;
        }
        let via = site.via(text);
        if (theirs.filename.as_str(), u32::try_from(theirs.lineno).ok())
            != (via.file(), Some(via.line()))
        {
            self.wrong.push(format!(
                "WRONG SITE {} {}: ours {site} (reported at {via}), PostgreSQL's {} L{}\n  {expected}",
                input.set, input.label, theirs.filename, theirs.lineno
            ));
            return;
        }
        self.hit.push(site);
        if via != site {
            self.hit.push(via);
        }
    }
}

/// `scan.l L742`, the key of a site in the record. A later major's sites are
/// on that major's lines, so its record names each with the tag of the tree
/// the site table was generated from, as a citation names it (AGENT.md rule
/// 9; `xtask check-cites`): `scan.l L717 at REL_19_0`.
pub fn key(site: Site) -> String {
    if cfg!(feature = "pg18") {
        site.to_string()
    } else {
        format!("{site} at {}", vendored_tag())
    }
}

/// The vendored tree of the build's major, `<feature>\t<tag>\t<commit>`: the
/// tree `cargo xtask gen-errors` read the sites from, so its tag is theirs
/// after any `bump-pin`.
#[cfg(feature = "pg18")]
const VENDORED_PIN: &str = include_str!("../../../../vendor/postgres/pg18/PIN");
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
const VENDORED_PIN: &str = include_str!("../../../../vendor/postgres/pg19/PIN");

/// The tag of [`VENDORED_PIN`], such as `REL_19_0`.
fn vendored_tag() -> &'static str {
    VENDORED_PIN.split('\t').nth(1).unwrap_or_default()
}

/// `<xq,xe,xus><<EOF>>: unterminated quoted string`: what the record
/// says of a site after its key.
pub fn describe(site: Site) -> String {
    let Some(info) = site.info() else {
        return String::new();
    };
    let message = info.message.unwrap_or("(a variable)");
    let text = format!("{}: {message}", info.context);
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pg_lexer::site::{gram_y, scan_l};

    fn input() -> Input {
        Input {
            set: "inputs",
            label: "test".into(),
            sql: "SELECT 'x".into(),
            gucs: pg_oracle::Gucs::default(),
            mode: crate::sentences::Mode::Default,
        }
    }

    /// The line the oracle reports for `site`.
    fn line(site: Site) -> i32 {
        i32::try_from(site.line()).expect("a line")
    }

    fn message(text: &str, filename: &str, lineno: i32) -> Message {
        Message {
            severity: "ERROR",
            sqlstate: "42601".into(),
            message: text.into(),
            detail: None,
            hint: None,
            cursor: 8,
            filename: filename.into(),
            lineno,
        }
    }

    fn error(site: Site, text: &str) -> PgError {
        PgError {
            sqlstate: pg_lexer::SqlState(*b"42601"),
            message: text.into(),
            detail: None,
            hint: None,
            position: Some(7),
            site,
        }
    }

    fn seen(ours: &PgError, theirs: &Message) -> Seen {
        let mut seen = Seen::default();
        let mut line = String::new();
        write_error(&mut line, ours, "SELECT 'x");
        seen.message(&input(), ours.site, &ours.message, line, theirs);
        seen
    }

    #[test]
    fn a_yyerror_site_is_hit_with_the_ereport_it_reports_through() {
        let text = "unterminated quoted string at or near \"'x\"";
        // The oracle reports the line of the build's major (decision D74).
        let reported = message(text, "scan.l", line(scan_l::L1236));
        let got = seen(&error(scan_l::L742, text), &reported);
        assert_eq!(got.hit, [scan_l::L742, scan_l::L1236]);
        assert!(got.wrong.is_empty() && got.differs.is_empty());
    }

    #[test]
    fn an_equal_message_from_another_site_is_a_wrong_site() {
        let text = "syntax error at or near \"'x\"";
        let reported = message(text, "scan.l", line(scan_l::L1236));
        let got = seen(&error(gram_y::L19041, text), &reported);
        assert!(got.hit.is_empty());
        assert_eq!(got.wrong.len(), 1, "{:?}", got.wrong);
        let ours = format!("WRONG SITE inputs test: ours {}", gram_y::L19041);
        assert!(got.wrong[0].starts_with(&ours), "{:?}", got.wrong);
    }

    #[test]
    fn a_different_message_hits_nothing() {
        let got = seen(
            &error(scan_l::L742, "unterminated quoted string at end of input"),
            &message(
                "unterminated quoted string at or near \"'x\"",
                "scan.l",
                line(scan_l::L1236),
            ),
        );
        assert!(got.hit.is_empty() && got.wrong.is_empty());
        assert_eq!(got.differs.len(), 1);
    }

    #[test]
    fn sites_are_described_by_context_and_message() {
        #[cfg(feature = "pg18")]
        assert_eq!(key(scan_l::L742), "scan.l L742");
        // The same call, on its line in PostgreSQL 19 (decision D74).
        #[cfg(not(feature = "pg18"))]
        assert_eq!(key(scan_l::L742), "scan.l L717 at REL_19_0");
        // The tag is the vendored tree's, the tree the site lines come from.
        assert!(vendored_tag().starts_with("REL_"), "{VENDORED_PIN:?}");
        assert_eq!(
            describe(scan_l::L742),
            "<xq,xe,xus><<EOF>>: unterminated quoted string"
        );
        assert_eq!(describe(gram_y::L18694), "base_yyerror: (a variable)");
        assert_eq!(describe(Site::PORT), "");
    }
}
