---
name: plan-task
description: Prepare the implementation plan for an accepted M or L issue (AGENTS.md section 2, gate 2). Use after the issue is accepted and before editing code. Not for S issues, which need no plan.
---

# Plan task (role: Architect)

> Generated from Dominik's shared sources by `build-agents-md.sh`; do not edit in the repository (see the AGENTS.md header).

Rules: AGENTS.md sections 2-4. This skill ends at the plan acceptance gate.

## Steps

1. Re-read the live issue, its comments and linked issues. Confirm it is accepted (Ready) and has no blocking `OPEN:` item.
2. Read the code paths involved and the relevant docs. Note interfaces and contracts the change must keep.
3. Write the plan in 2-4 points: what changes where, in which order, which tests prove each acceptance criterion.
4. If materially different approaches exist, compare them in a table (option, pros, cons, when to choose), recommend one and say why in one or two sentences.
5. List risks and how each is detected (test, benchmark, review focus).
6. For L: the sub-issue order and dependencies, whether an integration branch is proposed (section 4, optional, needs approval), and the ADR topics. An ADR states context, alternatives, decision, consequences and validation.
7. Post the plan as an issue comment and summarise it to Dominik in Polish.

## Output

- Plan comment in the issue (English).
- One question: which option, or "Accept the plan?".

## Stop

Do not edit code until Dominik accepts the plan. Record the accepted option in the issue.
