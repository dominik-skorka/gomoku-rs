---
name: revert-change
description: Revert a merged change whose post-merge checks failed, reopen its issue and restart the fix (AGENTS.md section 5). Use when checks fail on the default branch after a merge, or when Dominik asks to revert a merged PR.
---

# Revert change (role: Integrator)

> Generated from Dominik's shared sources by `build-agents-md.sh`; do not edit in the repository (see the AGENTS.md header).

Rules: AGENTS.md sections 4 and 5.

## Steps

1. Confirm the failure on the merge commit: failing check, log excerpt, whether it also fails on a rerun of the previous commit (to rule out an unrelated or flaky cause). Report what you found before acting.
2. Create `revert/<issue>-<short-description>` from the current default branch and revert the squash commit (`git revert <merge-commit>`).
3. Open a PR titled `fix: revert "<original PR title>"` (Conventional Commits; the squash commit takes this title) with `Refs #N`, the failure evidence and the reason. It goes through all normal gates: `verify-change`, `independent-review` and Dominik's acceptance before `merge-pr`. There is no exception for reverts.
4. After the revert is merged and post-merge checks pass, reopen the issue with a comment that links the failure and the revert. Then check the WIP limit (AGENTS.md "Owner"): if no other issue is In Progress, start the comment with `Status: In Progress`; otherwise write no status and ask Dominik which issue to continue (he decides `Paused`).
5. Continue the fix on a new branch from the current default branch. Its first commit reverts the revert commit; then fix the cause and add a test that would have caught it.

## Output

- Failure evidence, revert PR link, reopened issue, next step.

## Stop

Never push a revert directly to the default branch, and never disable or skip a failing check to make it pass.
