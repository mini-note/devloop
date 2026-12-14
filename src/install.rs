//! Installs the embedded skills and reviewer definition for each platform,
//! tracks what was installed in a manifest, manages the auto-activation block
//! in instruction files, and removes only what DevLoop itself installed.
//!
//! Layouts were taken from each platform's documentation (see README); a
//! same-named file DevLoop did not install is never overwritten.

use crate::config::{global_dir, Activation, ConfigFile};
use crate::state::{hash_bytes, hash_file, home_dir, read_json, write_atomic, write_json, Project};
use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Skill files, embedded so the binary can install from anywhere.
const SKILL_FILES: [(&str, &str); 10] = [
    (
        "devloop/SKILL.md",
        include_str!("../skills/devloop/SKILL.md"),
    ),
    (
        "devloop/references/rules.md",
        include_str!("../skills/devloop/references/rules.md"),
    ),
    (
        "devloop-plan/SKILL.md",
        include_str!("../skills/devloop-plan/SKILL.md"),
    ),
    (
        "devloop-test/SKILL.md",
        include_str!("../skills/devloop-test/SKILL.md"),
    ),
    (
        "devloop-implement/SKILL.md",
        include_str!("../skills/devloop-implement/SKILL.md"),
    ),
    (
        "devloop-review/SKILL.md",
        include_str!("../skills/devloop-review/SKILL.md"),
    ),
    // The reviewer brief also ships inside the review skill, for platforms
    // where the named reviewer agent cannot be spawned.
    (
        "devloop-review/references/reviewer.md",
        include_str!("../agents/reviewer.md"),
    ),
    (
        "devloop-verify/SKILL.md",
        include_str!("../skills/devloop-verify/SKILL.md"),
    ),
    (
        "devloop-remember/SKILL.md",
        include_str!("../skills/devloop-remember/SKILL.md"),
    ),
    (
        "devloop-improve/SKILL.md",
        include_str!("../skills/devloop-improve/SKILL.md"),
    ),
];
const REVIEWER: &str = include_str!("../agents/reviewer.md");
const ACTIVATION_TEXT: &str = include_str!("../templates/instructions.md");
const BLOCK_BEGIN: &str =
    "<!-- devloop:begin (managed by `devloop`; edits inside this block are overwritten) -->";
const BLOCK_BEGIN_PREFIX: &str = "<!-- devloop:begin";
const BLOCK_END: &str = "<!-- devloop:end -->";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Claude,
    Codex,
    Antigravity,
}

impl Target {
    pub const ALL: [Target; 3] = [Target::Claude, Target::Codex, Target::Antigravity];

