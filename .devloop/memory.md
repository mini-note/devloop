# Project Memory

<!-- Reusable project knowledge. Mark each item confirmed or assumed and cite a file, task id or check. No secrets. -->

## Architecture

- Single synchronous crate, no async runtime. Skills and the reviewer are embedded with `include_str!` (`src/install.rs` `SKILL_FILES`), so adding a skill file means adding a tuple there; the spec test in the same file fails otherwise. (confirmed, bootstrap)
- `src/state.rs` owns paths, state, lock and atomic writes; `workflow.rs` owns transitions and gates; `verify.rs` owns the runner, fingerprint and evidence evaluation. Gates call `verify::evidence`, never the other way round. (confirmed, bootstrap)
- Defaults live only in `templates/config.json`; `Config::merge` reads them from there. (confirmed, `src/config.rs`)

## Domain Rules

- A passing verification record exists only if a command really ran and exited 0. Manual attestations are a separate `kind` with `executed: false`. (confirmed, `src/verify.rs`)
- Evidence counts only when its `epoch` equals `state.evidence_epoch` and its fingerprint equals the current worktree fingerprint. Every `phase back` bumps the epoch. (confirmed, `tests/cli.rs` review_blockers_send_the_task_back_to_implement)
- Evidence for a configured check is matched by name AND by program, args and cwd (`verify::from_spec`). Name-only matching let any other command stand in for a required check. (confirmed, DEV-001, test evidence_must_come_from_the_configured_command_itself)
- The whole `.devloop/` directory is outside the fingerprint; a changed check command is caught by `from_spec`, not by the fingerprint. (confirmed, DEV-001)
- A failed, executed ad-hoc check stays outstanding within the epoch until the same name passes; expected failures must be recorded with `--baseline`. (confirmed, DEV-001)
- `State.required_checks` snapshots the configured check names at `start`; a name that disappears from the config blocks VERIFY and `complete`. The way out is restoring the check or cancel + new task. (confirmed, DEV-002, test required_check_cannot_be_removed_mid_task)
- A project `verification_commands` list replaces the global list as a whole, so the first project-level `add-check`/`rm-check` seeds it from global (`seed_project_checks`). (confirmed, DEV-002)
- `Review.fingerprint` binds the review to the code it saw; VERIFY and `complete` refuse a later change. `phase back` clears the review only for targets at or before REVIEW. (confirmed, DEV-001, test going_back_to_verify_keeps_the_review_binding)

## Development Conventions

- `devloop init` writes only project-specific keys into `.devloop/config.json`, so global config keeps applying to the rest. Do not write full defaults into project config. (confirmed, `src/init.rs`)

## Decisions

- Manual activation relies on skill descriptions, not on `disable-model-invocation` (Claude) or `allow_implicit_invocation: false` (Codex): those flags would also block "devloop으로 해줘" style requests and the auto-activation block. Trade-off: a platform may still pick a skill implicitly. (decided at bootstrap, 2026-12-14)
- Installed files are copies tracked by a hash manifest, not symlinks, so the binary works from anywhere and user edits are detectable. (decided at bootstrap)
- Project auto-activation never creates `CLAUDE.md`: Claude Code reads `AGENTS.md` only when no `CLAUDE.md` exists, so creating one would hide the user's `AGENTS.md`. (confirmed against code.claude.com/docs/en/memory, 2026-12-14)

## Pitfalls

- `~/.devloop/config.json` is the global config and has the same relative layout as a project. `Project::discover` must skip the home directory when walking ancestors, or every non-git directory under HOME resolves to HOME. (confirmed, `src/state.rs`)
- At project scope Codex and Antigravity both use `.agents/skills`; the manifest tracks owning targets per path. Uninstalling one target must not delete shared files. (confirmed, test uninstalling_one_target_keeps_files_shared_with_another)
- Codex custom agent examples use snake_case names while file names are hyphenated; the Codex reviewer is rendered as `devloop_reviewer`. In `codex exec` 0.177.4 the model reported only the default subagent as spawnable, so named-agent discovery there is unverified. (observed 2026-12-14)

- `write_atomic` goes through a 0600 temp file; it must restore the existing mode or 0644, or committed files and instruction files become private. (confirmed, DEV-001)
- `println!` panics on a closed pipe; `src/main.rs` shadows `println!/print!/eprintln!` crate-wide. Printing before persisting is still a smell: persist first. (confirmed, DEV-001, test closed_stdout_does_not_lose_the_verification_record)
- Instruction files: only NotFound means absent. Treating any read error as "no file" overwrote a non-UTF-8 `AGENTS.md`. (confirmed, DEV-001)
- Scripted search-and-replace patches written against pre-`cargo fmt` text fail after rustfmt rewraps lines; read the current text before patching. (confirmed, DEV-001: three failed patch runs)

## Testing

- Checks: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release` (registered in `.devloop/config.json`).
- Integration tests run the real binary with `HOME` pointed at a temp dir and `GIT_CONFIG_GLOBAL=/dev/null`; never rely on the developer's git identity or home. Platform "not detected" cases need `PATH=/usr/bin:/bin` because detection also looks for binaries on PATH. (confirmed, `tests/cli.rs`)
- Real platform checks need a throwaway git project with a project-scope install (`target/e2e/sample` is gitignored and has its own `git init`).

- A directory inside this repo that is not its own git repo (even a gitignored one such as `target/x`) resolves to this repo as the project. Throwaway projects for manual experiments need their own `git init`, or commands act on the devloop repo itself. (confirmed twice during bootstrap: an accidental task was started here)
- While a DevLoop task is running in this repo, drive it with a copied binary (`target/devloop-stable`), because `cargo build --release` replaces `target/release/devloop` mid-task and the copy keeps the gate semantics the task started with. (confirmed, DEV-001)

## Operations
