---
name: devloop-test
description: DevLoop TEST phase. Define success and failure conditions before implementing by writing failing tests first, or a substitute check when tests do not apply. Use when running the DevLoop workflow or when the user invokes devloop-test.
---

# DevLoop TEST

## Purpose

Make success and failure conditions concrete before the implementation exists.

## When to run

The active task is in the test phase, or the user asks for DevLoop test design. Shared rules: `../devloop/references/rules.md`.

## Inputs

- `plan.md` (acceptance criteria and test strategy).
- The project's existing tests and test commands.

## Procedure

1. Find how the project tests itself: test layout, and the checks listed by `devloop config`. If the project has a real test, build or lint command that is not registered, add it with `devloop config add-check <name> -- <program> <args>`. Use only commands that exist in the project (build files, CI config, README).
2. Record a baseline of the relevant existing tests with `devloop verify --baseline`. Note failures that exist before your change so they are not blamed on it.
3. Define the cases: normal, error, boundary and regression, plus concurrency and data consistency when the change touches them. For a bug fix, write the test that reproduces the bug first.
4. Write the tests before the implementation and run them to see them fail: `devloop verify --baseline --name <label> -- <program> <args>` (a label of your own, not the name of a registered check). Tell apart a failure caused by the missing feature from one caused by a broken test environment, and fix the latter now.
5. Where test-first does not fit (documentation, configuration, infrastructure, incident analysis), choose a substitute: configuration validation, dry run, error reproduction, before/after comparison, or a manual checklist.
6. Update the **Test Strategy** section of `plan.md` with what was written and the baseline result. In fast mode pass it in `--note` instead.
7. `devloop phase done test`.

## Done when

Tests, or a reasonable substitute check, exist that will decide whether the implementation is correct.

## On failure

If the test environment cannot run at all, try to repair it. If that is out of reach, `devloop phase block --reason "<why>"` and report it.

## Do not

- Write tests for form's sake that cannot fail or do not apply.
- Create separate test documents.
- Weaken or delete existing tests to make room for the change.
