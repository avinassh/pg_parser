//! `gen-errors --pg 18` (milestone **M4**): the tables of PostgreSQL's
//! errors that the lexer and the parser raise (decisions D63 and D65).
//!
//! * `errcodes.rs`: one constant per line of
//!   `src/backend/utils/errcodes.txt`, named as the C macro that
//!   `generate-errcodes.pl` writes into `errcodes.h`
//!   (`ERRCODE_SYNTAX_ERROR`), whose value is the SQLSTATE
//!   (`SqlState(*b"42601")`), with the file's sections as comments, and
//!   `ERRCODES`, every code in file order with its macro name.
//! * `sites.rs`: one constant per error site of the parser's C, that is
//!   per call of `ereport`, `elog` or a yyerror-style function in gram.y,
//!   scan.l and parser.c and in the helpers of other files whose errors
//!   the port reproduces ([`sites::SOURCES`]), named by file and line
//!   (`gram_y::L19041`), and `SITES`, every site with its kind, level,
//!   context and message. Errors and notices carry their site, and
//!   `pg-difftest coverage` fails when one is not hit that its record
//!   does not list.
//!
//! The vendored files must match their recorded SHA-256. The output
//! directory is a parameter so that `check-fresh` can generate into a
//! temporary one; it is shared with `gen-keywords`, which writes
//! `keywords.rs` there.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::pin::Pin;

mod sites;

/// The files `gen-errors` writes. `README.md` beside them is hand-written.
pub const OUTPUTS: &[&str] = &["errcodes.rs", "sites.rs"];

/// The vendored list of error codes, relative to the PostgreSQL tree.
const ERRCODES_TXT: &str = "src/backend/utils/errcodes.txt";

/// `crates/pg-lexer/src/generated/<feature>`, which `gen-keywords` writes
/// into too.
pub fn output_dir(root: &Path, feature: &str) -> PathBuf {
    crate::gen_keywords::output_dir(root, feature)
}

pub fn run(root: &Path, feature: &str) -> super::CmdResult {
    let pin = super::pin::load(root, feature)?;
    let out = output_dir(root, feature);
    let (codes, sites) = generate(root, &pin, &out)?;
    println!(
        "gen-errors: wrote {} for {} {}: {} error codes in {} classes, {} error sites",
        out.strip_prefix(root).unwrap_or(&out).display(),
        pin.feature,
        pin.tag,
        codes.iter().filter(|l| matches!(l, Line::Code(_))).count(),
        codes
            .iter()
            .filter(|l| matches!(l, Line::Section(_)))
            .count(),
        sites.len(),
    );
    Ok(())
}

/// Read errcodes.txt and the sources of [`sites::SOURCES`], and write
/// [`OUTPUTS`] into `out`.
pub fn generate(
    root: &Path,
    pin: &Pin,
    out: &Path,
) -> Result<(Vec<Line>, Vec<sites::Site>), String> {
    let text = read_vendored(root, &pin.feature, ERRCODES_TXT)?;
    let shown = format!("vendor/postgres/{}/{ERRCODES_TXT}", pin.feature);
    let lines = parse_errcodes(&text).map_err(|e| format!("{shown}: {e}"))?;
    let all = sites_of_major(root, &pin.feature)?;
    let names = site_names(root, &pin.feature, &all)?;
    std::fs::create_dir_all(out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    for (name, text) in [
        ("errcodes.rs", render_errcodes(pin, &shown, &lines)),
        ("sites.rs", sites::render(pin, &all, &names)?),
    ] {
        let path = out.join(name);
        std::fs::write(&path, text).map_err(|e| format!("writing {}: {e}", path.display()))?;
    }
    Ok((lines, all))
}

/// Every error site of a major's vendored C, in the order of `SITES`.
fn sites_of_major(root: &Path, feature: &str) -> Result<Vec<sites::Site>, String> {
    let mut all = Vec::new();
    for source in sites::SOURCES {
        let text = read_vendored(root, feature, source.rel)?;
        all.extend(sites::sites_of(source, &text)?);
    }
    Ok(all)
}

/// The constant names of a major's sites, `all` (decision D74): each
/// site's line in the oldest major of `pins.tsv` ([`sites::names`]).
fn site_names(root: &Path, feature: &str, all: &[sites::Site]) -> Result<Vec<String>, String> {
    let oldest = oldest_major(root)?;
    if oldest == feature {
        return Ok(sites::names(all, None, feature));
    }
    let old = sites_of_major(root, &oldest)?;
    Ok(sites::names(all, Some(&old), feature))
}

/// The constant of each error site in gram.y, by line, for the actions
/// that `gen-actions` writes: `L19041` names the site on that line at the
/// oldest major, and the same call at a newer one.
pub fn gram_y_site_names(
    root: &Path,
    feature: &str,
) -> Result<std::collections::HashMap<u32, String>, String> {
    let all = sites_of_major(root, feature)?;
    let names = site_names(root, feature, &all)?;
    Ok(all
        .iter()
        .zip(names)
        .filter(|(site, _)| site.file == "gram.y")
        .map(|(site, name)| (site.line, name))
        .collect())
}

/// One error site of a major, as `bump-pin` and `add-major` report it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteConstant {
    /// What finds the same call in another release ([`sites::key`]).
    pub key: String,
    /// `gram_y::L19041`, as code names it.
    pub constant: String,
    /// `context: message`.
    pub what: String,
}

