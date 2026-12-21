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

    /// Every pin is well formed and its vendored files are from it. The
    /// tags themselves are not spelled out here, so that `bump-pin` needs
    /// no test edited (decision D71).
    #[test]
    fn repository_pins_are_well_formed() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let pins = parse(&std::fs::read_to_string(root.join("pins.tsv")).unwrap()).unwrap();
        assert!(pins.iter().any(|p| p.feature == "pg18"), "{pins:?}");
        for pin in pins {
            let major = pin.feature.trim_start_matches("pg");
            assert!(
                pin.tag.starts_with(&format!("REL_{major}_")),
                "{pin:?}: the tag is not a release of {major}"
            );
            let vendored = std::fs::read_to_string(
                root.join("vendor/postgres").join(&pin.feature).join("PIN"),
            )
            .unwrap();
            assert_eq!(
                vendored.trim_end(),
                format!("{}\t{}\t{}", pin.feature, pin.tag, pin.commit),
                "vendor/postgres/{} is stale: run `cargo xtask vendor --pg {major}`",
                pin.feature
            );
        }
    }

    #[test]
    fn rejects_short_commits() {
        assert!(parse("pg18\tREL_18_7\tf5c41f6").is_err());
    }
}
