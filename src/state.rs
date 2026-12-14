//! Project paths, task state, locking and atomic file writes.

use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SCHEMA_VERSION: u32 = 1;
const LOCK_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Plan,
    Test,
    Implement,
    Review,
    Verify,
    Remember,
    Improve,
}

impl Phase {
    pub const ALL: [Phase; 7] = [
        Phase::Plan,
        Phase::Test,
        Phase::Implement,
        Phase::Review,
        Phase::Verify,
        Phase::Remember,
        Phase::Improve,
    ];

    pub fn next(self) -> Option<Phase> {
        Phase::ALL.get(self as usize + 1).copied()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Plan => "plan",
            Phase::Test => "test",
            Phase::Implement => "implement",
            Phase::Review => "review",
            Phase::Verify => "verify",
            Phase::Remember => "remember",
            Phase::Improve => "improve",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    InProgress,
    Paused,
    Blocked,
    Completed,
    Cancelled,
}

impl Status {
    /// A task that still occupies the worktree.
    pub fn is_active(self) -> bool {
        matches!(self, Status::InProgress | Status::Paused | Status::Blocked)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Status::InProgress => "in_progress",
            Status::Paused => "paused",
            Status::Blocked => "blocked",
            Status::Completed => "completed",
            Status::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Fast,
    Standard,
    Strict,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Fast => "fast",
            Mode::Standard => "standard",
            Mode::Strict => "strict",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Claude,
    Codex,
    Antigravity,
    Unknown,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Claude => "claude",
            Platform::Codex => "codex",
            Platform::Antigravity => "antigravity",
            Platform::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
pub enum ReviewKind {
    /// Review by an independent subagent or a separate session.
    #[serde(rename = "independent")]
    Independent,
    /// Review by the same agent that wrote the change.
    #[serde(rename = "self")]
    #[value(name = "self")]
    SelfReview,
}

/// The AI's recorded review verdict. The CLI cannot judge review quality; it
/// only stores the verdict and refuses to advance on unresolved blockers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Review {
    pub kind: ReviewKind,
    pub critical: u32,
    pub high: u32,
    /// Worktree fingerprint the review passed against; a later change means
    /// unreviewed code.
    #[serde(default)]
    pub fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Backtrack {
    pub from: Phase,
    pub to: Phase,
    pub reason: String,
    pub at: u64,
}

/// Snapshot taken at `start`, used by resume and by the REMEMBER/IMPROVE gates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Baseline {
    pub git_head: Option<String>,
    pub memory_hash: String,
    pub improvements_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct State {
    pub schema_version: u32,
    pub task_id: String,
    pub task: String,
    pub mode: Mode,
    pub phase: Phase,
    pub status: Status,
    pub completed_phases: Vec<Phase>,
    pub retry_count: u32,
    pub platform: Platform,
    #[serde(default)]
    pub improve_loops: u32,
    /// Names of the checks that were configured when the task started. One
    /// that later disappears from the config blocks completion: verification
    /// cannot be weakened in the middle of a task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_checks: Vec<String>,
    /// Bumped on every backtrack; verification records from older epochs no
    /// longer count as evidence.
    #[serde(default)]
    pub evidence_epoch: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    /// Per-phase judgment notes recorded by the AI (keyed by phase name).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub notes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backtracks: Vec<Backtrack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_reason: Option<String>,
    pub baseline: Baseline,
    pub created_at: u64,
    pub updated_at: u64,
}

impl State {
    pub fn is_done(&self, phase: Phase) -> bool {
        self.completed_phases.contains(&phase)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn home_dir() -> Result<PathBuf> {
    std::env::home_dir()
        .filter(|p| !p.as_os_str().is_empty())
        .context("cannot determine the home directory (HOME is not set)")
}

/// Runs git in `dir` and returns trimmed stdout when it succeeds.
pub fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn hash_bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// Content hash of a file; a missing file hashes to "absent".
pub fn hash_file(path: &Path) -> Result<String> {
    match File::open(path) {
        Ok(file) => {
            let mut hasher = blake3::Hasher::new();
            hasher
                .update_reader(file)
                .with_context(|| format!("cannot read {}", path.display()))?;
            Ok(hasher.finalize().to_hex().to_string())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("absent".to_string()),
        Err(e) => Err(e).with_context(|| format!("cannot open {}", path.display())),
    }
}

/// Writes through a temp file in the same directory, then renames over `path`.
/// An existing file keeps its permissions; a new one gets the usual 0644
/// instead of the temp file's private 0600.
pub fn write_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .with_context(|| format!("{} has no parent directory", path.display()))?;
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)
        .with_context(|| format!("cannot create a temp file in {}", dir.display()))?;
    tmp.write_all(contents)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path).map_or(0o644, |m| m.permissions().mode());
        tmp.as_file()
            .set_permissions(fs::Permissions::from_mode(mode))?;
    }
    tmp.as_file().sync_all()?;
    tmp.persist(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    write_atomic(path, text.as_bytes())
}

pub fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let text =
        fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("invalid JSON in {}", path.display()))
}

#[derive(Debug, Clone)]
pub struct Project {
    pub root: PathBuf,
}

impl Project {
    /// Git toplevel if inside a worktree, else the nearest ancestor that was
    /// initialized, else the current directory.
    pub fn discover() -> Result<Project> {
        let cwd = std::env::current_dir().context("cannot read the current directory")?;
        if let Some(top) = git(&cwd, &["rev-parse", "--show-toplevel"]).filter(|s| !s.is_empty()) {
            return Ok(Project { root: top.into() });
        }
        // `~/.devloop/config.json` is the global config, not a project.
        let home = home_dir().ok().map(|h| h.canonicalize().unwrap_or(h));
        for dir in cwd.ancestors() {
            if Some(dir) != home.as_deref() && dir.join(".devloop/config.json").is_file() {
                return Ok(Project { root: dir.into() });
            }
        }
        Ok(Project { root: cwd })
    }

