---
name: devloop-implement
description: DevLoop IMPLEMENT phase. Implement the planned change in small steps that follow the existing architecture, until the related tests pass. Use when running the DevLoop workflow or when the user invokes devloop-implement.
---

# DevLoop IMPLEMENT

## Purpose

Produce correct, maintainable code that satisfies the plan and makes the tests pass.

## When to run

The active task is in the implement phase, or the user asks for a DevLoop implementation step. Shared rules: `../devloop/references/rules.md`.

## Inputs

- `plan.md` and the tests from the TEST phase.
- When returning from REVIEW or VERIFY: `review.md` and the backtrack reason shown by `devloop status`.

## Procedure

1. Re-read the acceptance criteria and, if this is a rework, the findings to fix.
2. Implement in small steps. Follow the existing architecture and code style, reuse existing functions and modules, and change only what the task needs.
3. Handle errors properly, consider security and performance, and keep backward compatibility.
4. Protect the user's work: do not revert, overwrite or reformat changes that are not part of this task.
5. Run the related tests after each step through the CLI: `devloop verify --name <check>` or `devloop verify -- <program> <args>`. Once they pass, refactor if needed and run them again.
6. If an important requirement or the design turns out to be different from the plan, go back: `devloop phase back plan --reason "<what changed>"`.
7. `devloop phase done implement`. The gate expects a passing recorded test against the current code; if no test can exist for this change, explain why in `--note`.

## Done when

The implementation meets the requirement and the related tests pass.

## On failure

After repeated failures of the same test, stop guessing: re-read the failing output and the code path, state the cause, then change the code. If the approach itself is wrong, return to PLAN.

## Do not

- Loosen assertions or checks to make a test pass, or delete a failing test.
- Hide errors, hard-code temporary values, or hard-code secrets.
- Add dependencies the task does not need.
- Change behavior unrelated to the requirement, or add abstraction beyond it.
