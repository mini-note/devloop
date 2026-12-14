//! Phase transitions and lightweight quality gates.
//!
//! Gates check what can be checked mechanically (files exist, commands ran,
//! evidence matches the worktree). Semantic judgments — is the plan sound, is
//! the review thorough — stay with the AI and are recorded as notes/verdicts.

use crate::config::{Activation, Config};
use crate::state::{
    acquire_lock, active_state, all_states, git, hash_file, next_task_id, now, save_state,
    write_atomic, Backtrack, Baseline, Lock, Mode, Phase, Platform, Project, Review, ReviewKind,
    State, Status, SCHEMA_VERSION,
};
use crate::verify;
use anyhow::{bail, Result};
use clap::ValueEnum;
use std::fs;

const MAX_IMPROVE_LOOPS: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ImproveOutcome {
    /// A small, safe improvement was applied in this task.
    Applied,
    /// A larger improvement was recorded in `.devloop/improvements.md`.
    Backlog,
    /// Nothing worth improving was found.
    None,
}

#[derive(Debug, Default)]
pub struct DoneArgs {
    pub note: Option<String>,
    pub critical: Option<u32>,
    pub high: Option<u32>,
    pub reviewer: Option<ReviewKind>,
    pub outcome: Option<ImproveOutcome>,
}

/// A command either succeeded or was refused by a rule (exit code 2).
pub enum Outcome {
    Done,
    Refused,
}

fn refuse(title: &str, problems: &[String]) -> Outcome {
    eprintln!("REFUSED: {title}");
    for problem in problems {
        eprintln!("  - {problem}");
    }
    Outcome::Refused
}

pub fn require_active(project: &Project) -> Result<State> {
    project.require_initialized()?;
    match active_state(project)? {
        Some(state) => Ok(state),
        None => bail!("no active task (start one with `devloop start \"<task>\"`)"),
    }
}

/// Takes the worktree lock, then reads the active task, so the state cannot
/// change between the read and the write that follows.
fn locked_active(project: &Project) -> Result<(Lock, State)> {
    project.require_initialized()?;
    let lock = acquire_lock(project)?;
    Ok((lock, require_active(project)?))
}

/// Minimal cross-session conflict check: a platform other than the recorded
/// owner must take the task over explicitly with `devloop resume`.
fn check_owner(state: &State, platform: Option<Platform>) -> Result<()> {
    if let Some(p) = platform {
        if p != Platform::Unknown && state.platform != Platform::Unknown && p != state.platform {
            bail!(
                "task {} is owned by platform `{}`; run `devloop resume --platform {}` to take it over",
                state.task_id,
                state.platform.as_str(),
                p.as_str()
            );
        }
    }
    Ok(())
}

fn require_in_progress(state: &State) -> Result<()> {
    if state.status != Status::InProgress {
        bail!(
            "task {} is {}; run `devloop resume` first",
            state.task_id,
            state.status.as_str()
        );
    }
    Ok(())
}

const PLAN_TEMPLATE: &str = "\n## Goal\n\n## Scope\n\n## Approach\n\n## Test Strategy\n\n## Acceptance Criteria\n\n## Risks\n";

