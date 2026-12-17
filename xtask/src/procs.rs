//! The processes the calling agent left running (REQ-DEV-007).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

use crate::cli::{Command, Ctx, Outcome, Usage};

pub type Pid = u32;

/// What a process's environment says about `CLAUDE_PID`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentEnv {
    /// The environment can't be read.
    Unreadable,
    /// The environment has no `CLAUDE_PID`.
    Missing,
    Value(String),
}

/// One row of the process table.
#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: Pid,
    pub parent: Option<Pid>,
    pub name: String,
    pub exe: Option<PathBuf>,
    /// `None` when it can't be read.
    pub cwd: Option<PathBuf>,
    pub agent: AgentEnv,
    pub minutes: u64,
    pub command_line: String,
}

/// What `classify` decides about a process of a known kind (AC-DEV-007.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Belongs,
    AnotherAgent,
    AnotherCheckout,
    NoAgent,
    Unreadable,
}

/// The names of the kinds of process that can belong to the agent
/// (REQ-DEV-007); shells are never among them.
const KNOWN_NAMES: &[&str] = &[
    "cargo",
    "rustc",
    "clippy-driver",
    "rustfmt",
    "python",
    "python3",
    "py",
    "exiftool",
];

/// How long `--kill` waits for a stopped process to be gone.
const EXIT_WAIT: Duration = Duration::from_secs(5);

pub fn command() -> Command {
    Command {
        name: "procs",
        summary: "List, or with --kill stop, the processes this agent left running here",
        usage: "usage: cargo xtask procs [--kill]\n\
                \n\
                Lists the processes the calling agent (the CLAUDE_PID in its environment)\n\
                left running in this checkout: cargo, rustc, clippy-driver, rustfmt, python,\n\
                exiftool and the binaries under target/. With --kill it stops them.\n\
                Processes of the operator, of other agents and of nested worktrees are\n\
                never stopped.",
        run,
    }
}

fn run(ctx: &Ctx, args: &[String]) -> Result<Outcome, Usage> {
    let kill = match args {
        [] => false,
        [flag] if flag == "--kill" => true,
        _ => return Err(Usage(format!("unexpected arguments: {}", args.join(" ")))),
    };
    let agent = std::env::var("CLAUDE_PID").ok().filter(|v| !v.is_empty());
    Ok(execute(
        &ctx.root,
        agent.as_deref(),
        kill,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    ))
}

/// The pid and the pids of all its ancestors, from the parent links of the
/// table (AC-DEV-007.6).
pub fn ancestors(table: &[Proc], pid: Pid) -> Vec<Pid> {
    let mut chain = vec![pid];
    let mut current = pid;
    while let Some(parent) = table
        .iter()
        .find(|p| p.pid == current)
        .and_then(|p| p.parent)
    {
        if chain.contains(&parent) {
            break;
        }
        chain.push(parent);
        current = parent;
    }
    chain
}

