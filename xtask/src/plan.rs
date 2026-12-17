//! Keeping a plan in step with its roadmap and its tests (REQ-DEV-006).

use std::path::Path;

use crate::cli::{Command, Ctx, Outcome, Usage, print_change};
use crate::ids::{self, Id};

pub fn command() -> Command {
    Command {
        name: "plan",
        summary: "Set a plan's status, or check its criteria against its tests and roadmap",
        usage: "usage: cargo xtask plan status <plan> <status> [--write]\n\
                \x20      cargo xtask plan check <plan> [--task <n>]\n\n\
                status: draft | approved [--date <YYYY-MM-DD>] | in-progress --tasks <n>\n\
                \x20       | done --pr <n>\n\
                Sets the plan's `> Status:` line and its row in every roadmap in\n\
                docs/plans/. Prints each change and writes only with --write.\n\n\
                check: prints, for each criterion the tasks cover, its tests, `checked\n\
                another way` or `no test`; errors in the **Covers:** lines; and\n\
                differences between the plan's status and its roadmap row. Exits with 1\n\
                for an error or a criterion with no test.\n\
                <plan> is a path, or a file name in docs/plans/.",
        run,
    }
}

/// The status a plan is set to (REQ-DEV-006, `plan status`).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    Draft,
    Approved { date: String },
    InProgress { done: u32, total: u32 },
    Done { pr: u32 },
}

/// One changed line of AC-DEV-001.3.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    line: usize,
    before: String,
    after: String,
}

/// A file with its changes and its text after them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileEdit {
    file: String,
    text: String,
    changes: Vec<Change>,
}

/// What `plan check` found.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Report {
    lines: Vec<String>,
    failed: bool,
}

fn usage(message: impl Into<String>) -> Usage {
    Usage(message.into())
}

/// The positional arguments and the options of a command line.
#[derive(Default)]
struct Opts {
    positional: Vec<String>,
    write: bool,
    date: Option<String>,
    tasks: Option<String>,
    pr: Option<String>,
    task: Option<String>,
}

/// Splits `args`; an option not in `allowed` is a usage error.
fn parse_opts(args: &[String], allowed: &[&str]) -> Result<Opts, Usage> {
    let mut opts = Opts::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if !arg.starts_with("--") {
            opts.positional.push(arg.clone());
            continue;
        }
        if !allowed.contains(&arg.as_str()) {
            return Err(usage(format!("unexpected option `{arg}`")));
        }
        if arg == "--write" {
            opts.write = true;
            continue;
        }
        let Some(value) = it.next() else {
            return Err(usage(format!("`{arg}` needs a value")));
        };
        let slot = match arg.as_str() {
            "--date" => &mut opts.date,
            "--tasks" => &mut opts.tasks,
            "--pr" => &mut opts.pr,
            _ => &mut opts.task,
        };
        *slot = Some(value.clone());
    }
    Ok(opts)
}

fn number(option: &str, value: &str) -> Result<u32, Usage> {
    value
        .parse()
        .map_err(|_| usage(format!("`{option}` needs a number, not `{value}`")))
}

fn run(ctx: &Ctx, args: &[String]) -> Result<Outcome, Usage> {
    match args.split_first() {
        Some((sub, rest)) if sub == "status" => run_status(ctx, rest),
        Some((sub, rest)) if sub == "check" => run_check(ctx, rest),
        Some((sub, _)) => Err(usage(format!("unknown subcommand `{sub}`"))),
        None => Err(usage("no subcommand given")),
    }
}

fn run_status(ctx: &Ctx, args: &[String]) -> Result<Outcome, Usage> {
    let opts = parse_opts(args, &["--write", "--date", "--tasks", "--pr"])?;
    let [plan_arg, word] = opts.positional.as_slice() else {
        return Err(usage("`plan status` needs a plan and a status"));
    };
    let allowed = match word.as_str() {
        "draft" => (false, false, false),
        "approved" => (true, false, false),
        "in-progress" => (false, true, false),
        "done" => (false, false, true),
        _ => return Err(usage(format!("unknown status `{word}`"))),
    };
    for (given, allowed, name) in [
        (opts.date.is_some(), allowed.0, "--date"),
        (opts.tasks.is_some(), allowed.1, "--tasks"),
        (opts.pr.is_some(), allowed.2, "--pr"),
    ] {
        if given && !allowed {
            return Err(usage(format!("`{name}` doesn't go with `{word}`")));
        }
    }
    let plan = match resolve_plan(&ctx.root, plan_arg) {
        Ok(plan) => plan,
        Err(message) => return Ok(fail(&message)),
    };
    let status = match word.as_str() {
        "draft" => Status::Draft,
        "approved" => {
            let date = opts.date.clone().unwrap_or_else(today);
            if !is_date(&date) {
                return Err(usage(format!("`--date` must be YYYY-MM-DD, not `{date}`")));
            }
            Status::Approved { date }
        }
        "in-progress" => {
            let value = opts
                .tasks
                .as_deref()
                .ok_or_else(|| usage("`in-progress` needs `--tasks <n>`"))?;
            let done = number("--tasks", value)?;
            let text = match std::fs::read_to_string(ctx.root.join(&plan)) {
                Ok(text) => text,
                Err(e) => return Ok(fail(&format!("{plan}: {e}"))),
            };
            let total = text.lines().filter(|l| l.starts_with("### Task")).count() as u32;
            if done > total {
                return Err(usage(format!(
                    "`--tasks {done}` is more than the {total} tasks of {plan}"
                )));
            }
            Status::InProgress { done, total }
        }
        _ => {
            let value = opts
                .pr
                .as_deref()
                .ok_or_else(|| usage("`done` needs `--pr <n>`"))?;
            Status::Done {
                pr: number("--pr", value)?,
            }
        }
    };
    let edits = match status_edits(&ctx.root, &plan, &status) {
        Ok(edits) => edits,
        Err(errors) => {
            for e in errors {
                eprintln!("error: {e}");
            }
            return Ok(Outcome::Failed);
        }
    };
    for edit in &edits {
        for c in &edit.changes {
            print_change(Path::new(&edit.file), c.line, &c.before, &c.after);
        }
    }
    // AC-DEV-001.3: nothing is written without `--write`.
    if opts.write {
        for edit in &edits {
            if let Err(e) = std::fs::write(ctx.root.join(&edit.file), &edit.text) {
                return Ok(fail(&format!("{}: {e}", edit.file)));
            }
        }
    }
    Ok(Outcome::Passed)
}