pub fn start(
    project: &Project,
    cfg: &Config,
    task: &str,
    mode: Option<Mode>,
    platform: Option<Platform>,
) -> Result<State> {
    project.require_initialized()?;
    if !cfg.enabled || cfg.activation == Activation::Off {
        bail!("DevLoop is disabled for this project (see `devloop config`)");
    }
    // Single line: the task is echoed into plan.md and must not be able to
    // add headings there.
    let task = task.split_whitespace().collect::<Vec<_>>().join(" ");
    if task.is_empty() {
        bail!("describe the task: devloop start \"<task>\"");
    }
    let _lock = acquire_lock(project)?;
    if let Some(active) = active_state(project)? {
        bail!(
            "task {} is already active in this worktree (phase {}, {}, platform {}). \
             Continue it with `devloop resume`, or end it with `devloop cancel`",
            active.task_id,
            active.phase.as_str(),
            active.status.as_str(),
            active.platform.as_str()
        );
    }
    let mode = mode.unwrap_or(cfg.default_mode);
    let mut state = State {
        schema_version: SCHEMA_VERSION,
        task_id: next_task_id(project)?,
        task,
        mode,
        phase: Phase::Plan,
        status: Status::InProgress,
        completed_phases: Vec::new(),
        retry_count: 0,
        platform: platform.unwrap_or(Platform::Unknown),
        improve_loops: 0,
        required_checks: cfg
            .verification_commands
            .iter()
            .map(|c| c.name.clone())
            .collect(),
        evidence_epoch: 0,
        review: None,
        notes: Default::default(),
        backtracks: Vec::new(),
        status_reason: None,
        baseline: Baseline {
            git_head: git(&project.root, &["rev-parse", "HEAD"]),
            memory_hash: hash_file(&project.memory_path())?,
            improvements_hash: hash_file(&project.improvements_path())?,
        },
        created_at: now(),
        updated_at: now(),
    };
    fs::create_dir_all(project.run_dir(&state.task_id))?;
    if mode != Mode::Fast {
        let plan = format!(
            "# Plan: {}\n\nTask: {}\n{PLAN_TEMPLATE}",
            state.task_id, state.task
        );
        write_atomic(
            &project.run_dir(&state.task_id).join("plan.md"),
            plan.as_bytes(),
        )?;
    }
    save_state(project, &mut state)?;
    Ok(state)
}

/// True when `text` has a `## <title>` section with any non-blank content.
fn section_has_content(text: &str, title: &str) -> bool {
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("## ") {
            inside = heading.trim().eq_ignore_ascii_case(title);
        } else if trimmed.starts_with("# ") {
            inside = false;
        } else if inside && !trimmed.is_empty() {
            return true;
        }
    }
    false
}

fn non_empty_file(path: &std::path::Path) -> bool {
    fs::read_to_string(path).is_ok_and(|t| !t.trim().is_empty())
}

/// Problems that stop the current phase from being marked done.
fn gate(project: &Project, cfg: &Config, state: &State, args: &DoneArgs) -> Result<Vec<String>> {
    let run = project.run_dir(&state.task_id);
    let plan = fs::read_to_string(run.join("plan.md")).unwrap_or_default();
    let has_note = args.note.as_deref().is_some_and(|n| !n.trim().is_empty());
    let fast_note = state.mode == Mode::Fast && has_note;
    let mut problems = Vec::new();

    match state.phase {
        Phase::Plan => {
            let planned = section_has_content(&plan, "Approach")
                && section_has_content(&plan, "Acceptance Criteria");
            if !planned && !fast_note {
                problems.push(format!(
                    "{} needs non-empty `## Approach` and `## Acceptance Criteria` sections \
                     (fast mode may pass --note \"<approach; acceptance criteria>\" instead)",
                    run.join("plan.md").display()
                ));
            }
        }
        Phase::Test => {
            if !section_has_content(&plan, "Test Strategy") && !fast_note {
                problems.push(
                    "plan.md needs a non-empty `## Test Strategy` section: tests, or the substitute \
                     check when tests do not apply (fast mode may pass --note instead)"
                        .into(),
                );
            }
        }
        Phase::Implement => {
            let evidence = verify::evidence(project, state, cfg)?;
            if evidence.passing.is_empty() && !has_note {
                problems.push(
                    "no test result is recorded for the current code: run the related tests through \
                     `devloop verify`, or pass --note explaining why none can be run yet"
                        .into(),
                );
            }
        }
        Phase::Review => {
            match (args.critical, args.high) {
                (Some(critical), Some(high)) if critical > 0 || high > 0 => problems.push(format!(
                    "{critical} critical and {high} high issue(s) are unresolved: \
                     run `devloop phase back implement --reason \"<findings>\"` and fix them"
                )),
                (Some(_), Some(_)) => {}
                _ => problems
                    .push("report unresolved issue counts with --critical <n> --high <n>".into()),
            }
            match args.reviewer {
                None => problems.push("state who reviewed with --reviewer independent|self".into()),
                Some(ReviewKind::SelfReview) if state.mode == Mode::Strict => problems.push(
                    "strict mode requires an independent review (--reviewer independent); \
                     if no independent reviewer is available, block the task instead"
                        .into(),
                ),
                Some(_) => {}
            }
            if state.mode != Mode::Fast && !non_empty_file(&run.join("review.md")) {
                problems.push(format!(
                    "{} is missing or empty",
                    run.join("review.md").display()
                ));
            } else if state.mode == Mode::Fast
                && !has_note
                && !non_empty_file(&run.join("review.md"))
            {
                problems.push("fast mode needs a one-line review result in --note".into());
            }
        }
        Phase::Verify => {
            let evidence = verify::evidence(project, state, cfg)?;
            problems.extend(unreviewed_change(state, &evidence.fingerprint));
            problems.extend(evidence.problems);
        }
        Phase::Remember => {
            let changed = hash_file(&project.memory_path())? != state.baseline.memory_hash;
            if cfg.memory_enabled && !changed && !has_note {
                problems.push(
                    "record reusable knowledge in .devloop/memory.md, or pass --note explaining \
                     why nothing is worth saving"
                        .into(),
                );
            }
        }
        Phase::Improve => match args.outcome {
            None => problems.push("report the result with --outcome applied|backlog|none".into()),
            Some(ImproveOutcome::Backlog) => {
                if hash_file(&project.improvements_path())? == state.baseline.improvements_hash {
                    problems.push(
                        "--outcome backlog needs a new entry in .devloop/improvements.md".into(),
                    );
                }
            }
            Some(ImproveOutcome::Applied) if !has_note => {
                problems.push("--outcome applied needs --note describing what was applied".into());
            }
            Some(_) => {}
        },
    }
    Ok(problems)
}

