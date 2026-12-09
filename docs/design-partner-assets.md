# RD-N12 Design-Partner Assets

These are approved internal drafts for outreach preparation. They do not
authorize sending outreach, incentives, billing, data collection, or public
claims.

## Screener

Invite people who meet all of these conditions:

- They use Claude Code, Codex, or another coding agent at least weekly.
- They have recently reviewed agent-generated code in a real repository.
- They personally make or participate in the human approval decision.
- They can run the signed Review Desk Mac app locally.
- They can show a representative workflow without sharing source, credentials,
  private diffs, filenames, repository names, or confidential comments.

Prioritize people who handle several agent changes per week, review multiple
rounds, or worry about approving a revision different from the one they saw.

Exclude people seeking a generic AI code-review bot, people unable to run the
Mac app, and anyone who requires Review Desk to upload source by default.

## Outreach draft

Subject: Paid design-partner study for reviewing coding-agent work

We are looking for a small group of developers who use coding agents and want
a tighter human review loop before code ships. Review Desk is a local-first
workspace where an agent submits work, a person reviews the exact snapshot,
sends feedback, and approves or requests another round.

The study involves one short interview and an observed real review workflow.
We will focus on what saves time, what causes manual repair, and whether
digest-bound evidence and exact-revision checks are worth paying for. We will
not request repository access, source code, credentials, or private diffs.

This is a paid design-partner program, not a free-trial promise. Scope, price,
support, and any incentive will be confirmed before participation. Interested
participants should be able to use a signed Mac build and discuss a recent
agent-generated change.

## Interview and observation worksheet

### Before the session

- Participant consent recorded.
- Repository and personal data remain on the participant’s machine.
- App version and environment recorded without repository identifiers.
- Recent agent-generated task selected by participant.

### Baseline questions

1. What happens today when an agent says a change is ready?
2. Where do you inspect the change, and where do you send feedback?
3. What makes a second review slow or error-prone?
4. Have you ever approved the wrong revision or had to reconstruct what changed?
5. What would make this workflow worth paying for?

### Observe one complete loop

Record only event timestamps, outcome, repair steps, and participant comments:

- submit
- first reviewer action
- feedback or approval
- resubmit, if needed
- interdiff review
- final decision
- check/evidence inspection

Capture whether the participant understood the current digest, the evidence
provenance, and any stale-state warning without coaching.

### After the session

- Minutes from submission to first reviewer action.
- Minutes from first review to final decision.
- Number of rounds and manual repairs.
- Whether the participant completed the loop.
- Most valuable feature named spontaneously.
- Objections to the proposed paid design-partner offer.
- Explicit paid commitment, follow-up requested, or no interest.

## Offer hypothesis for founder approval

Start with one simple offer rather than a public pricing page:

- Individual/founder: $99–249 for three months.
- Small team: $250–1,000/month for a defined engagement.
- Includes onboarding, workflow configuration, evidence/GitHub-gate setup as
  available, direct support, and a scheduled findings review.
- Excludes unspecified custom development, guaranteed security/compliance
  outcomes, and hosted source storage by default.

These are test ranges, not final prices. Confirm price, duration, support
promise, payment method, refund terms, and participant data handling before any
offer is made.
