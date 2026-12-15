//! The pin check (AC-REL-002.1, AC-REL-002.2): `third_party/libvips.toml`
//! pins every source by version, URL and SHA-256, and the Linux libraries are
//! the Windows build's, at the same versions.

use std::collections::BTreeSet;
use std::path::Path;

pub const PIN_FILE: &str = "third_party/libvips.toml";

/// Checks the pin file; returns the number of Linux libraries.
pub fn check(root: &Path) -> Result<usize, Vec<String>> {
    let text = crate::read(root, PIN_FILE).map_err(|e| vec![e])?;
    check_text(&text)
}

fn check_text(text: &str) -> Result<usize, Vec<String>> {
    let doc: toml::Table = text.parse().map_err(|e| vec![format!("{PIN_FILE}: {e}")])?;
    let mut errors = Vec::new();

    let windows = doc.get("windows-x86_64").and_then(|w| w.as_table());
    match windows {
        Some(w) => source(&mut errors, "[windows-x86_64]", w, false),
        None => errors.push(format!("{PIN_FILE} has no [windows-x86_64]")),
    }
    let windows_versions = windows
        .and_then(|w| w.get("versions"))
        .and_then(|v| v.as_table());
    if windows_versions.is_none() {
        errors.push(format!("{PIN_FILE} has no [windows-x86_64.versions]"));
    }
    let linux = doc.get("linux").and_then(|l| l.as_table());
    if linux.is_none_or(|l| l.is_empty()) {
        errors.push(format!("{PIN_FILE} has no [linux.<name>] sources"));
    }

    if let (Some(win), Some(linux)) = (windows_versions, linux) {
        for (name, pin) in linux {
            let section = format!("[linux.{name}]");
            let Some(pin) = pin.as_table() else {
                errors.push(format!("{section} is not a table"));
                continue;
            };
            source(&mut errors, &section, pin, true);
            let version = pin.get("version").and_then(|v| v.as_str());
            match (version, win.get(name).and_then(|v| v.as_str())) {
                (Some(l), Some(w)) if l != w => errors.push(format!(
                    "{section} is at {l}, but the Windows build has {w}"
                )),
                (_, None) => errors.push(format!(
                    "{section} has no version in [windows-x86_64.versions]"
                )),
                _ => {}
            }
        }
        let linux_names: BTreeSet<&String> = linux.keys().collect();
        for name in win.keys().filter(|n| !linux_names.contains(n)) {
            errors.push(format!(
                "[windows-x86_64.versions] has {name}, which has no [linux.{name}]"
            ));
        }
    }

    if errors.is_empty() {
        Ok(linux.map_or(0, |l| l.len()))
    } else {
        Err(errors)
    }
}

/// A source must have an https URL and a SHA-256, and a version if asked.
fn source(errors: &mut Vec<String>, section: &str, pin: &toml::Table, needs_version: bool) {
    let get = |key: &str| pin.get(key).and_then(|v| v.as_str());
    if needs_version && get("version").is_none_or(str::is_empty) {
        errors.push(format!("{section} has no version"));
    }
    if !get("url").is_some_and(|u| u.starts_with("https://")) {
        errors.push(format!("{section} has no https url"));
    }
    if !get("sha256").is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }) {
        errors.push(format!("{section} has no sha256 (64 lowercase hex digits)"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn file(linux_jxl: &str, windows_jxl: &str) -> String {
        format!(
            r#"
[windows-x86_64]
url = "https://example.org/vips.zip"
sha256 = "{SHA}"

[windows-x86_64.versions]
jxl = "{windows_jxl}"
vips = "8.19.0"

[linux.jxl]
version = "{linux_jxl}"
url = "https://example.org/jxl.tar.gz"
sha256 = "{SHA}"

[linux.vips]
version = "8.19.0"
url = "https://example.org/vips.tar.xz"
sha256 = "{SHA}"
"#
        )
    }

    #[test]
    fn ac_rel_002_2_matching_versions_pass() {
        assert_eq!(check_text(&file("0.13.0", "0.13.0")), Ok(2));
    }

    #[test]
    fn ac_rel_002_2_a_differing_version_fails() {
        let errors = check_text(&file("0.11.2", "0.13.0")).unwrap_err();
        assert_eq!(
            errors,
            ["[linux.jxl] is at 0.11.2, but the Windows build has 0.13.0"]
        );
    }

    #[test]
    fn ac_rel_002_2_a_library_on_one_side_only_fails() {
        let text =
            file("0.13.0", "0.13.0").replace("vips = \"8.19.0\"\n\n[linux.jxl]", "\n[linux.jxl]");
        let errors = check_text(&text).unwrap_err();
        assert_eq!(
            errors,
            ["[linux.vips] has no version in [windows-x86_64.versions]"]
        );

        let text = file("0.13.0", "0.13.0").replace(
            "vips = \"8.19.0\"\n",
            "vips = \"8.19.0\"\naom = \"3.15.3\"\n",
        );
        let errors = check_text(&text).unwrap_err();
        assert_eq!(
            errors,
            ["[windows-x86_64.versions] has aom, which has no [linux.aom]"]
        );
    }

    #[test]
    fn ac_rel_002_1_a_source_without_a_sha256_fails() {
        let text = file("0.13.0", "0.13.0").replacen(
            &format!("sha256 = \"{SHA}\"\n\n[linux.vips]"),
            "\n[linux.vips]",
            1,
        );
        let errors = check_text(&text).unwrap_err();
        assert_eq!(
            errors,
            ["[linux.jxl] has no sha256 (64 lowercase hex digits)"]
        );
    }

    #[test]
    fn ac_rel_002_2_the_repository_passes() {
        let root = crate::repo_root();
        assert!(check(&root).is_ok(), "{:?}", check(&root));
    }
}