/// Code that changed after the review passed has not been reviewed.
fn unreviewed_change(state: &State, current: &str) -> Option<String> {
    // An empty fingerprint is a review recorded before this check existed.
    let review = state
        .review
        .as_ref()
        .filter(|r| !r.fingerprint.is_empty())?;
    (review.fingerprint != current).then(|| {
        "files changed after the review passed, so the current code is unreviewed".to_string()
    })
}

pub fn done(
    project: &Project,
    cfg: &Config,
    phase: Phase,
    args: DoneArgs,
    platform: Option<Platform>,
) -> Result<Outcome> {
    let (_lock, mut state) = locked_active(project)?;
    check_owner(&state, platform)?;
    require_in_progress(&state)?;
    if phase != state.phase {
        return Ok(refuse(
            &format!(
                "cannot complete `{}`: the current phase is `{}`",
                phase.as_str(),
                state.phase.as_str()
            ),
            &[
                "phases run in order: plan, test, implement, review, verify, remember, improve"
                    .into(),
            ],
        ));
    }
    if state.is_done(phase) {
        bail!(
            "phase `{}` is already complete; run `devloop complete`",
            phase.as_str()
        );
    }
    let problems = gate(project, cfg, &state, &args)?;
    if !problems.is_empty() {
        return Ok(refuse(
            &format!(
                "the {} gate is not satisfied",
                phase.as_str().to_uppercase()
            ),
            &problems,
        ));
    }

    let mut note = args
        .note
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty());
    if phase == Phase::Review {
        state.review = Some(Review {
            kind: args.reviewer.expect("gate checked reviewer"),
            critical: 0,
            high: 0,
            fingerprint: verify::fingerprint(&project.root)?,
        });
    }
    if let (Phase::Improve, Some(outcome)) = (phase, args.outcome) {
        let label = outcome.to_possible_value().expect("no skipped variants");
        note = Some(match note {
            Some(n) => format!("{}: {n}", label.get_name()),
            None => label.get_name().to_string(),
        });
    }
    if let Some(note) = note {
        state.notes.insert(phase.as_str().to_string(), note);
    }
    state.completed_phases.push(phase);
    if let Some(next) = phase.next() {
        state.phase = next;
    }
    save_state(project, &mut state)?;
    print_board(&state);
    if phase == Phase::Improve {
        println!("All phases passed. Finish with `devloop complete`.");
    }
    Ok(Outcome::Done)
}

