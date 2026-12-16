---
name: verify-change
description: Run and document final pre-merge verification of a PR in a fresh environment on a branch up to date with the target (AGENTS.md section 5). Use after implementation and again whenever the target branch or the PR head changes.
---

# Verify change (role: Tester)

> Generated from Dominik's shared sources by `build-agents-md.sh`; do not edit in the repository (see the AGENTS.md header).

Rules: AGENTS.md sections 5 and 7 and the Project part (required checks).

## Steps

1. Identify the PR head SHA and the current target branch SHA.
2. If the branch is behind the target, update it (merge the target into the branch; do not rewrite published history) and push. Verification always refers to the new head.
3. Read the required checks from the live ruleset and the workflows. Wait for every required check on the exact head SHA; a fresh CI runner counts as a fresh environment.
4. For each acceptance criterion, run or cite its verification method and record the result.
5. Record evidence in the PR body: head and target SHAs, environment, check names with results, workflow URLs, passed/failed/skipped counts where relevant. Mark anything not executed as `NOT RUN` with the reason.
6. On failure: report it with the log excerpt and hand back to `implement-task`. Never retry until green without understanding the failure, and never present a skipped or cancelled check as passed.

7. After the independent review verdict is Approve and its correctness findings are resolved, confirm the checks on the final head, mark the PR ready for review and ask Dominik to accept that head SHA.

## Output

- Evidence table in the PR and a short status for Dominik: ready for review, or what failed.

## Stop

Verification does not replace the independent review or Dominik's acceptance. Never mark the PR ready before the review verdict.