fn run_check(ctx: &Ctx, args: &[String]) -> Result<Outcome, Usage> {
    let opts = parse_opts(args, &["--task"])?;
    let [plan_arg] = opts.positional.as_slice() else {
        return Err(usage("`plan check` needs a plan"));
    };
    let task = opts
        .task
        .as_deref()
        .map(|v| number("--task", v))
        .transpose()?;
    let plan = match resolve_plan(&ctx.root, plan_arg) {
        Ok(plan) => plan,
        Err(message) => return Ok(fail(&message)),
    };
    match check_plan(&ctx.root, &plan, task) {
        Ok(report) => {
            for line in &report.lines {
                println!("{line}");
            }
            Ok(if report.failed {
                Outcome::Failed
            } else {
                Outcome::Passed
            })
        }
        Err(message) => Ok(fail(&message)),
    }
}

/// Prints the message on stderr (AC-DEV-001.2) and gives exit code 1.
fn fail(message: &str) -> Outcome {
    eprintln!("error: {message}");
    Outcome::Failed
}

/// The plan's path relative to the root, from a path or a bare file name.
fn resolve_plan(root: &Path, arg: &str) -> Result<String, String> {
    let arg = arg.replace('\\', "/");
    let path = Path::new(&arg);
    if path.is_absolute() {
        if let Ok(rel) = path.strip_prefix(root)
            && path.is_file()
        {
            return Ok(rel.to_string_lossy().replace('\\', "/"));
        }
    } else if root.join(&arg).is_file() {
        return Ok(arg);
    }
    let bare = format!("docs/plans/{arg}");
    if !arg.contains('/') && root.join(&bare).is_file() {
        return Ok(bare);
    }
    Err(format!("plan `{arg}` not found"))
}

// ---- Texts -------------------------------------------------------------

/// The lines of a text, each as its body and its line ending.
fn split_lines(text: &str) -> Vec<(&str, &str)> {
    text.split_inclusive('\n')
        .map(|l| {
            let body = l.trim_end_matches(['\r', '\n']);
            (body, &l[body.len()..])
        })
        .collect()
}

/// `text` with the lines `replacements` (0-based) replaced, keeping the line
/// endings, and the lines that changed.
fn apply(text: &str, replacements: &[(usize, String)]) -> (String, Vec<Change>) {
    let mut out = String::new();
    let mut changes = Vec::new();
    for (i, (body, eol)) in split_lines(text).into_iter().enumerate() {
        match replacements.iter().find(|(at, _)| *at == i) {
            Some((_, new)) if new != body => {
                changes.push(Change {
                    line: i + 1,
                    before: body.to_string(),
                    after: new.clone(),
                });
                out.push_str(new);
            }
            _ => out.push_str(body),
        }
        out.push_str(eol);
    }
    (out, changes)
}

/// A status as it is read: the word, and the parenthesis after it.
struct Parsed {
    word: String,
    paren: Option<String>,
    /// Where the status and its parenthesis end.
    end: usize,
}

impl Parsed {
    /// What `plan check` compares (AC-DEV-006.5): Approved has no date in the
    /// roadmap.
    fn key(&self) -> String {
        match (&self.paren, self.word.as_str()) {
            (Some(p), w) if w != "Approved" => format!("{w} {p}"),
            _ => self.word.clone(),
        }
    }
}

/// The parenthesis that starts at `rest` after a space, and where it ends.
fn paren_after(rest: &str) -> Option<(String, usize)> {
    let inner = rest.strip_prefix(" (")?;
    let close = inner.find(')')?;
    Some((format!("({}", &inner[..=close]), 2 + close + 1))
}

/// `> Status: **Word** (paren)` (docs/process/plans.md, "Status").
fn parse_plan_status(line: &str) -> Option<Parsed> {
    let rest = line.strip_prefix("> Status: **")?;
    let close = rest.find("**")?;
    let word = rest[..close].to_string();
    let start = "> Status: **".len() + close + 2;
    match paren_after(&line[start..]) {
        Some((paren, len)) => Some(Parsed {
            word,
            paren: Some(paren),
            end: start + len,
        }),
        None => Some(Parsed {
            word,
            paren: None,
            end: start,
        }),
    }
}

const WORDS: &[&str] = &["Not planned", "In progress", "Approved", "Draft", "Done"];

/// A roadmap's status cell, without its padding.
fn parse_cell(content: &str) -> Option<Parsed> {
    let word = WORDS.iter().find(|w| {
        content
            .strip_prefix(**w)
            .is_some_and(|r| r.is_empty() || r.starts_with([' ', ',', ';']))
    })?;
    let rest = &content[word.len()..];
    let (paren, end) = match paren_after(rest) {
        Some((p, len)) => (Some(p), word.len() + len),
        None => (None, word.len()),
    };
    Some(Parsed {
        word: (*word).to_string(),
        paren,
        end,
    })
}

fn plan_status_text(status: &Status) -> String {
    match status {
        Status::Draft => "**Draft**".into(),
        Status::Approved { date } => format!("**Approved** (owner, {date})"),
        Status::InProgress { done, total } => format!("**In progress** (tasks {done} of {total})"),
        Status::Done { pr } => format!("**Done** (#{pr})"),
    }
}

fn cell_status_text(status: &Status) -> String {
    match status {
        Status::Draft => "Draft".into(),
        Status::Approved { .. } => "Approved".into(),
        Status::InProgress { done, total } => format!("In progress (tasks {done} of {total})"),
        Status::Done { pr } => format!("Done (#{pr})"),
    }
}

