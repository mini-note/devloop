//! End-to-end tests that drive the real `devloop` binary inside throwaway
//! project and HOME directories. Nothing here touches the user's real home.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

const PLAN: &str = "# Plan\n\n## Goal\nAdd a greeting.\n\n## Approach\nEdit greet.txt.\n\n\
## Test Strategy\nRun the unit check.\n\n## Acceptance Criteria\n- unit check passes\n";

struct Env {
    home: TempDir,
    project: TempDir,
}

impl Env {
    /// A git project with DevLoop initialized and an empty fake HOME.
    fn new() -> Env {
        let env = Env::bare();
        env.ok(&["init"]);
        env
    }

    fn bare() -> Env {
        let env = Env::plain();
        git_init(env.project.path());
        env
    }

    /// A project directory that is not a git repository.
    fn plain() -> Env {
        Env {
            home: TempDir::new().unwrap(),
            project: TempDir::new().unwrap(),
        }
    }

    fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_devloop"));
        cmd.args(args)
            .current_dir(dir)
            .env("HOME", self.home.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("DEVLOOP_PLATFORM");
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(self.project.path(), args).output().unwrap()
    }

    fn expect(&self, args: &[&str], code: i32) -> String {
        let out = self.run(args);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            out.status.code(),
            Some(code),
            "devloop {args:?} printed:\n{text}"
        );
        text
    }

    /// Succeeds (exit 0).
    fn ok(&self, args: &[&str]) -> String {
        self.expect(args, 0)
    }

    /// Refused by a gate or rule (exit 2).
    fn refused(&self, args: &[&str]) -> String {
        self.expect(args, 2)
    }

    /// Fails with an error (exit 1).
    fn fails(&self, args: &[&str]) -> String {
        self.expect(args, 1)
    }

    fn status(&self) -> Value {
        serde_json::from_str(&self.ok(&["status", "--json"])).unwrap()
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.project.path().join(rel)
    }

    fn write(&self, rel: &str, contents: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn home(&self, rel: &str) -> PathBuf {
        self.home.path().join(rel)
    }

    fn start(&self, mode: &str) {
        self.ok(&[
            "start",
            "add greeting",
            "--mode",
            mode,
            "--platform",
            "claude",
        ]);
    }

    fn plan_and_test(&self) {
        self.write(".devloop/runs/DEV-001/plan.md", PLAN);
        self.ok(&["phase", "done", "plan"]);
        self.ok(&["phase", "done", "test"]);
    }

    fn implement(&self) {
        self.ok(&["verify", "--name", "unit", "--", "true"]);
        self.ok(&["phase", "done", "implement"]);
    }

    fn review(&self) {
        self.write(".devloop/runs/DEV-001/review.md", "Verdict: PASS\n");
        self.ok(&[
            "phase",
            "done",
            "review",
            "--critical",
            "0",
            "--high",
            "0",
            "--reviewer",
            "independent",
        ]);
    }

    fn remember_and_improve(&self) {
        self.ok(&["phase", "done", "remember", "--note", "nothing new"]);
        self.ok(&["phase", "done", "improve", "--outcome", "none"]);
    }

    /// Standard-mode task advanced until VERIFY has passed.
    fn verified(&self) {
        self.start("standard");
        self.plan_and_test();
        self.implement();
        self.review();
        self.ok(&["phase", "done", "verify"]);
    }
}

fn git_init(dir: &Path) {
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap();
    assert!(status.success());
}