    pub fn as_str(self) -> &'static str {
        match self {
            Target::Claude => "claude",
            Target::Codex => "codex",
            Target::Antigravity => "antigravity",
        }
    }

    fn skills_dir(self, scope: Scope) -> &'static str {
        match (self, scope) {
            (Target::Claude, _) => ".claude/skills",
            (Target::Codex, _) => ".agents/skills",
            (Target::Antigravity, Scope::Global) => ".gemini/config/skills",
            (Target::Antigravity, Scope::Project) => ".agents/skills",
        }
    }

    fn reviewer_path(self, scope: Scope) -> &'static str {
        match (self, scope) {
            (Target::Claude, _) => ".claude/agents/devloop-reviewer.md",
            (Target::Codex, _) => ".codex/agents/devloop-reviewer.toml",
            (Target::Antigravity, Scope::Global) => ".gemini/config/agents/devloop-reviewer.md",
            (Target::Antigravity, Scope::Project) => ".agents/agents/devloop-reviewer.md",
        }
    }

    fn reviewer_content(self) -> String {
        let (name, description, body) = reviewer_parts();
        match self {
            // Bash is needed for `git diff`; the prompt forbids edits, and Claude
            // Code has no tool-level way to make Bash read-only.
            Target::Claude => format!(
                "---\nname: {name}\ndescription: {description}\ntools: Read, Grep, Glob, Bash\n---\n{body}"
            ),
            Target::Antigravity => format!("---\nname: {name}\ndescription: {description}\n---\n{body}"),
            Target::Codex => format!(
                "name = {}\ndescription = {}\ndeveloper_instructions = \"\"\"\n{}\"\"\"\n",
                // Codex's documented examples use snake_case agent names.
                toml_string(&name.replace('-', "_")),
                toml_string(description),
                body.replace('\\', "\\\\").replace("\"\"\"", "\"\"\\\"")
            ),
        }
    }

    /// Global instruction file that carries the auto-activation block.
    fn global_instructions(self) -> &'static str {
        match self {
            Target::Claude => ".claude/CLAUDE.md",
            Target::Codex => ".codex/AGENTS.md",
            Target::Antigravity => ".gemini/config/AGENTS.md",
        }
    }

    fn home_marker(self) -> &'static str {
        match self {
            Target::Claude => ".claude",
            Target::Codex => ".codex",
            Target::Antigravity => ".gemini",
        }
    }

    fn binaries(self) -> &'static [&'static str] {
        match self {
            Target::Claude => &["claude"],
            Target::Codex => &["codex"],
            Target::Antigravity => &["agy", "antigravity"],
        }
    }

    /// Whether the platform appears to be installed for this user.
    pub fn detected(self, home: &Path) -> bool {
        home.join(self.home_marker()).is_dir() || self.binaries().iter().any(|b| on_path(b))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TargetArg {
    All,
    Claude,
    Codex,
    Antigravity,
}

impl TargetArg {
    fn targets(self) -> Vec<Target> {
        match self {
            TargetArg::All => Target::ALL.to_vec(),
            TargetArg::Claude => vec![Target::Claude],
            TargetArg::Codex => vec![Target::Codex],
            TargetArg::Antigravity => vec![Target::Antigravity],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Scope {
    Global,
    Project,
}

impl Scope {
    fn as_str(self) -> &'static str {
        match self {
            Scope::Global => "global",
            Scope::Project => "project",
        }
    }
}

fn on_path(binary: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(binary).is_file()))
}

fn toml_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Splits `agents/reviewer.md` into (name, description, body).
fn reviewer_parts() -> (&'static str, &'static str, &'static str) {
    let (name, description, body) =
        frontmatter(REVIEWER).expect("agents/reviewer.md has frontmatter");
    (name, description, body)
}

/// Parses the `name` and single-line `description` of a markdown file with
/// YAML frontmatter and returns them with the body.
fn frontmatter(source: &str) -> Option<(&str, &str, &str)> {
    let rest = source.strip_prefix("---\n")?;
    let (head, body) = rest.split_once("\n---\n")?;
    let field = |key: &str| {
        head.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
            .map(str::trim)
    };
    Some((field("name")?, field("description")?, body))
}

// ---------------------------------------------------------------------------
// Manifest
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    /// Hash of the content DevLoop wrote; a different hash on disk means the
    /// user edited the file.
    hash: String,
    targets: BTreeSet<Target>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Manifest {
    schema_version: u32,
    /// Keyed by path relative to the scope's base directory.
    files: BTreeMap<String, Entry>,
}

struct Base {
    scope: Scope,
    dir: PathBuf,
    manifest: PathBuf,
}

fn base(scope: Scope, project: &Project) -> Result<Base> {
    Ok(match scope {
        Scope::Global => Base {
            scope,
            dir: home_dir()?,
            manifest: global_dir()?.join("install.json"),
        },
        Scope::Project => Base {
            scope,
            dir: project.root.clone(),
            manifest: project.dir().join("install.json"),
        },
    })
}

fn load_manifest(base: &Base) -> Result<Manifest> {
    if base.manifest.is_file() {
        read_json(&base.manifest)
    } else {
        Ok(Manifest::default())
    }
}

fn save_manifest(base: &Base, manifest: &mut Manifest) -> Result<()> {
    if manifest.files.is_empty() {
        if base.manifest.is_file() {
            fs::remove_file(&base.manifest)?;
        }
        return Ok(());
    }
    manifest.schema_version = crate::state::SCHEMA_VERSION;
    write_json(&base.manifest, manifest)
}

// ---------------------------------------------------------------------------
// Install
// ---------------------------------------------------------------------------

/// Files to install for the targets: relative path -> (content, owning targets).
/// Codex and Antigravity share `.agents/skills` at project scope, so one path
/// can be owned by several targets.
fn planned(scope: Scope, targets: &[Target]) -> BTreeMap<String, (String, BTreeSet<Target>)> {
    let mut plan: BTreeMap<String, (String, BTreeSet<Target>)> = BTreeMap::new();
    let mut add = |rel: String, content: String, target: Target| {
        let slot = plan
            .entry(rel)
            .or_insert_with(|| (content.clone(), BTreeSet::new()));
        debug_assert_eq!(
            slot.0, content,
            "targets sharing a path must agree on its content"
        );
        slot.1.insert(target);
    };
    for &target in targets {
        for (rel, content) in SKILL_FILES {
            add(
                format!("{}/{rel}", target.skills_dir(scope)),
                content.to_string(),
                target,
            );
        }
        add(
            target.reviewer_path(scope).to_string(),
            target.reviewer_content(),
            target,
        );
    }
    plan
}

/// True for paths DevLoop itself installs in this scope: a reviewer file, or
/// a file inside one of its own skill directories.
fn is_install_path(scope: Scope, rel: &str) -> bool {
    if Path::new(rel).is_absolute() || rel.split('/').any(|part| part == ".." || part.is_empty()) {
        return false;
    }
    Target::ALL.iter().any(|t| {
        rel == t.reviewer_path(scope)
            || rel
                .strip_prefix(t.skills_dir(scope))
                .and_then(|rest| rest.strip_prefix('/'))
                .and_then(|rest| rest.split('/').next())
                .is_some_and(|dir| {
                    SKILL_FILES
                        .iter()
                        .any(|(f, _)| f.split('/').next() == Some(dir))
                })
    })
}

/// Refuses to write through a symlink below the platform's top-level
/// directory: the link could point anywhere, including another tool's files.
fn symlink_in_path(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut path = base.to_path_buf();
    for (depth, part) in Path::new(rel).components().enumerate() {
        path.push(part);
        if depth > 0 && fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Some(path);
        }
    }
    None
}

