//! The version check (REQ-REL-005).

use std::path::Path;

/// A file that carries the version, and how to read it there.
///
/// This is the one list of version carriers: the release tool's bump
/// (AC-REL-007.4) will write the same list, so a file added here is both
/// bumped and checked (AC-REL-005.3). REQ-PKG adds the MSIX manifest and the
/// AppStream metainfo.
pub struct Carrier {
    pub path: &'static str,
    /// The version in the file's text, or `None` when it carries none.
    pub read: fn(&str) -> Result<Option<String>, String>,
}

pub const CARRIERS: &[Carrier] = &[
    Carrier {
        path: "Cargo.toml",
        read: cargo_toml,
    },
    Carrier {
        path: "Cargo.lock",
        read: cargo_lock,
    },
];

/// The package whose version is the product's.
const PACKAGE: &str = "light-accretor";

fn cargo_toml(text: &str) -> Result<Option<String>, String> {
    let doc: toml::Table = text.parse().map_err(|e| format!("{e}"))?;
    Ok(doc
        .get("package")
        .and_then(|p| p.get("version"))
        .and_then(|v| v.as_str())
        .map(str::to_owned))
}

fn cargo_lock(text: &str) -> Result<Option<String>, String> {
    let doc: toml::Table = text.parse().map_err(|e| format!("{e}"))?;
    Ok(doc
        .get("package")
        .and_then(|p| p.as_array())
        .into_iter()
        .flatten()
        .find(|p| p.get("name").and_then(|n| n.as_str()) == Some(PACKAGE))
        .and_then(|p| p.get("version"))
        .and_then(|v| v.as_str())
        .map(str::to_owned))
}

/// Checks every carrier against `Cargo.toml`; returns the version.
pub fn check(root: &Path) -> Result<String, Vec<String>> {
    let texts: Vec<(&str, Result<String, String>)> = CARRIERS
        .iter()
        .map(|c| (c.path, crate::read(root, c.path)))
        .collect();
    let mut errors = Vec::new();
    let mut found = Vec::new();
    for (carrier, (_, text)) in CARRIERS.iter().zip(texts) {
        match text.and_then(|t| (carrier.read)(&t)) {
            Ok(Some(v)) => found.push((carrier.path, v)),
            Ok(None) => errors.push(format!("{} carries no version", carrier.path)),
            Err(e) => errors.push(format!("{}: {e}", carrier.path)),
        }
    }
    errors.extend(compare(&found));
    let version = found.first().map(|(_, v)| v.clone());
    match version {
        Some(v) if errors.is_empty() => Ok(v),
        _ => Err(errors),
    }
}

/// The disagreements with the first carrier (`Cargo.toml`).
fn compare(found: &[(&str, String)]) -> Vec<String> {
    let Some((first, expected)) = found.first() else {
        return Vec::new();
    };
    found[1..]
        .iter()
        .filter(|(_, v)| v != expected)
        .map(|(path, v)| format!("{path} carries {v}, but {first} has {expected}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"
version = 4

[[package]]
name = "light-accretor"
version = "1.2.3"

[[package]]
name = "xtask"
version = "0.0.0"
"#;

    #[test]
    fn ac_rel_005_1_reads_each_carrier_in_its_form() {
        assert_eq!(
            cargo_toml("[package]\nname = \"x\"\nversion = \"1.2.3\"\n")
                .unwrap()
                .as_deref(),
            Some("1.2.3")
        );
        assert_eq!(cargo_lock(LOCK).unwrap().as_deref(), Some("1.2.3"));
    }

    #[test]
    fn ac_rel_005_1_agreeing_carriers_pass() {
        let found = [
            ("Cargo.toml", "1.2.3".to_string()),
            ("Cargo.lock", "1.2.3".to_string()),
        ];
        assert!(compare(&found).is_empty());
    }

    #[test]
    fn ac_rel_005_2_a_disagreeing_carrier_fails() {
        let found = [
            ("Cargo.toml", "1.2.3".to_string()),
            ("Cargo.lock", "1.2.2".to_string()),
        ];
        assert_eq!(
            compare(&found),
            ["Cargo.lock carries 1.2.2, but Cargo.toml has 1.2.3"]
        );
    }

    #[test]
    fn ac_rel_005_2_a_carrier_without_a_version_fails() {
        assert_eq!(cargo_lock("version = 4\n").unwrap(), None);
        assert_eq!(cargo_toml("[workspace]\n").unwrap(), None);
    }

    #[test]
    fn ac_rel_005_1_the_repository_passes() {
        let root = crate::repo_root();
        assert!(check(&root).is_ok(), "{:?}", check(&root));
    }
}
