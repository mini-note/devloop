---
name: devloop-remember
description: DevLoop REMEMBER phase. Save reusable project knowledge learned during the task into .devloop/memory.md so the next task does not repeat the same investigation. Use when running the DevLoop workflow or when the user invokes devloop-remember.
---

# DevLoop REMEMBER

## Purpose

Keep the facts this task uncovered that a future task would otherwise have to rediscover.

## When to run

The active task is in the remember phase, or the user asks to record project knowledge. Shared rules: `../devloop/references/rules.md`.

## Inputs

- What was learned in this task: plan, review, verification results, dead ends.
- The current `.devloop/memory.md`.

## Procedure

1. List candidate knowledge: architecture, domain rules, project-specific conventions, important technical decisions, easy-to-repeat mistakes, approaches that failed and why, how to build and test, operational constraints, incident causes and fixes.
2. Keep an item only if it will be useful again, is not obvious from reading the code, and is not already recorded (search the file first).
3. If nothing qualifies, do not touch the file: `devloop phase done remember --note "nothing new: <reason>"`.
4. Otherwise edit `.devloop/memory.md` under the matching section (Architecture, Domain Rules, Development Conventions, Decisions, Pitfalls, Testing, Operations). For each item write the fact, whether it is confirmed or assumed, and its source (file, task id, or the check that showed it). Correct or remove entries that are outdated or wrong instead of adding a contradicting one.
5. `devloop phase done remember`.

## Done when

Reusable knowledge is recorded, or the reason nothing was saved is recorded.

## On failure

If `memory_enabled` is false, record the phase with `--note "memory disabled"`.

## Do not

- Store API keys, tokens, credentials or personal data.
- Store a one-off task report, or copy what the source code already says.
- Mix in knowledge from a different project.