enum Action {
    Create,
    Update,
    Unchanged,
    Conflict(String),
}

fn classify(base: &Base, manifest: &Manifest, rel: &str, content: &str) -> Result<Action> {
    if !is_install_path(base.scope, rel) {
        bail!("unsafe install path `{rel}`");
    }
    if let Some(link) = symlink_in_path(&base.dir, rel) {
        return Ok(Action::Conflict(format!(
            "{} is a symlink; DevLoop does not write through symlinks",
            link.display()
        )));
    }
    let path = base.dir.join(rel);
    let meta = match fs::symlink_metadata(&path) {
        Err(_) => return Ok(Action::Create),
        Ok(meta) => meta,
    };
    if !meta.is_file() {
        return Ok(Action::Conflict("exists and is not a regular file".into()));
    }
    let on_disk = hash_file(&path)?;
    if on_disk == hash_bytes(content.as_bytes()) {
        return Ok(Action::Unchanged);
    }
    match manifest.files.get(rel) {
        Some(entry) if entry.hash == on_disk => Ok(Action::Update),
        Some(_) => Ok(Action::Conflict(
            "was installed by DevLoop but has been edited since; move it aside to reinstall".into(),
        )),
        None => Ok(Action::Conflict(
            "already exists and was not installed by DevLoop".into(),
        )),
    }
}