// ---- Roadmaps ----------------------------------------------------------

/// The roadmaps: `docs/plans/*-roadmap.md`, as relative path and text.
fn roadmaps(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root.join("docs/plans")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with("-roadmap.md")
                && let Ok(text) = std::fs::read_to_string(entry.path())
            {
                found.push((format!("docs/plans/{name}"), text));
            }
        }
    }
    found.sort();
    found
}

/// A table row of a roadmap that links to the plan, and its status cell.
struct Row {
    /// 0-based.
    line: usize,
    cell: usize,
}

fn is_table_row(line: &str) -> bool {
    line.trim_start().starts_with('|')
}

/// The rows of `text` with a status cell that link to the plan file `name`;
/// `None` when the text doesn't link to it at all (AC-DEV-006.2).
fn rows_for(text: &str, name: &str) -> Option<Vec<Row>> {
    let link = format!("]({name})");
    if !text.contains(&link) {
        return None;
    }
    let lines = split_lines(text);
    let mut rows = Vec::new();
    for (i, (body, _)) in lines.iter().enumerate() {
        if !is_table_row(body) || !body.contains(&link) {
            continue;
        }
        let mut head = i;
        while head > 0 && is_table_row(lines[head - 1].0) {
            head -= 1;
        }
        let column = lines[head].0.split('|').position(|c| c.trim() == "Status");
        if let Some(cell) = column
            && head != i
            && cell < body.split('|').count()
        {
            rows.push(Row { line: i, cell });
        }
    }
    Some(rows)
}

/// The row `body` with its status cell set.
fn set_cell(body: &str, cell: usize, status: &Status) -> String {
    let mut cells: Vec<String> = body.split('|').map(String::from).collect();
    let old = &cells[cell];
    let content = old.trim();
    let lead = old.len() - old.trim_start().len();
    let new = cell_status_text(status);
    let kept = parse_cell(content).map_or("", |p| &content[p.end..]);
    cells[cell] = format!(
        "{}{new}{kept}{}",
        &old[..lead],
        &old[lead + content.len()..]
    );
    cells.join("|")
}

/// AC-DEV-006.1, AC-DEV-006.2: the edits that set the plan's status, or the
/// reasons it can't be done.
fn status_edits(root: &Path, plan: &str, status: &Status) -> Result<Vec<FileEdit>, Vec<String>> {
    let text =
        std::fs::read_to_string(root.join(plan)).map_err(|e| vec![format!("{plan}: {e}")])?;
    let mut errors = Vec::new();
    let mut edits = Vec::new();
    let found = split_lines(&text)
        .iter()
        .enumerate()
        .find_map(|(i, (body, _))| parse_plan_status(body).map(|p| (i, body.to_string(), p.end)));
    match found {
        Some((i, body, end)) => {
            let new = format!("> Status: {}{}", plan_status_text(status), &body[end..]);
            let (new_text, changes) = apply(&text, &[(i, new)]);
            edits.push(FileEdit {
                file: plan.to_string(),
                text: new_text,
                changes,
            });
        }
        None => errors.push(format!("{plan}: no `> Status:` line")),
    }
    let name = plan.rsplit('/').next().unwrap_or(plan);
    for (rel, roadmap) in roadmaps(root) {
        let Some(rows) = rows_for(&roadmap, name) else {
            continue;
        };
        if rows.is_empty() {
            errors.push(format!("{rel}: no row with a status cell for {plan}"));
            continue;
        }
        let lines = split_lines(&roadmap);
        let replacements: Vec<(usize, String)> = rows
            .iter()
            .map(|r| (r.line, set_cell(lines[r.line].0, r.cell, status)))
            .collect();
        let (new_text, changes) = apply(&roadmap, &replacements);
        edits.push(FileEdit {
            file: rel,
            text: new_text,
            changes,
        });
    }
    if errors.is_empty() {
        edits.retain(|e| !e.changes.is_empty());
        Ok(edits)
    } else {
        Err(errors)
    }
}

// ---- Criteria ----------------------------------------------------------

/// A criterion in a **Covers:** line or the **Checked another way** section.
enum Token {
    Full { area: String, number: String },
    Short { number: String },
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_'
}

fn digits(b: &[u8], from: usize) -> usize {
    b.get(from..)
        .map_or(0, |s| s.iter().take_while(|c| c.is_ascii_digit()).count())
}

/// The ID that starts at `b[i]`: `AC-AREA-NNN.N`, or a short `NNN.N`. It
/// ends at `end`.
fn token_at(b: &[u8], i: usize) -> Option<(Token, usize)> {
    if i > 0 && (is_word(b[i - 1]) || b[i - 1] == b'.') {
        return None;
    }
    let mut at = i;
    let mut area = None;
    if b[i..].starts_with(b"AC-") {
        let start = i + 3;
        let letters = b.get(start..).map_or(0, |s| {
            s.iter().take_while(|c| c.is_ascii_uppercase()).count()
        });
        if letters == 0 || b.get(start + letters) != Some(&b'-') {
            return None;
        }
        area = Some(String::from_utf8_lossy(&b[start..start + letters]).into_owned());
        at = start + letters + 1;
    }
    let first = digits(b, at);
    // A short ID has exactly three digits: `0.7` and `6.5` are not IDs.
    if first == 0 || (area.is_none() && first != 3) || b.get(at + first) != Some(&b'.') {
        return None;
    }
    let second = digits(b, at + first + 1);
    if second == 0 {
        return None;
    }
    let end = at + first + 1 + second;
    if b.get(end).is_some_and(|&c| is_word(c)) {
        return None;
    }
    let number = String::from_utf8_lossy(&b[at..end]).into_owned();
    Some(match area {
        Some(area) => (Token::Full { area, number }, end),
        None => (Token::Short { number }, end),
    })
}

/// The criteria a text gives, and its errors with their byte offsets.
#[derive(Default)]
struct Criteria {
    ids: Vec<String>,
    errors: Vec<(usize, String)>,
}

