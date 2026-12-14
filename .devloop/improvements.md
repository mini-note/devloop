# Improvements

<!-- One entry per improvement:
## <title> (<task id>)
- Problem:
- Cause:
- Improvement:
- Expected effect:
- Status: applied | deferred | proposed
-->

## Required checks can be removed mid-task without trace (DEV-001, review M1)
- Problem: `config rm-check` during a task drops a failing or never-run check from the required set; the task then completes.
- Cause: the required set is read from config at evaluation time; nothing remembers what was required when the task started.
- Improvement: snapshot required check names in `state.json` at `start`; evidence reports a snapshot name that is no longer configured as a problem.
- Expected effect: weakening verification mid-task is refused by the gate instead of relying on the skill rules.
- Status: applied (DEV-002: `State.required_checks` snapshot; `seed_project_checks`)

## First project `add-check` silently replaces global checks (DEV-001, review M2)
- Problem: a project-level `verification_commands` list overrides the whole global list; the first `add-check` in a project hides every global check without saying so.
- Cause: per-key config merge, applied to a list.
- Improvement: when the project list does not exist yet, seed it from the global list and say so.
- Expected effect: following the `devloop-test` skill never drops globally required checks.
- Status: applied (DEV-002: `State.required_checks` snapshot; `seed_project_checks`)

## Independent review before the first release paid off (DEV-001)
- Problem: the bootstrap code passed 47 tests yet had two Critical defects (forged evidence by name, instruction file overwritten).
- Cause: tests were written from the implementer's model of the feature; nobody attacked the gates.
- Improvement: for changes to gates, evidence or file-writing code, give the reviewer the requirement list and ask for reproductions against the built binary, then turn each reproduction into a regression test first.
- Expected effect: gate holes are found before use rather than in it.
- Status: applied (58 integration tests; 29 of them regressions from review)

## Low findings left open (DEV-001, review L1)
- Problem: `AGENTS.md -> .git/config` style in-project links are edited; a dangling global instruction link is skipped silently; a forged manifest key inside DevLoop's own skill directory with a matching hash is removed; an outstanding ad-hoc failure is cleared by any command under the same label; one corrupt `state.json` fails every command.
- Cause: accepted trade-offs of a minimal implementation.
- Improvement: revisit if any of them is hit in real use.
- Expected effect: none until then.
- Status: deferred