/// Returns `false` when conflicts prevented the install (nothing is written).
pub fn install(scope: Scope, target: TargetArg, dry_run: bool, project: &Project) -> Result<bool> {
    let base = base(scope, project)?;
    let home = home_dir()?;
    let mut targets = Vec::new();
    for t in target.targets() {
        let detected = t.detected(&home);
        match (scope, target, detected) {
            (Scope::Global, TargetArg::All, false) => {
                println!("[SKIP] {}: platform not detected for this user", t.as_str());
                continue;
            }
            (_, _, false) => println!(
                "[NOTE] {}: platform not detected; installing files anyway",
                t.as_str()
            ),
            _ => {}
        }
        targets.push(t);
    }
    if targets.is_empty() {
        println!("Nothing to install: no supported platform was detected.");
        return Ok(true);
    }

    let mut manifest = load_manifest(&base)?;
    let plan = planned(scope, &targets);
    let mut conflicts = 0;
    let mut actions = Vec::new();
    for (rel, (content, owners)) in &plan {
        let action = classify(&base, &manifest, rel, content)?;
        let label = match &action {
            Action::Create => "CREATE",
            Action::Update => "UPDATE",
            Action::Unchanged => "OK",
            Action::Conflict(_) => "CONFLICT",
        };
        let shown = base.dir.join(rel);
        match &action {
            Action::Conflict(why) => {
                conflicts += 1;
                println!("[{label}] {} — {why}", shown.display());
            }
            _ => println!("[{label}] {}", shown.display()),
        }
        actions.push((rel, content, owners, action));
    }
    if conflicts > 0 {
        println!(
            "\n{conflicts} conflict(s). Nothing was written. Existing files are never overwritten: \
             move or remove the conflicting files, then run the install again."
        );
        return Ok(false);
    }
    let changes = actions
        .iter()
        .filter(|(.., a)| matches!(a, Action::Create | Action::Update))
        .count();
    if dry_run {
        println!(
            "\nDry run ({} scope): {changes} file(s) would be written; nothing was changed.",
            scope.as_str()
        );
        return Ok(true);
    }
    for (rel, content, owners, action) in actions {
        if matches!(action, Action::Create | Action::Update) {
            write_atomic(&base.dir.join(rel), content.as_bytes())?;
        }
        let entry = manifest.files.entry(rel.clone()).or_insert_with(|| Entry {
            hash: String::new(),
            targets: BTreeSet::new(),
        });
        entry.hash = hash_bytes(content.as_bytes());
        entry.targets.extend(owners.iter().copied());
    }
    save_manifest(&base, &mut manifest)?;
    let names: Vec<&str> = targets.iter().map(|t| t.as_str()).collect();
    println!(
        "\nInstalled for {} ({} scope): {changes} file(s) written. Manifest: {}",
        names.join(", "),
        scope.as_str(),
        base.manifest.display()
    );
    Ok(true)
}

// ---------------------------------------------------------------------------
// Uninstall
// ---------------------------------------------------------------------------

