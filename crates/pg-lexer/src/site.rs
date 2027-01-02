//! Where PostgreSQL raises each error and notice that the port
//! reproduces: the C file's base name and the line of the `ereport`,
//! `elog` or yyerror-style call, which is what elog.c records in
//! `ErrorData` (`filename`, `lineno`) and a server sends as the `F` and
//! `L` fields of an ErrorResponse (decision D65).
//!
//! Every [`PgError`](crate::PgError) and [`Notice`](crate::Notice)
//! carries its [`Site`]. The code that raises one names it with a
//! constant of the table `cargo xtask gen-errors` generates from the
//! vendored C: `gram_y::L19041` is the `ereport` on line 19041 of
//! gram.y. A constant exists only for a line that holds such a call,
//! and a `Site` cannot be built any other way, so a site cannot be made
//! up. A `Site` is the call's index in [`SITES`]: two bytes, which fit
//! in padding, so a [`PgError`](crate::PgError) is 88 bytes with it, as
//! it was without (decision D26).
//!
//! An error that is replaced while it is being raised, as
//! [`errposition`](crate::diag::errposition) replaces one whose position
//! falls inside a character, carries the replacement's site, the one
//! PostgreSQL reports.
//!
//! A yyerror-style site (`yyerror`, `parser_yyerror`, `scanner_yyerror`
//! and Bison's own calls of `base_yyerror`) reports through one of
//! `scanner_yyerror`'s two `ereport`s, `scan_l::L1228` ("at end of
//! input") and `scan_l::L1236` ("at or near"), which is the site elog.c
//! records; the error carries the call's site, and [`Site::via`] names
//! the `ereport`.
//!
//! `pg-difftest coverage` counts a site as hit when the error or notice
//! that carries it equals the oracle's, site included, and fails when a
//! site of [`SITES`] is not hit that its record does not list.

use std::fmt;

/// A call in PostgreSQL's C that raises an error or a notice: one of the
/// constants of the per-file modules (`gram_y`, `scan_l`, `parser_c`,
/// ...), or [`Site::PORT`]. It orders as [`SITES`] does: by file, in the
/// order of the modules, then by line.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Site(u16);

impl Site {
    /// For the generated table only, so that no other site exists: the
    /// call's index in [`SITES`].
    const fn at(index: u16) -> Site {
        Site(index)
    }

    /// An error of the port's own, which PostgreSQL has no call for: a
    /// state that would be a bug in the port, such as an action reading a
    /// value its rule does not have. Always `XX000`.
    pub const PORT: Site = Site(u16::MAX);

    /// This site's entry in [`SITES`]; `None` for [`Site::PORT`].
    pub fn info(self) -> Option<&'static SiteInfo> {
        SITES.get(usize::from(self.0))
    }

    /// The file's base name, `"gram.y"`, as `ErrorData.filename` holds
    /// it; empty for [`Site::PORT`].
    pub fn file(self) -> &'static str {
        self.info().map_or("", |info| info.file)
    }

    /// The 1-based line of the call, as `ErrorData.lineno` holds it: the
    /// line of the called name when the call spans lines, as GCC expands
    /// `__LINE__` there. 0 for [`Site::PORT`].
    pub fn line(self) -> u32 {
        self.info().map_or(0, |info| info.line)
    }

    /// Every site of [`SITES`], in its order.
    pub fn all() -> impl Iterator<Item = Site> {
        (0..SITES.len()).filter_map(|i| u16::try_from(i).ok().map(Site))
    }

    /// The site of [`SITES`] at `file` and `line`, as a server or the
    /// oracle reports them, if there is one.
    pub fn find(file: &str, line: u32) -> Option<Site> {
        Site::all().find(|site| site.file() == file && site.line() == line)
    }

    /// The `ereport` that reports an error raised here, as elog.c
    /// records it: for a yyerror-style site, `scanner_yyerror`'s
    /// `ereport` that formats `message` (scan.l L1222-L1243: "at end of
    /// input" or "at or near"); for any other site, the site itself.
    pub fn via(self, message: &str) -> Site {
        match self.info().map(|info| info.kind) {
            Some(Kind::Yyerror) if message.ends_with(" at end of input") => scan_l::L1228,
            Some(Kind::Yyerror) => scan_l::L1236,
            _ => self,
        }
    }
}

impl fmt::Debug for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// `gram.y L19041`, as the port cites C; `port` for [`Site::PORT`].
impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self == Site::PORT {
            f.write_str("port")
        } else {
            write!(f, "{} L{}", self.file(), self.line())
        }
    }
}

