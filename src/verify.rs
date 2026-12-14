//! Verification runner: executes real commands, records what happened in
//! `verification.json`, and decides whether recorded evidence still matches
//! the current worktree.
//!
//! The CLI never writes a passing record without having run the command and
//! observed exit code 0. Manual attestations are stored as a separate kind and
//! are always reported as "not executed".

use crate::config::{CommandSpec, Config};
use crate::state::{git, hash_file, now, read_json, write_json, Mode, Phase, Project, State};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_TIMEOUT_SECS: u64 = 600;
/// A command producing more output than this is killed.
const MAX_OUTPUT_BYTES: u64 = 32 * 1024 * 1024;
/// Only the tail of a log is kept on disk.
const KEEP_LOG_BYTES: u64 = 1024 * 1024;
const FAILURE_TAIL_LINES: usize = 25;
/// Top-level directories skipped when fingerprinting a project that is not a
/// git repo (there is no .gitignore to say what is a build artifact).
const NON_GIT_SKIP: [&str; 9] = [
    "target",
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    "build",
    "dist",
    ".gradle",
    ".dart_tool",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// An executed check that counts as evidence.
    Check,
    /// An executed pre-change run, kept for comparison only.
    Baseline,
    /// A manual attestation; nothing was executed.
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub seq: u32,
    pub name: String,
    pub kind: Kind,
    pub program: Option<String>,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub phase: Phase,
    pub epoch: u32,
    pub started_at: u64,
    pub duration_ms: u64,
    pub executed: bool,
    pub exit_code: Option<i32>,
    pub success: bool,
    /// Why the command failed to run, timed out, or what was attested manually.
    pub reason: Option<String>,
    /// Fingerprint of the worktree the command ran against.
    pub fingerprint: String,
    /// The command itself modified fingerprinted files.
    #[serde(default)]
    pub worktree_changed: bool,
    pub log: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Verification {
    pub schema_version: u32,
    pub records: Vec<Record>,
}

fn verification_path(project: &Project, task_id: &str) -> PathBuf {
    project.run_dir(task_id).join("verification.json")
}

pub fn load(project: &Project, task_id: &str) -> Result<Verification> {
    let path = verification_path(project, task_id);
    if !path.is_file() {
        return Ok(Verification {
            schema_version: crate::state::SCHEMA_VERSION,
            records: Vec::new(),
        });
    }
    read_json(&path)
}

// ---------------------------------------------------------------------------
// Fingerprint
// ---------------------------------------------------------------------------

/// DevLoop's own directory is not the code under test: run artifacts, the
/// lock, the knowledge files REMEMBER/IMPROVE edit after VERIFY, and the
/// config. A changed verification command is caught by `from_spec` instead.
fn excluded(rel: &str) -> bool {
    rel == ".devloop" || rel.starts_with(".devloop/")
}

/// A record proves a configured check only if it ran that exact command;
/// matching by name alone would let any other command stand in for it.
fn from_spec(record: &Record, spec: &CommandSpec) -> bool {
    record.program.as_deref() == Some(spec.program.as_str())
        && record.args == spec.args
        && record.cwd == spec.cwd
}

fn list_files(root: &Path) -> Result<Vec<String>> {
    if git(root, &["rev-parse", "--git-dir"]).is_some() {
        // Tracked files plus untracked files that are not ignored, so
        // uncommitted work is part of the fingerprint.
        let out = Command::new("git")
            .arg("-C")
            .arg(root)
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ])
            .output()
            .context("cannot run git ls-files")?;
        if !out.status.success() {
            bail!(
                "git ls-files failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        return Ok(out
            .stdout
            .split(|b| *b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect());
    }
    let mut files = Vec::new();
    walk(root, root, &mut files)?;
    Ok(files)
}

fn walk(root: &Path, dir: &Path, files: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        // Only at the root: a nested `src/build` is source, not an artifact.
        if name == ".git" || (dir == root && NON_GIT_SKIP.iter().any(|skip| name == *skip)) {
            continue;
        }
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            walk(root, &path, files)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            files.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// Content hash of every source, test and config file in the worktree.
pub fn fingerprint(root: &Path) -> Result<String> {
    let mut files = list_files(root)?;
    files.sort();
    files.dedup();
    let mut hasher = blake3::Hasher::new();
    for rel in files.iter().filter(|rel| !excluded(rel)) {
        let path = root.join(rel);
        hasher.update(rel.as_bytes());
        hasher.update(&[0]);
        match fs::symlink_metadata(&path) {
            // Tracked but deleted in the worktree.
            Err(_) => {
                hasher.update(b"missing");
            }
            Ok(meta) if meta.file_type().is_symlink() => {
                hasher.update(b"link:");
                hasher.update(fs::read_link(&path)?.to_string_lossy().as_bytes());
            }
            Ok(meta) if meta.is_file() => {
                hasher.update(if is_executable(&meta) {
                    b"exec:"
                } else {
                    b"file:"
                });
                hasher.update(hash_file(&path)?.as_bytes());
            }
            // A nested repository or submodule: git lists only the directory,
            // so fingerprint its own tracked and untracked content.
            Ok(_) if path.join(".git").exists() => {
                hasher.update(b"repo:");
                hasher.update(fingerprint(&path)?.as_bytes());
            }
            Ok(_) => {
                hasher.update(b"dir");
            }
        }
        hasher.update(&[0]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn is_executable(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

// ---------------------------------------------------------------------------
// Evidence evaluation
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct Evidence {
    /// True when the VERIFY gate is satisfied for the current worktree.
    pub ok: bool,
    pub problems: Vec<String>,
    /// Executed checks that passed against the current worktree.
    pub passing: Vec<String>,
    /// Evidence rests only on a manual attestation.
    pub manual_only: bool,
    pub fingerprint: String,
}

pub fn evidence(project: &Project, state: &State, cfg: &Config) -> Result<Evidence> {
    let current = fingerprint(&project.root)?;
    let verification = load(project, &state.task_id)?;
    // Latest record per name in the current evidence epoch.
    let mut latest: BTreeMap<&str, &Record> = BTreeMap::new();
    let mut manual: Option<&Record> = None;
    for record in verification
        .records
        .iter()
        .filter(|r| r.epoch == state.evidence_epoch)
    {
        match record.kind {
            Kind::Check => {
                latest.insert(record.name.as_str(), record);
            }
            Kind::Manual => manual = Some(record),
            Kind::Baseline => {}
        }
    }

    let mut problems = Vec::new();
    let mut passing = Vec::new();
    let required: Vec<&str> = cfg
        .verification_commands
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    for name in &state.required_checks {
        if !required.contains(&name.as_str()) {
            problems.push(format!(
                "check `{name}` was required when this task started and is no longer configured; \
                 restore it with `devloop config add-check {name} -- <program> <args>`"
            ));
        }
    }
    for spec in &cfg.verification_commands {
        let name = &spec.name.as_str();
        match latest.get(name).filter(|r| from_spec(r, spec)) {
            None => problems.push(format!("required check `{name}` has not been run")),
            Some(r) if !r.success => problems.push(format!(
                "required check `{name}` failed ({})",
                describe_failure(r)
            )),
            Some(r) if r.fingerprint != current => problems.push(format!(
                "required check `{name}` is stale: files changed after it ran"
            )),
            Some(_) => passing.push(name.to_string()),
        }
    }
    // Ad-hoc checks: a pass counts only for the code it ran against, but a
    // failure stays outstanding until that same check passes. Otherwise an
    // unrelated edit would quietly retire a failing test.
    for (name, record) in &latest {
        if required.contains(name) || !record.executed {
            continue;
        }
        if !record.success {
            problems.push(format!(
                "check `{name}` failed and has not passed since ({})",
                describe_failure(record)
            ));
        } else if record.fingerprint == current {
            passing.push(name.to_string());
        }
    }

    let mut manual_only = false;
    if passing.is_empty() && problems.is_empty() {
        let attested = manual.is_some_and(|m| m.fingerprint == current);
        if required.is_empty() && attested && state.mode != Mode::Strict {
            manual_only = true;
        } else if required.is_empty() && attested {
            problems.push(
                "strict mode requires executed verification; a manual attestation is not enough"
                    .into(),
            );
        } else {
            problems.push(
                "no executed verification passed against the current code \
                 (run `devloop verify`, or `devloop verify -- <program> <args>`)"
                    .into(),
            );
        }
    }
    Ok(Evidence {
        ok: problems.is_empty(),
        problems,
        passing,
        manual_only,
        fingerprint: current,
    })
}

fn describe_failure(record: &Record) -> String {
    match (&record.reason, record.exit_code) {
        (Some(reason), _) => reason.clone(),
        (None, Some(code)) => format!("exit code {code}"),
        (None, None) => "terminated by a signal".to_string(),
    }
}

// ---------------------------------------------------------------------------
// Runner
// ---------------------------------------------------------------------------

pub struct RunOptions {
    /// Configured commands to run (empty means all), or the single label of
    /// an ad-hoc command.
    pub names: Vec<String>,
    /// Ad-hoc command (program followed by its arguments).
    pub adhoc: Vec<String>,
    pub cwd: Option<String>,
    pub baseline: bool,
    pub force: bool,
    pub timeout_secs: Option<u64>,
    pub manual: Option<String>,
}

struct Outcome {
    executed: bool,
    exit_code: Option<i32>,
    success: bool,
    reason: Option<String>,
    duration_ms: u64,
}

/// Runs the selected commands. Returns `true` when every command passed.
/// With an active task the results are appended to `verification.json`;
/// without one they are only printed.
pub fn run(
    project: &Project,
    cfg: &Config,
    state: Option<&State>,
    opts: RunOptions,
) -> Result<bool> {
    if let Some(text) = &opts.manual {
        return record_manual(project, state, text);
    }
    let specs = select_commands(cfg, &opts)?;
    let kind = if opts.baseline {
        Kind::Baseline
    } else {
        Kind::Check
    };
    let mut verification = match state {
        Some(s) => load(project, &s.task_id)?,
        None => Verification::default(),
    };
    let mut all_passed = true;
    // If devloop itself is told to stop (Ctrl-C, or an agent's tool timeout),
    // the check must stop with it instead of running on unrecorded.
    let interrupted = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    for signal in [
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGHUP,
    ] {
        signal_hook::flag::register(signal, Arc::clone(&interrupted))
            .context("cannot install a signal handler")?;
    }

    for spec in specs {
        if interrupted.load(Ordering::Relaxed) {
            all_passed = false;
            break;
        }
        let before = fingerprint(&project.root)?;
        if let (Some(s), false, Kind::Check) = (state, opts.force, kind) {
            let reusable = verification.records.iter().rev().find(|r| {
                r.kind == Kind::Check && r.name == spec.name && r.epoch == s.evidence_epoch
            });
            if reusable.is_some_and(|r| r.success && r.fingerprint == before && from_spec(r, &spec))
            {
                println!(
                    "[PASS] {} (reused: nothing changed since it last passed)",
                    spec.name
                );
                continue;
            }
        }

        let seq = verification.records.last().map_or(1, |r| r.seq + 1);
        let log_rel = state.map(|_| format!("logs/{seq:03}-{}.log", slug(&spec.name)));
        let log_path = match (state, &log_rel) {
            (Some(s), Some(rel)) => Some(project.run_dir(&s.task_id).join(rel)),
            _ => None,
        };
        let started_at = now();
        let timeout = opts
            .timeout_secs
            .or(spec.timeout_secs)
            .unwrap_or(DEFAULT_TIMEOUT_SECS);
        let (outcome, tail) = execute(project, &spec, timeout, log_path.as_deref(), &interrupted)?;
        let worktree_changed = fingerprint(&project.root)? != before;

        let label = if outcome.success { "PASS" } else { "FAIL" };
        let detail = match (&outcome.reason, outcome.exit_code) {
            (Some(reason), _) => reason.clone(),
            (None, Some(code)) => format!("exit {code}"),
            (None, None) => "killed by signal".into(),
        };
        println!(
            "[{label}] {} ({}) {:.1}s {detail}{}",
            spec.name,
            spec.display(),
            outcome.duration_ms as f64 / 1000.0,
            if kind == Kind::Baseline {
                " [baseline]"
            } else {
                ""
            }
        );
        if !outcome.success {
            all_passed = false;
            if !tail.is_empty() {
                println!("--- last output lines ---\n{tail}\n-------------------------");
            }
            if let (Some(s), Some(rel)) = (state, &log_rel) {
                println!("full log: .devloop/runs/{}/{rel}", s.task_id);
            }
        }
        if worktree_changed {
            println!(
                "warning: `{}` modified files in the worktree, so this result is already stale. \
                 Ignore its build artifacts in .gitignore, or re-run after the change settles.",
                spec.name
            );
        }

        if let Some(s) = state {
            verification.schema_version = crate::state::SCHEMA_VERSION;
            verification.records.push(Record {
                seq,
                name: spec.name.clone(),
                kind,
                program: Some(spec.program.clone()),
                args: spec.args.clone(),
                cwd: spec.cwd.clone(),
                phase: s.phase,
                epoch: s.evidence_epoch,
                started_at,
                duration_ms: outcome.duration_ms,
                executed: outcome.executed,
                exit_code: outcome.exit_code,
                success: outcome.success,
                reason: outcome.reason,
                fingerprint: before,
                worktree_changed,
                log: log_rel,
            });
            // Persist after every command so an interrupted run keeps its evidence.
            write_json(&verification_path(project, &s.task_id), &verification)?;
        }
    }
    if state.is_none() {
        println!("note: no active task, so these results were not recorded");
    }
    Ok(all_passed)
}

fn record_manual(project: &Project, state: Option<&State>, text: &str) -> Result<bool> {
    let Some(state) = state else {
        bail!("a manual attestation needs an active task (run `devloop start` first)");
    };
    if text.trim().is_empty() {
        bail!("describe what was checked manually");
    }
    let mut verification = load(project, &state.task_id)?;
    let seq = verification.records.last().map_or(1, |r| r.seq + 1);
    verification.schema_version = crate::state::SCHEMA_VERSION;
    verification.records.push(Record {
        seq,
        name: "manual".into(),
        kind: Kind::Manual,
        program: None,
        args: Vec::new(),
        cwd: None,
        phase: state.phase,
        epoch: state.evidence_epoch,
        started_at: now(),
        duration_ms: 0,
        executed: false,
        exit_code: None,
        success: false,
        reason: Some(text.trim().to_string()),
        fingerprint: fingerprint(&project.root)?,
        worktree_changed: false,
        log: None,
    });
    write_json(&verification_path(project, &state.task_id), &verification)?;
    println!(
        "[MANUAL] recorded as a manual attestation (not executed): {}",
        text.trim()
    );
    Ok(true)
}

fn select_commands(cfg: &Config, opts: &RunOptions) -> Result<Vec<CommandSpec>> {
    if let Some((program, args)) = opts.adhoc.split_first() {
        if opts.names.len() > 1 {
            bail!("an ad-hoc command takes a single --name label");
        }
        let mut spec = CommandSpec {
            name: String::new(),
            program: program.clone(),
            args: args.to_vec(),
            cwd: opts.cwd.clone(),
            timeout_secs: None,
        };
        spec.name = opts
            .names
            .first()
            .cloned()
            .unwrap_or_else(|| spec.display());
        // An ad-hoc run must never stand in for a registered check of the
        // same name: evidence is matched by name.
        if cfg
            .verification_commands
            .iter()
            .any(|c| c.name == spec.name)
        {
            bail!(
                "`{0}` is a configured check; run it with `devloop verify --name {0}`, \
                 or give the ad-hoc command a different --name",
                spec.name
            );
        }
        return Ok(vec![spec]);
    }
    if cfg.verification_commands.is_empty() {
        bail!(
            "no verification commands are configured. Register the project's real commands with \
             `devloop config add-check <name> -- <program> <args>` or run one ad hoc with \
             `devloop verify -- <program> <args>`"
        );
    }
    if opts.names.is_empty() {
        return Ok(cfg.verification_commands.clone());
    }
    opts.names
        .iter()
        .map(|name| {
            cfg.verification_commands
                .iter()
                .find(|c| &c.name == name)
                .cloned()
                .with_context(|| format!("no configured verification command named `{name}`"))
        })
        .collect()
}

fn slug(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    slug.trim_matches('-').to_string()
}

fn not_run(reason: String) -> Outcome {
    Outcome {
        executed: false,
        exit_code: None,
        success: false,
        reason: Some(reason),
        duration_ms: 0,
    }
}

/// Runs one command with a timeout and an output cap. Output goes to a file
/// rather than a pipe, so a chatty command can never block on a full pipe.
fn execute(
    project: &Project,
    spec: &CommandSpec,
    timeout_secs: u64,
    log_path: Option<&Path>,
    interrupted: &AtomicBool,
) -> Result<(Outcome, String)> {
    let root = project
        .root
        .canonicalize()
        .with_context(|| format!("cannot resolve {}", project.root.display()))?;
    let cwd = match root.join(spec.cwd.as_deref().unwrap_or(".")).canonicalize() {
        Ok(dir) if dir.starts_with(&root) && dir.is_dir() => dir,
        Ok(_) => {
            return Ok((
                not_run("working directory is outside the project".into()),
                String::new(),
            ))
        }
        Err(e) => {
            return Ok((
                not_run(format!("working directory not found: {e}")),
                String::new(),
            ))
        }
    };

    let mut log = match log_path {
        Some(path) => {
            fs::create_dir_all(path.parent().expect("log path has a parent"))?;
            fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .read(true)
                .write(true)
                .open(path)
                .with_context(|| format!("cannot create {}", path.display()))?
        }
        None => tempfile::tempfile().context("cannot create a temporary log file")?,
    };

    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log.try_clone()?));
    #[cfg(unix)]
    {
        // Own process group, so a timeout can stop the whole command tree.
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    let started = Instant::now();
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            return Ok((
                not_run(format!("could not start `{}`: {e}", spec.program)),
                String::new(),
            ))
        }
    };
    let timeout = Duration::from_secs(timeout_secs);
    let mut reason = None;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if interrupted.load(Ordering::Relaxed) {
            reason = Some("interrupted by a signal before it finished".to_string());
        } else if started.elapsed() >= timeout {
            reason = Some(format!("timed out after {timeout_secs}s"));
        } else if log.metadata().map(|m| m.len()).unwrap_or(0) > MAX_OUTPUT_BYTES {
            reason = Some(format!(
                "output exceeded {} MiB",
                MAX_OUTPUT_BYTES / 1024 / 1024
            ));
        }
        if reason.is_some() {
            kill_tree(&mut child);
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let duration_ms = started.elapsed().as_millis() as u64;

    let tail = finish_log(&mut log, log_path.is_some())?;
    let exit_code = status.and_then(|s| s.code());
    let success = reason.is_none() && status.is_some_and(|s| s.success());
    Ok((
        Outcome {
            executed: true,
            exit_code,
            success,
            reason,
            duration_ms,
        },
        if success { String::new() } else { tail },
    ))
}

fn kill_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // Negative pid targets the process group created at spawn.
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
}

/// Trims an oversized log to its tail and returns the last lines for display.
fn finish_log(log: &mut File, keep_on_disk: bool) -> Result<String> {
    let len = log.metadata()?.len();
    let start = len.saturating_sub(KEEP_LOG_BYTES);
    log.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    log.read_to_end(&mut bytes)?;
    if keep_on_disk && start > 0 {
        log.set_len(0)?;
        log.seek(SeekFrom::Start(0))?;
        writeln!(log, "[devloop: log truncated, first {start} bytes dropped]")?;
        log.write_all(&bytes)?;
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.len().saturating_sub(FAILURE_TAIL_LINES);
    Ok(lines[from..].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookkeeping_files_are_excluded_from_the_fingerprint() {
        assert!(excluded(".devloop/runs/DEV-001/verification.json"));
        assert!(excluded(".devloop/memory.md"));
        assert!(excluded(".devloop/improvements.md"));
        assert!(excluded(".devloop/lock"));
        assert!(excluded(".devloop/config.json"));
        assert!(!excluded("src/main.rs"));
        assert!(!excluded(".devloop-notes/x"));
    }

    #[test]
    fn fingerprint_changes_with_content_in_a_non_git_directory() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one").unwrap();
        let first = fingerprint(dir.path()).unwrap();
        assert_eq!(first, fingerprint(dir.path()).unwrap());
        fs::write(dir.path().join("a.txt"), "two").unwrap();
        assert_ne!(first, fingerprint(dir.path()).unwrap());
    }

    #[test]
    fn slug_is_filesystem_safe() {
        assert_eq!(slug("cargo test --all"), "cargo-test---all");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
    }
}