/// Removes empty `devloop*` skill directories left behind by an uninstall.
fn prune_empty_dirs(file: &Path) {
    let mut dir = file.parent();
    while let Some(d) = dir {
        let name = d.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if !(name == "references" || name.starts_with("devloop")) || fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}

/// Removes files DevLoop installed for the given targets. A file is deleted
/// only when it still matches what was installed and no remaining target
/// uses it. Project data in `.devloop/` is never touched.
pub fn uninstall(scope: Scope, target: TargetArg, apply: bool, project: &Project) -> Result<usize> {
    let base = base(scope, project)?;
    let mut manifest = load_manifest(&base)?;
    let targets = target.targets();
    let mut planned_changes = 0;
    // Entries that will still be managed afterwards (also tracked in a dry run).
    let had = manifest.files.len();
    let mut left = had;

    let rels: Vec<String> = manifest.files.keys().cloned().collect();
    for rel in rels {
        // The manifest is a plain file that can travel with a repository:
        // never delete anything outside the places DevLoop installs to. A
        // foreign entry is dropped from the manifest and its file left alone.
        if !is_install_path(scope, &rel) {
            println!("[SKIP]   {rel} — not a DevLoop install path; left untouched");
            left -= 1;
            if apply {
                manifest.files.remove(&rel);
            }
            continue;
        }
        let entry = manifest.files.get_mut(&rel).expect("key from this map");
        if !targets.iter().any(|t| entry.targets.contains(t)) {
            continue;
        }
        let path = base.dir.join(&rel);
        let remaining: BTreeSet<Target> = entry
            .targets
            .iter()
            .copied()
            .filter(|t| !targets.contains(t))
            .collect();
        if !remaining.is_empty() {
            let users: Vec<&str> = remaining.iter().map(|t| t.as_str()).collect();
            println!(
                "[KEEP]   {} — still used by {}",
                path.display(),
                users.join(", ")
            );
            if apply {
                entry.targets = remaining;
            }
            continue;
        }
        planned_changes += 1;
        left -= 1;
        let on_disk = hash_file(&path)?;
        if symlink_in_path(&base.dir, &rel).is_some() {
            println!(
                "[KEEP]   {} — path now goes through a symlink",
                path.display()
            );
        } else if on_disk == "absent" {
            println!("[GONE]   {}", path.display());
        } else if on_disk != entry.hash {
            println!("[KEEP]   {} — edited after install", path.display());
        } else {
            println!("[REMOVE] {}", path.display());
            if apply {
                fs::remove_file(&path)
                    .with_context(|| format!("cannot remove {}", path.display()))?;
                prune_empty_dirs(&path);
            }
        }
        if apply {
            manifest.files.remove(&rel);
        }
    }

    if apply {
        save_manifest(&base, &mut manifest)?;
    }
    // The activation block belongs to the installation as a whole: it goes
    // when this run removes the last installed files of the scope.
    if had > 0 && left == 0 {
        for line in sync_activation(scope, project, Activation::Off, apply)? {
            planned_changes += 1;
            println!("{line}");
        }
    }
    Ok(planned_changes)
}

// ---------------------------------------------------------------------------
// Auto-activation block
// ---------------------------------------------------------------------------

fn block() -> String {
    format!("{BLOCK_BEGIN}\n{}\n{BLOCK_END}\n", ACTIVATION_TEXT.trim())
}

/// Byte range of the managed block (including its trailing newline).
/// Markers count only at the start of a line, so prose that merely mentions
/// the marker is never mistaken for the block.
fn block_range(text: &str) -> Result<Option<(usize, usize)>> {
    let mut offset = 0;
    let mut start = None;
    for line in text.split_inclusive('\n') {
        match start {
            None if line.starts_with(BLOCK_BEGIN_PREFIX) => start = Some(offset),
            Some(begin) if line.trim_end() == BLOCK_END => {
                return Ok(Some((begin, offset + line.len())));
            }
            _ => {}
        }
        offset += line.len();
    }
    if start.is_some() {
        bail!("found a `devloop:begin` line without a `devloop:end` line; fix the file by hand");
    }
    Ok(None)
}

/// Adds or refreshes the managed block, leaving all other content untouched.
fn upsert_block(text: &str) -> Result<String> {
    Ok(match block_range(text)? {
        Some((start, end)) => format!("{}{}{}", &text[..start], block(), &text[end..]),
        None if text.trim().is_empty() => block(),
        None => format!("{}\n\n{}", text.trim_end(), block()),
    })
}

/// Removes the managed block; `None` when the file has no block.
fn remove_block(text: &str) -> Result<Option<String>> {
    Ok(block_range(text)?.map(|(start, end)| {
        let head = text[..start].trim_end();
        let tail = &text[end..];
        if head.is_empty() {
            tail.trim_start().to_string()
        } else if tail.trim().is_empty() {
            format!("{head}\n")
        } else {
            format!("{head}\n\n{}", tail.trim_start())
        }
    }))
}

/// Instruction files that carry the block for a scope, with whether the file
/// may be created when missing.
fn instruction_files(scope: Scope, project: &Project) -> Result<Vec<(PathBuf, bool)>> {
    Ok(match scope {
        // AGENTS.md is read by Codex and Antigravity, and by Claude Code when
        // no CLAUDE.md exists. An existing CLAUDE.md gets its own block unless
        // it already imports AGENTS.md. A CLAUDE.md is never created: that
        // would stop Claude Code from reading AGENTS.md.
        Scope::Project => vec![
            (project.root.join("AGENTS.md"), true),
            (project.root.join("CLAUDE.md"), false),
        ],
        Scope::Global => {
            let home = home_dir()?;
            Target::ALL
                .iter()
                .filter(|t| t.detected(&home))
                .map(|t| (home.join(t.global_instructions()), true))
                .collect()
        }
    })
}

/// Makes the instruction files of a scope match its activation setting.
/// Returns one line per file changed (or to be changed when `apply` is false).
pub fn sync_activation(
    scope: Scope,
    project: &Project,
    activation: Activation,
    apply: bool,
) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    let mut seen = BTreeSet::new();
    let project_root = project
        .root
        .canonicalize()
        .unwrap_or_else(|_| project.root.clone());
    for (path, may_create) in instruction_files(scope, project)? {
        let is_claude_md = path.ends_with("CLAUDE.md");
        // A symlinked instruction file (dotfiles, or CLAUDE.md -> AGENTS.md)
        // is edited at its target, so the link itself is preserved.
        let is_link = fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
        let path = if is_link {
            match fs::canonicalize(&path) {
                // A link in a repository must not lead devloop to a file
                // outside that project.
                Ok(real) if scope == Scope::Project && !real.starts_with(&project_root) => bail!(
                    "{} is a symlink that points outside the project; it was left untouched",
                    path.display()
                ),
                Ok(real) => real,
                // Dangling link: nothing to edit, and never create through it.
                Err(_) => continue,
            }
        } else {
            path
        };
        if !seen.insert(fs::canonicalize(&path).unwrap_or_else(|_| path.clone())) {
            continue;
        }
        // Only a missing file counts as absent. A file that cannot be read as
        // UTF-8 text must never be replaced by the block.
        let existing = match fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) if activation != Activation::Auto => continue,
            Err(e) => {
                return Err(e).with_context(|| {
                    format!(
                        "cannot read {} as UTF-8 text; it was left untouched",
                        path.display()
                    )
                })
            }
        };
        let current = existing.clone().unwrap_or_default();
        let updated = if activation == Activation::Auto {
            let imports_agents = is_claude_md && current.contains("@AGENTS.md");
            if (existing.is_none() && !may_create) || imports_agents {
                continue;
            }
            Some(upsert_block(&current).with_context(|| path.display().to_string())?)
        } else {
            remove_block(&current).with_context(|| path.display().to_string())?
        };
        let Some(updated) = updated.filter(|u| *u != current) else {
            continue;
        };
        // A file reached through a link is emptied rather than deleted, so
        // the link never ends up dangling.
        if updated.trim().is_empty() && !is_link {
            lines.push(format!(
                "[REMOVE] {} — only held the DevLoop block",
                path.display()
            ));
            if apply {
                fs::remove_file(&path)?;
            }
        } else {
            let verb = if activation == Activation::Auto {
                "add"
            } else {
                "remove"
            };
            lines.push(format!(
                "[BLOCK]  {} — {verb} DevLoop auto-activation block",
                path.display()
            ));
            if apply {
                write_atomic(&path, updated.as_bytes())?;
            }
        }
    }
    Ok(lines)
}