/// The parts of a path, compared as the platform compares them: on Windows
/// without case, with `/` as `\` and without a `\\?\` prefix.
fn parts(path: &Path) -> Vec<String> {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_lowercase();
        text.split(['\\', '/'])
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        text.split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

/// Inside the checkout and not inside a worktree nested in it
/// (AC-DEV-007.4).
fn in_checkout(cwd: &Path, checkout: &Path) -> bool {
    let (cwd, root) = (parts(cwd), parts(checkout));
    match cwd.strip_prefix(root.as_slice()) {
        Some(rest) => !(rest.len() >= 2 && rest[0] == ".claude" && rest[1] == "worktrees"),
        None => false,
    }
}

/// A known name, or an executable under the checkout's `target/`.
fn known_kind(p: &Proc, checkout: &Path) -> bool {
    let name = p.name.to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    if KNOWN_NAMES.contains(&name) {
        return true;
    }
    let target = parts(&checkout.join("target"));
    p.exe
        .as_deref()
        .is_some_and(|exe| parts(exe).starts_with(&target))
}

/// The processes of a known kind in `table`, each with its verdict, leaving
/// out `own_ancestors` (the command itself and its ancestors). `agent` is the
/// command's own `CLAUDE_PID`.
pub fn classify(
    table: &[Proc],
    agent: Option<&str>,
    checkout: &Path,
    own_ancestors: &[Pid],
) -> Vec<(Proc, Verdict)> {
    table
        .iter()
        .filter(|p| !own_ancestors.contains(&p.pid) && known_kind(p, checkout))
        .map(|p| {
            let verdict = match (&p.agent, &p.cwd) {
                (AgentEnv::Unreadable, _) | (_, None) => Verdict::Unreadable,
                (AgentEnv::Missing, _) => Verdict::NoAgent,
                (AgentEnv::Value(v), _) if Some(v.as_str()) != agent => Verdict::AnotherAgent,
                (_, Some(cwd)) if !in_checkout(cwd, checkout) => Verdict::AnotherCheckout,
                _ => Verdict::Belongs,
            };
            (p.clone(), verdict)
        })
        .collect()
}

/// Why `--kill` is refused, if it is (AC-DEV-007.5).
pub fn kill_refusal(agent: Option<&str>, kill: bool) -> Option<String> {
    (kill && agent.is_none()).then(|| {
        "--kill needs CLAUDE_PID in the environment, which only an agent's shell has; \
         without it no process can be told from the operator's. Nothing was stopped."
            .to_string()
    })
}

/// A command line cut at 100 characters (AC-DEV-007.1).
pub fn cut_command(command_line: &str) -> String {
    command_line.chars().take(100).collect()
}

fn refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_environ(UpdateKind::Always)
        .with_cwd(UpdateKind::Always)
        .with_exe(UpdateKind::Always)
        .with_cmd(UpdateKind::Always)
}

/// Reads the real process table. Zombies (stopped, not yet collected by their
/// parent) are left out: they have exited.
pub fn read_table() -> Vec<Proc> {
    let Ok(mut sys) = System::new() else {
        return Vec::new();
    };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
    sys.processes()
        .values()
        .filter(|p| p.status() != ProcessStatus::Zombie)
        .map(|p| {
            let agent = p
                .environ()
                .iter()
                .find_map(|e| {
                    e.to_string_lossy()
                        .strip_prefix("CLAUDE_PID=")
                        .map(str::to_owned)
                })
                .map_or_else(
                    // sysinfo gives an empty environment when it can't read it.
                    || {
                        if p.environ().is_empty() {
                            AgentEnv::Unreadable
                        } else {
                            AgentEnv::Missing
                        }
                    },
                    AgentEnv::Value,
                );
            let command_line: Vec<String> = p
                .cmd()
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            Proc {
                pid: p.pid().as_u32(),
                parent: p.parent().map(|pid| pid.as_u32()),
                name: p.name().to_string_lossy().into_owned(),
                exe: p.exe().map(Path::to_path_buf),
                cwd: p.cwd().map(Path::to_path_buf),
                agent,
                minutes: p.run_time() / 60,
                command_line: command_line.join(" "),
            }
        })
        .collect()
}

/// Asks the system to stop `pid`.
fn stop(pid: Pid) {
    let Ok(mut sys) = System::new() else { return };
    let pid = sysinfo::Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    if let Some(p) = sys.process(pid) {
        p.kill();
    }
}

/// Whether `pid` still runs; a zombie has exited.
fn running(pid: Pid) -> bool {
    let Ok(mut sys) = System::new() else {
        return false;
    };
    let pid = sysinfo::Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(pid)
        .is_some_and(|p| p.status() != ProcessStatus::Zombie)
}