fn phases(status: &Value) -> Vec<&str> {
    status["task"]["completed_phases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect()
}

// 1. Normal seven-phase transition ------------------------------------------

#[test]
fn full_workflow_passes_all_seven_phases_in_order() {
    let env = Env::new();
    env.start("standard");
    let status = env.status();
    assert_eq!(status["task"]["task_id"], "DEV-001");
    assert_eq!(status["task"]["phase"], "plan");
    assert_eq!(status["task"]["status"], "in_progress");
    assert_eq!(status["task"]["schema_version"], 1);

    env.plan_and_test();
    env.implement();
    env.review();
    env.ok(&["phase", "done", "verify"]);
    env.remember_and_improve();
    let board = env.ok(&["complete"]);
    assert!(
        board.contains("DevLoop | STANDARD | DEV-001 | COMPLETED"),
        "{board}"
    );
    assert_eq!(board.matches("[PASS]").count(), 7, "{board}");

    let state: Value = serde_json::from_str(
        &fs::read_to_string(env.path(".devloop/runs/DEV-001/state.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(state["status"], "completed");
    assert_eq!(state["platform"], "claude");
    assert_eq!(state["completed_phases"].as_array().unwrap().len(), 7);
    // The worktree is free again.
    env.ok(&["start", "next task"]);
    assert_eq!(env.status()["task"]["task_id"], "DEV-002");
}

#[test]
fn fast_mode_accepts_notes_instead_of_documents() {
    let env = Env::new();
    env.start("fast");
    assert!(!env.path(".devloop/runs/DEV-001/plan.md").exists());
    env.refused(&["phase", "done", "plan"]);
    env.ok(&[
        "phase",
        "done",
        "plan",
        "--note",
        "fix typo; README renders",
    ]);
    env.ok(&["phase", "done", "test", "--note", "run the unit check"]);
    env.implement();
    env.ok(&[
        "phase",
        "done",
        "review",
        "--critical",
        "0",
        "--high",
        "0",
        "--reviewer",
        "self",
        "--note",
        "ok",
    ]);
    env.ok(&["phase", "done", "verify"]);
    env.remember_and_improve();
    env.ok(&["complete"]);
}

// 2. Disallowed transitions ---------------------------------------------------

#[test]
fn skipping_or_reordering_phases_is_refused() {
    let env = Env::new();
    env.start("standard");
    let out = env.refused(&["phase", "done", "implement"]);
    assert!(out.contains("current phase is `plan`"), "{out}");
    env.refused(&["phase", "back", "verify", "--reason", "skip ahead"]);
    env.refused(&["phase", "back", "plan", "--reason", "same phase"]);
    // An empty plan does not satisfy the PLAN gate.
    let out = env.refused(&["phase", "done", "plan"]);
    assert!(out.contains("Acceptance Criteria"), "{out}");
    env.refused(&["complete"]);

    let status = env.status();
    assert_eq!(status["task"]["phase"], "plan");
    assert!(phases(&status).is_empty());
}

// 3. A failing test blocks completion ----------------------------------------

#[test]
fn failing_required_check_blocks_verify_and_completion() {
    let env = Env::new();
    env.ok(&["config", "add-check", "test", "--", "false"]);
    env.start("standard");
    env.plan_and_test();
    env.ok(&[
        "phase",
        "done",
        "implement",
        "--note",
        "check is expected to fail in this scenario",
    ]);
    env.review();

    let out = env.refused(&["verify"]);
    assert!(out.contains("[FAIL] test"), "{out}");
    let out = env.refused(&["phase", "done", "verify"]);
    assert!(out.contains("required check `test` failed"), "{out}");
    env.refused(&["complete"]);
    assert_eq!(env.status()["task"]["status"], "in_progress");
    assert_eq!(env.status()["evidence"]["ok"], false);
}

#[test]
fn verify_gate_needs_executed_evidence() {
    let env = Env::new();
    env.start("standard");
    env.plan_and_test();
    let out = env.refused(&["phase", "done", "implement"]);
    assert!(out.contains("no test result is recorded"), "{out}");
    env.ok(&[
        "phase",
        "done",
        "implement",
        "--note",
        "no runnable test yet",
    ]);
    env.review();
    let out = env.refused(&["phase", "done", "verify"]);
    assert!(out.contains("no executed verification passed"), "{out}");
    // A baseline run is for comparison only and is not evidence.
    env.ok(&["verify", "--baseline", "--", "true"]);
    env.refused(&["phase", "done", "verify"]);
    // Without any registered check, `devloop verify` has nothing to run.
    let out = env.fails(&["verify"]);
    assert!(
        out.contains("no verification commands are configured"),
        "{out}"
    );
}

#[test]
fn manual_attestation_is_labelled_and_rejected_in_strict_mode() {
    let env = Env::new();
    env.start("standard");
    env.plan_and_test();
    env.ok(&["phase", "done", "implement", "--note", "documentation only"]);
    env.review();
    let out = env.ok(&["verify", "--manual", "rendered the README and read it"]);
    assert!(out.contains("not executed"), "{out}");
    env.ok(&["phase", "done", "verify"]);
    env.remember_and_improve();
    env.ok(&["complete"]);
    let state = fs::read_to_string(env.path(".devloop/runs/DEV-001/state.json")).unwrap();
    assert!(state.contains("manual attestation only"), "{state}");

    let strict = Env::new();
    strict.start("strict");
    strict.plan_and_test();
    strict.ok(&["phase", "done", "implement", "--note", "documentation only"]);
    strict.review();
    strict.ok(&["verify", "--manual", "looked at it"]);
    let out = strict.refused(&["phase", "done", "verify"]);
    assert!(
        out.contains("strict mode requires executed verification"),
        "{out}"
    );
}

#[test]
fn verification_records_command_result_and_timeout() {
    let env = Env::new();
    env.start("standard");
    env.ok(&[
        "verify",
        "--name",
        "ok",
        "--",
        "sh",
        "-c",
        "echo hello; exit 0",
    ]);
    let out = env.refused(&[
        "verify",
        "--name",
        "bad",
        "--",
        "sh",
        "-c",
        "echo boom; exit 3",
    ]);
    assert!(out.contains("exit 3") && out.contains("boom"), "{out}");
    let out = env.refused(&[
        "verify",
        "--name",
        "slow",
        "--timeout",
        "1",
        "--",
        "sleep",
        "30",
    ]);
    assert!(out.contains("timed out after 1s"), "{out}");
    let out = env.refused(&[
        "verify",
        "--name",
        "missing",
        "--",
        "devloop-no-such-program",
    ]);
    assert!(out.contains("could not start"), "{out}");

    let file: Value = serde_json::from_str(
        &fs::read_to_string(env.path(".devloop/runs/DEV-001/verification.json")).unwrap(),
    )
    .unwrap();
    let records = file["records"].as_array().unwrap();
    assert_eq!(records.len(), 4);
    assert_eq!(records[0]["program"], "sh");
    assert_eq!(records[0]["args"][0], "-c");
    assert_eq!(records[0]["exit_code"], 0);
    assert_eq!(records[0]["success"], true);
    assert_eq!(records[0]["fingerprint"].as_str().unwrap().len(), 64);
    assert_eq!(records[1]["exit_code"], 3);
    assert_eq!(records[1]["success"], false);
    assert_eq!(records[2]["success"], false);
    assert_eq!(records[3]["executed"], false);
    assert_eq!(records[3]["success"], false);
    let log = fs::read_to_string(env.path(".devloop/runs/DEV-001/logs/002-bad.log")).unwrap();
    assert_eq!(log.trim(), "boom");
}

// 4. Review failure returns to IMPLEMENT -------------------------------------

#[test]
fn review_blockers_send_the_task_back_to_implement() {
    let env = Env::new();
    env.start("standard");
    env.plan_and_test();
    env.implement();
    env.write(
        ".devloop/runs/DEV-001/review.md",
        "Verdict: CHANGES REQUIRED\n",
    );
    let out = env.refused(&[
        "phase",
        "done",
        "review",
        "--critical",
        "1",
        "--high",
        "0",
        "--reviewer",
        "independent",
    ]);
    assert!(out.contains("phase back implement"), "{out}");

    env.ok(&[
        "phase",
        "back",
        "implement",
        "--reason",
        "null check missing",
    ]);
    let status = env.status();
    assert_eq!(status["task"]["phase"], "implement");
    assert_eq!(status["task"]["retry_count"], 1);
    assert_eq!(phases(&status), ["plan", "test"]);
    assert_eq!(
        status["task"]["backtracks"][0]["reason"],
        "null check missing"
    );
    // The old review cannot satisfy the next REVIEW gate.
    assert!(!env.path(".devloop/runs/DEV-001/review.md").exists());
    assert!(env.path(".devloop/runs/DEV-001/review.0.md").is_file());
    // Evidence from before the backtrack no longer counts, even with unchanged files.
    env.refused(&["phase", "done", "implement"]);
    env.ok(&["verify", "--name", "unit", "--", "true"]);
    env.ok(&["phase", "done", "implement"]);
}

#[test]
fn retry_limit_blocks_the_task() {
    let env = Env::new();
    env.start("standard");
    env.plan_and_test();
    for _ in 0..3 {
        env.ok(&["phase", "back", "plan", "--reason", "rethink"]);
        env.plan_and_test();
    }
    let out = env.refused(&["phase", "back", "plan", "--reason", "again"]);
    assert!(out.contains("retry limit reached (3/3)"), "{out}");
    assert_eq!(env.status()["task"]["status"], "blocked");
    env.fails(&["phase", "done", "implement", "--note", "x"]);
}

#[test]
fn strict_mode_requires_an_independent_review() {
    let env = Env::new();
    env.start("strict");
    env.plan_and_test();
    env.implement();
    env.write(".devloop/runs/DEV-001/review.md", "Verdict: PASS\n");
    let out = env.refused(&[
        "phase",
        "done",
        "review",
        "--critical",
        "0",
        "--high",
        "0",
        "--reviewer",
        "self",
    ]);
    assert!(out.contains("independent review"), "{out}");
    env.ok(&[
        "phase",
        "done",
        "review",
        "--critical",
        "0",
        "--high",
        "0",
        "--reviewer",
        "independent",
    ]);
}

// 5. Code change after verification invalidates the evidence ------------------

#[test]
fn editing_code_after_verify_invalidates_evidence() {
    let env = Env::new();
    env.write("greet.txt", "hello\n");
    env.verified();
    // DevLoop's own knowledge files do not count as a code change.
    env.write(
        ".devloop/memory.md",
        "# Project Memory\n\n## Testing\n- unit check is `true` (confirmed)\n",
    );
    env.ok(&["phase", "done", "remember"]);
    assert_eq!(env.status()["evidence"]["ok"], true);

    // An uncommitted edit: HEAD does not move, the fingerprint does.
    env.write("greet.txt", "hello, world\n");
    env.ok(&[
        "phase",
        "done",
        "improve",
        "--outcome",
        "applied",
        "--note",
        "reworded greeting",
    ]);
    let out = env.refused(&["complete"]);
    assert!(
        out.contains("the reviewed and verified code is not the current code"),
        "{out}"
    );
    assert_eq!(env.status()["evidence"]["ok"], false);

    // The single improvement loop: re-review and re-verify the changed code.
    env.ok(&[
        "phase",
        "back",
        "review",
        "--reason",
        "improve: reworded greeting",
    ]);
    assert_eq!(env.status()["task"]["improve_loops"], 1);
    assert_eq!(env.status()["task"]["retry_count"], 0);
    env.review();
    env.ok(&["verify", "--name", "unit", "--", "true"]);
    env.ok(&["phase", "done", "verify"]);
    env.remember_and_improve();
    env.ok(&["complete"]);
}

#[test]
fn unchanged_code_reuses_a_passing_check() {
    let env = Env::new();
    env.ok(&["config", "add-check", "test", "--", "true"]);
    env.start("standard");
    let first = env.ok(&["verify"]);
    assert!(first.contains("[PASS] test (true)"), "{first}");
    let second = env.ok(&["verify"]);
    assert!(second.contains("reused"), "{second}");
    env.write("new.txt", "change\n");
    let third = env.ok(&["verify"]);
    assert!(!third.contains("reused"), "{third}");
}

// 6. Resuming an interrupted task ---------------------------------------------

#[test]
fn interrupted_task_resumes_from_its_phase_on_another_platform() {
    let env = Env::new();
    env.start("standard");
    env.plan_and_test();
    env.write("wip.txt", "half done\n");
    env.ok(&["phase", "pause", "--reason", "session ended"]);
    assert_eq!(env.status()["task"]["status"], "paused");
    let out = env.fails(&["phase", "done", "implement", "--note", "x"]);
    assert!(out.contains("devloop resume"), "{out}");

    let out = env.ok(&["resume", "--platform", "codex"]);
    assert!(out.contains("platform claude -> codex"), "{out}");
    assert!(out.contains("[RUN ] IMPLEMENT"), "{out}");
    assert!(out.contains("wip.txt"), "{out}");
    assert!(out.contains("Next: do the IMPLEMENT phase"), "{out}");
    let status = env.status();
    assert_eq!(status["task"]["status"], "in_progress");
    assert_eq!(status["task"]["platform"], "codex");
    assert_eq!(phases(&status), ["plan", "test"]);
}

// 7. Global vs project configuration -----------------------------------------

#[test]
fn project_config_overrides_global_config_per_key() {
    let env = Env::bare();
    fs::create_dir_all(env.home(".devloop")).unwrap();
    fs::write(
        env.home(".devloop/config.json"),
        r#"{"max_retries": 5, "default_mode": "fast"}"#,
    )
    .unwrap();
    env.ok(&["init", "--mode", "strict"]);
    assert_eq!(env.ok(&["config", "get", "default_mode"]).trim(), "strict");
    assert_eq!(env.ok(&["config", "get", "max_retries"]).trim(), "5");
    assert_eq!(env.ok(&["config", "get", "activation"]).trim(), "manual");
    let shown = env.ok(&["config"]);
    assert!(
        shown.contains("default_mode: Project") && shown.contains("max_retries: Global"),
        "{shown}"
    );

    env.ok(&["start", "task"]);
    assert_eq!(env.status()["task"]["mode"], "strict");

    env.ok(&["config", "set", "max_retries", "1"]);
    assert_eq!(env.ok(&["config", "get", "max_retries"]).trim(), "1");
    env.fails(&["config", "set", "max_retries", "999"]);
    env.fails(&["config", "set", "bogus", "1"]);
}

#[test]
fn disabled_project_refuses_to_start() {
    let env = Env::new();
    env.ok(&["config", "set", "activation", "off"]);
    let out = env.fails(&["start", "task"]);
    assert!(out.contains("disabled"), "{out}");
}

// 8. Per-project memory --------------------------------------------------------

#[test]
fn memory_and_tasks_are_separate_per_project() {
    let a = Env::new();
    let b_dir = TempDir::new().unwrap();
    git_init(b_dir.path());
    let run_b = |args: &[&str]| {
        let out = a.command(b_dir.path(), args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    run_b(&["init"]);

    a.write(
        ".devloop/memory.md",
        "# Project Memory\n\n## Domain Rules\n- A-only rule\n",
    );
    let memory_b = fs::read_to_string(b_dir.path().join(".devloop/memory.md")).unwrap();
    assert!(!memory_b.contains("A-only rule"));
    assert!(memory_b.contains("## Architecture") && memory_b.contains("## Operations"));

    a.ok(&["start", "task in a"]);
    run_b(&["start", "task in b"]);
    let status_b: Value = serde_json::from_str(&run_b(&["status", "--json"])).unwrap();
    assert_eq!(status_b["task"]["task_id"], "DEV-001");
    assert_eq!(status_b["task"]["task"], "task in b");
    assert_eq!(a.status()["task"]["task"], "task in a");
    // Nothing project-specific leaks into the shared home.
    assert!(!a.home(".devloop/memory.md").exists());
}

#[test]
fn reinitializing_preserves_memory_config_and_runs() {
    let env = Env::new();
    env.write(
        ".devloop/memory.md",
        "# Project Memory\n\n## Pitfalls\n- keep me\n",
    );
    env.ok(&["config", "add-check", "test", "--", "true"]);
    env.start("standard");
    let out = env.ok(&["init", "--mode", "fast"]);
    assert!(out.contains("[KEEP]   .devloop/memory.md"), "{out}");
    assert!(fs::read_to_string(env.path(".devloop/memory.md"))
        .unwrap()
        .contains("keep me"));
    assert_eq!(env.ok(&["config", "get", "default_mode"]).trim(), "fast");
    assert!(env.ok(&["config"]).contains("\"name\": \"test\""));
    assert_eq!(env.status()["task"]["task_id"], "DEV-001");
    let ignore = fs::read_to_string(env.path(".devloop/.gitignore")).unwrap();
    assert!(ignore.contains("runs/"));
}

#[test]
fn init_proposes_checks_from_build_files() {
    let env = Env::bare();
    env.write(
        "Cargo.toml",
        "[package]\nname = \"x\"\nversion = \"0.1.0\"\n",
    );
    let out = env.ok(&["init"]);
    assert!(
        out.contains("Stack: rust") && out.contains("cargo test"),
        "{out}"
    );
    let config: Value =
        serde_json::from_str(&fs::read_to_string(env.path(".devloop/config.json")).unwrap())
            .unwrap();
    assert_eq!(config["verification_commands"][0]["program"], "cargo");
    assert_eq!(config["verification_commands"][0]["args"][0], "test");
    // Only project-specific keys are pinned; the rest still follows global config.
    assert!(config.get("max_retries").is_none());
}

// 9. Global and project installation -------------------------------------------

fn make_platform_dirs(env: &Env) {
    for dir in [".claude", ".codex", ".gemini"] {
        fs::create_dir_all(env.home(dir)).unwrap();
    }
}

#[test]
fn global_install_writes_each_platform_layout() {
    let env = Env::new();
    make_platform_dirs(&env);
    let dry = env.ok(&[
        "install",
        "--target",
        "all",
        "--scope",
        "global",
        "--dry-run",
    ]);
    assert!(dry.contains("nothing was changed"), "{dry}");
    assert!(!env.home(".claude/skills").exists());
    assert!(!env.home(".devloop/install.json").exists());

    env.ok(&["install", "--target", "all", "--scope", "global"]);
    for skill in [
        "devloop",
        "devloop-plan",
        "devloop-test",
        "devloop-implement",
        "devloop-review",
        "devloop-verify",
        "devloop-remember",
        "devloop-improve",
    ] {
        for root in [".claude/skills", ".agents/skills", ".gemini/config/skills"] {
            assert!(
                env.home(&format!("{root}/{skill}/SKILL.md")).is_file(),
                "{root}/{skill}"
            );
        }
    }
    assert!(env
        .home(".claude/skills/devloop/references/rules.md")
        .is_file());
    let claude = fs::read_to_string(env.home(".claude/agents/devloop-reviewer.md")).unwrap();
    assert!(
        claude.contains("name: devloop-reviewer")
            && claude.contains("tools: Read, Grep, Glob, Bash")
    );
    let codex = fs::read_to_string(env.home(".codex/agents/devloop-reviewer.toml")).unwrap();
    assert!(codex.contains("developer_instructions = \"\"\""));
    assert!(env
        .home(".gemini/config/agents/devloop-reviewer.md")
        .is_file());
    assert!(env.home(".devloop/install.json").is_file());
    // Installing does not turn on auto-activation.
    assert!(!env.home(".claude/CLAUDE.md").exists());

    let again = env.ok(&["install", "--target", "all", "--scope", "global"]);
    assert!(
        again.contains("0 file(s) written") && !again.contains("[CREATE]"),
        "{again}"
    );
    let doctor = env.ok(&["doctor"]);
    assert!(
        doctor.contains("claude: detected") && doctor.contains("global: 11 file(s) installed"),
        "{doctor}"
    );
}

#[test]
fn project_install_shares_agents_dir_and_single_target_works() {
    let env = Env::new();
    env.ok(&["install", "--target", "all", "--scope", "project"]);
    assert!(env.path(".claude/skills/devloop/SKILL.md").is_file());
    assert!(env.path(".claude/agents/devloop-reviewer.md").is_file());
    assert!(env.path(".agents/skills/devloop-verify/SKILL.md").is_file());
    assert!(env.path(".codex/agents/devloop-reviewer.toml").is_file());
    assert!(env.path(".agents/agents/devloop-reviewer.md").is_file());
    assert!(env.path(".devloop/install.json").is_file());
    assert!(
        !env.home(".claude").exists(),
        "project scope must not write to HOME"
    );

    let other = Env::new();
    other.ok(&["install", "--target", "claude", "--scope", "project"]);
    assert!(other.path(".claude/skills/devloop/SKILL.md").is_file());
    assert!(!other.path(".agents").exists() && !other.path(".codex").exists());
}

#[test]
fn undetected_platforms_are_skipped_for_global_all() {
    let env = Env::new();
    fs::create_dir_all(env.home(".codex")).unwrap();
    let out = env
        .command(
            env.project.path(),
            &["install", "--target", "all", "--scope", "global"],
        )
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains("[SKIP] claude") && text.contains("[SKIP] antigravity"),
        "{text}"
    );
    assert!(env.home(".agents/skills/devloop/SKILL.md").is_file());
    assert!(!env.home(".claude").exists() && !env.home(".gemini").exists());
}

// 10. Existing user files and install conflicts --------------------------------

#[test]
fn existing_user_files_are_never_overwritten() {
    let env = Env::new();
    make_platform_dirs(&env);
    let mine = env.home(".claude/skills/devloop/SKILL.md");
    fs::create_dir_all(mine.parent().unwrap()).unwrap();
    fs::write(&mine, "my own skill\n").unwrap();

    let out = env.refused(&["install", "--target", "claude", "--scope", "global"]);
    assert!(
        out.contains("[CONFLICT]") && out.contains("was not installed by DevLoop"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(&mine).unwrap(), "my own skill\n");
    // All-or-nothing: no other file was written either.
    assert!(!env.home(".claude/skills/devloop-plan").exists());
    assert!(!env.home(".devloop/install.json").exists());
}

#[test]
fn install_refuses_symlinks_and_locally_edited_files() {
    let env = Env::new();
    make_platform_dirs(&env);
    let elsewhere = TempDir::new().unwrap();
    fs::create_dir_all(env.home(".claude/skills")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), env.home(".claude/skills/devloop-plan")).unwrap();
    let out = env.refused(&["install", "--target", "claude", "--scope", "global"]);
    assert!(out.contains("is a symlink"), "{out}");
    assert_eq!(
        fs::read_dir(elsewhere.path()).unwrap().count(),
        0,
        "nothing written through the link"
    );

    fs::remove_file(env.home(".claude/skills/devloop-plan")).unwrap();
    env.ok(&["install", "--target", "claude", "--scope", "global"]);
    fs::write(
        env.home(".claude/skills/devloop-plan/SKILL.md"),
        "edited by the user\n",
    )
    .unwrap();
    let out = env.refused(&["install", "--target", "claude", "--scope", "global"]);
    assert!(out.contains("has been edited since"), "{out}");
    assert_eq!(
        fs::read_to_string(env.home(".claude/skills/devloop-plan/SKILL.md")).unwrap(),
        "edited by the user\n"
    );
}

// 11. Concurrent changes in one worktree --------------------------------------

#[test]
fn one_worktree_allows_one_active_task_and_one_owner() {
    let env = Env::new();
    env.start("standard");
    let out = env.fails(&["start", "second task", "--platform", "codex"]);
    assert!(out.contains("DEV-001 is already active"), "{out}");

    env.write(".devloop/runs/DEV-001/plan.md", PLAN);
    let out = env.fails(&["phase", "done", "plan", "--platform", "codex"]);
    assert!(out.contains("owned by platform `claude`"), "{out}");
    let out = env.fails(&["verify", "--platform", "codex", "--", "true"]);
    assert!(out.contains("owned by platform `claude`"), "{out}");
    assert_eq!(env.status()["task"]["phase"], "plan");
    env.ok(&["phase", "done", "plan", "--platform", "claude"]);
}

#[test]
fn state_changes_wait_for_the_worktree_lock() {
    let env = Env::new();
    env.start("standard");
    let lock = fs::OpenOptions::new()
        .write(true)
        .open(env.path(".devloop/lock"))
        .unwrap();
    lock.lock().unwrap();
    let out = env.fails(&["phase", "pause"]);
    assert!(out.contains("lock busy"), "{out}");
    // Reading stays possible while another command holds the lock.
    assert_eq!(env.status()["task"]["status"], "in_progress");
    lock.unlock().unwrap();
    env.ok(&["phase", "pause"]);
}

// 12. Safe uninstall -----------------------------------------------------------

#[test]
fn uninstall_removes_only_unmodified_devloop_files() {
    let env = Env::new();
    make_platform_dirs(&env);
    env.ok(&["install", "--target", "all", "--scope", "global"]);
    fs::create_dir_all(env.home(".claude/skills/mine")).unwrap();
    fs::write(env.home(".claude/skills/mine/SKILL.md"), "user skill\n").unwrap();
    fs::write(env.home(".claude/skills/devloop-test/SKILL.md"), "edited\n").unwrap();

    let preview = env.ok(&["uninstall"]);
    assert!(preview.contains("Nothing was removed"), "{preview}");
    assert!(env.home(".claude/skills/devloop/SKILL.md").is_file());

    let out = env.ok(&["uninstall", "--yes"]);
    assert!(out.contains("edited after install"), "{out}");
    assert!(!env.home(".claude/skills/devloop").exists());
    assert!(!env.home(".agents/skills/devloop-plan").exists());
    assert!(!env.home(".gemini/config/skills/devloop").exists());
    assert!(!env.home(".codex/agents/devloop-reviewer.toml").exists());
    assert!(!env.home(".devloop/install.json").exists());
    assert_eq!(
        fs::read_to_string(env.home(".claude/skills/mine/SKILL.md")).unwrap(),
        "user skill\n"
    );
    assert_eq!(
        fs::read_to_string(env.home(".claude/skills/devloop-test/SKILL.md")).unwrap(),
        "edited\n"
    );
    // Project data survives an uninstall.
    assert!(env.path(".devloop/config.json").is_file() && env.path(".devloop/memory.md").is_file());
}

#[test]
fn uninstalling_one_target_keeps_files_shared_with_another() {
    let env = Env::new();
    env.ok(&["install", "--target", "all", "--scope", "project"]);
    let out = env.ok(&[
        "uninstall",
        "--target",
        "codex",
        "--scope",
        "project",
        "--yes",
    ]);
    assert!(out.contains("still used by antigravity"), "{out}");
    assert!(env.path(".agents/skills/devloop/SKILL.md").is_file());
    assert!(!env.path(".codex/agents/devloop-reviewer.toml").exists());
    assert!(env.path(".claude/skills/devloop/SKILL.md").is_file());

    env.ok(&[
        "uninstall",
        "--target",
        "antigravity",
        "--scope",
        "project",
        "--yes",
    ]);
    assert!(!env.path(".agents/skills/devloop").exists());
    assert!(env.path(".claude/skills/devloop/SKILL.md").is_file());
}

// Auto-activation block --------------------------------------------------------

#[test]
fn activation_block_is_managed_without_touching_user_instructions() {
    let env = Env::new();
    env.write("CLAUDE.md", "# Team rules\n\nUse tabs.\n");
    let out = env.ok(&["config", "set", "activation", "auto"]);
    assert!(out.contains("not an enforced hook"), "{out}");
    let agents = fs::read_to_string(env.path("AGENTS.md")).unwrap();
    assert!(agents.contains("devloop:begin") && agents.contains("activation: auto"));
    let claude = fs::read_to_string(env.path("CLAUDE.md")).unwrap();
    assert!(claude.starts_with("# Team rules\n\nUse tabs.\n") && claude.contains("devloop:end"));
    assert!(env.ok(&["status"]).contains("activation: auto"));

    env.ok(&["config", "set", "activation", "manual"]);
    assert!(
        !env.path("AGENTS.md").exists(),
        "a file holding only the block is removed"
    );
    assert_eq!(
        fs::read_to_string(env.path("CLAUDE.md")).unwrap(),
        "# Team rules\n\nUse tabs.\n"
    );
}

#[test]
fn global_auto_activation_only_touches_detected_platforms() {
    let env = Env::new();
    fs::create_dir_all(env.home(".codex")).unwrap();
    fs::write(env.home(".codex/AGENTS.md"), "Be brief.\n").unwrap();
    let out = env
        .command(
            env.project.path(),
            &["config", "set", "activation", "auto", "--global"],
        )
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert!(out.status.success());
    let agents = fs::read_to_string(env.home(".codex/AGENTS.md")).unwrap();
    assert!(agents.starts_with("Be brief.\n") && agents.contains("devloop:begin"));
    assert!(!env.home(".claude").exists() && !env.home(".gemini").exists());
}

// Regressions from the bootstrap independent review (DEV-001) -----------------

#[test]
fn adhoc_label_cannot_stand_in_for_a_configured_check() {
    let env = Env::new();
    env.ok(&["config", "add-check", "test", "--", "false"]);
    env.start("fast");
    env.refused(&["verify"]);
    let out = env.fails(&["verify", "--name", "test", "--", "true"]);
    assert!(out.contains("is a configured check"), "{out}");
    let out = env.refused(&["verify"]);
    assert!(
        out.contains("[FAIL] test") && !out.contains("reused"),
        "{out}"
    );
    assert_eq!(env.status()["evidence"]["ok"], false);
}

#[test]
fn failed_adhoc_check_stays_outstanding_until_it_passes() {
    let env = Env::new();
    env.start("standard");
    env.refused(&["verify", "--name", "tests", "--", "false"]);
    env.write("a.txt", "changed\n");
    env.ok(&["verify", "--", "true"]);
    let status = env.status();
    assert_eq!(status["evidence"]["ok"], false, "{status}");
    assert!(status["evidence"]["problems"][0]
        .as_str()
        .unwrap()
        .contains("`tests`"));
    env.ok(&["verify", "--name", "tests", "--", "true"]);
    assert_eq!(env.status()["evidence"]["ok"], true);
}

#[test]
fn unreadable_instruction_file_is_never_replaced() {
    let env = Env::new();
    let bytes: &[u8] = b"# \xb1\xd4\xc4\xa2\nAlways run tests.\n";
    fs::write(env.path("AGENTS.md"), bytes).unwrap();
    let out = env.fails(&["config", "set", "activation", "auto"]);
    assert!(out.contains("AGENTS.md"), "{out}");
    assert_eq!(fs::read(env.path("AGENTS.md")).unwrap(), bytes);
    assert_eq!(env.ok(&["config", "get", "activation"]).trim(), "manual");
}

#[test]
fn malformed_block_fails_before_the_setting_is_saved() {
    let env = Env::new();
    env.write("AGENTS.md", "<!-- devloop:begin -->\nno end marker\n");
    env.fails(&["config", "set", "activation", "auto"]);
    assert_eq!(env.ok(&["config", "get", "activation"]).trim(), "manual");
}

#[test]
fn uninstall_ignores_manifest_entries_it_would_never_install() {
    let env = Env::new();
    env.ok(&["install", "--target", "claude", "--scope", "project"]);
    let skill = fs::read(env.path(".claude/skills/devloop/SKILL.md")).unwrap();
    let outside = env.home("victim.txt");
    fs::write(&outside, &skill).unwrap();
    fs::write(env.path(".devloop/memory.md"), &skill).unwrap();

    let manifest_path = env.path(".devloop/install.json");
    let mut manifest: Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    let entry = manifest["files"][".claude/skills/devloop/SKILL.md"].clone();
    let files = manifest["files"].as_object_mut().unwrap();
    files.insert(outside.to_str().unwrap().to_string(), entry.clone());
    files.insert(".devloop/memory.md".to_string(), entry.clone());
    files.insert("../escape/victim.txt".to_string(), entry);
    fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();

    let out = env.ok(&[
        "uninstall",
        "--scope",
        "project",
        "--target",
        "claude",
        "--yes",
    ]);
    assert!(out.contains("not a DevLoop install path"), "{out}");
    assert!(
        outside.is_file(),
        "absolute path outside the project was deleted"
    );
    assert!(
        env.path(".devloop/memory.md").is_file(),
        "project data was deleted"
    );
    assert!(!env.path(".claude/skills/devloop/SKILL.md").exists());
}

#[test]
fn uninstalling_nothing_keeps_the_activation_block() {
    let env = Env::new();
    env.ok(&["config", "set", "activation", "auto"]);
    env.ok(&[
        "uninstall",
        "--target",
        "codex",
        "--scope",
        "project",
        "--yes",
    ]);
    assert!(fs::read_to_string(env.path("AGENTS.md"))
        .unwrap()
        .contains("devloop:begin"));
}

#[test]
fn marker_text_in_prose_is_not_taken_for_the_block() {
    let env = Env::new();
    let original = "Do not edit the `<!-- devloop:begin` block by hand.\n\nUser rule.\n";
    env.write("AGENTS.md", original);
    env.ok(&["config", "set", "activation", "auto"]);
    let with_block = fs::read_to_string(env.path("AGENTS.md")).unwrap();
    assert!(with_block.starts_with(original.trim_end()), "{with_block}");
    assert!(
        with_block.contains("\n<!-- devloop:begin (managed"),
        "{with_block}"
    );
    env.ok(&["config", "set", "activation", "manual"]);
    assert_eq!(fs::read_to_string(env.path("AGENTS.md")).unwrap(), original);
}

#[test]
fn symlinked_instruction_file_is_updated_at_its_target() {
    let env = Env::new();
    fs::create_dir_all(env.home(".claude")).unwrap();
    fs::create_dir_all(env.home("dotfiles")).unwrap();
    fs::write(env.home("dotfiles/CLAUDE.md"), "My global rules.\n").unwrap();
    std::os::unix::fs::symlink(
        env.home("dotfiles/CLAUDE.md"),
        env.home(".claude/CLAUDE.md"),
    )
    .unwrap();
    let out = env
        .command(
            env.project.path(),
            &["config", "set", "activation", "auto", "--global"],
        )
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let target = fs::read_to_string(env.home("dotfiles/CLAUDE.md")).unwrap();
    assert!(
        target.starts_with("My global rules.\n") && target.contains("devloop:begin"),
        "{target}"
    );
    let link = fs::symlink_metadata(env.home(".claude/CLAUDE.md")).unwrap();
    assert!(link.file_type().is_symlink());
}

#[test]
fn status_reports_activation_before_a_project_is_initialized() {
    let env = Env::bare();
    fs::create_dir_all(env.home(".devloop")).unwrap();
    fs::write(
        env.home(".devloop/config.json"),
        r#"{"activation": "auto"}"#,
    )
    .unwrap();
    let out = env.ok(&["status"]);
    assert!(
        out.contains("activation: auto") && out.contains("not initialized"),
        "{out}"
    );
}

#[test]
fn nested_repositories_and_exec_bits_are_part_of_the_fingerprint() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    fs::create_dir_all(env.path("vendor")).unwrap();
    git_init(&env.path("vendor"));
    env.write("vendor/lib.txt", "v1\n");
    env.write("run.sh", "#!/bin/sh\n");
    env.start("standard");
    env.ok(&["verify", "--name", "unit", "--", "true"]);
    assert_eq!(env.status()["evidence"]["ok"], true);

    env.write("vendor/lib.txt", "v2\n");
    assert_eq!(
        env.status()["evidence"]["ok"],
        false,
        "edit inside a nested repo went unnoticed"
    );
    env.ok(&["verify", "--name", "unit", "--", "true"]);
    assert_eq!(env.status()["evidence"]["ok"], true);

    fs::set_permissions(env.path("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        env.status()["evidence"]["ok"],
        false,
        "exec bit change went unnoticed"
    );
}

#[test]
fn non_git_project_only_skips_build_directories_at_the_root() {
    let env = Env::plain();
    env.write("src/build/gen.py", "print(1)\n");
    env.write("build/out.bin", "artifact\n");
    env.ok(&["init"]);
    env.start("standard");
    env.ok(&["verify", "--name", "unit", "--", "true"]);
    env.write("build/out.bin", "rebuilt\n");
    assert_eq!(
        env.status()["evidence"]["ok"],
        true,
        "root build dir should be skipped"
    );
    env.write("src/build/gen.py", "print(2)\n");
    assert_eq!(
        env.status()["evidence"]["ok"],
        false,
        "nested dir named build was skipped"
    );
}

#[test]
fn interrupting_verify_stops_the_check_and_records_it() {
    use std::time::{Duration, Instant};
    let env = Env::new();
    env.start("standard");
    let pid_file = env.home("child.pid");
    let script = format!("echo $$ > {}; sleep 30", pid_file.display());
    let mut devloop = env
        .command(
            env.project.path(),
            &["verify", "--name", "slow", "--", "sh", "-c", &script],
        )
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while fs::read_to_string(&pid_file).map_or(true, |s| s.trim().is_empty()) {
        assert!(Instant::now() < deadline, "check never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    let child_pid = fs::read_to_string(&pid_file).unwrap().trim().to_string();
    Command::new("kill")
        .args(["-TERM", &devloop.id().to_string()])
        .status()
        .unwrap();
    let status = devloop.wait().unwrap();
    assert_eq!(
        status.code(),
        Some(2),
        "devloop should exit as a failed verification"
    );

    std::thread::sleep(Duration::from_millis(200));
    let alive = Command::new("kill")
        .args(["-0", &child_pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(
        !alive,
        "the check kept running after devloop was terminated"
    );
    let records = fs::read_to_string(env.path(".devloop/runs/DEV-001/verification.json")).unwrap();
    assert!(records.contains("interrupted"), "{records}");
}

#[test]
fn concurrent_config_writes_do_not_lose_entries() {
    let env = Env::new();
    let children: Vec<_> = (0..8)
        .map(|i| {
            env.command(
                env.project.path(),
                &["config", "add-check", &format!("c{i}"), "--", "true"],
            )
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap()
        })
        .collect();
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    let config: Value =
        serde_json::from_str(&fs::read_to_string(env.path(".devloop/config.json")).unwrap())
            .unwrap();
    assert_eq!(config["verification_commands"].as_array().unwrap().len(), 8);
}

#[test]
fn review_counts_cannot_wrap_around() {
    let env = Env::new();
    env.start("standard");
    env.plan_and_test();
    env.implement();
    env.write(
        ".devloop/runs/DEV-001/review.md",
        "Verdict: CHANGES REQUIRED\n",
    );
    env.refused(&[
        "phase",
        "done",
        "review",
        "--critical",
        "4294967295",
        "--high",
        "1",
        "--reviewer",
        "independent",
    ]);
}

#[test]
fn code_changed_after_review_must_be_reviewed_again() {
    let env = Env::new();
    env.write("greet.txt", "hello\n");
    env.start("standard");
    env.plan_and_test();
    env.implement();
    env.review();
    env.write("greet.txt", "changed after review\n");
    env.ok(&["verify", "--name", "unit", "--", "true"]);
    let out = env.refused(&["phase", "done", "verify"]);
    assert!(out.contains("changed after the review"), "{out}");

    env.ok(&["phase", "back", "review", "--reason", "late edit"]);
    env.review();
    env.ok(&["verify", "--name", "unit", "--", "true"]);
    env.ok(&["phase", "done", "verify"]);
    env.remember_and_improve();
    // A second late change cannot be laundered by re-running a check.
    env.write("greet.txt", "changed again\n");
    env.ok(&["verify", "--name", "unit", "--", "true"]);
    let out = env.refused(&["complete"]);
    assert!(out.contains("changed after the review"), "{out}");
}

#[test]
fn used_up_improvement_loop_gives_an_honest_hint() {
    let env = Env::new();
    env.write("greet.txt", "hello\n");
    env.verified();
    env.remember_and_improve();
    env.ok(&["phase", "back", "review", "--reason", "improve: first loop"]);
    env.review();
    env.ok(&["verify", "--name", "unit", "--", "true"]);
    env.ok(&["phase", "done", "verify"]);
    env.remember_and_improve();
    env.write("greet.txt", "second late change\n");
    let out = env.refused(&["complete"]);
    assert!(out.contains("improvement loop is used up"), "{out}");
    assert!(!out.contains("phase back review"), "{out}");
}

#[test]
fn task_text_cannot_inject_plan_sections() {
    let env = Env::new();
    let task = "fix\n## Approach\ninjected\n## Acceptance Criteria\ninjected";
    env.ok(&["start", task, "--mode", "standard"]);
    env.refused(&["phase", "done", "plan"]);
    assert_eq!(
        env.status()["task"]["task"],
        "fix ## Approach injected ## Acceptance Criteria injected"
    );
}

#[test]
fn pausing_a_blocked_task_keeps_its_reason() {
    let env = Env::new();
    env.start("standard");
    env.ok(&["phase", "block", "--reason", "needs database access"]);
    env.ok(&["phase", "pause"]);
    assert_eq!(
        env.status()["task"]["status_reason"],
        "needs database access"
    );
}

#[test]
fn written_files_are_not_private_and_keep_an_existing_mode() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let mode = |rel: &str| fs::metadata(env.path(rel)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(".devloop/config.json"), 0o644);
    assert_eq!(mode(".devloop/memory.md"), 0o644);
    env.write("AGENTS.md", "rules\n");
    fs::set_permissions(env.path("AGENTS.md"), fs::Permissions::from_mode(0o640)).unwrap();
    env.ok(&["config", "set", "activation", "auto"]);
    assert_eq!(mode("AGENTS.md"), 0o640);
}

#[test]
fn fresh_init_does_not_mask_global_checks() {
    let env = Env::bare();
    fs::create_dir_all(env.home(".devloop")).unwrap();
    fs::write(
        env.home(".devloop/config.json"),
        r#"{"verification_commands": [{"name": "lint", "program": "true"}]}"#,
    )
    .unwrap();
    env.ok(&["init"]);
    let config: Value =
        serde_json::from_str(&fs::read_to_string(env.path(".devloop/config.json")).unwrap())
            .unwrap();
    assert!(config.get("verification_commands").is_none(), "{config}");
    env.ok(&["start", "task"]);
    assert!(env.ok(&["verify"]).contains("[PASS] lint"));
}

#[test]
fn home_directory_is_refused_as_a_project() {
    let env = Env::plain();
    let out = env.command(env.home.path(), &["init"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("home directory"));
    assert!(!env.home(".devloop").exists());
}

#[test]
fn closed_stdout_does_not_lose_the_verification_record() {
    let env = Env::new();
    env.start("standard");
    let mut child = env
        .command(
            env.project.path(),
            &["verify", "--name", "unit", "--", "true"],
        )
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    drop(child.stdout.take()); // like `devloop verify ... | head -0`
    assert_eq!(child.wait().unwrap().code(), Some(0));
    assert_eq!(env.status()["evidence"]["ok"], true);
}

// Regressions from the second review round (DEV-001) -------------------------

#[test]
fn evidence_must_come_from_the_configured_command_itself() {
    let env = Env::new();
    env.start("fast");
    env.ok(&["phase", "done", "plan", "--note", "a"]);
    env.ok(&["phase", "done", "test", "--note", "t"]);
    // An ad-hoc pass recorded before a check of the same name is registered
    // outside the project (global config is not part of the fingerprint).
    env.ok(&["verify", "--name", "test", "--", "true"]);
    env.ok(&["config", "add-check", "test", "--global", "--", "false"]);
    let out = env.refused(&["verify"]);
    assert!(
        out.contains("[FAIL] test") && !out.contains("reused"),
        "{out}"
    );
    assert_eq!(env.status()["evidence"]["ok"], false);

    // Changing a registered command also retires its old result.
    env.ok(&["config", "add-check", "test", "--global", "--", "true"]);
    env.ok(&["verify"]);
    env.ok(&[
        "config",
        "add-check",
        "test",
        "--global",
        "--",
        "sh",
        "-c",
        "exit 0",
    ]);
    let status = env.status();
    assert_eq!(status["evidence"]["ok"], false, "{status}");
}

#[test]
fn going_back_to_verify_keeps_the_review_binding() {
    let env = Env::new();
    env.write("greet.txt", "hello\n");
    env.verified();
    env.write("greet.txt", "edited after review\n");
    env.ok(&["phase", "done", "remember", "--note", "n"]);
    env.ok(&["phase", "back", "verify", "--reason", "re-run checks"]);
    env.ok(&["verify", "--name", "unit", "--", "true"]);
    let out = env.refused(&["phase", "done", "verify"]);
    assert!(out.contains("changed after the review"), "{out}");
}

#[test]
fn registering_a_check_after_review_does_not_unreview_the_code() {
    let env = Env::new();
    env.start("standard");
    env.plan_and_test();
    env.implement();
    env.review();
    env.ok(&["config", "add-check", "smoke", "--", "true"]);
    env.ok(&["verify"]);
    env.ok(&["phase", "done", "verify"]);
}

#[test]
fn project_instruction_symlinks_cannot_reach_outside_the_project() {
    let env = Env::new();
    let outside = env.home("outside-rc.txt");
    fs::write(&outside, "export SECRET=1\n").unwrap();
    std::os::unix::fs::symlink(&outside, env.path("AGENTS.md")).unwrap();
    let out = env.fails(&["config", "set", "activation", "auto"]);
    assert!(out.contains("outside the project"), "{out}");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "export SECRET=1\n");
    assert_eq!(env.ok(&["config", "get", "activation"]).trim(), "manual");
}

#[test]
fn claude_md_linked_to_agents_md_survives_activation_round_trips() {
    let env = Env::new();
    std::os::unix::fs::symlink("AGENTS.md", env.path("CLAUDE.md")).unwrap();
    for _ in 0..2 {
        env.ok(&["config", "set", "activation", "auto"]);
        assert!(fs::read_to_string(env.path("AGENTS.md"))
            .unwrap()
            .contains("devloop:begin"));
        env.ok(&["config", "set", "activation", "manual"]);
        assert!(!env.path("AGENTS.md").exists());
    }
    let link = fs::symlink_metadata(env.path("CLAUDE.md")).unwrap();
    assert!(link.file_type().is_symlink());
}

#[test]
fn init_does_not_save_activation_when_the_block_cannot_be_written() {
    let env = Env::bare();
    fs::write(env.path("AGENTS.md"), b"\xb1\xd4\xc4\xa2\n").unwrap();
    env.fails(&["init", "--activation", "auto"]);
    let saved = fs::read_to_string(env.path(".devloop/config.json")).unwrap_or_default();
    assert!(!saved.contains("auto"), "{saved}");
}

#[test]
fn uninstall_only_touches_known_skill_directories() {
    let env = Env::new();
    env.ok(&["install", "--target", "claude", "--scope", "project"]);
    let skill = fs::read(env.path(".claude/skills/devloop/SKILL.md")).unwrap();
    env.write(".claude/skills/devloop-mine/SKILL.md", "");
    fs::write(env.path(".claude/skills/devloop-mine/SKILL.md"), &skill).unwrap();
    let manifest_path = env.path(".devloop/install.json");
    let mut manifest: Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    let entry = manifest["files"][".claude/skills/devloop/SKILL.md"].clone();
    manifest["files"][".claude/skills/devloop-mine/SKILL.md"] = entry;
    fs::write(&manifest_path, serde_json::to_string(&manifest).unwrap()).unwrap();
    env.ok(&["config", "set", "activation", "auto"]);

    env.ok(&["uninstall", "--scope", "project", "--yes"]);
    assert!(env.path(".claude/skills/devloop-mine/SKILL.md").is_file());
    // Foreign manifest keys are dropped, so the uninstall still finishes cleanly.
    assert!(!env.path(".devloop/install.json").exists());
    assert!(
        !env.path("AGENTS.md").exists(),
        "activation block should be removed"
    );
}

// Regressions from the final review round (DEV-002) --------------------------

#[test]
fn required_check_cannot_be_removed_mid_task() {
    // Never run, removed, replaced by a manual attestation.
    let env = Env::new();
    env.ok(&["config", "add-check", "test", "--", "false"]);
    env.start("standard");
    env.ok(&["config", "rm-check", "test"]);
    env.ok(&["verify", "--manual", "looked at it"]);
    let status = env.status();
    assert_eq!(status["evidence"]["ok"], false, "{status}");
    assert!(
        status["evidence"]["problems"][0]
            .as_str()
            .unwrap()
            .contains("no longer configured"),
        "{status}"
    );

    // Failed, removed, then "passed" by another command under the same name.
    let env = Env::new();
    env.ok(&["config", "add-check", "test", "--", "false"]);
    env.start("strict");
    env.refused(&["verify"]);
    env.ok(&["config", "rm-check", "test"]);
    env.ok(&["verify", "--name", "test", "--", "true"]);
    assert_eq!(env.status()["evidence"]["ok"], false);
    env.plan_and_test();
    env.ok(&["phase", "done", "implement", "--note", "scenario"]);
    env.review();
    let out = env.refused(&["phase", "done", "verify"]);
    assert!(
        out.contains("`test`") && out.contains("no longer configured"),
        "{out}"
    );

    // Restoring the check makes it an ordinary required check again.
    env.ok(&["config", "add-check", "test", "--", "true"]);
    env.ok(&["verify"]);
    env.ok(&["phase", "done", "verify"]);
}

#[test]
fn first_project_check_keeps_global_checks() {
    let env = Env::new();
    env.ok(&["config", "add-check", "gpolicy", "--global", "--", "false"]);
    let out = env.ok(&["config", "add-check", "unit", "--", "true"]);
    assert!(out.contains("gpolicy"), "{out}");
    let effective = env.ok(&["config", "get", "verification_commands"]);
    assert!(
        effective.contains("gpolicy") && effective.contains("unit"),
        "{effective}"
    );
    env.start("fast");
    let out = env.refused(&["verify"]);
    assert!(
        out.contains("[FAIL] gpolicy") && out.contains("[PASS] unit"),
        "{out}"
    );
}