pub fn back(
    project: &Project,
    cfg: &Config,
    target: Phase,
    reason: &str,
    platform: Option<Platform>,
) -> Result<Outcome> {
    let (_lock, mut state) = locked_active(project)?;
    check_owner(&state, platform)?;
    require_in_progress(&state)?;
    if reason.trim().is_empty() {
        bail!(
            "give a reason: devloop phase back {} --reason \"<why>\"",
            target.as_str()
        );
    }
    if target >= state.phase {
        return Ok(refuse(
            &format!(
                "cannot go back to `{}` from `{}`",
                target.as_str(),
                state.phase.as_str()
            ),
            &["`phase back` only returns to an earlier phase; phases cannot be skipped".into()],
        ));
    }
    // A backtrack out of IMPROVE is the single allowed improvement loop;
    // every other backtrack consumes the task-wide retry budget.
    if state.phase == Phase::Improve {
        if state.improve_loops >= MAX_IMPROVE_LOOPS {
            return Ok(refuse(
                "the improvement loop already ran once for this task",
                &["record further improvements in .devloop/improvements.md instead of changing code; \
                   if the code did change, the task cannot complete without the user's decision"
                    .into()],
            ));
        }
        state.improve_loops += 1;
    } else {
        if state.retry_count >= cfg.max_retries {
            let reason = format!(
                "retry limit reached ({}/{}); stop and report to the user",
                state.retry_count, cfg.max_retries
            );
            return block(project, &mut state, reason);
        }
        state.retry_count += 1;
    }

    state.backtracks.push(Backtrack {
        from: state.phase,
        to: target,
        reason: reason.trim().to_string(),
        at: now(),
    });
    // Everything from the target phase onward must be redone and re-proven.
    // The old review is archived so it cannot satisfy the next REVIEW gate.
    let run = project.run_dir(&state.task_id);
    if target <= Phase::Review && run.join("review.md").exists() {
        let archived = run.join(format!("review.{}.md", state.evidence_epoch));
        fs::rename(run.join("review.md"), archived)?;
    }
    state.completed_phases.retain(|p| *p < target);
    state.notes.retain(|name, _| {
        Phase::ALL
            .iter()
            .find(|p| p.as_str() == name)
            .is_some_and(|p| *p < target)
    });
    // Going back only as far as VERIFY keeps the review and its fingerprint,
    // so a change made since then still counts as unreviewed.
    if target <= Phase::Review {
        state.review = None;
    }
    state.evidence_epoch += 1;
    state.phase = target;
    save_state(project, &mut state)?;
    println!(
        "Returned to {} (retries {}/{}). Earlier verification evidence no longer counts.",
        target.as_str().to_uppercase(),
        state.retry_count,
        cfg.max_retries
    );
    print_board(&state);
    Ok(Outcome::Done)
}

fn block(project: &Project, state: &mut State, reason: String) -> Result<Outcome> {
    state.status = Status::Blocked;
    state.status_reason = Some(reason.clone());
    save_state(project, state)?;
    Ok(refuse(
        &format!("task {} is now BLOCKED", state.task_id),
        &[reason],
    ))
}

/// Marks the task paused or blocked; `devloop resume` returns it to in-progress.
pub fn hold(
    project: &Project,
    status: Status,
    reason: Option<String>,
    platform: Option<Platform>,
) -> Result<State> {
    let (_lock, mut state) = locked_active(project)?;
    check_owner(&state, platform)?;
    state.status = status;
    // Without a new reason the previous one (e.g. why it was blocked) stays.
    if let Some(reason) = reason
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
    {
        state.status_reason = Some(reason);
    }
    save_state(project, &mut state)?;
    Ok(state)
}

/// Re-activates the active task (optionally taking it over from another
/// platform) and returns it for reporting.
pub fn resume(project: &Project, platform: Option<Platform>) -> Result<(State, Option<Platform>)> {
    let (_lock, mut state) = locked_active(project)?;
    let mut previous = None;
    if let Some(p) = platform.filter(|p| *p != Platform::Unknown && *p != state.platform) {
        previous = Some(state.platform);
        state.platform = p;
    }
    if state.status != Status::InProgress {
        state.status = Status::InProgress;
        state.status_reason = None;
    }
    save_state(project, &mut state)?;
    Ok((state, previous))
}