    pub fn dir(&self) -> PathBuf {
        self.root.join(".devloop")
    }
    pub fn config_path(&self) -> PathBuf {
        self.dir().join("config.json")
    }
    pub fn memory_path(&self) -> PathBuf {
        self.dir().join("memory.md")
    }
    pub fn improvements_path(&self) -> PathBuf {
        self.dir().join("improvements.md")
    }
    pub fn runs_dir(&self) -> PathBuf {
        self.dir().join("runs")
    }
    pub fn run_dir(&self, task_id: &str) -> PathBuf {
        self.runs_dir().join(task_id)
    }
    /// `~/.devloop` holds the global config, so HOME can never be a project.
    pub fn is_home(&self) -> bool {
        // Compare resolved paths: HOME may be given through a symlink.
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        home_dir().is_ok_and(|home| real(&home) == real(&self.root))
    }
    pub fn is_initialized(&self) -> bool {
        !self.is_home() && self.config_path().is_file()
    }
    pub fn require_initialized(&self) -> Result<()> {
        if !self.is_initialized() {
            bail!(
                "DevLoop is not initialized in {} (run `devloop init`)",
                self.root.display()
            );
        }
        Ok(())
    }
    pub fn is_git(&self) -> bool {
        git(&self.root, &["rev-parse", "--git-dir"]).is_some()
    }
}

/// Exclusive advisory lock on `.devloop/lock`, held for the lifetime of a
/// mutating command. Released when dropped (or when the process dies).
pub struct Lock {
    _file: File,
}

pub fn acquire_lock(project: &Project) -> Result<Lock> {
    lock_dir(&project.dir())
}

/// Locks `<dir>/lock`, creating the directory if needed.
pub fn lock_dir(dir: &Path) -> Result<Lock> {
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let path = dir.join("lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Lock { _file: file }),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(TryLockError::WouldBlock) => bail!(
                "another devloop command is running here (lock busy: {}); \
                 wait for it to finish and retry",
                path.display()
            ),
            Err(TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("cannot lock {}", path.display()))
            }
        }
    }
}

pub fn state_path(project: &Project, task_id: &str) -> PathBuf {
    project.run_dir(task_id).join("state.json")
}

pub fn save_state(project: &Project, state: &mut State) -> Result<()> {
    state.updated_at = now();
    write_json(&state_path(project, &state.task_id), state)
}

/// Every task in `.devloop/runs`, ordered by task id.
pub fn all_states(project: &Project) -> Result<Vec<State>> {
    let mut states = Vec::new();
    let entries = match fs::read_dir(project.runs_dir()) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(states),
        Err(e) => return Err(e).context("cannot read .devloop/runs"),
    };
    for entry in entries {
        let path = entry?.path().join("state.json");
        if path.is_file() {
            states.push(read_json::<State>(&path).context(
                "a task state file is unreadable; repair it or remove its run directory",
            )?);
        }
    }
    states.sort_by(|a, b| a.task_id.cmp(&b.task_id));
    Ok(states)
}

/// The single task that currently occupies this worktree, if any.
pub fn active_state(project: &Project) -> Result<Option<State>> {
    let mut active: Vec<State> = all_states(project)?
        .into_iter()
        .filter(|s| s.status.is_active())
        .collect();
    if active.len() > 1 {
        let ids: Vec<&str> = active.iter().map(|s| s.task_id.as_str()).collect();
        bail!(
            "more than one active task found ({}); cancel all but one with `devloop cancel --task <id>`",
            ids.join(", ")
        );
    }
    Ok(active.pop())
}

pub fn next_task_id(project: &Project) -> Result<String> {
    let mut max = 0u32;
    if let Ok(entries) = fs::read_dir(project.runs_dir()) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(n) = name
                .to_str()
                .and_then(|s| s.strip_prefix("DEV-"))
                .and_then(|s| s.parse::<u32>().ok())
            {
                max = max.max(n);
            }
        }
    }
    Ok(format!("DEV-{:03}", max + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_advance_in_order_and_stop_at_improve() {
        let mut phase = Phase::Plan;
        let mut seen = vec![phase];
        while let Some(next) = phase.next() {
            seen.push(next);
            phase = next;
        }
        assert_eq!(seen, Phase::ALL);
        assert_eq!(Phase::Improve.next(), None);
    }

    #[test]
    fn state_json_uses_documented_names() {
        assert_eq!(
            serde_json::to_string(&Status::InProgress).unwrap(),
            "\"in_progress\""
        );
        assert_eq!(serde_json::to_string(&Phase::Review).unwrap(), "\"review\"");
        assert_eq!(
            serde_json::to_string(&Mode::Standard).unwrap(),
            "\"standard\""
        );
        assert_eq!(
            serde_json::to_string(&ReviewKind::SelfReview).unwrap(),
            "\"self\""
        );
    }
}