/// `AC-HDR-006.2` is in `REQ-HDR-006`.
fn requirement_of(id: &str) -> &str {
    id.rsplit_once('.').map_or(id, |(r, _)| r)
}

/// Reads the criteria of `text` (REQ-DEV-006): a full ID sets the area, a
/// short one is in the same area, `<a> to <b>` is every criterion defined
/// from a to b; other words are ignored.
fn parse_criteria(text: &str, defined: &[Id]) -> Criteria {
    let b = text.as_bytes();
    let mut out = Criteria::default();
    let mut area: Option<String> = None;
    let position = |id: &str| defined.iter().position(|d| d.id == id);
    let mut i = 0;
    while i < b.len() {
        let Some((token, end)) = token_at(b, i) else {
            i += 1;
            continue;
        };
        let first = resolve(token, i, &mut area, &mut out.errors);
        let mut next = end;
        // `<a> to <b>`
        let rest = &text[end..];
        let spaces = rest.len() - rest.trim_start().len();
        let after_to = rest[spaces..]
            .strip_prefix("to")
            .filter(|r| spaces > 0 && r.starts_with(char::is_whitespace));
        let second = after_to.and_then(|r| {
            let at = end + rest.len() - r.len() + (r.len() - r.trim_start().len());
            token_at(b, at).map(|(t, e)| (t, at, e))
        });
        if let Some((token, at, stop)) = second {
            let last = resolve(token, at, &mut area, &mut out.errors);
            next = stop;
            if let (Some(a), Some(z)) = (first, last) {
                range(&a, &z, i, defined, &mut out);
            }
        } else if let Some(id) = first {
            if position(&id).is_some() {
                out.ids.push(id);
            } else {
                out.errors.push((i, format!("{id} is not defined")));
            }
        }
        i = next;
    }
    out
}

/// The full ID of a token; a short one before any full one is an error.
fn resolve(
    token: Token,
    at: usize,
    area: &mut Option<String>,
    errors: &mut Vec<(usize, String)>,
) -> Option<String> {
    match token {
        Token::Full { area: a, number } => {
            let id = format!("AC-{a}-{number}");
            *area = Some(a);
            Some(id)
        }
        Token::Short { number } => match area {
            Some(a) => Some(format!("AC-{a}-{number}")),
            None => {
                errors.push((at, format!("short ID {number} comes before any full ID")));
                None
            }
        },
    }
}

/// AC-DEV-006.4: a range's ends are defined, in one requirement, in order.
fn range(a: &str, z: &str, at: usize, defined: &[Id], out: &mut Criteria) {
    let find = |id: &str| defined.iter().position(|d| d.id == id);
    let (ia, iz) = (find(a), find(z));
    for (id, i) in [(a, ia), (z, iz)] {
        if i.is_none() {
            out.errors.push((at, format!("{id} is not defined")));
        }
    }
    let (Some(ia), Some(iz)) = (ia, iz) else {
        return;
    };
    if requirement_of(a) != requirement_of(z) {
        out.errors.push((
            at,
            format!("{a} to {z}: the ends are in different requirements"),
        ));
    } else if ia > iz {
        out.errors
            .push((at, format!("{a} to {z}: {z} is defined before {a}")));
    } else {
        out.ids.extend(
            defined[ia..=iz]
                .iter()
                .filter(|d| d.id.starts_with("AC-"))
                .map(|d| d.id.clone()),
        );
    }
}

/// A task of the plan.
struct Task {
    number: u32,
    /// The line of **Covers:** (1-based) and its text.
    covers: Option<(usize, String)>,
}

/// The tasks of the plan, and the text of its **Checked another way**
/// section with the line it starts at.
fn read_plan(text: &str) -> (Vec<Task>, Option<(usize, String)>) {
    let lines: Vec<&str> = split_lines(text).into_iter().map(|(b, _)| b).collect();
    let mut tasks: Vec<Task> = Vec::new();
    let mut other_way: Option<(usize, String)> = None;
    let mut in_task = false;
    let mut in_other_way = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.starts_with("## ") {
            in_task = false;
            in_other_way = line.trim_end() == "## Checked another way";
            if in_other_way {
                other_way = Some((i + 2, String::new()));
            }
        } else if line.starts_with("### ") {
            in_other_way = false;
            in_task = false;
            if let Some(rest) = line.strip_prefix("### Task ") {
                let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
                if let Ok(number) = n.parse() {
                    tasks.push(Task {
                        number,
                        covers: None,
                    });
                    in_task = true;
                }
            }
        } else if in_other_way {
            if let Some((_, section)) = &mut other_way {
                section.push_str(line);
                section.push('\n');
            }
        } else if in_task && let Some(rest) = line.strip_prefix("- **Covers:**") {
            let first = i + 1;
            let mut covers = rest.to_string();
            while lines
                .get(i + 1)
                .is_some_and(|l| l.starts_with([' ', '\t']) && !l.trim().is_empty())
            {
                i += 1;
                covers.push('\n');
                covers.push_str(lines[i]);
            }
            if let Some(task) = tasks.last_mut() {
                task.covers.get_or_insert((first, covers));
            }
        }
        i += 1;
    }
    (tasks, other_way)
}

/// The line that `offset` of `text` is on, when `text` starts at `first`.
fn line_at(text: &str, first: usize, offset: usize) -> usize {
    first + text[..offset].matches('\n').count()
}