/// How a site raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `ereport(level, ...)`.
    Ereport,
    /// `elog(level, ...)`: XX000 for an ERROR, no cursor.
    Elog,
    /// `yyerror`, `parser_yyerror` or `scanner_yyerror`: a 42601 ERROR
    /// through `scanner_yyerror` ([`Site::via`]).
    Yyerror,
}

/// A site as the generator read it from the C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SiteInfo {
    /// The file's base name, `"gram.y"`.
    pub file: &'static str,
    /// The line of the called name.
    pub line: u32,
    pub kind: Kind,
    /// `"ERROR"`, `"WARNING"` or `"NOTICE"`, as the call names it;
    /// `"ERROR"` for [`Kind::Yyerror`].
    pub level: &'static str,
    /// The C function, gram.y rule or flex pattern the call is in.
    pub context: &'static str,
    /// The format string of `errmsg` (or `elog`), or the message of a
    /// yyerror-style call, with C's escapes read; `None` when the
    /// message is a variable (`base_yyerror`'s `msg`).
    pub message: Option<&'static str>,
}

/// The constants, one module per file, and [`SITES`]. Generated by
/// `cargo xtask gen-errors` from the vendored C. Every major names a site
/// by its line in PostgreSQL 18, the oldest major of `pins.tsv`, so that
/// code names it once: in a pg19 build `gram_y::L19041` is the same call
/// on another line, whose [`Site::line`] is PostgreSQL 19's. A call that
/// PostgreSQL 18 does not have is named by its own line and its major,
/// `gram_y::L19897_PG19` (decision D74).
#[cfg(feature = "pg18")]
#[rustfmt::skip]
#[path = "generated/pg18/sites.rs"]
mod table;
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
#[rustfmt::skip]
#[path = "generated/pg19/sites.rs"]
mod table;

pub use table::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_are_unique_and_known() {
        let mut seen: Vec<(&str, u32)> = Site::all().map(|s| (s.file(), s.line())).collect();
        seen.dedup();
        assert_eq!(seen.len(), SITES.len());
        assert_eq!(Site::all().count(), SITES.len());
        for site in Site::all() {
            assert_eq!(Site::find(site.file(), site.line()), Some(site));
        }
        assert!(gram_y::L18694 < scan_l::L742, "by file, then by line");
        assert!(scan_l::L742 < scan_l::L1228);
        assert_eq!((Site::PORT.file(), Site::PORT.line()), ("", 0));
        assert_eq!(
            gram_y::L18694.info().map(|i| i.context),
            Some("base_yyerror")
        );
        assert_eq!(Site::PORT.info(), None);
        assert_eq!(Site::PORT.to_string(), "port");
        // A constant is named by its line in PostgreSQL 18, and stands for
        // the same call in PostgreSQL 19, on its own line (decision D74).
        #[cfg(feature = "pg18")]
        let (base_yyerror, unterminated) = (18694, 742);
        #[cfg(not(feature = "pg18"))]
        let (base_yyerror, unterminated) = (19000, 717);
        assert_eq!(gram_y::L18694.line(), base_yyerror);
        assert_eq!(Site::find("gram.y", base_yyerror), Some(gram_y::L18694));
        assert_eq!(Site::find("gram.y", base_yyerror + 1), None);
        assert_eq!(scan_l::L742.to_string(), format!("scan.l L{unterminated}"));
        assert_eq!(format!("{:?}", scan_l::L742), scan_l::L742.to_string());
    }

    /// A site fits in the padding of an error (decision D26).
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn a_site_costs_an_error_nothing() {
        assert_eq!(std::mem::size_of::<Site>(), 2);
        assert_eq!(std::mem::size_of::<crate::PgError>(), 88);
    }

    /// Every yyerror-style call reports through scanner_yyerror's two
    /// `ereport`s, whose formats [`Site::via`] tells apart.
    #[test]
    fn yyerror_sites_report_through_scanner_yyerror() {
        for at in [scan_l::L1228, scan_l::L1236] {
            let info = at.info().expect("in the table");
            assert_eq!(
                (info.kind, info.context),
                (Kind::Ereport, "scanner_yyerror")
            );
        }
        assert_eq!(
            scan_l::L1228.info().unwrap().message,
            Some("%s at end of input")
        );
        let via = |site: Site, message| site.via(message);
        assert_eq!(
            via(scan_l::L742, "unterminated quoted string at end of input"),
            scan_l::L1228
        );
        assert_eq!(
            via(gram_y::L18694, "syntax error at or near \"x\""),
            scan_l::L1236
        );
        assert_eq!(via(scan_l::L700, "invalid Unicode escape"), scan_l::L700);
        assert_eq!(via(Site::PORT, "x at end of input"), Site::PORT);
    }
}
