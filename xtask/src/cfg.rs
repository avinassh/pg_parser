//! The `#[cfg(...)]` attributes that hand-written code uses where two
//! PostgreSQL majors differ (decision D72), as the generators that read
//! that code by its text meet them: a runtime helper, or one of its
//! parameters, that exists for one major only.
//!
//! Only the two forms the convention allows are understood: `feature =
//! "pg18"` (the code of PostgreSQL 18, the oldest major that behaves this
//! way) and `not(feature = "pg18")` (the code of every later major). Any
//! other `cfg` is an error, so that a new form is taught here instead of
//! being misread.

/// Whether the attribute `attr` (one line, such as `#[cfg(feature =
/// "pg18")]`) keeps an item in the build for `feature`. Attributes other
/// than `cfg` keep it.
pub fn allows(attr: &str, feature: &str) -> Result<bool, String> {
    let attr = attr.trim();
    let Some(inner) = attr
        .strip_prefix("#[cfg(")
        .and_then(|s| s.strip_suffix(")]"))
    else {
        return Ok(true);
    };
    let inner = inner.trim();
    if let Some(f) = feature_eq(inner) {
        return Ok(f == feature);
    }
    if let Some(f) = inner
        .strip_prefix("not(")
        .and_then(|s| s.strip_suffix(')'))
        .and_then(|s| feature_eq(s.trim()))
    {
        return Ok(f != feature);
    }
    Err(format!(
        "{attr}: only `cfg(feature = \"pgNN\")` and `cfg(not(feature = \"pgNN\"))` mark \
         code of one major (xtask/src/cfg.rs)"
    ))
}

/// `feature = "pg18"` → `pg18`.
fn feature_eq(s: &str) -> Option<&str> {
    let rest = s.strip_prefix("feature")?.trim_start().strip_prefix('=')?;
    rest.trim()
        .strip_prefix('"')?
        .strip_suffix('"')
        .filter(|f| !f.contains('"'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_and_their_negation() {
        assert_eq!(allows("#[cfg(feature = \"pg18\")]", "pg18"), Ok(true));
        assert_eq!(allows("#[cfg(feature = \"pg18\")]", "pg19"), Ok(false));
        assert_eq!(
            allows("  #[cfg(not(feature = \"pg18\"))]", "pg18"),
            Ok(false)
        );
        assert_eq!(allows("#[cfg(not(feature = \"pg18\"))]", "pg19"), Ok(true));
        assert_eq!(allows("#[inline]", "pg18"), Ok(true));
        assert_eq!(
            allows("#[allow(clippy::too_many_arguments)]", "pg19"),
            Ok(true)
        );
        assert!(allows("#[cfg(any(feature = \"pg18\", test))]", "pg18").is_err());
        assert!(allows("#[cfg(test)]", "pg18").is_err());
    }
}