/// AC-DEV-006.3 to AC-DEV-006.6.
fn check_plan(root: &Path, plan: &str, task: Option<u32>) -> Result<Report, String> {
    let text = std::fs::read_to_string(root.join(plan)).map_err(|e| format!("{plan}: {e}"))?;
    let defined = ids::defined(root).map_err(|errors| errors.join("\n"))?;
    let (tasks, other_way) = read_plan(&text);
    if let Some(n) = task
        && !tasks.iter().any(|t| t.number == n)
    {
        return Err(format!("{plan}: there is no task {n}"));
    }
    let mut errors: Vec<String> = Vec::new();
    let mut covered: Vec<String> = Vec::new();
    for t in tasks.iter().filter(|t| task.is_none_or(|n| t.number == n)) {
        let Some((line, covers)) = &t.covers else {
            continue;
        };
        let parsed = parse_criteria(covers, &defined);
        for (_, message) in parsed.errors {
            errors.push(format!("{plan}:{line}: {message}"));
        }
        for id in parsed.ids {
            if !covered.contains(&id) {
                covered.push(id);
            }
        }
    }
    let mut checked_otherwise: Vec<String> = Vec::new();
    if let Some((first, section)) = &other_way {
        let parsed = parse_criteria(section, &defined);
        for (offset, message) in parsed.errors {
            let line = line_at(section, *first, offset);
            errors.push(format!("{plan}:{line}: {message}"));
        }
        checked_otherwise = parsed.ids;
    }
    let tests = ids::tests(root);
    let mut lines = Vec::new();
    let mut without = 0;
    for id in &covered {
        let places: Vec<String> = tests
            .iter()
            .filter(|t| &t.id == id)
            .map(|t| format!("{}:{}", t.file.to_string_lossy().replace('\\', "/"), t.line))
            .collect();
        if !places.is_empty() {
            lines.push(format!("{id}: {}", places.join(", ")));
        } else if checked_otherwise.contains(id) {
            lines.push(format!("{id}: checked another way"));
        } else {
            without += 1;
            lines.push(format!("{id}: no test"));
        }
    }
    errors.extend(status_differences(root, plan, &text));
    lines.extend(errors.iter().cloned());
    lines.push(format!(
        "{} criteria, {without} with no test, {} errors",
        covered.len(),
        errors.len()
    ));
    Ok(Report {
        lines,
        failed: without > 0 || !errors.is_empty(),
    })
}

/// AC-DEV-006.5: the plan's status against each roadmap row's.
fn status_differences(root: &Path, plan: &str, text: &str) -> Vec<String> {
    let Some((at, status)) = split_lines(text)
        .iter()
        .enumerate()
        .find_map(|(i, (body, _))| parse_plan_status(body).map(|p| (i, p)))
    else {
        return Vec::new();
    };
    let name = plan.rsplit('/').next().unwrap_or(plan);
    let mut found = Vec::new();
    for (rel, roadmap) in roadmaps(root) {
        let lines = split_lines(&roadmap);
        for row in rows_for(&roadmap, name).unwrap_or_default() {
            let content = lines[row.line]
                .0
                .split('|')
                .nth(row.cell)
                .unwrap_or("")
                .trim();
            let key = parse_cell(content).map_or_else(|| content.to_string(), |p| p.key());
            if key != status.key() {
                found.push(format!(
                    "{plan}:{}: status `{}` differs from the row at {rel}:{} (`{key}`)",
                    at + 1,
                    status.key(),
                    row.line + 1
                ));
            }
        }
    }
    found
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 {
        return false;
    }
    let digits_ok = b.iter().enumerate().all(|(i, c)| {
        if i == 4 || i == 7 {
            *c == b'-'
        } else {
            c.is_ascii_digit()
        }
    });
    let part = |from: usize| s[from..from + 2].parse::<u32>().unwrap_or(0);
    digits_ok && (1..=12).contains(&part(5)) && (1..=31).contains(&part(8))
}

