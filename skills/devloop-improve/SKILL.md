---
name: devloop-improve
description: DevLoop IMPROVE phase. Analyze the trial and error of this task and prevent its recurrence with a regression test, guide, checklist or check, or record a larger improvement in .devloop/improvements.md. Use when running the DevLoop workflow or when the user invokes devloop-improve.
---

# DevLoop IMPROVE

## Purpose

Turn this task's mistakes into something that stops them from happening again. REMEMBER records what was learned; IMPROVE changes how the work is done.

## When to run

The active task is in the improve phase, or the user asks for a DevLoop retrospective. Shared rules: `../devloop/references/rules.md`.

## Inputs

- The task's history: backtracks and retries from `devloop status`, failed checks in `verification.json`, findings in `review.md`.
- `.devloop/improvements.md`.

## Procedure

1. Look for friction in this task: repeated errors, the causes of test failures, review findings that keep recurring, checks that were missing, slow or wasteful steps, context that was loaded without need.
2. For each real problem, name the cause and a prevention: a regression test, a test helper, a development guide entry, a project checklist item, a lint or static-analysis rule, a verification command, an operations runbook, or a candidate improvement to a DevLoop skill.
3. Decide how to act.
   - Small, safe and directly related to this task: apply it only if `devloop config get auto_apply_minor_improvements` is `true` or the user asked for it.
   - Anything larger, and everything else: add an entry to `.devloop/improvements.md` with Problem, Cause, Improvement, Expected effect and Status (applied, deferred or proposed).
4. If you changed code, tests or verification settings: `devloop phase back review --reason "improve: <what changed>"`, then redo REVIEW and VERIFY. This loop is allowed once per task; after it, `devloop complete` refuses any further unreviewed change.
5. `devloop phase done improve --outcome applied|backlog|none`, with `--note` describing what was applied.

## Done when

An improvement was applied, a backlog entry was written, or it is recorded that nothing needed improving.

## On failure

If an improvement turns out to be bigger than expected, revert your attempt, record it in `improvements.md`, and finish with `--outcome backlog`.

## Do not

- Modify DevLoop's own skills, CLI, permissions or policies. Record the candidate and let the user approve it as separate work.
- Run the improvement loop more than once in a task.
- Make changes when nothing needs improving.
