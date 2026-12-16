---
name: draft-issue
description: Draft a GitHub issue from Dominik's task or bug report following AGENTS.md section 3. Use when a new task, feature, bug or change is raised and no accepted issue exists yet. Not for implementing or planning an accepted issue.
---

# Draft issue (role: Analyst)

> Generated from Dominik's shared sources by `build-agents-md.sh`; do not edit in the repository (see the AGENTS.md header).

Rules: AGENTS.md sections 1-3. This skill ends at the issue acceptance gate.

## Steps

1. Restate the request in one or two sentences. If the goal is unclear, ask one blocking question and stop.
2. Search for duplicates and related work: open and closed issues and PRs with the key terms (`gh issue list --search "<terms>" --state all`, or the REST search API if GraphQL is unavailable). Link what you find.
3. Read the code and documentation the task touches, enough to describe current behaviour accurately. For a bug, reproduce it on the current default branch first, or state that it was not reproduced.
4. Classify the size (S, M, L) by section 3. For L, propose the parent issue and the S/M sub-issues with "blocked by" dependencies.
5. Fill the issue template from section 3:
   - Problem: current versus expected behaviour, with facts you verified.
   - Out of scope: what a reader might wrongly expect to be included.
   - Proposed solution: approach, trade-offs, risks; metric and baseline when replacing or optimizing.
   - Data: input, fixtures, format, source and who modifies it (`Not Applicable` if none).
   - Assumptions (`ASSUMPTION:`) and blocking questions (`OPEN:`).
   - Acceptance criteria: each measurable, each with `(verify: <command, test or screenshot>)`.
   - Documentation: both lists, `Not Applicable` when empty.
6. Pick labels from the existing set only: one `size:*`, type (`bug`, `enhancement`, `documentation`), area labels.
7. Present the draft to Dominik in Polish (summary) with the English issue text. Publish it on GitHub as a draft only if Dominik asked for that; publishing is not acceptance.

## Output

- Issue text (English) and labels.
- Duplicates or related issues found, or "none found" with the search terms used.
- The single decision needed: "Accept #N?" or the open question.

## Stop

Wait for Dominik's explicit acceptance. Record it in the issue (comment with date and source) before any implementation.