/// Lists, or with `kill` stops, the agent's processes in `checkout`
/// (AC-DEV-007.1, AC-DEV-007.2, AC-DEV-007.5).
pub fn execute(
    checkout: &Path,
    agent: Option<&str>,
    kill: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Outcome {
    if let Some(why) = kill_refusal(agent, kill) {
        let _ = writeln!(err, "error: {why}");
        return Outcome::Failed;
    }
    let table = read_table();
    let own = ancestors(&table, std::process::id());
    let verdicts = classify(&table, agent, checkout, &own);
    let mine: Vec<&Proc> = verdicts
        .iter()
        .filter(|(_, v)| *v == Verdict::Belongs)
        .map(|(p, _)| p)
        .collect();
    let count = |wanted: Verdict| verdicts.iter().filter(|(_, v)| *v == wanted).count();

    let mut outcome = Outcome::Passed;
    if mine.is_empty() {
        let _ = writeln!(out, "No processes of this agent in {}", checkout.display());
    }
    if kill {
        for p in &mine {
            stop(p.pid);
            let _ = writeln!(out, "stopped {} {}", p.pid, p.name);
        }
        let end = Instant::now() + EXIT_WAIT;
        for p in &mine {
            while running(p.pid) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(50));
            }
            if running(p.pid) {
                let _ = writeln!(err, "error: {} {} is still running", p.pid, p.name);
                outcome = Outcome::Failed;
            }
        }
    } else {
        for p in &mine {
            let cwd = p.cwd.as_deref().map(Path::display);
            let _ = writeln!(
                out,
                "{} {} {} min {} {}",
                p.pid,
                p.name,
                p.minutes,
                cwd.map_or_else(String::new, |d| d.to_string()),
                cut_command(&p.command_line)
            );
        }
        let _ = writeln!(
            out,
            "others: another agent {}, another checkout {}, no agent {}, unreadable {}",
            count(Verdict::AnotherAgent),
            count(Verdict::AnotherCheckout),
            count(Verdict::NoAgent),
            count(Verdict::Unreadable),
        );
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Stdio};
    use std::time::{Duration, Instant};

    const AGENT: &str = "agent-7";

    fn checkout() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\dev\co")
        } else {
            PathBuf::from("/dev/co")
        }
    }

    /// A cargo of the agent in the checkout; tests change what they test.
    fn proc(pid: Pid, parent: Option<Pid>, name: &str) -> Proc {
        Proc {
            pid,
            parent,
            name: name.to_string(),
            exe: None,
            cwd: Some(checkout().join("crates")),
            agent: AgentEnv::Value(AGENT.to_string()),
            minutes: 3,
            command_line: name.to_string(),
        }
    }

    fn verdict_of(table: &[Proc], agent: Option<&str>, pid: Pid) -> Option<Verdict> {
        classify(table, agent, &checkout(), &[])
            .into_iter()
            .find(|(p, _)| p.pid == pid)
            .map(|(_, v)| v)
    }

    #[test]
    fn ac_dev_007_1_counts_the_other_processes_by_reason() {
        let mut other_agent = proc(2, None, "cargo");
        other_agent.agent = AgentEnv::Value("agent-8".into());
        let mut elsewhere = proc(3, None, "python");
        elsewhere.cwd = Some(checkout().parent().unwrap().join("other"));
        let mut no_agent = proc(4, None, "rustc");
        no_agent.agent = AgentEnv::Missing;
        let mut no_env = proc(5, None, "exiftool");
        no_env.agent = AgentEnv::Unreadable;
        let mut no_cwd = proc(6, None, "py");
        no_cwd.cwd = None;
        let table = [
            proc(1, None, "cargo"),
            other_agent,
            elsewhere,
            no_agent,
            no_env,
            no_cwd,
            proc(7, None, "bash"),
            proc(8, None, "notepad"),
        ];
        let got: Vec<(Pid, Verdict)> = classify(&table, Some(AGENT), &checkout(), &[])
            .into_iter()
            .map(|(p, v)| (p.pid, v))
            .collect();
        assert_eq!(
            got,
            vec![
                (1, Verdict::Belongs),
                (2, Verdict::AnotherAgent),
                (3, Verdict::AnotherCheckout),
                (4, Verdict::NoAgent),
                (5, Verdict::Unreadable),
                (6, Verdict::Unreadable),
            ]
        );
    }

    #[test]
    fn ac_dev_007_1_cuts_the_command_line_at_100_characters() {
        let long = "x".repeat(250);
        assert_eq!(cut_command(&long).chars().count(), 100);
        assert_eq!(cut_command("cargo test"), "cargo test");
    }

    #[test]
    fn ac_dev_007_1_known_kinds_by_name_and_by_target_folder() {
        let names = [
            "cargo",
            "rustc",
            "clippy-driver",
            "rustfmt",
            "python",
            "python3",
            "py",
            "exiftool",
        ];
        let mut table: Vec<Proc> = names
            .iter()
            .enumerate()
            .map(|(i, n)| proc(10 + i as Pid, None, n))
            .collect();
        // An executable under the checkout's target/, of any name.
        let mut test_bin = proc(30, None, "xtask-1a2b3c");
        test_bin.exe = Some(checkout().join("target").join("debug").join("xtask-1a2b3c"));
        // The same name elsewhere is not of a known kind.
        let mut foreign = proc(31, None, "xtask-1a2b3c");
        foreign.exe = Some(
            checkout()
                .parent()
                .unwrap()
                .join("bin")
                .join("xtask-1a2b3c"),
        );
        table.extend([
            test_bin,
            foreign,
            proc(32, None, "pwsh"),
            proc(33, None, "bash"),
        ]);
        let pids: Vec<Pid> = classify(&table, Some(AGENT), &checkout(), &[])
            .into_iter()
            .map(|(p, _)| p.pid)
            .collect();
        assert_eq!(pids, vec![10, 11, 12, 13, 14, 15, 16, 17, 30]);
    }

    #[cfg(windows)]
    #[test]
    fn ac_dev_007_1_known_names_ignore_exe_and_case_on_windows() {
        let table = [proc(1, None, "CARGO.EXE"), proc(2, None, "Python.exe")];
        let got = classify(&table, Some(AGENT), &checkout(), &[]);
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn ac_dev_007_3_other_or_missing_claude_pid_is_not_stopped() {
        let mut other = proc(2, None, "cargo");
        other.agent = AgentEnv::Value("agent-8".into());
        let mut none = proc(3, None, "cargo");
        none.agent = AgentEnv::Missing;
        let table = [proc(1, None, "cargo"), other, none];
        assert_eq!(verdict_of(&table, Some(AGENT), 1), Some(Verdict::Belongs));
        assert_eq!(
            verdict_of(&table, Some(AGENT), 2),
            Some(Verdict::AnotherAgent)
        );
        assert_eq!(verdict_of(&table, Some(AGENT), 3), Some(Verdict::NoAgent));
    }

    #[test]
    fn ac_dev_007_3_nothing_belongs_to_an_operator_without_claude_pid() {
        let table = [proc(1, None, "cargo")];
        assert_ne!(verdict_of(&table, None, 1), Some(Verdict::Belongs));
    }

    #[test]
    fn ac_dev_007_4_nested_worktree_and_other_folders_are_not_stopped() {
        let mut nested = proc(2, None, "cargo");
        nested.cwd = Some(
            checkout()
                .join(".claude")
                .join("worktrees")
                .join("task-1")
                .join("xtask"),
        );
        let mut other = proc(3, None, "cargo");
        other.cwd = Some(checkout().parent().unwrap().join("co-other"));
        // A sibling folder that only starts with the checkout's name.
        let mut sibling = proc(4, None, "cargo");
        let mut name = checkout().into_os_string();
        name.push("-2");
        sibling.cwd = Some(PathBuf::from(name));
        let mut root = proc(5, None, "cargo");
        root.cwd = Some(checkout());
        let mut other_claude = proc(6, None, "cargo");
        other_claude.cwd = Some(checkout().join(".claude").join("settings"));
        let table = [
            proc(1, None, "cargo"),
            nested,
            other,
            sibling,
            root,
            other_claude,
        ];
        assert_eq!(verdict_of(&table, Some(AGENT), 1), Some(Verdict::Belongs));
        assert_eq!(
            verdict_of(&table, Some(AGENT), 2),
            Some(Verdict::AnotherCheckout)
        );
        assert_eq!(
            verdict_of(&table, Some(AGENT), 3),
            Some(Verdict::AnotherCheckout)
        );
        assert_eq!(
            verdict_of(&table, Some(AGENT), 4),
            Some(Verdict::AnotherCheckout)
        );
        assert_eq!(verdict_of(&table, Some(AGENT), 5), Some(Verdict::Belongs));
        assert_eq!(verdict_of(&table, Some(AGENT), 6), Some(Verdict::Belongs));
    }

    #[cfg(windows)]
    #[test]
    fn ac_dev_007_4_paths_compare_without_case_slashes_or_verbatim_prefix() {
        let mut p = proc(1, None, "cargo");
        p.cwd = Some(PathBuf::from(r"\\?\c:\DEV\Co/crates"));
        assert_eq!(verdict_of(&[p], Some(AGENT), 1), Some(Verdict::Belongs));
        let mut nested = proc(2, None, "cargo");
        nested.cwd = Some(PathBuf::from(r"C:\DEV\CO\.Claude\Worktrees\x"));
        assert_eq!(
            verdict_of(&[nested], Some(AGENT), 2),
            Some(Verdict::AnotherCheckout)
        );
    }

    #[test]
    fn ac_dev_007_5_kill_without_claude_pid_is_refused_with_a_reason() {
        let why = kill_refusal(None, true).expect("refused");
        assert!(why.contains("CLAUDE_PID"), "{why}");
        assert_eq!(kill_refusal(None, false), None);
        assert_eq!(kill_refusal(Some(AGENT), true), None);
    }

    #[test]
    fn ac_dev_007_5_the_command_stops_nothing_and_fails_without_claude_pid() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = execute(&checkout(), None, true, &mut out, &mut err);
        assert_eq!(outcome, Outcome::Failed);
        assert!(String::from_utf8_lossy(&err).contains("CLAUDE_PID"));
    }

    #[test]
    fn ac_dev_007_6_the_command_and_its_ancestors_are_never_listed() {
        // 1 = cargo, 2 = shell, 3 = this command, 4 = an unrelated cargo.
        let table = [
            proc(1, None, "cargo"),
            proc(2, Some(1), "cargo"),
            proc(3, Some(2), "cargo"),
            proc(4, None, "cargo"),
        ];
        assert_eq!(ancestors(&table, 3), vec![3, 2, 1]);
        let own = ancestors(&table, 3);
        let pids: Vec<Pid> = classify(&table, Some(AGENT), &checkout(), &own)
            .into_iter()
            .map(|(p, _)| p.pid)
            .collect();
        assert_eq!(pids, vec![4]);
    }

    #[test]
    fn ac_dev_007_6_a_parent_loop_in_the_table_ends() {
        let table = [proc(1, Some(2), "cargo"), proc(2, Some(1), "cargo")];
        let got = ancestors(&table, 1);
        assert!(got.contains(&1) && got.contains(&2) && got.len() == 2);
    }

    // --- Live tests --------------------------------------------------------
    //
    // A child is this test binary (under the checkout's `target/`, so a known
    // kind) started again with `SLEEPER` set, which makes the test
    // `sleeper_entry` sleep. Every child gets a made-up `CLAUDE_PID`, and the
    // command runs with the same made-up value as its own, so no real process
    // can match.

    const SLEEPER: &str = "XTASK_PROCS_TEST_SLEEPER";

    /// Only does something in a child started by `spawn`.
    #[test]
    fn sleeper_entry() {
        if std::env::var_os(SLEEPER).is_some() {
            std::thread::sleep(Duration::from_secs(120));
        }
    }

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf()
    }

    fn made_up_agent(tag: &str) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("test-{tag}-{}-{nanos}", std::process::id())
    }

    fn spawn(cwd: &Path, agent: Option<&str>) -> Child {
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "procs::tests::sleeper_entry",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(SLEEPER, "1")
        .env_remove("CLAUDE_PID")
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        if let Some(agent) = agent {
            cmd.env("CLAUDE_PID", agent);
        }
        cmd.spawn().expect("start a sleeping child")
    }

    /// Waits until the child's environment can be read from the table.
    fn wait_visible(pid: Pid) {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if read_table().iter().any(|p| p.pid == pid && p.cwd.is_some()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("child {pid} never showed in the process table");
    }

    fn exited(child: &mut Child) -> bool {
        child.try_wait().expect("wait").is_some()
    }

    /// Children in the checkout with the agent, in the checkout without one,
    /// and in a nested worktree with the agent.
    struct Children {
        agent: String,
        mine: Child,
        no_agent: Child,
        nested: Child,
        nested_dir: PathBuf,
    }

    impl Children {
        fn start(tag: &str) -> Children {
            let agent = made_up_agent(tag);
            let nested_dir = root()
                .join(".claude")
                .join("worktrees")
                .join(format!("procs-test-{}", std::process::id()));
            std::fs::create_dir_all(&nested_dir).expect("nested folder");
            let c = Children {
                mine: spawn(&root(), Some(&agent)),
                no_agent: spawn(&root(), None),
                nested: spawn(&nested_dir, Some(&agent)),
                agent,
                nested_dir,
            };
            for child in [&c.mine, &c.no_agent, &c.nested] {
                wait_visible(child.id());
            }
            c
        }
    }

    impl Drop for Children {
        fn drop(&mut self) {
            for child in [&mut self.mine, &mut self.no_agent, &mut self.nested] {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = std::fs::remove_dir(&self.nested_dir);
        }
    }

    #[test]
    fn ac_dev_007_1_lists_the_agents_processes_and_stops_nothing() {
        let mut c = Children::start("list");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = execute(&root(), Some(&c.agent), false, &mut out, &mut err);
        let out = String::from_utf8_lossy(&out).to_string();
        assert_eq!(outcome, Outcome::Passed, "{err:?}");
        let line = out
            .lines()
            .find(|l| l.split_whitespace().next() == Some(&c.mine.id().to_string()))
            .unwrap_or_else(|| panic!("no line for the child in:\n{out}"));
        assert!(line.contains("min"), "{line}");
        assert!(
            !out.lines()
                .any(|l| l.split_whitespace().next() == Some(&c.no_agent.id().to_string()))
        );
        assert!(
            out.contains("another checkout") && out.contains("no agent"),
            "{out}"
        );
        assert!(!exited(&mut c.mine) && !exited(&mut c.no_agent) && !exited(&mut c.nested));
    }

    #[test]
    fn ac_dev_007_2_kill_stops_only_the_agents_processes_in_the_checkout() {
        let mut c = Children::start("kill");
        let mine_pid = c.mine.id();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let outcome = execute(&root(), Some(&c.agent), true, &mut out, &mut err);
        let out = String::from_utf8_lossy(&out).to_string();
        assert_eq!(outcome, Outcome::Passed, "{err:?}");
        assert!(
            out.lines().any(|l| l.contains(&mine_pid.to_string())),
            "{out}"
        );
        let end = Instant::now() + Duration::from_secs(5);
        while !exited(&mut c.mine) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(exited(&mut c.mine), "the agent's child is still running");
        // AC-DEV-007.3 and AC-DEV-007.4, live.
        assert!(
            !exited(&mut c.no_agent),
            "stopped a process without CLAUDE_PID"
        );
        assert!(
            !exited(&mut c.nested),
            "stopped a process in a nested worktree"
        );
    }
}
