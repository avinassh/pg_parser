//! `pins.tsv`: which PostgreSQL commit each version feature is built from.

use std::path::Path;

/// One line of `pins.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// Cargo feature, e.g. `pg18`.
    pub feature: String,
    /// Release tag, e.g. `REL_18_7`.
    pub tag: String,
    /// Full 40-hex commit id the tag points to.
    pub commit: String,
}

/// Parse `pins.tsv` text: `#` comments, blank lines, and
/// `feature<TAB>tag<TAB>commit` lines.
pub fn parse(text: &str) -> Result<Vec<Pin>, String> {
    let mut pins = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let [feature, tag, commit] = fields[..] else {
            return Err(format!(
                "pins.tsv:{}: expected 3 tab-separated fields",
                n + 1
            ));
        };
        if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!(
                "pins.tsv:{}: commit must be a full 40-hex id",
                n + 1
            ));
        }
        pins.push(Pin {
            feature: feature.into(),
            tag: tag.into(),
            commit: commit.into(),
        });
    }
    Ok(pins)
}

/// The pin for `feature`, read from `<root>/pins.tsv`.
pub fn load(root: &Path, feature: &str) -> Result<Pin, String> {
    let text = std::fs::read_to_string(root.join("pins.tsv"))
        .map_err(|e| format!("reading pins.tsv: {e}"))?;
    parse(&text)?
        .into_iter()
        .find(|p| p.feature == feature)
        .ok_or_else(|| format!("no pin for {feature} in pins.tsv"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_pin_is_well_formed() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let pin = load(root, "pg18").unwrap();
        assert_eq!(pin.tag, "REL_18_7");
        let vendored = std::fs::read_to_string(root.join("vendor/postgres/pg18/PIN")).unwrap();
        assert_eq!(
            vendored.trim_end(),
            format!("{}\t{}\t{}", pin.feature, pin.tag, pin.commit),
            "vendor/postgres/pg18 is stale: run `cargo xtask vendor --pg 18`"
        );
    }

    #[test]
    fn rejects_short_commits() {
        assert!(parse("pg18\tREL_18_7\tf5c41f6").is_err());
    }
}
