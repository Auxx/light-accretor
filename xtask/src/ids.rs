//! The IDs the documents define and cite (REQ-DEV-005).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::cli::{Command, Ctx, Outcome, Usage};

pub fn command() -> Command {
    Command {
        name: "doc-ids",
        summary: "Check the IDs the documents define and the places that cite them",
        usage: "usage: cargo xtask doc-ids\n\n\
                Checks that no ID is defined twice, that every cited ID is defined,\n\
                that each criterion is in the section of its requirement, and that\n\
                every test named after a criterion names a defined one.\n\
                Prints each error as `file:line: message`, then their count.",
        run,
    }
}

/// An ID at the place where it is defined or cited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Id {
    pub id: String,
    /// Relative to the root, with forward slashes.
    pub file: PathBuf,
    /// 1-based.
    pub line: usize,
}

fn run(ctx: &Ctx, args: &[String]) -> Result<Outcome, Usage> {
    if let Some(a) = args.first() {
        return Err(Usage(format!("unexpected argument `{a}`")));
    }
    let errors = check(&ctx.root);
    for e in &errors {
        println!("{e}");
    }
    if errors.is_empty() {
        println!("Every ID is defined once and every citation is defined");
        Ok(Outcome::Passed)
    } else {
        println!("{} errors", errors.len());
        Ok(Outcome::Failed)
    }
}

/// A finding: file, line, message.
type Finding = (String, usize, String);

/// Everything the documents and sources say about IDs.
#[derive(Default)]
struct Scan {
    defined: Vec<Id>,
    /// Every ID cited as a token, anywhere.
    cited: Vec<Id>,
    /// The criteria that test functions are named after.
    tests: Vec<Id>,
    /// Duplicate and misplaced definitions (AC-DEV-005.1, AC-DEV-005.3).
    errors: Vec<Finding>,
}

/// The folders and files that are read (REQ-DEV-005); `spikes/` and
/// `target/` are not.
const ROOTS: &[&str] = &["docs", "CLAUDE.md", ".claude", "src", "tests", "xtask"];

/// Folders that are never entered. `.claude/worktrees` holds the checkouts
/// of other tasks, which are not part of this repository's documents.
const SKIPPED_DIRS: &[&str] = &["target", "spikes", ".git"];
const SKIPPED_PATHS: &[&str] = &[".claude/worktrees"];

/// The extensions of the text files that are read; the binary samples under
/// `tests/` are not.
const TEXT_EXTENSIONS: &[&str] = &["md", "rs", "toml", "yml", "yaml", "json", "txt"];

/// The defined IDs, in each file's order. The error is every duplicate and
/// misplaced criterion, as `file:line: message` lines.
pub fn defined(root: &Path) -> Result<Vec<Id>, Vec<String>> {
    let scan = scan(root);
    if scan.errors.is_empty() {
        Ok(scan.defined)
    } else {
        Err(lines(scan.errors))
    }
}

/// The tests named after a criterion, as `Id`s of the criterion.
pub fn tests(root: &Path) -> Vec<Id> {
    scan(root).tests
}

/// All the errors of AC-DEV-005.1 to 005.4, as `file:line: message` lines.
pub fn check(root: &Path) -> Vec<String> {
    let scan = scan(root);
    let known: HashSet<&str> = scan.defined.iter().map(|d| d.id.as_str()).collect();
    let mut findings = scan.errors.clone();
    for c in &scan.cited {
        if !known.contains(c.id.as_str()) {
            findings.push((
                path_text(&c.file),
                c.line,
                format!("{} is cited but not defined", c.id),
            ));
        }
    }
    for t in &scan.tests {
        if !known.contains(t.id.as_str()) {
            findings.push((
                path_text(&t.file),
                t.line,
                format!("test named after {}, which is not defined", t.id),
            ));
        }
    }
    lines(findings)
}

