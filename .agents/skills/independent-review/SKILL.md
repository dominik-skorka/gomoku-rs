---
name: independent-review
description: Independently review a PR in a fresh agent session with no implementation history (AGENTS.md section 6). Use when Dominik or the workflow asks for the review gate of a PR. Do not use in the session that implemented the change.
---

# Independent review (role: Reviewer)

> Generated from Dominik's shared sources by `build-agents-md.sh`; do not edit in the repository (see the AGENTS.md header).

Rules: AGENTS.md section 6 and the Project part (e.g. the engine review checklist).

## Preconditions

- This session did not implement the change. If it did, say so and stop; the gate needs a fresh session.
- Inputs: PR and issue numbers, head and target SHAs. Read the accepted plan and decisions from the issue yourself.

## Steps

1. Read the issue, acceptance criteria, plan and PR description. Do not rely on the implementer's conclusions.
2. Read the full diff (`git diff <target>...<head>`) and the surrounding code it affects.
3. Check correctness, interfaces, state and concurrency, security, regressions, test quality (independent oracles, no weakened assertions), performance risks, documentation lists and acceptance criteria.
4. Verify facts the change states about the repository (paths, commands, versions) against the repository itself.
5. Check that required checks passed on the head SHA and that the evidence supports each claim.
6. Write findings ordered by severity (Critical, High, Medium, Low). Each: file and line, concrete failure scenario, recommended fix. Only actionable defects introduced by the change; no style or speculation.
7. End with an explicit verdict: Approve or Request changes.

## Output

- The review report, posted as a PR comment if the environment allows, otherwise returned to Dominik.

## Stop

Do not edit, push or merge. After fixes, re-review only the changed part and report again.
