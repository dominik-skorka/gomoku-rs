---
name: implement-task
description: Implement an accepted issue on a short-lived branch and open a Draft PR with evidence (AGENTS.md sections 4-5). Use when an issue is Ready (and, for M/L, its plan is accepted). Not for reviewing or merging.
---

# Implement task (role: Developer)

> Generated from Dominik's shared sources by `build-agents-md.sh`; do not edit in the repository (see the AGENTS.md header).

Rules: AGENTS.md sections 1, 4, 5, 7 and the Project part.

## Steps

0. Check the WIP limit using the In Progress definition in AGENTS.md "Owner". If another issue is In Progress, stop and ask Dominik. Otherwise comment `Status: In Progress` with the branch name on the issue.
1. Re-read the live issue, the accepted plan and decisions. Check `git status`, the current branch and recent changes; never overwrite others' work.
2. Update the default branch and create `<type>/<issue>-<short-description>` from it (from the integration branch only if the issue belongs to an approved one).
3. Bug: first add a deterministic regression test and show it failing on the unchanged code. Record the command and output.
4. Implement the smallest coherent change within the accepted scope. Out-of-scope ideas go to a new draft issue, not into this branch.
5. Add or update unit and contract tests, including boundaries and failure paths. Never weaken existing tests, assertions, seeds or sample sizes.
6. Update and create every document on the issue's two lists. Add newly discovered documentation needs to the issue.
7. Run focused tests locally, then the project's CI-equivalent commands (Project part) where the environment allows; otherwise report `NOT RUN` with the reason.
8. Commit with Conventional Commits. Push and open a Draft PR from the PR template: `Closes #N` (or `Refs #N` for a partial or integration PR), what changed, before/after when behaviour changes, evidence, checklist.
9. Hand over to `verify-change`.

## Output

- Draft PR link, head SHA, evidence so far, open items.

## Stop

Do not mark the PR ready, merge, or claim review. If the plan turns out wrong, stop and ask Dominik for a new decision.