fn lines(mut findings: Vec<Finding>) -> Vec<String> {
    findings.sort();
    findings.dedup();
    findings
        .into_iter()
        .map(|(file, line, message)| format!("{file}:{line}: {message}"))
        .collect()
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn scan(root: &Path) -> Scan {
    let mut scan = Scan::default();
    let mut first: HashMap<String, (String, usize)> = HashMap::new();
    for (rel, text) in text_files(root) {
        let is_rust = rel.ends_with(".rs");
        // The REQ section that a criterion has to be in.
        let mut section: Option<String> = None;
        for (n, line) in text.lines().enumerate() {
            let number = n + 1;
            let id_at = |id: String| Id {
                id,
                file: PathBuf::from(&rel),
                line: number,
            };
            for id in ids_in(line) {
                scan.cited.push(id_at(id));
            }
            let test = if is_rust { test_criterion(line) } else { None };
            if let Some(id) = test {
                scan.tests.push(id_at(id));
            }
            if rel.starts_with("docs/requirements/") && line.starts_with("## ") {
                section = definition(line, &rel).filter(|id| id.starts_with("REQ-"));
            }
            let Some(id) = definition(line, &rel) else {
                continue;
            };
            if let Some((file, at)) = first.get(&id) {
                scan.errors.push((
                    rel.clone(),
                    number,
                    format!("{id} is defined twice, first at {file}:{at}"),
                ));
                continue;
            }
            first.insert(id.clone(), (rel.clone(), number));
            if id.starts_with("AC-") && section.as_deref() != Some(&requirement_of(&id)) {
                let message = match &section {
                    Some(s) => format!("{id} is defined in the section of {s}"),
                    None => format!("{id} is defined outside a requirement's section"),
                };
                scan.errors.push((rel.clone(), number, message));
            }
            scan.defined.push(id_at(id));
        }
    }
    scan
}

/// `REQ-DEV-005` for `AC-DEV-005.3`.
fn requirement_of(criterion: &str) -> String {
    let body = criterion.strip_prefix("AC-").unwrap_or(criterion);
    let number = body.rsplit_once('.').map_or(body, |(n, _)| n);
    format!("REQ-{number}")
}

/// The ID that `line` of the file `rel` defines (REQ-DEV-005, "Defined").
fn definition(line: &str, rel: &str) -> Option<String> {
    let (wanted, heading) = if rel.starts_with("docs/requirements/") {
        if line.starts_with("## ") {
            ("REQ-", true)
        } else {
            ("AC-", false)
        }
    } else if rel == "docs/architecture/decisions.md" {
        ("D-", false)
    } else if rel == "docs/architecture/non-functional.md" {
        ("NF-", false)
    } else if rel.starts_with("docs/architecture/") {
        ("A-", false)
    } else if rel == "docs/prototype/libvips-issues.md" {
        ("LV-", true)
    } else {
        return None;
    };
    if !rel.ends_with(".md") {
        return None;
    }
    let rest = if heading {
        line.strip_prefix("## ")?
    } else {
        line.strip_prefix("- **")
            .or_else(|| line.strip_prefix("* **"))?
    };
    let (id, end) = id_at(rest.as_bytes(), 0)?;
    if !id.starts_with(wanted) {
        return None;
    }
    let after = rest.as_bytes().get(end).copied();
    match (heading, after) {
        (true, Some(b':')) | (false, Some(b'*')) => Some(id),
        _ => None,
    }
}

/// Every ID in the line that stands as a whole token.
fn ids_in(line: &str) -> Vec<String> {
    let b = line.as_bytes();
    let mut found = Vec::new();
    for i in 0..b.len() {
        if i > 0 && is_word_byte(b[i - 1]) {
            continue;
        }
        if let Some((id, _)) = id_at(b, i) {
            found.push(id);
        }
    }
    found
}

fn is_word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_'
}