pub fn complete(project: &Project, cfg: &Config, platform: Option<Platform>) -> Result<Outcome> {
    let (_lock, mut state) = locked_active(project)?;
    check_owner(&state, platform)?;
    require_in_progress(&state)?;
    let remaining: Vec<&str> = Phase::ALL
        .iter()
        .filter(|p| !state.is_done(**p))
        .map(|p| p.as_str())
        .collect();
    if !remaining.is_empty() {
        return Ok(refuse(
            "the workflow is not finished",
            &[format!("phases not completed: {}", remaining.join(", "))],
        ));
    }
    // Re-check at the very end: files may have changed after REVIEW or VERIFY.
    let evidence = verify::evidence(project, &state, cfg)?;
    let mut problems: Vec<String> = unreviewed_change(&state, &evidence.fingerprint)
        .into_iter()
        .collect();
    problems.extend(evidence.problems.iter().cloned());
    if !problems.is_empty() {
        problems.push(if state.improve_loops >= MAX_IMPROVE_LOOPS {
            "the improvement loop is used up: undo the late change so the reviewed and verified \
             code is what remains, or stop and ask the user how to proceed"
                .into()
        } else {
            "re-review and re-verify the final code: \
             `devloop phase back review --reason \"<what changed>\"`"
                .into()
        });
        return Ok(refuse(
            "the reviewed and verified code is not the current code",
            &problems,
        ));
    }
    state.status = Status::Completed;
    state.status_reason = evidence
        .manual_only
        .then(|| "verified by manual attestation only (no command was executed)".to_string());
    save_state(project, &mut state)?;
    print_board(&state);
    Ok(Outcome::Done)
}

pub fn cancel(project: &Project, task_id: Option<&str>, reason: Option<String>) -> Result<State> {
    project.require_initialized()?;
    let _lock = acquire_lock(project)?;
    let mut state = match task_id {
        Some(id) => all_states(project)?
            .into_iter()
            .find(|s| s.task_id == id && s.status.is_active())
            .ok_or_else(|| anyhow::anyhow!("no active task with id `{id}`"))?,
        None => {
            active_state(project)?.ok_or_else(|| anyhow::anyhow!("no active task to cancel"))?
        }
    };
    state.status = Status::Cancelled;
    state.status_reason = reason
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty());
    save_state(project, &mut state)?;
    Ok(state)
}

pub fn board(state: &State) -> String {
    let mut out = format!(
        "DevLoop | {} | {} | {}\n\n",
        state.mode.as_str().to_uppercase(),
        state.task_id,
        state.status.as_str().to_uppercase()
    );
    for phase in Phase::ALL {
        let mark = if state.is_done(phase) {
            "PASS"
        } else if phase == state.phase && state.status == Status::InProgress {
            "RUN "
        } else if phase == state.phase && state.status.is_active() {
            "HOLD"
        } else {
            "WAIT"
        };
        out.push_str(&format!("[{mark}] {}\n", phase.as_str().to_uppercase()));
    }
    out
}

pub fn print_board(state: &State) {
    print!("{}", board(state));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_detection_requires_real_content() {
        let plan =
            "# Plan\n\n## Approach\n\n## Test Strategy\n- unit tests\n\n## Acceptance Criteria\n\n";
        assert!(!section_has_content(plan, "Approach"));
        assert!(section_has_content(plan, "Test Strategy"));
        assert!(section_has_content(plan, "test strategy"));
        assert!(!section_has_content(plan, "Acceptance Criteria"));
        assert!(!section_has_content(plan, "Risks"));
    }

    #[test]
    fn plan_template_starts_with_empty_gate_sections() {
        assert!(!section_has_content(PLAN_TEMPLATE, "Approach"));
        assert!(!section_has_content(PLAN_TEMPLATE, "Acceptance Criteria"));
        assert!(!section_has_content(PLAN_TEMPLATE, "Test Strategy"));
    }
}
