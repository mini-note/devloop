---
name: devloop
description: Run the full DevLoop workflow (PLAN, TEST, IMPLEMENT, REVIEW, VERIFY, REMEMBER, IMPROVE) for a development or operations task such as a feature, bug fix, refactor, performance work, security fix, infrastructure change or incident. Use when the user asks for DevLoop, or when project instructions enable DevLoop auto-activation. Not for questions, code explanations or read-only lookups.
---

# DevLoop

## Purpose

Carry one task through all seven phases in a single request, with real verification and with knowledge kept for the next task.

## When to run

- The user invokes DevLoop, or project instructions carry the DevLoop auto-activation block and `devloop status` reports `activation: auto`.
- The request changes something: code, tests, configuration, infrastructure, or a running system.

Skip it for questions, explanations, learning and read-only lookups.

## Inputs

- The user's request.
- Shared rules: `references/rules.md` (read once).
- Project state from `devloop status` and git.

## Procedure

1. **Context.** Check `git status --short` and the branch, then run `devloop status`.
   - Not initialized: run `devloop init` and tell the user what it detected.
   - Disabled (`enabled: false` or activation `off`): stop using DevLoop, say so, work normally.
   - A task is already active: run `devloop resume --platform <p>`, compare its state with the git changes, and continue from its phase. If the user wants a different task, ask whether to finish or cancel the active one.
2. **Memory.** Search `.devloop/memory.md` for entries relevant to this task (by heading and keyword). Do not load unrelated sections.
3. **Mode.** Classify the task type and risk, then choose the mode.

   | Mode | Use for |
   |---|---|
   | fast | typos, documentation, trivial UI changes, small low-risk bug fixes |
   | standard | features, enhancements, APIs, ordinary bug fixes, refactors (default) |
   | strict | authentication, authorization, security, payments, data integrity, concurrency, core business logic, database or infrastructure changes, incident response |

   The project's `default_mode` applies when nothing else decides. An explicit request from the user wins, except that a high-risk task is never run as fast: use the stricter mode and say why.
4. **Start.** `devloop start "<task in one sentence>" --mode <mode> --platform <p>`.
5. **Phases.** For each phase in order, load its skill through the platform's skill mechanism, or read `../devloop-<phase>/SKILL.md` next to this skill's directory. Do the phase, then record it with `devloop phase done <phase>`. Show the progress board the CLI prints. Do not ask the user for approval between phases.

   | Phase | fast | standard | strict |
   |---|---|---|---|
   | plan | one-line `--note`, no `plan.md` | `plan.md` | `plan.md` with impact analysis and rollback |
   | test | reuse existing tests or one check | tests first | plus integration, data-consistency or concurrency tests as relevant |
   | implement | minimal change | small steps | small steps |
   | review | self-review, one-line `--note` | independent reviewer | independent reviewer, mandatory |
   | verify | required checks | required checks | plus integration and post-change checks |
   | remember, improve | only when something is worth keeping | yes | yes, with follow-ups recorded |

   Going back:
   - Review finds a Critical or High issue: `devloop phase back implement --reason "<findings>"`.
   - Verification fails: `devloop phase back test` if the test is wrong, `back implement` if the code is wrong.
   - The requirement or scope changed materially: `devloop phase back plan`.
   - Any file changed after REVIEW passed, for example a fix made during VERIFY: `devloop phase back review` (or `back implement` when more work is needed).
   - IMPROVE changed code, tests or verification settings: `devloop phase back review` (once per task).
6. **Finish.** `devloop complete`. If it refuses, resolve what it lists.
7. **Report**, briefly: what was built, main changes, review result (independent or self), the verification that actually ran (from `devloop status`), new project knowledge, improvements applied or proposed, remaining problems and unverified items, final status.

### Strict mode for operations and incidents

Confirm the impact, form cause hypotheses, read the relevant logs, plan the recovery, verify stabilization, then prevent recurrence. In an emergency, stabilize the service first within the scope the user approved, and record every deferred check as a follow-up in `.devloop/improvements.md`.

## Done when

`devloop complete` succeeds and the final report is given.

## On failure

- A required check cannot be run: `devloop phase block --reason "<why>"` and report the task as BLOCKED, with what remains unverified.
- The retry limit is reached: the CLI blocks the task. Stop and report to the user; do not start a new task to get around it.
- The work is interrupted: the state is kept. `devloop resume` continues it later, on this platform or another.

## Do not

- Report a task as complete unless `devloop complete` succeeded.
- Classify a high-risk task as fast to skip checks.
- Call the workflow complete after running only single phase skills.