/// The ID that starts at `b[i]`, and where it ends. It needs digits, so
/// placeholders such as `REQ-<AREA>-NNN` or `D-x.y` are not IDs.
fn id_at(b: &[u8], i: usize) -> Option<(String, usize)> {
    let rest = &b[i..];
    let (prefix, kind) = [
        ("REQ-", Kind::Req),
        ("AC-", Kind::Criterion),
        ("NF-", Kind::Dotted),
        ("LV-", Kind::Plain),
        ("D-", Kind::Dotted),
        ("A-", Kind::Dotted),
    ]
    .into_iter()
    .find(|(p, _)| rest.starts_with(p.as_bytes()))?;
    let mut end = i + prefix.len();
    if matches!(kind, Kind::Req | Kind::Criterion) {
        let letters = count(b, end, |c| c.is_ascii_uppercase());
        if letters == 0 || b.get(end + letters) != Some(&b'-') {
            return None;
        }
        end += letters + 1;
    }
    let digits = count(b, end, |c| c.is_ascii_digit());
    if digits == 0 {
        return None;
    }
    end += digits;
    if matches!(kind, Kind::Criterion | Kind::Dotted) {
        if b.get(end) != Some(&b'.') {
            return None;
        }
        let digits = count(b, end + 1, |c| c.is_ascii_digit());
        if digits == 0 {
            return None;
        }
        end += 1 + digits;
    }
    if b.get(end).is_some_and(|&c| is_word_byte(c)) {
        return None;
    }
    Some((String::from_utf8_lossy(&b[i..end]).into_owned(), end))
}

#[derive(Clone, Copy)]
enum Kind {
    Req,
    Criterion,
    Dotted,
    Plain,
}

fn count(b: &[u8], from: usize, f: impl Fn(u8) -> bool) -> usize {
    b.get(from..)
        .map_or(0, |s| s.iter().take_while(|&&c| f(c)).count())
}

/// The criterion that a test function on this line is named after:
/// `fn ac_hdr_003_1_x(` cites `AC-HDR-003.1`.
fn test_criterion(line: &str) -> Option<String> {
    let b = line.as_bytes();
    let mut from = 0;
    while let Some(at) = line[from..].find("fn") {
        let start = from + at;
        from = start + 2;
        if start > 0 && is_word_byte(b[start - 1]) {
            continue;
        }
        let name_at = from + count(b, from, |c| c.is_ascii_whitespace());
        if name_at == from {
            continue;
        }
        let len = count(b, name_at, |c| c.is_ascii_alphanumeric() || c == b'_');
        if let Some(id) = criterion_of(&line[name_at..name_at + len]) {
            return Some(id);
        }
    }
    None
}

fn criterion_of(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split('_').collect();
    let all = |s: &str, f: fn(&char) -> bool| !s.is_empty() && s.chars().all(|c| f(&c));
    match parts[..] {
        ["ac", area, number, n, ..]
            if all(area, char::is_ascii_lowercase)
                && all(number, char::is_ascii_digit)
                && all(n, char::is_ascii_digit) =>
        {
            Some(format!("AC-{}-{number}.{n}", area.to_ascii_uppercase()))
        }
        _ => None,
    }
}

/// The text files under the read folders: relative path (forward slashes)
/// and contents, sorted by path.
fn text_files(root: &Path) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for entry in ROOTS {
        walk(root, entry, &mut files);
    }
    files.sort();
    files
}