/// A major's error sites, in the order of `SITES`, each with its constant
/// as `gen-errors` would name it now (decision D74).
pub fn site_constants(root: &Path, feature: &str) -> Result<Vec<SiteConstant>, String> {
    let all = sites_of_major(root, feature)?;
    let names = site_names(root, feature, &all)?;
    Ok(all
        .iter()
        .zip(names)
        .map(|(site, name)| SiteConstant {
            key: sites::key(site),
            constant: format!("{}::{name}", sites::module_of(site.file)),
            what: format!(
                "{}: {}",
                site.context,
                site.message.as_deref().unwrap_or("(not a literal)")
            ),
        })
        .collect())
}

/// The oldest major of `pins.tsv`, whose lines name every major's sites
/// (decision D74).
pub fn oldest_major(root: &Path) -> Result<String, String> {
    let pins = std::fs::read_to_string(root.join("pins.tsv"))
        .map_err(|e| format!("reading pins.tsv: {e}"))?;
    crate::pin::parse(&pins)?
        .into_iter()
        .filter_map(|pin| {
            let major: u32 = pin.feature.strip_prefix("pg")?.parse().ok()?;
            Some((major, pin.feature))
        })
        .min()
        .map(|(_, feature)| feature)
        .ok_or_else(|| "pins.tsv has no pin".to_owned())
}

/// A vendored file as text, after checking it against `SHA256SUMS`.
fn read_vendored(root: &Path, feature: &str, rel: &str) -> Result<String, String> {
    let path = crate::vendored::dir(root, feature).join(rel);
    let bytes = std::fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    if crate::sha256::hex(&bytes) != crate::vendored::sum_of(root, feature, rel)? {
        return Err(format!(
            "vendor/postgres/{feature}/{rel} differs from SHA256SUMS; never edit vendored files \
             (run `cargo xtask vendor --pg {}`)",
            feature.trim_start_matches("pg")
        ));
    }
    String::from_utf8(bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// A line of errcodes.txt that matters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// `Section: <description>`.
    Section(String),
    Code(Code),
}

/// `sqlstate E/W/S errcode_macro_name [spec_name]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    pub sqlstate: String,
    /// `E`, `W` or `S`: an error, a warning or success.
    pub kind: char,
    /// `ERRCODE_...`.
    pub macro_name: String,
    /// The PL/pgSQL condition name, when the line has one.
    pub spec_name: Option<String>,
    /// 1-based.
    pub line: usize,
}

/// Parse errcodes.txt as `generate-errcodes.pl` reads it: `#` lines and
/// blank lines are comments, `Section:` lines head a class, and every
/// other line is `sqlstate E/W/S macro [spec_name]`. Also checks what
/// the Perl script takes for granted: five-character codes of digits and
/// upper-case letters, and macro names that start with `ERRCODE_` and
/// appear once.
pub fn parse_errcodes(text: &str) -> Result<Vec<Line>, String> {
    let mut lines = Vec::new();
    let mut macros = std::collections::BTreeSet::new();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if let Some(section) = line.strip_prefix("Section:") {
            lines.push(Line::Section(section.trim().to_owned()));
            continue;
        }
        let bad = |what: &str| format!("line {}: {what}: {line:?}", n + 1);
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (sqlstate, kind, macro_name, spec_name) = match fields[..] {
            [s, k, m] => (s, k, m, None),
            [s, k, m, spec] => (s, k, m, Some(spec.to_owned())),
            _ => return Err(bad("expected three or four fields")),
        };
        if sqlstate.len() != 5
            || !sqlstate
                .bytes()
                .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
        {
            return Err(bad("the SQLSTATE is not five digits or upper-case letters"));
        }
        let kind = match kind {
            "E" => 'E',
            "W" => 'W',
            "S" => 'S',
            _ => return Err(bad("the second field is not E, W or S")),
        };
        if !macro_name.starts_with("ERRCODE_")
            || !macro_name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(bad("the macro name is not ERRCODE_ in upper case"));
        }
        if !macros.insert(macro_name) {
            return Err(bad("the macro name appears twice"));
        }
        lines.push(Line::Code(Code {
            sqlstate: sqlstate.to_owned(),
            kind,
            macro_name: macro_name.to_owned(),
            spec_name,
            line: n + 1,
        }));
    }
    if !lines.iter().any(|l| matches!(l, Line::Code(_))) {
        return Err("no error codes".into());
    }
    Ok(lines)
}