// ---------------------------------------------------------------------------
// Doctor
// ---------------------------------------------------------------------------

/// Prints an environment report and returns the number of failures.
pub fn doctor(project: &Project) -> Result<usize> {
    let mut failures = 0;
    let home = home_dir()?;
    println!("devloop {}", env!("CARGO_PKG_VERSION"));

    match crate::state::git(&project.root, &["--version"]) {
        Some(version) => println!("[ok]   {version}"),
        None => println!("[warn] git not found: fingerprints fall back to a plain directory walk"),
    }

    println!("\nProject: {}", project.root.display());
    if project.is_initialized() {
        println!("[ok]   initialized (.devloop/config.json)");
    } else {
        println!("[info] not initialized (run `devloop init`)");
    }
    match crate::config::Config::load(Some(project)) {
        Ok(cfg) => {
            println!(
                "[ok]   config valid: enabled={} activation={} mode={} checks={}",
                cfg.enabled,
                cfg.activation.as_str(),
                cfg.default_mode.as_str(),
                cfg.verification_commands.len()
            );
            if project.is_initialized() && cfg.verification_commands.is_empty() {
                println!("[warn] no verification commands configured (`devloop config add-check`)");
            }
        }
        Err(e) => {
            failures += 1;
            println!("[fail] config: {e:#}");
        }
    }
    if project.is_initialized() {
        match crate::state::active_state(project) {
            Ok(Some(s)) => println!(
                "[info] active task {} (phase {}, {}, platform {})",
                s.task_id,
                s.phase.as_str(),
                s.status.as_str(),
                s.platform.as_str()
            ),
            Ok(None) => println!("[ok]   no active task"),
            Err(e) => {
                failures += 1;
                println!("[fail] task state: {e:#}");
            }
        }
    }

    println!("\nPlatforms:");
    let mut installed: BTreeMap<(Target, &str), String> = BTreeMap::new();
    for target in Target::ALL {
        let detected = target.detected(&home);
        println!(
            "  {}: {}",
            target.as_str(),
            if detected { "detected" } else { "not detected" }
        );
        for scope in [Scope::Global, Scope::Project] {
            let base = base(scope, project)?;
            let manifest = match load_manifest(&base) {
                Ok(m) => m,
                Err(e) => {
                    failures += 1;
                    println!("    [fail] {} manifest: {e:#}", scope.as_str());
                    continue;
                }
            };
            let entries: Vec<(&String, &Entry)> = manifest
                .files
                .iter()
                .filter(|(_, e)| e.targets.contains(&target))
                .collect();
            if entries.is_empty() {
                println!("    [info] {}: not installed", scope.as_str());
                continue;
            }
            let (mut edited, mut missing) = (0, 0);
            for (rel, entry) in &entries {
                match hash_file(&base.dir.join(rel))?.as_str() {
                    "absent" => missing += 1,
                    hash if hash != entry.hash => edited += 1,
                    _ => {}
                }
            }
            if missing > 0 {
                failures += 1;
                println!(
                    "    [fail] {}: {missing} of {} installed file(s) missing (re-run install)",
                    scope.as_str(),
                    entries.len()
                );
            } else if edited > 0 {
                println!(
                    "    [warn] {}: {edited} installed file(s) edited locally",
                    scope.as_str()
                );
            } else {
                println!(
                    "    [ok]   {}: {} file(s) installed",
                    scope.as_str(),
                    entries.len()
                );
            }
            let skill = base
                .dir
                .join(target.skills_dir(scope))
                .join("devloop/SKILL.md");
            installed.insert((target, scope.as_str()), hash_file(&skill)?);
        }
        if let (Some(g), Some(p)) = (
            installed.get(&(target, "global")),
            installed.get(&(target, "project")),
        ) {
            if g != p {
                let rule = match target {
                    Target::Claude => {
                        "Claude Code uses the personal (global) skill over the project one"
                    }
                    Target::Antigravity => {
                        "Antigravity uses the workspace (project) skill over the global one"
                    }
                    Target::Codex => "Codex lists both same-named skills without merging them",
                };
                println!("    [warn] global and project skills differ; {rule}");
            }
        }
    }

    // An `auto` setting without its instruction block does nothing.
    for (scope, path) in [
        (Scope::Global, crate::config::global_config_path()?),
        (Scope::Project, project.config_path()),
    ] {
        let auto = ConfigFile::load(&path).is_ok_and(|f| f.activation == Some(Activation::Auto));
        if auto && !sync_activation(scope, project, Activation::Auto, false)?.is_empty() {
            println!(
                "[warn] {} activation is `auto` but an instruction file lacks the DevLoop block \
                 (re-run `devloop config set activation auto{}`)",
                scope.as_str(),
                if scope == Scope::Global {
                    " --global"
                } else {
                    ""
                }
            );
        }
    }
    println!(
        "\n{}",
        if failures == 0 {
            "No failures."
        } else {
            "Failures found."
        }
    );
    Ok(failures)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_skills_follow_the_agent_skills_spec() {
        let mut skills = 0;
        for (rel, content) in SKILL_FILES {
            let Some(dir) = rel.strip_suffix("/SKILL.md") else {
                continue;
            };
            skills += 1;
            let (name, description, body) =
                frontmatter(content).unwrap_or_else(|| panic!("{rel}: missing frontmatter"));
            assert_eq!(name, dir, "{rel}: name must match its directory");
            assert!(name.len() <= 64 && !name.starts_with('-') && !name.ends_with('-'));
            assert!(!name.contains("--"));
            assert!(name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
            assert!(
                !description.is_empty() && description.len() <= 1024,
                "{rel}: description length"
            );
            assert!(
                body.lines().count() < 500,
                "{rel}: keep SKILL.md under 500 lines"
            );
            for section in [
                "## Purpose",
                "## When to run",
                "## Inputs",
                "## Procedure",
                "## Done when",
                "## On failure",
                "## Do not",
            ] {
                assert!(body.contains(section), "{rel}: missing section `{section}`");
            }
        }
        assert_eq!(skills, 8);
    }

    #[test]
    fn reviewer_renders_for_every_platform() {
        let (name, description, body) = reviewer_parts();
        assert_eq!(name, "devloop-reviewer");
        assert!(!description.contains('\n') && !body.trim().is_empty());
        assert!(Target::Claude
            .reviewer_content()
            .contains("tools: Read, Grep, Glob, Bash"));
        assert!(!Target::Antigravity.reviewer_content().contains("tools:"));
        let toml = Target::Codex.reviewer_content();
        assert!(toml.starts_with("name = \"devloop_reviewer\"\n"));
        assert!(toml.contains("developer_instructions = \"\"\"\n"));
        assert!(toml.trim_end().ends_with("\"\"\""));
    }

    #[test]
    fn planned_paths_stay_inside_the_base_directory() {
        for scope in [Scope::Global, Scope::Project] {
            for rel in planned(scope, &Target::ALL).keys() {
                assert!(is_install_path(scope, rel), "{rel}");
            }
            for bad in [
                "/etc/passwd",
                "../x",
                ".devloop/memory.md",
                ".claude/skills/mine/SKILL.md",
            ] {
                assert!(!is_install_path(scope, bad), "{bad}");
            }
        }
    }

    #[test]
    fn project_scope_shares_agents_skills_between_codex_and_antigravity() {
        let plan = planned(Scope::Project, &Target::ALL);
        let (_, owners) = &plan[".agents/skills/devloop/SKILL.md"];
        assert_eq!(owners.len(), 2);
        assert!(owners.contains(&Target::Codex) && owners.contains(&Target::Antigravity));
    }

    #[test]
    fn block_is_added_refreshed_and_removed_without_touching_user_text() {
        let user = "# My rules\n\nAlways run tests.\n";
        let with_block = upsert_block(user).unwrap();
        assert!(with_block.starts_with(user.trim_end()));
        assert!(with_block.contains(BLOCK_BEGIN) && with_block.contains(BLOCK_END));
        assert_eq!(upsert_block(&with_block).unwrap(), with_block);
        assert_eq!(remove_block(&with_block).unwrap().unwrap(), user);
        assert!(remove_block(user).unwrap().is_none());
        assert!(remove_block(&upsert_block("").unwrap())
            .unwrap()
            .unwrap()
            .is_empty());
        assert!(upsert_block("<!-- devloop:begin -->\nno end").is_err());
        // CRLF files and a marker mentioned in prose.
        let crlf = upsert_block("rules\r\n").unwrap();
        assert_eq!(remove_block(&crlf).unwrap().unwrap(), "rules\n");
        let prose = "see the `<!-- devloop:begin` marker\nrule\n";
        assert!(remove_block(prose).unwrap().is_none());
        assert!(upsert_block(prose).unwrap().starts_with(prose.trim_end()));
    }
}