/// The civil date of a day count since 1970-01-01 (Howard Hinnant's
/// algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Today's date in UTC, as `YYYY-MM-DD` (AC-DEV-006.1).
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Fixture texts hold made-up IDs, which must not count as citations
    /// when the command reads this very file (AC-DEV-005.6): they are
    /// written with `~` for `-` and `^` for a space.
    fn fx(s: &str) -> String {
        s.replace('~', "-").replace('^', " ")
    }

    struct Fixture {
        dir: PathBuf,
    }

    impl Fixture {
        fn new(name: &str) -> Fixture {
            let dir =
                std::env::temp_dir().join(format!("xtask-plan-{}-{name}", std::process::id()));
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

        fn read(&self, path: &str) -> String {
            std::fs::read_to_string(self.dir.join(path)).unwrap()
        }

        fn ctx(&self) -> Ctx {
            Ctx {
                root: self.dir.clone(),
            }
        }

        fn run(&self, line: &str) -> Result<Outcome, Usage> {
            let args: Vec<String> = line.split_whitespace().map(String::from).collect();
            run(&self.ctx(), &args)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const REQS: &str = "# Zed\n\n\
        ## REQ~ZED~001: One\n\n\
        - **AC~ZED~001.1** A.\n- **AC~ZED~001.2** B.\n- **AC~ZED~001.3** C.\n\
        - **AC~ZED~001.4** D.\n\n\
        ## REQ~ZED~002: Two\n\n\
        - **AC~ZED~002.1** E.\n- **AC~ZED~002.2** F.\n\n\
        ## REQ~ZED~003: Three, out of numeric order\n\n\
        - **AC~ZED~003.2** G.\n- **AC~ZED~003.1** H.\n- **AC~ZED~003.3** I.\n";

    const PLAN: &str = "# P\n\n> Status: **Done** (#10); approved (owner, 2026-12-16)\n\n\
        ## Tasks\n\n### Task 1: A\n\n- **Covers:** AC~ZED~001.1\n\n\
        ### Task 2: B\n\n- **Covers:** AC~ZED~001.2\n";

    const ROADMAP: &str = "# Roadmap\n\nSee [p](p.md) in prose.\n\n\
        | Plan | Builds | Needs | Status |\n| --- | --- | --- | --- |\n\
        | [Other](other.md) | X | – | Done (#2) |\n\
        | [P](p.md) | Y | Other | Done (#9) |\n";

    const ROADMAP_PATH: &str = "docs/plans/2026-01-01-zed-roadmap.md";

    /// A plan, a roadmap with a row for it, a roadmap without, and a
    /// non-roadmap plan with a table that links to it.
    fn status_fixture(name: &str) -> Fixture {
        let f = Fixture::new(name);
        f.write("docs/plans/p.md", PLAN);
        f.write(ROADMAP_PATH, ROADMAP);
        f.write(
            "docs/plans/other-roadmap.md",
            "| Plan | Status |\n| --- | --- |\n| [O](o.md) | Draft |\n",
        );
        f.write(
            "docs/plans/notes.md",
            "| Plan | Status |\n| --- | --- |\n| [P](p.md) | Draft |\n",
        );
        f
    }

    // AC-DEV-006.1

    #[test]
    fn ac_dev_006_1_status_changes_the_plan_line_and_the_roadmap_row_and_keeps_the_rest() {
        let f = status_fixture("s1");
        let status = Status::InProgress { done: 3, total: 6 };
        let edits = status_edits(&f.dir, "docs/plans/p.md", &status).unwrap();
        assert_eq!(edits.len(), 2, "{edits:?}");
        assert_eq!(edits[0].file, "docs/plans/p.md");
        assert_eq!(
            edits[0].changes,
            [Change {
                line: 3,
                before: "> Status: **Done** (#10); approved (owner, 2026-12-16)".into(),
                after: "> Status: **In progress** (tasks 3 of 6); approved (owner, 2026-12-16)"
                    .into(),
            }]
        );
        assert_eq!(
            edits[0].text,
            fx(PLAN).replace("**Done** (#10)", "**In progress** (tasks 3 of 6)")
        );
        assert_eq!(edits[1].file, ROADMAP_PATH);
        assert_eq!(
            edits[1].changes,
            [Change {
                line: 8,
                before: "| [P](p.md) | Y | Other | Done (#9) |".into(),
                after: "| [P](p.md) | Y | Other | In progress (tasks 3 of 6) |".into(),
            }]
        );
        assert_eq!(
            edits[1].text,
            ROADMAP.replace("| Done (#9) |", "| In progress (tasks 3 of 6) |")
        );
    }

    #[test]
    fn ac_dev_006_1_the_four_statuses_are_written_as_the_process_says() {
        let cases = [
            (Status::Draft, "> Status: **Draft**; approved (x)", "Draft"),
            (
                Status::Approved {
                    date: "2026-12-16".into(),
                },
                "> Status: **Approved** (owner, 2026-12-16); approved (x)",
                "Approved",
            ),
            (
                Status::InProgress { done: 3, total: 6 },
                "> Status: **In progress** (tasks 3 of 6); approved (x)",
                "In progress (tasks 3 of 6)",
            ),
            (
                Status::Done { pr: 12 },
                "> Status: **Done** (#12); approved (x)",
                "Done (#12)",
            ),
        ];
        for (status, line, cell) in cases {
            let f = status_fixture("s1b");
            f.write(
                "docs/plans/p.md",
                "# P\n\n> Status: **In progress** (tasks 1 of 2); approved (x)\n\n### Task 1: A\n",
            );
            let edits = status_edits(&f.dir, "docs/plans/p.md", &status).unwrap();
            assert_eq!(edits[0].changes[0].after, line, "{status:?}");
            assert_eq!(
                edits[1].changes[0].after,
                format!("| [P](p.md) | Y | Other | {cell} |"),
                "{status:?}"
            );
        }
    }

    #[test]
    fn ac_dev_006_1_a_plan_found_by_path_or_by_bare_file_name() {
        let f = status_fixture("s1c");
        assert_eq!(
            resolve_plan(&f.dir, "docs/plans/p.md").as_deref(),
            Ok("docs/plans/p.md")
        );
        assert_eq!(
            resolve_plan(&f.dir, r"docs\plans\p.md").as_deref(),
            Ok("docs/plans/p.md")
        );
        assert_eq!(
            resolve_plan(&f.dir, "p.md").as_deref(),
            Ok("docs/plans/p.md")
        );
        assert!(resolve_plan(&f.dir, "missing.md").is_err());
    }

    #[test]
    fn ac_dev_006_1_status_options_are_checked() {
        let f = status_fixture("s1d");
        let bad = [
            "status",
            "status p.md",
            "status p.md bogus",
            "status p.md in-progress",
            "status p.md in-progress --tasks x",
            "status p.md in-progress --tasks 3",
            "status p.md done",
            "status p.md done --pr x",
            "status p.md approved --date 2026-13-01",
            "status p.md approved --date 17-12-2026",
            "status p.md draft --date 2026-01-01",
            "status p.md done --pr 1 --tasks 1",
            "status p.md draft --unknown",
            "status p.md draft extra",
            "bogus",
            "",
            "check",
            "check p.md --task x",
            "check p.md --write",
        ];
        for line in bad {
            assert!(
                matches!(f.run(line), Err(Usage(_))),
                "`{line}` should be a usage error"
            );
        }
        for line in [
            "status p.md approved --date 2026-12-16",
            "status p.md in-progress --tasks 2",
            "status p.md in-progress --tasks 1 --write",
        ] {
            assert_eq!(f.run(line), Ok(Outcome::Passed), "{line}");
        }
    }

    #[test]
    fn ac_dev_006_1_the_date_is_today_in_utc_unless_given() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11017), (2000, 3, 1));
        assert_eq!(civil_from_days(19782), (2024, 2, 29));
        assert!(is_date("2026-12-17"));
        assert!(!is_date("2026-13-17"));
        assert!(!is_date("2026-12-1"));
        assert!(!is_date("2026/12/17"));
        assert!(is_date(&today()));
        let f = status_fixture("s1e");
        f.run("status p.md approved --write").unwrap();
        let line = f
            .read("docs/plans/p.md")
            .lines()
            .nth(2)
            .unwrap()
            .to_string();
        assert_eq!(
            line,
            format!(
                "> Status: **Approved** (owner, {}); approved (owner, 2026-12-16)",
                today()
            )
        );
    }

    #[test]
    fn ac_dev_006_1_with_write_both_files_change() {
        let f = status_fixture("s1f");
        let notes = f.read("docs/plans/notes.md");
        assert_eq!(
            f.run("status p.md in-progress --tasks 2 --write"),
            Ok(Outcome::Passed)
        );
        assert!(
            f.read("docs/plans/p.md").contains(
                "> Status: **In progress** (tasks 2 of 2); approved (owner, 2026-12-16)\n"
            )
        );
        assert!(
            f.read(ROADMAP_PATH)
                .contains("| [P](p.md) | Y | Other | In progress (tasks 2 of 2) |\n")
        );
        assert_eq!(f.read("docs/plans/notes.md"), notes);
    }

    // AC-DEV-001.3

    #[test]
    fn ac_dev_001_3_plan_status_changes_nothing_without_write() {
        let f = status_fixture("c3");
        let before = (f.read("docs/plans/p.md"), f.read(ROADMAP_PATH));
        assert_eq!(f.run("status p.md done --pr 11"), Ok(Outcome::Passed));
        assert_eq!((f.read("docs/plans/p.md"), f.read(ROADMAP_PATH)), before);
    }

    // AC-DEV-006.2

    #[test]
    fn ac_dev_006_2_a_plan_without_a_status_line_is_reported_and_nothing_changes() {
        let f = status_fixture("s2a");
        f.write("docs/plans/p.md", "# P\n\nNo status.\n\n### Task 1: A\n");
        let roadmap = f.read(ROADMAP_PATH);
        let errors = status_edits(&f.dir, "docs/plans/p.md", &Status::Done { pr: 9 }).unwrap_err();
        assert!(
            errors.iter().any(|e| e.contains("docs/plans/p.md")),
            "{errors:?}"
        );
        assert_eq!(
            f.run("status p.md done --pr 9 --write"),
            Ok(Outcome::Failed)
        );
        assert_eq!(
            f.read("docs/plans/p.md"),
            "# P\n\nNo status.\n\n### Task 1: A\n"
        );
        assert_eq!(f.read(ROADMAP_PATH), roadmap);
    }

    #[test]
    fn ac_dev_006_2_a_roadmap_without_a_row_or_a_status_cell_is_reported_and_nothing_changes() {
        for (name, roadmap) in [
            (
                "prose",
                "# R\n\nSee [p](p.md) in prose.\n\n| Plan | Status |\n| --- | --- |\n| [O](o.md) | Done |\n",
            ),
            (
                "nostatus",
                "| Plan | Builds |\n| --- | --- |\n| [P](p.md) | Y |\n",
            ),
        ] {
            let f = status_fixture(name);
            f.write("docs/plans/bad-roadmap.md", roadmap);
            let plan = f.read("docs/plans/p.md");
            let good = f.read(ROADMAP_PATH);
            let errors =
                status_edits(&f.dir, "docs/plans/p.md", &Status::Done { pr: 9 }).unwrap_err();
            assert!(
                errors
                    .iter()
                    .any(|e| e.contains("docs/plans/bad-roadmap.md")),
                "{name}: {errors:?}"
            );
            assert_eq!(
                f.run("status p.md done --pr 9 --write"),
                Ok(Outcome::Failed)
            );
            assert_eq!(f.read("docs/plans/p.md"), plan, "{name}");
            assert_eq!(f.read(ROADMAP_PATH), good, "{name}");
        }
    }

    // AC-DEV-006.3

    const CHECK_PLAN: &str = "# P\n\n> Status: **Draft**\n\n## Tasks\n\n\
        ### Task 1: A\n\n- **Covers:** AC~ZED~001.2\n\n\
        ### Task 2: B\n\n- **Covers:** AC~ZED~001.1 to 001.3, AC~ZED~001.2, AC~ZED~002.1\n\n\
        ## Checked^another^way\n\n\
        - AC~ZED~001.1 and AC~ZED~002.1 by hand.\n\n\
        ## Wrap-up\n\nAC~ZED~001.4 is not covered.\n";

    const CHECK_TESTS: &str = "#[test]\nfn^ac_zed_001_1_a() {}\nfn^ac_zed_001_1_b() {}\n\
        fn^ac_zed_001_3_c() {}\n";

    fn check_fixture(name: &str) -> Fixture {
        let f = Fixture::new(name);
        f.write("docs/requirements/zed.md", REQS);
        f.write("docs/plans/p.md", CHECK_PLAN);
        f.write("tests/z.rs", CHECK_TESTS);
        f
    }

    #[test]
    fn ac_dev_006_3_each_criterion_is_listed_with_its_tests_or_its_way_or_no_test() {
        let f = check_fixture("c3a");
        let report = check_plan(&f.dir, "docs/plans/p.md", None).unwrap();
        let want: Vec<String> = [
            "AC~ZED~001.2: no test",
            "AC~ZED~001.1: tests/z.rs:2, tests/z.rs:3",
            "AC~ZED~001.3: tests/z.rs:4",
            "AC~ZED~002.1: checked^another^way",
            "4^criteria, 1^with^no^test, 0^errors",
        ]
        .map(fx)
        .into();
        assert_eq!(report.lines, want);
    }

    #[test]
    fn ac_dev_006_3_task_limits_the_criteria_to_that_task() {
        let f = check_fixture("c3b");
        let report = check_plan(&f.dir, "docs/plans/p.md", Some(1)).unwrap();
        assert_eq!(
            report.lines,
            [
                fx("AC~ZED~001.2: no test"),
                fx("1^criteria, 1^with^no^test, 0^errors")
            ]
        );
        let message = check_plan(&f.dir, "docs/plans/p.md", Some(9)).unwrap_err();
        assert!(message.contains('9'), "{message}");
    }

    #[test]
    fn ac_dev_006_3_the_covers_line_reads_full_short_and_range_ids_and_ignores_words() {
        let f = Fixture::new("c3c");
        f.write("docs/requirements/zed.md", REQS);
        f.write(
            "docs/plans/p.md",
            "# P\n\n> Status: **Draft**\n\n\
             ### Task 1: A\n\n\
             - **Covers:** AC~ZED~001.1; `weight` at headrooms 1, the full boost\n\
             \x20 and 001.3 (JPEG); REQ~ZED~001's sections **Making**, AC~ZED~002.1, 002.2\n\
             - **Files:** owns 004.9\n\n\
             ### Task 2: B\n\n\
             - **Covers:** AC~ZED~003.2 to 003.3\n",
        );
        let report = check_plan(&f.dir, "docs/plans/p.md", None).unwrap();
        let ids: Vec<&str> = report
            .lines
            .iter()
            .filter_map(|l| l.split_once(':').map(|(id, _)| id))
            .collect();
        let want = [
            "AC~ZED~001.1",
            "AC~ZED~001.3",
            "AC~ZED~002.1",
            "AC~ZED~002.2",
            "AC~ZED~003.2",
            "AC~ZED~003.1",
            "AC~ZED~003.3",
        ]
        .map(fx);
        assert_eq!(&ids[..7], want, "{:?}", report.lines);
        assert!(
            report
                .lines
                .iter()
                .all(|l| !l.starts_with("docs/plans/p.md:")),
            "{:?}",
            report.lines
        );
    }

    // AC-DEV-006.4

    #[test]
    fn ac_dev_006_4_undefined_orphan_short_and_bad_range_ids_are_errors_at_the_covers_line() {
        let f = Fixture::new("c4");
        f.write("docs/requirements/zed.md", REQS);
        f.write(
            "docs/plans/p.md",
            "# P\n\n> Status: **Draft**\n\n## Tasks\n\n\
             ### Task 1: A\n\n- **Covers:** AC~ZED~001.9\n\n\
             ### Task 2: B\n\n- **Covers:** 001.1\n\n\
             ### Task 3: C\n\n- **Covers:** AC~ZED~001.1 to AC~ZED~002.1\n\n\
             ### Task 4: D\n\n- **Covers:** AC~ZED~001.3 to 001.1\n\n\
             ### Task 5: E\n\n- **Covers:** AC~ZED~001.1 to 001.9\n",
        );
        let report = check_plan(&f.dir, "docs/plans/p.md", None).unwrap();
        assert!(report.failed);
        for line in [9, 13, 17, 21, 25] {
            let prefix = format!("docs/plans/p.md:{line}: ");
            assert!(
                report.lines.iter().any(|l| l.starts_with(&prefix)),
                "no error at line {line}: {:?}",
                report.lines
            );
        }
        assert!(
            report.lines.last().unwrap().ends_with("5 errors"),
            "{:?}",
            report.lines
        );
    }

    // AC-DEV-006.5

    #[test]
    fn ac_dev_006_5_a_status_that_differs_from_the_roadmap_row_is_an_error_at_the_status_line() {
        let f = check_fixture("c5a");
        f.write(
            "docs/plans/p.md",
            "# P\n\n> Status: **In progress** (tasks 3 of 6)\n\n### Task 1: A\n\n- **Covers:** AC~ZED~001.3\n",
        );
        f.write(
            "docs/plans/r-roadmap.md",
            "| Plan | Status |\n| --- | --- |\n| [P](p.md) | In progress (tasks 2 of 6) |\n",
        );
        let report = check_plan(&f.dir, "docs/plans/p.md", None).unwrap();
        assert!(report.failed);
        let line = report
            .lines
            .iter()
            .find(|l| l.starts_with("docs/plans/p.md:3: "))
            .unwrap_or_else(|| panic!("{:?}", report.lines));
        assert!(line.contains("differs"), "{line}");
        assert!(line.contains("docs/plans/r-roadmap.md:3"), "{line}");
    }

    #[test]
    fn ac_dev_006_5_equal_statuses_and_a_plan_without_a_row_are_not_errors() {
        for (status, cell) in [
            ("**Approved** (owner, 2026-12-16)", "Approved"),
            ("**Done** (#10); approved (owner, 2026-12-16)", "Done (#10)"),
            ("**Draft**", "Draft"),
        ] {
            let f = check_fixture("c5b");
            f.write(
                "docs/plans/p.md",
                &format!(
                    "# P\n\n> Status: {status}\n\n### Task 1: A\n\n- **Covers:** AC~ZED~001.3\n"
                ),
            );
            f.write(
                "docs/plans/r-roadmap.md",
                &format!("| Plan | Status |\n| --- | --- |\n| [P](p.md) | {cell} |\n"),
            );
            let report = check_plan(&f.dir, "docs/plans/p.md", None).unwrap();
            assert!(!report.failed, "{status}: {:?}", report.lines);
            std::fs::remove_file(f.dir.join("docs/plans/r-roadmap.md")).unwrap();
            let report = check_plan(&f.dir, "docs/plans/p.md", None).unwrap();
            assert!(!report.failed, "{status}: {:?}", report.lines);
        }
    }

    // AC-DEV-006.6

    #[test]
    fn ac_dev_006_6_the_exit_code_is_1_for_an_error_or_a_criterion_without_a_test() {
        let f = check_fixture("c6");
        // 001.2 has no test
        assert_eq!(f.run("check p.md"), Ok(Outcome::Failed));
        assert_eq!(f.run("check p.md --task 1"), Ok(Outcome::Failed));
        // every criterion has a test
        f.write(
            "docs/plans/p.md",
            "# P\n\n> Status: **Draft**\n\n### Task 1: A\n\n- **Covers:** AC~ZED~001.1, AC~ZED~001.3\n",
        );
        assert_eq!(f.run("check p.md"), Ok(Outcome::Passed));
        // an error, though every criterion has a test
        f.write(
            "docs/plans/p.md",
            "# P\n\n> Status: **Draft**\n\n### Task 1: A\n\n- **Covers:** AC~ZED~001.1, AC~ZED~001.9\n",
        );
        assert_eq!(f.run("check p.md"), Ok(Outcome::Failed));
        // an unknown task
        assert_eq!(f.run("check p.md --task 7"), Ok(Outcome::Failed));
    }
}