fn render_errcodes(pin: &Pin, shown: &str, lines: &[Line]) -> String {
    let major = pin.feature.trim_start_matches("pg");
    let mut s = format!(
        "// @generated by `cargo xtask gen-errors --pg {major}`. Do not edit.\n\
         //\n\
         // Source: {shown} of PostgreSQL {tag}\n\
         // ({commit}): one constant per error code, named as\n\
         // generate-errcodes.pl names its macro in errcodes.h.\n\
         \n\
         use crate::diag::SqlState;\n",
        tag = pin.tag,
        commit = pin.commit,
    );
    let mut codes = Vec::new();
    for line in lines {
        match line {
            Line::Section(section) => {
                let _ = write!(s, "\n// {section}\n");
            }
            Line::Code(code) => {
                let kind = match code.kind {
                    'E' => "an error",
                    'W' => "a warning",
                    _ => "success",
                };
                let spec = code
                    .spec_name
                    .as_ref()
                    .map_or(String::new(), |spec| format!(" `{spec}`,"));
                let _ = write!(
                    s,
                    "\n/// `{}`,{spec} {kind} (errcodes.txt L{}).\n\
                     pub const {}: SqlState = SqlState(*b\"{}\");\n",
                    code.sqlstate, code.line, code.macro_name, code.sqlstate
                );
                codes.push(code);
            }
        }
    }
    let _ = write!(
        s,
        "\n/// Every code of errcodes.txt in file order, with its macro name. Six\n\
         /// SQLSTATEs have two names.\n\
         pub static ERRCODES: [(&str, SqlState); {}] = [\n",
        codes.len()
    );
    for code in &codes {
        let _ = writeln!(s, "    ({:?}, {}),", code.macro_name, code.macro_name);
    }
    s.push_str("];\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "# comment\n\
        \n\
        Section: Class 00 - Successful Completion\n\
        \n\
        00000    S    ERRCODE_SUCCESSFUL_COMPLETION      successful_completion\n\
        Section: Class 22 - Data Exception\n\
        # a comment inside a class\n\
        22008    E    ERRCODE_DATETIME_FIELD_OVERFLOW    datetime_field_overflow\n\
        22008    E    ERRCODE_DATETIME_VALUE_OUT_OF_RANGE\n";

    #[test]
    fn errcodes_txt_parses_like_generate_errcodes_pl() {
        let lines = parse_errcodes(TEXT).expect("parses");
        assert_eq!(lines.len(), 5);
        assert_eq!(
            lines[0],
            Line::Section("Class 00 - Successful Completion".into())
        );
        let Line::Code(code) = &lines[4] else {
            panic!("a code: {lines:?}");
        };
        assert_eq!(
            (code.sqlstate.as_str(), code.kind, code.line),
            ("22008", 'E', 9)
        );
        assert_eq!(code.macro_name, "ERRCODE_DATETIME_VALUE_OUT_OF_RANGE");
        assert_eq!(code.spec_name, None);
    }

    #[test]
    fn malformed_lines_are_errors() {
        for bad in [
            "2200    E    ERRCODE_X",
            "22000    X    ERRCODE_X",
            "22000    E    errcode_x",
            "22000    E",
            "22000    E    ERRCODE_X    x    y",
            "22000    E    ERRCODE_X\n22001    E    ERRCODE_X",
            "",
        ] {
            assert!(parse_errcodes(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_table_names_every_code() {
        let pin = Pin {
            feature: "pg18".into(),
            tag: "REL_18_7".into(),
            commit: "f5c41f66".into(),
        };
        let text = render_errcodes(&pin, "errcodes.txt", &parse_errcodes(TEXT).unwrap());
        assert!(text.contains(
            "\n// Class 22 - Data Exception\n\n\
             /// `22008`, `datetime_field_overflow`, an error (errcodes.txt L8).\n\
             pub const ERRCODE_DATETIME_FIELD_OVERFLOW: SqlState = SqlState(*b\"22008\");\n"
        ));
        assert!(text.contains(
            "/// `22008`, an error (errcodes.txt L9).\n\
             pub const ERRCODE_DATETIME_VALUE_OUT_OF_RANGE"
        ));
        assert!(text.ends_with(
            "pub static ERRCODES: [(&str, SqlState); 3] = [\n    \
             (\"ERRCODE_SUCCESSFUL_COMPLETION\", ERRCODE_SUCCESSFUL_COMPLETION),\n    \
             (\"ERRCODE_DATETIME_FIELD_OVERFLOW\", ERRCODE_DATETIME_FIELD_OVERFLOW),\n    \
             (\"ERRCODE_DATETIME_VALUE_OUT_OF_RANGE\", ERRCODE_DATETIME_VALUE_OUT_OF_RANGE),\n\
             ];\n"
        ));
    }
}