fn walk(root: &Path, rel: &str, files: &mut Vec<(String, String)>) {
    if SKIPPED_PATHS.contains(&rel) {
        return;
    }
    let path = root.join(rel);
    if path.is_dir() {
        let Ok(entries) = std::fs::read_dir(&path) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_dir() && SKIPPED_DIRS.contains(&name.as_str()) {
                continue;
            }
            walk(root, &format!("{rel}/{name}"), files);
        }
    } else if path
        .extension()
        .is_some_and(|e| TEXT_EXTENSIONS.iter().any(|t| e == *t))
    {
        // A file that isn't UTF-8 text is not read.
        if let Ok(text) = std::fs::read_to_string(&path) {
            files.push((rel.to_string(), text));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fixture texts hold made-up IDs, which must not count as citations
    /// when the command reads this very file (AC-DEV-005.6): they are
    /// written with `~` for `-` and `^` for a space, and turned into the
    /// real text at runtime.
    fn fx(s: &str) -> String {
        s.replace('~', "-").replace('^', " ")
    }

    /// A folder under the temp dir that is removed afterwards.
    struct Fixture {
        dir: PathBuf,
    }

    impl Fixture {
        fn new(name: &str) -> Fixture {
            let dir = std::env::temp_dir().join(format!("xtask-ids-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Fixture { dir }
        }

        fn write(&self, path: &str, text: &str) -> &Fixture {
            let full = self.dir.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, fx(text)).unwrap();
            self
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const REQS: &str =
        "# Zed\n\n## REQ~ZED~001: One\n\n- **AC~ZED~001.1** A.\n- **AC~ZED~001.2** B.\n";

    #[test]
    fn ac_dev_005_1_an_id_defined_twice_names_both_places() {
        let f = Fixture::new("dup");
        f.write("docs/requirements/zed.md", REQS);
        f.write(
            "docs/requirements/zed2.md",
            "## REQ~ZED~002: Two\n\n- **AC~ZED~002.1** A.\n\n## REQ~ZED~001: Again\n",
        );
        let errors = check(&f.dir);
        let want = fx("docs/requirements/zed.md:3");
        assert!(
            errors
                .iter()
                .any(|e| e.starts_with(&fx("docs/requirements/zed2.md:5: ")) && e.contains(&want)),
            "{errors:?}"
        );
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(defined(&f.dir).is_err());
    }

    #[test]
    fn ac_dev_005_2_a_citation_of_an_undefined_id_is_an_error_at_its_place() {
        let f = Fixture::new("cite");
        f.write("docs/requirements/zed.md", REQS);
        f.write(
            "docs/plans/p.md",
            "Covers AC~ZED~001.1 and\nAC~ZED~001.9, D~9.9. and REQ~ZED~001.\n",
        );
        let errors = check(&f.dir);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(
            errors[0].starts_with(&fx("docs/plans/p.md:2: ")),
            "{errors:?}"
        );
        assert!(errors[0].contains(&fx("AC~ZED~001.9")), "{errors:?}");
        assert!(errors[1].contains(&fx("D~9.9")), "{errors:?}");
    }

    #[test]
    fn ac_dev_005_2_ids_are_whole_tokens_and_placeholders_are_not_ids() {
        let f = Fixture::new("tokens");
        f.write("docs/requirements/zed.md", REQS);
        f.write(
            "docs/a.md",
            "UHD~1.2 XD~1.2 REQ~<AREA>~NNN AC~… D~x.y LV~N AD~1.1 ac~zed~001.1 `D~1.1x`\n",
        );
        assert_eq!(check(&f.dir), Vec::<String>::new());
    }

    #[test]
    fn ac_dev_005_2_decisions_issues_and_the_other_kinds_are_defined_by_their_files() {
        let f = Fixture::new("kinds");
        f.write(
            "docs/architecture/decisions.md",
            "- **D~1.1** Text\n- **D~1.2** More\n",
        );
        f.write("docs/architecture/non-functional.md", "- **NF~1.1** Fast\n");
        f.write("docs/architecture/overview.md", "- **A~1.1** Shape\n");
        f.write("docs/prototype/libvips-issues.md", "## LV~1: Bug\n");
        f.write("CLAUDE.md", "D~1.1, NF~1.1, A~1.1, LV~1 and D~1.2.\n");
        f.write(".claude/agents/x.md", "see D~1.1\n");
        f.write("src/a.rs", "// D~1.2\n");
        let ids: Vec<String> = defined(&f.dir).unwrap().into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["D~1.1", "D~1.2", "NF~1.1", "A~1.1", "LV~1"].map(fx));
        assert_eq!(check(&f.dir), Vec::<String>::new());
        // a D-x.y defined only in the wrong kind of place isn't defined
        f.write("docs/b.md", "- **D~7.7** Not in decisions.\n");
        f.write("docs/c.md", "## REQ~ZED~009: nope\nD~7.7\n");
        assert!(!check(&f.dir).is_empty());
    }

    #[test]
    fn ac_dev_005_2_spikes_target_and_worktrees_are_not_read() {
        let f = Fixture::new("skip");
        f.write("docs/requirements/zed.md", REQS);
        f.write("spikes/a/notes.md", "AC~ZED~009.9\n");
        f.write("target/x.md", "AC~ZED~009.9\n");
        f.write("xtask/target/x.md", "AC~ZED~009.9\n");
        f.write(".claude/worktrees/t/docs/a.md", "AC~ZED~009.9\n");
        f.write("tests/blob.bin", "AC~ZED~009.9\n");
        assert_eq!(check(&f.dir), Vec::<String>::new());
    }

    #[test]
    fn ac_dev_005_3_a_criterion_outside_its_requirement_section_is_an_error() {
        let f = Fixture::new("misplaced");
        f.write(
            "docs/requirements/zed.md",
            "## REQ~ZED~001: One\n\n- **AC~ZED~001.1** A.\n- **AC~ZED~002.1** Wrong number.\n\n\
             ## REQ~ZED~002: Two\n\n- **AC~YES~002.1** Wrong area.\n- **AC~ZED~002.2** Fine.\n\n\
             ## Notes\n\n- **AC~ZED~002.3** No section.\n",
        );
        let errors = check(&f.dir);
        let at = |n: usize| fx(&format!("docs/requirements/zed.md:{n}: "));
        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(errors[0].starts_with(&at(4)), "{errors:?}");
        assert!(errors[1].starts_with(&at(8)), "{errors:?}");
        assert!(errors[2].starts_with(&at(13)), "{errors:?}");
        assert!(errors[0].contains(&fx("REQ~ZED~001")), "{errors:?}");
    }

    #[test]
    fn ac_dev_005_4_a_test_named_after_an_undefined_criterion_is_an_error_at_the_test() {
        let f = Fixture::new("tests");
        f.write("docs/requirements/zed.md", REQS);
        f.write(
            "tests/t.rs",
            "#[test]\nfn^ac_zed_001_1_works() {}\n\nfn^ac_zed_001_7_missing() {}\n\
             fn^helper_zed_001_8() {}\nfn^ac_zed_001_9<T>() {}\nlet ac_zed_001_6 = 1;\n",
        );
        f.write("src/lib.rs", "pub fn^ac_zed_001_2_x() {}\n");
        let errors = check(&f.dir);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].starts_with(&fx("tests/t.rs:4: ")), "{errors:?}");
        assert!(errors[0].contains(&fx("AC~ZED~001.7")), "{errors:?}");
        assert!(errors[1].starts_with(&fx("tests/t.rs:6: ")), "{errors:?}");
        let found = tests(&f.dir);
        let names: Vec<(String, String, usize)> = found
            .iter()
            .map(|i| (i.id.clone(), i.file.to_string_lossy().into_owned(), i.line))
            .collect();
        let want = [
            ("AC~ZED~001.2", "src/lib.rs", 1),
            ("AC~ZED~001.1", "tests/t.rs", 2),
            ("AC~ZED~001.7", "tests/t.rs", 4),
            ("AC~ZED~001.9", "tests/t.rs", 6),
        ]
        .map(|(id, file, line)| (fx(id), file.to_string(), line));
        assert_eq!(names, want);
    }

    #[test]
    fn ac_dev_005_5_the_command_prints_file_line_message_and_the_count() {
        let f = Fixture::new("run");
        f.write("docs/requirements/zed.md", REQS);
        f.write("docs/a.md", "x\nD~9.9\n");
        let errors = check(&f.dir);
        assert_eq!(errors.len(), 1);
        let (place, message) = errors[0].split_once(": ").unwrap();
        assert_eq!(place, "docs/a.md:2");
        assert!(!message.is_empty());
        let ctx = Ctx {
            root: f.dir.clone(),
        };
        assert_eq!(run(&ctx, &[]), Ok(Outcome::Failed));
        f.write("docs/a.md", "x\n");
        assert_eq!(run(&ctx, &[]), Ok(Outcome::Passed));
    }

    #[test]
    fn ac_dev_005_5_an_argument_is_a_usage_error() {
        let ctx = Ctx {
            root: PathBuf::new(),
        };
        assert!(matches!(run(&ctx, &["x".to_string()]), Err(Usage(_))));
    }

    #[test]
    fn ac_dev_005_6_the_repository_has_no_error() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        assert_eq!(check(root), Vec::<String>::new());
    }
}
