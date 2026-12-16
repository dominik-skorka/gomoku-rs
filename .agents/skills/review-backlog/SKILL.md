---
name: review-backlog
description: Review the open backlog and propose priorities, the next tasks and a roadmap draft for Dominik's decision (role Coordinator). Use when Dominik asks what to do next, asks for priorities or a roadmap, or when the current task is done and no next task is accepted.
---

# Review backlog (role: Coordinator)

> Generated from Dominik's shared sources by `build-agents-md.sh`; do not edit in the repository (see the AGENTS.md header).

Rules: AGENTS.md sections 1-3 and "Owner". The Coordinator proposes; only Dominik decides priorities and the roadmap.

## Steps

1. Read the live state: open issues and PRs with labels, sizes, "blocked by" relationships, milestones, last activity; issues closed or merged in the last 7 days (or since a date Dominik gives).
2. Check the WIP limit: one issue In Progress at a time (definition in AGENTS.md "Owner"). If one is already in progress, put it first and do not propose starting another.
3. Flag hygiene problems: duplicates, issues without size or acceptance criteria, stale issues (no activity for 30 days or more), blocked issues whose blocker is closed, open PRs without an issue.
4. Score candidate issues briefly on value, risk reduction, dependencies (what they unblock) and cost (size). State the facts behind each score; mark judgements as such.
5. Propose the next 3-5 issues in a table (issue, size, why now, depends on, risk), with one recommended next task.
6. If asked for a roadmap: group issues into initiatives or milestones for the coming period, in dependency order, and state what is deliberately left out.
7. Report to Dominik in Polish.

## Output

- Proposal table, hygiene findings, roadmap draft if requested.
- One question: "Which task next?" (with the recommended default) or "Accept the roadmap?".

## Stop

Do not change labels, milestones, priorities or issue state without Dominik's decision. After his decision, record it (issue comment or milestone) and hand over to `draft-issue` or `plan-task`.
