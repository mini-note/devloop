---
name: devloop-plan
description: DevLoop PLAN phase. Analyze the requirement and the existing system, then write a short plan with verifiable acceptance criteria before any code is changed. Use when running the DevLoop workflow or when the user invokes devloop-plan.
---

# DevLoop PLAN

## Purpose

Understand the requirement and the existing system well enough to choose a safe implementation direction.

## When to run

The active task is in the plan phase, or the user asks for a DevLoop plan. Shared rules: `../devloop/references/rules.md`.

## Inputs

- The user's request and anything they already specified.
- Project instructions, and the relevant entries of `.devloop/memory.md`.
- The code the change will touch.

## Procedure

1. Restate the requirement in one or two sentences. List assumptions instead of asking, unless a requirement or operational safety is truly unclear.
2. Check project instructions and relevant memory (decisions, pitfalls, conventions).
3. Read the related code, architecture and business logic until you can name the files and functions that change. Look for existing functions and modules to reuse.
4. Work out the impact: callers, data, API compatibility, configuration. In strict mode add operational impact and a rollback approach.
5. Write `.devloop/runs/<task-id>/plan.md`, filling the sections the CLI created:
   - **Goal** — the outcome.
   - **Scope** — what changes and what explicitly does not.
   - **Approach** — the direction and the files involved.
   - **Test Strategy** — which tests, or which substitute check when tests do not apply.
   - **Acceptance Criteria** — conditions that can be checked by running something.
   - **Risks** — risks, constraints, assumptions.

   Keep it short for simple work. In fast mode skip the file and pass the essence in `--note`.
6. `devloop phase done plan`.

## Done when

An implementation direction and verifiable acceptance criteria are written down.

## On failure

If something important cannot be decided, ask the user one focused question and run `devloop phase pause --reason "<question>"`.

## Do not

- Modify production code in this phase.
- Design new structures before understanding the existing ones.
- Plan abstractions or refactors the task does not need.
