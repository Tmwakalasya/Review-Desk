# Risk / attention map

Review Desk exposes a small, rule-based attention map on each round. It is an
advisory reading aid for the human reviewer, available in the round API, CLI
`show`, MCP status responses, and the Mac app.

Signals currently cover:

- a changed or unavailable current snapshot;
- files not marked as viewed;
- stale, unverified, missing, or reported-unsuccessful check evidence; and
- a round with no reviewer notes yet.

The rules describe observable review and evidence state. They do not infer code
correctness, security, test quality, reviewer intent, or tamper resistance.
“High” is only a prompt to inspect something sooner; it is not a verdict.
Evidence remains unverified unless a trusted integration marks it verified.
The map does not approve, reject, alter, erase, or trust anything, and it never
changes audit history or review state.

The map is intentionally conservative: an absent signal is not proof that a
change is safe, complete, or fully reviewed. Thresholds and result labels are
simple conventions, so reviewers should inspect the exact snapshot, diff, and
evidence details before deciding.
