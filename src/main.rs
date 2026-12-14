//! DevLoop CLI: deterministic bookkeeping for the DevLoop agent workflow.
//!
//! The AI work (planning, coding, reviewing) is done by the DevLoop skills on
//! each platform. This binary only keeps state, checks phase transitions,
//! runs verification commands and installs the skills. Its gates steer the
//! normal workflow path; they are not a security boundary around the agent.

/// Printing macros that ignore a closed pipe instead of panicking, so that
/// `devloop verify | head -1` cannot abort before its results are saved.
macro_rules! println {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}
macro_rules! print {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = write!(std::io::stdout(), $($arg)*);
    }};
}
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

mod config;
mod init;
mod install;
mod state;
mod verify;
mod workflow;

use anyhow::{bail, Result};
use clap::{Args, Parser, Subcommand};
use config::{Activation, CommandSpec, Config, ConfigFile};
use install::{Scope, TargetArg};
use state::{Mode, Phase, Platform, Project, ReviewKind, Status};
use std::process::ExitCode;
use workflow::{DoneArgs, ImproveOutcome, Outcome};

#[derive(Parser)]
#[command(
    name = "devloop",
    version,
    about = "State, quality gates and verification for the DevLoop workflow"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

/// The calling platform. A task is owned by the platform that started or
/// resumed it; another platform must take it over with `devloop resume`.
#[derive(Args)]
struct PlatformArg {
    #[arg(long, env = "DEVLOOP_PLATFORM", value_enum)]
    platform: Option<Platform>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Install the DevLoop skills and reviewer for one or all platforms
    Install {
        #[arg(long, value_enum)]
        target: TargetArg,
        #[arg(long, value_enum)]
        scope: Scope,
        /// Show what would be written without changing anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove files DevLoop installed (project data in .devloop/ is kept)
    Uninstall {
        #[arg(long, value_enum, default_value = "all")]
        target: TargetArg,
        /// Limit to one scope (default: every scope that has an installation)
        #[arg(long, value_enum)]
        scope: Option<Scope>,
        /// Show what would be removed (the default without --yes)
        #[arg(long)]
        dry_run: bool,
        /// Actually remove the files
        #[arg(long)]
        yes: bool,
    },
    /// Create .devloop/ for this project (existing data is preserved)
    Init {
        /// Default execution mode for this project
        #[arg(long, value_enum)]
        mode: Option<Mode>,
        /// Activation policy for this project
        #[arg(long, value_enum)]
        activation: Option<Activation>,
    },
    /// Show or change configuration
    Config {
        #[command(subcommand)]
        action: Option<ConfigCmd>,
    },
    /// Show the active task and its progress
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Check the environment, configuration and installations
    Doctor,
    /// Start a task at the PLAN phase
    Start {
        /// What the task should achieve
        task: String,
        #[arg(long, value_enum)]
        mode: Option<Mode>,
        #[command(flatten)]
        platform: PlatformArg,
    },
    /// Show progress, or complete / go back / hold the current phase
    Phase {
        #[command(subcommand)]
        action: Option<PhaseCmd>,
    },
    /// Run verification commands and record the results
    Verify {
        /// Run only this configured check (repeatable; default: all)
        #[arg(long = "name")]
        names: Vec<String>,
        /// Record as a pre-change baseline that does not count as evidence
        #[arg(long)]
        baseline: bool,
        /// Re-run even if the check already passed against the same code
        #[arg(long)]
        force: bool,
        /// Timeout in seconds (default: per-command setting, else 600)
        #[arg(long)]
        timeout: Option<u64>,
        /// Working directory for an ad-hoc command, relative to the project root
        #[arg(long)]
        cwd: Option<String>,
        /// Record a manual check that no command can perform (never counts as executed)
        #[arg(long, conflicts_with_all = ["names", "baseline", "command"])]
        manual: Option<String>,
        #[command(flatten)]
        platform: PlatformArg,
        /// Ad-hoc command: -- <program> [args...]; `--name` then labels it
        #[arg(last = true)]
        command: Vec<String>,
    },
    /// Resume the active task (use --platform to take it over)
    Resume {
        #[command(flatten)]
        platform: PlatformArg,
    },
    /// Mark the task completed once all phases passed and evidence is current
    Complete {
        #[command(flatten)]
        platform: PlatformArg,
    },
    /// Cancel the active task
    Cancel {
        #[arg(long)]
        reason: Option<String>,
        /// Cancel a specific task id
        #[arg(long)]
        task: Option<String>,
    },
}

#[derive(Subcommand)]
enum ConfigCmd {
    /// Print one effective value
    Get { key: String },
    /// Set a value in the project config (or the global one with --global)
    Set {
        key: String,
        value: String,
        #[arg(long)]
        global: bool,
    },
    /// Register a verification command: add-check <name> -- <program> [args...]
    AddCheck {
        name: String,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long)]
        timeout: Option<u64>,
        #[arg(long)]
        global: bool,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Remove a verification command
    RmCheck {
        name: String,
        #[arg(long)]
        global: bool,
    },
}

