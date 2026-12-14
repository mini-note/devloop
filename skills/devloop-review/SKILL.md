---
name: devloop-review
description: DevLoop REVIEW phase. Have the change reviewed from an independent viewpoint, record findings by severity, and send Critical or High issues back to implementation. Use when running the DevLoop workflow or when the user invokes devloop-review.
---

# DevLoop REVIEW

## Purpose

Examine the implemented change independently of the author's intent.

## When to run

The active task is in the review phase, or the user asks for a DevLoop review. Shared rules: `../devloop/references/rules.md`.

## Inputs

- The user requirement and the acceptance criteria in `plan.md`.
- The change: `git diff`, plus new files from `git status --short`.
- The surrounding code needed to judge the change.

## Procedure

1. Pick the review items that fit this change: correctness, requirement coverage, business logic, error handling, code quality, maintainability, security, performance, concurrency, data consistency, regressions, test sufficiency, needless complexity. Do not walk through all of them for form's sake.
2. Choose the reviewer.
   - Standard and strict mode: delegate to the independent `devloop-reviewer` subagent. Claude Code: the `devloop-reviewer` agent. Codex: spawn the `devloop_reviewer` custom agent. Antigravity: invoke the `devloop-reviewer` subagent. Give it the requirement, the acceptance criteria, how to see the diff, and the focus areas. Use one reviewer; do not repeat the same analysis in several agents.
   - The named reviewer cannot be spawned, but a general subagent can: spawn one and give it `references/reviewer.md` as its instructions. This still counts as independent.
   - Fast mode, or no subagent of any kind: review it yourself with fresh eyes and label the result a self-review.
3. Write `.devloop/runs/<task-id>/review.md`: the verdict, who reviewed (independent or self), and each issue with severity (Critical, High, Medium, Low), file location, problem, impact and fix direction. In fast mode a one-line result in `--note` replaces the file.
4. If a Critical or High issue is open: `devloop phase back implement --reason "<findings>"`, fix it in IMPLEMENT, then review the changed parts again.
5. Otherwise: `devloop phase done review --critical 0 --high 0 --reviewer independent|self`.

## Done when

No Critical or High issue remains unresolved, and the review result is recorded.

## On failure

In strict mode an independent review is required. If none is possible, do not finish the phase: `devloop phase block --reason "independent review unavailable"` and report it.

## Do not

- Let the reviewer modify production code; it returns findings and IMPLEMENT fixes them.
- Report a self-review as independent.
- Downgrade a severity to get through the gate.
