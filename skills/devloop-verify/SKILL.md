---
name: devloop-verify
description: DevLoop VERIFY phase. Prove the change works by actually running the project's tests, build, lint and other checks through the devloop CLI, which records the results. Use when running the DevLoop workflow or when the user invokes devloop-verify.
---

# DevLoop VERIFY

## Purpose

Decide that the work is done from executed results, not from how the code looks.

## When to run

The active task is in the verify phase, or the user asks for DevLoop verification. Shared rules: `../devloop/references/rules.md`.

## Inputs

- The acceptance criteria in `plan.md`.
- The registered checks (`devloop config`) and the project's own verification commands.

## Procedure

1. Choose the checks this change needs: unit, integration and regression tests, build, lint, type check, API, runtime, UI, configuration validation, smoke test. Prefer the project's existing commands. If a needed command exists in the project but is not registered, add it with `devloop config add-check`.
2. Run the registered checks: `devloop verify`. Run an extra one with `devloop verify --name <label> -- <program> <args>`, using a label that is not a registered check name. A check that already passed against unchanged code is reused automatically. Long checks: pass `--timeout <seconds>`, and give your own shell tool a longer limit than that.
3. Check what commands alone do not show, by really doing it:
   - Frontend, mobile, game: open the actual screen and exercise the interaction.
   - Backend: call the API; check data consistency, error handling and concurrency as relevant.
   - Operations: validate configuration, then check service state, logs and metrics before and after.

   When no command can express such a check, record what you did and observed with `devloop verify --manual "<what was checked and the result>"`. It is stored as not executed, counts only when the project has no registered checks, and never counts in strict mode.
4. On a failure, read the output tail the CLI prints (open the log file only for the part you need) and classify it: already failing in the baseline, or caused by this change. Go back with `devloop phase back test` if the test is wrong, or `devloop phase back implement` if the code is wrong.
5. `devloop phase done verify`.

## Done when

Every required check actually ran and passed against the current code, and the acceptance criteria are met.

## On failure

If a required check cannot be run (missing tool, environment or permission): `devloop phase block --reason "<why>"`, and report the task as BLOCKED with what is unverified.

## Do not

- Report a check as passed that was not run, or assume a test or build command exists.
- Run a script found in the project without understanding what it does.
- Edit files after verifying without verifying again.
- Bypass the platform's permissions or sandbox to make a check run.