#[derive(Subcommand)]
enum PhaseCmd {
    /// Mark the current phase done if its gate is satisfied
    Done {
        #[arg(value_enum)]
        phase: Phase,
        /// Judgment or justification to record for this phase
        #[arg(long)]
        note: Option<String>,
        /// REVIEW: unresolved Critical issues
        #[arg(long)]
        critical: Option<u32>,
        /// REVIEW: unresolved High issues
        #[arg(long)]
        high: Option<u32>,
        /// REVIEW: who reviewed
        #[arg(long, value_enum)]
        reviewer: Option<ReviewKind>,
        /// IMPROVE: what was done
        #[arg(long, value_enum)]
        outcome: Option<ImproveOutcome>,
        #[command(flatten)]
        platform: PlatformArg,
    },
    /// Return to an earlier phase; later phases and evidence are invalidated
    Back {
        #[arg(value_enum)]
        phase: Phase,
        #[arg(long)]
        reason: String,
        #[command(flatten)]
        platform: PlatformArg,
    },
    /// Pause the task
    Pause {
        #[arg(long)]
        reason: Option<String>,
        #[command(flatten)]
        platform: PlatformArg,
    },
    /// Mark the task blocked (required verification or approval unavailable)
    Block {
        #[arg(long)]
        reason: String,
        #[command(flatten)]
        platform: PlatformArg,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(Outcome::Done) => ExitCode::SUCCESS,
        Ok(Outcome::Refused) => ExitCode::from(2),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Cmd) -> Result<Outcome> {
    let project = Project::discover()?;
    match command {
        Cmd::Install {
            target,
            scope,
            dry_run,
        } => {
            let ok = install::install(scope, target, dry_run, &project)?;
            Ok(if ok { Outcome::Done } else { Outcome::Refused })
        }
        Cmd::Uninstall {
            target,
            scope,
            dry_run,
            yes,
        } => {
            let apply = yes && !dry_run;
            let scopes = scope.map_or(vec![Scope::Global, Scope::Project], |s| vec![s]);
            let mut changes = 0;
            for scope in scopes {
                changes += install::uninstall(scope, target, apply, &project)?;
            }
            if changes == 0 {
                println!("Nothing installed by DevLoop was found.");
            } else if !apply {
                println!("\nNothing was removed. Re-run with --yes to apply.");
            } else {
                println!("\nRemoved. Project data in .devloop/ and config files were kept.");
            }
            Ok(Outcome::Done)
        }
        Cmd::Init { mode, activation } => {
            init::init(&project, mode, activation)?;
            Ok(Outcome::Done)
        }
        Cmd::Config { action } => config_command(&project, action),
        Cmd::Status { json } => status(&project, json),
        Cmd::Doctor => {
            let failures = install::doctor(&project)?;
            Ok(if failures == 0 {
                Outcome::Done
            } else {
                Outcome::Refused
            })
        }
        Cmd::Start {
            task,
            mode,
            platform,
        } => {
            let cfg = Config::load(Some(&project))?;
            let state = workflow::start(&project, &cfg, &task, mode, platform.platform)?;
            workflow::print_board(&state);
            println!("\nTask: {}", state.task);
            println!("Run directory: .devloop/runs/{}/", state.task_id);
            Ok(Outcome::Done)
        }
        Cmd::Phase { action } => {
            let cfg = Config::load(Some(&project))?;
            match action {
                None => status(&project, false),
                Some(PhaseCmd::Done {
                    phase,
                    note,
                    critical,
                    high,
                    reviewer,
                    outcome,
                    platform,
                }) => {
                    let args = DoneArgs {
                        note,
                        critical,
                        high,
                        reviewer,
                        outcome,
                    };
                    workflow::done(&project, &cfg, phase, args, platform.platform)
                }
                Some(PhaseCmd::Back {
                    phase,
                    reason,
                    platform,
                }) => workflow::back(&project, &cfg, phase, &reason, platform.platform),
                Some(PhaseCmd::Pause { reason, platform }) => {
                    let state =
                        workflow::hold(&project, Status::Paused, reason, platform.platform)?;
                    workflow::print_board(&state);
                    Ok(Outcome::Done)
                }
                Some(PhaseCmd::Block { reason, platform }) => {
                    let state =
                        workflow::hold(&project, Status::Blocked, Some(reason), platform.platform)?;
                    workflow::print_board(&state);
                    Ok(Outcome::Done)
                }
            }
        }
        Cmd::Verify {
            names,
            baseline,
            force,
            timeout,
            cwd,
            manual,
            platform,
            command,
        } => {
            let cfg = Config::load(Some(&project))?;
            // Hold the lock for the whole run so the state cannot move under it.
            let (_lock, state) = if project.is_initialized() {
                let lock = state::acquire_lock(&project)?;
                (Some(lock), state::active_state(&project)?)
            } else {
                (None, None)
            };
            if let (Some(s), Some(p)) = (&state, platform.platform) {
                if p != Platform::Unknown && s.platform != Platform::Unknown && p != s.platform {
                    bail!(
                        "task {} is owned by platform `{}`; run `devloop resume --platform {}` to take it over",
                        s.task_id,
                        s.platform.as_str(),
                        p.as_str()
                    );
                }
            }
            let options = verify::RunOptions {
                names,
                adhoc: command,
                cwd,
                baseline,
                force,
                timeout_secs: timeout,
                manual,
            };
            let passed = verify::run(&project, &cfg, state.as_ref(), options)?;
            Ok(if passed {
                Outcome::Done
            } else {
                Outcome::Refused
            })
        }
        Cmd::Resume { platform } => {
            let cfg = Config::load(Some(&project))?;
            let (state, previous) = workflow::resume(&project, platform.platform)?;
            if let Some(previous) = previous {
                println!(
                    "Task taken over: platform {} -> {}\n",
                    previous.as_str(),
                    state.platform.as_str()
                );
            }
            report(&project, &cfg, &state)?;
            Ok(Outcome::Done)
        }
        Cmd::Complete { platform } => {
            let cfg = Config::load(Some(&project))?;
            workflow::complete(&project, &cfg, platform.platform)
        }
        Cmd::Cancel { reason, task } => {
            let state = workflow::cancel(&project, task.as_deref(), reason)?;
            println!(
                "Task {} cancelled. Its files stay in .devloop/runs/{}/.",
                state.task_id, state.task_id
            );
            Ok(Outcome::Done)
        }
    }
}

/// Config edits are read-modify-write, so they take the lock next to the file.
fn lock_config(path: &std::path::Path) -> Result<state::Lock> {
    state::lock_dir(path.parent().expect("config files live in a directory"))
}

/// A project's `verification_commands` list replaces the global one as a
/// whole. Before the first project-level edit creates that list, copy the
/// global checks into it so they do not silently stop applying.
fn seed_project_checks(file: &mut ConfigFile, global: bool) -> Result<()> {
    if global || file.verification_commands.is_some() {
        return Ok(());
    }
    let inherited = ConfigFile::load(&config::global_config_path()?)?
        .verification_commands
        .unwrap_or_default();
    if !inherited.is_empty() {
        let names: Vec<&str> = inherited.iter().map(|c| c.name.as_str()).collect();
        println!(
            "note: copied global check(s) into the project config so they stay active: {}",
            names.join(", ")
        );
        file.verification_commands = Some(inherited);
    }
    Ok(())
}

fn config_command(project: &Project, action: Option<ConfigCmd>) -> Result<Outcome> {
    let path_for = |global: bool| -> Result<std::path::PathBuf> {
        if global {
            config::global_config_path()
        } else {
            project.require_initialized()?;
            Ok(project.config_path())
        }
    };
    match action {
        None => {
            let cfg = Config::load(Some(project))?;
            println!("{}", serde_json::to_string_pretty(&cfg)?);
            println!("\nSources (project overrides global overrides default):");
            for (key, source) in &cfg.sources {
                println!("  {key}: {source:?}");
            }
            println!("\nGlobal:  {}", config::global_config_path()?.display());
            println!(
                "Project: {}{}",
                project.config_path().display(),
                if project.is_initialized() {
                    ""
                } else {
                    " (not initialized)"
                }
            );
        }
        Some(ConfigCmd::Get { key }) => {
            let value = Config::load(Some(project))?.get(&key)?;
            match value.as_str() {
                Some(text) => println!("{text}"),
                None => println!("{value}"),
            }
        }
        Some(ConfigCmd::Set { key, value, global }) => {
            let path = path_for(global)?;
            let _lock = lock_config(&path)?;
            let mut file = ConfigFile::load(&path)?;
            file.set(&key, &value)?;
            let scope = if global {
                Scope::Global
            } else {
                Scope::Project
            };
            if let ("activation", Some(activation)) = (key.as_str(), file.activation) {
                // Dry run first: a broken instruction file must fail before
                // the setting is saved, not after.
                install::sync_activation(scope, project, activation, false)?;
            }
            file.save(&path)?;
            println!("Set {key} = {value} in {}", path.display());
            if key == "activation" {
                let activation = file.activation.expect("just set");
                for line in install::sync_activation(scope, project, activation, true)? {
                    println!("{line}");
                }
                if activation == Activation::Auto {
                    println!(
                        "note: auto-activation is an instruction to the agent, not an enforced hook; \
                         a platform may still skip it."
                    );
                }
            }
        }
        Some(ConfigCmd::AddCheck {
            name,
            cwd,
            timeout,
            global,
            command,
        }) => {
            let path = path_for(global)?;
            let _lock = lock_config(&path)?;
            let mut file = ConfigFile::load(&path)?;
            let spec = CommandSpec {
                name: name.clone(),
                program: command[0].clone(),
                args: command[1..].to_vec(),
                cwd,
                timeout_secs: timeout,
            };
            seed_project_checks(&mut file, global)?;
            let commands = file.verification_commands.get_or_insert_with(Vec::new);
            match commands.iter_mut().find(|c| c.name == name) {
                Some(existing) => *existing = spec.clone(),
                None => commands.push(spec.clone()),
            }
            file.save(&path)?;
            println!("Registered check `{name}`: {}", spec.display());
        }
        Some(ConfigCmd::RmCheck { name, global }) => {
            let path = path_for(global)?;
            let _lock = lock_config(&path)?;
            let mut file = ConfigFile::load(&path)?;
            seed_project_checks(&mut file, global)?;
            let commands = file.verification_commands.get_or_insert_with(Vec::new);
            let before = commands.len();
            commands.retain(|c| c.name != name);
            if commands.len() == before {
                bail!(
                    "no verification command named `{name}` in {}",
                    path.display()
                );
            }
            file.save(&path)?;
            println!("Removed check `{name}`");
        }
    }
    Ok(Outcome::Done)
}

fn status(project: &Project, json: bool) -> Result<Outcome> {
    let cfg = Config::load(Some(project))?;
    let active = if project.is_initialized() {
        state::active_state(project)?
    } else {
        None
    };
    if json {
        let evidence = match &active {
            Some(s) => Some(verify::evidence(project, s, &cfg)?),
            None => None,
        };
        let value = serde_json::json!({
            "initialized": project.is_initialized(),
            "enabled": cfg.enabled,
            "activation": cfg.activation,
            "default_mode": cfg.default_mode,
            "task": active,
            "evidence": evidence,
        });
        println!("{}", serde_json::to_string_pretty(&value)?);
        return Ok(Outcome::Done);
    }
    println!(
        "enabled: {} | activation: {} | default mode: {}",
        cfg.enabled,
        cfg.activation.as_str(),
        cfg.default_mode.as_str()
    );
    if !project.is_initialized() {
        println!(
            "DevLoop is not initialized in {} (run `devloop init`).",
            project.root.display()
        );
        return Ok(Outcome::Done);
    }
    match active {
        Some(state) => {
            println!();
            report(project, &cfg, &state)?;
        }
        None => {
            let last = state::all_states(project)?.pop();
            match last {
                Some(s) => println!(
                    "No active task. Last task: {} ({}) — {}",
                    s.task_id,
                    s.status.as_str(),
                    s.task
                ),
                None => println!("No active task."),
            }
        }
    }
    Ok(Outcome::Done)
}

/// Full picture of a task for status and resume: progress, what changed in
/// git, whether the evidence still holds, and the next step.
fn report(project: &Project, cfg: &Config, state: &state::State) -> Result<()> {
    workflow::print_board(state);
    println!("\nTask: {}", state.task);
    println!(
        "Platform: {} | retries: {}/{} | improve loops: {}",
        state.platform.as_str(),
        state.retry_count,
        cfg.max_retries,
        state.improve_loops
    );
    if let Some(reason) = &state.status_reason {
        println!("Reason: {reason}");
    }
    if let Some(last) = state.backtracks.last() {
        println!(
            "Last backtrack: {} -> {} ({})",
            last.from.as_str(),
            last.to.as_str(),
            last.reason
        );
    }
    if project.is_git() {
        let head = state::git(&project.root, &["rev-parse", "HEAD"]);
        if head != state.baseline.git_head {
            println!("Git: HEAD moved since the task started");
        }
        let changes = state::git(&project.root, &["status", "--short"]).unwrap_or_default();
        let lines: Vec<&str> = changes.lines().collect();
        println!("Git: {} uncommitted path(s)", lines.len());
        for line in lines.iter().take(15) {
            println!("  {line}");
        }
        if lines.len() > 15 {
            println!("  ... {} more", lines.len() - 15);
        }
    }
    let evidence = verify::evidence(project, state, cfg)?;
    if evidence.ok {
        let what = if evidence.manual_only {
            "manual attestation only (not executed)".to_string()
        } else {
            evidence.passing.join(", ")
        };
        println!("Verification: current — {what}");
    } else {
        println!("Verification: not satisfied for the current code");
        for problem in &evidence.problems {
            println!("  - {problem}");
        }
    }
    if state.status == Status::InProgress {
        let all_done = Phase::ALL.iter().all(|p| state.is_done(*p));
        if all_done {
            println!("\nNext: `devloop complete`");
        } else {
            println!(
                "\nNext: do the {} phase (skill `devloop-{}`), then `devloop phase done {}`",
                state.phase.as_str().to_uppercase(),
                state.phase.as_str(),
                state.phase.as_str()
            );
        }
    } else {
        println!("\nNext: `devloop resume` to continue, or `devloop cancel`");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_consistent() {
        Cli::command().debug_assert();
    }
}
