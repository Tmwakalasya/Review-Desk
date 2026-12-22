# Paid tier market research and agent workstreams

_Research date: December 21, 2026. Pricing and plan details below were read from vendor pricing pages on that date and will change; re-check before publishing any price._

## Executive summary

Review Desk should stay **MIT-licensed and free for the local review loop** — desktop apps, CLI, MCP server, human-only approvals, snapshots, interdiff, comments, exports, and evidence. That is the trust foundation and the reason people will adopt it.

The paid tier should sell **coordination, governance, remote convenience, and support** that sit beside the free core rather than holding existing features hostage:

1. **Free / Community (MIT):** everything that runs locally today, on macOS, Windows, and Linux.
2. **Team (self-serve, per reviewer/month):** shared review queue, reviewer assignment, team policy/templates, audit/retention reports, GitHub/Slack notifications.
3. **Business / Enterprise (annual contract):** SSO/SAML, SCIM, self-hosted or air-gapped relay, compliance exports, SLA/support, security review, custom DPA/MSA.
4. **Paid design-partner pilot (validation step, not a permanent tier):** paid onboarding + early team workflow access for 5 commitments.

Do **not** meter or paywall local reviews: marginal server cost is near zero, metering would punish the behaviour the product encourages, and it would contradict the local-first promise. Do **not** resell model tokens; Review Desk orchestrates agents the user already pays for.

Before building billing, validate willingness to pay through the existing design-partner program (RD-N12 / #42): 15–20 interviews, 30+ real loops, and 5 paid commitments. Then RD-N13 (#40) can implement purchase/activation/renewal/cancellation/recovery with evidence.

## Market map

| Product | Model | Public pricing (Dec 21, 2026) | What they charge for | Takeaway for Review Desk |
| --- | --- | --- | --- | --- |
| **CodeRabbit** | AI PR review, cloud | Pay-per-review "Carrots" ($1 = 1 Carrot; Essentials 1/25 files, Advanced 3/50 files); legacy seats $30/$60/$90 per dev/mo ($24/$48/$72 annual); Enterprise custom; free OSS and limited free CLI | Review volume, security, triage, enterprise controls (SSO, audit logs) | Usage pricing is accepted for cloud compute; seats still exist in the market. Their Enterprise moat is controls, not the review button. |
| **Graphite** | Stacked PRs + AI review | Hobby free; Starter $20/user/mo; Team $40/user/mo (annual, 20% off); Enterprise custom | Team collaboration, unlimited AI review/chat, merge queue, analytics, SAML/audit/SIEM | Clear team ladder at $20/$40 per seat. Free personal tier drives adoption; team features carry the paid price. |
| **Greptile** | AI code review | Pro $1/credit pay-as-you-go; Core $100/mo for one dev with unlimited Lite reviews; Enterprise custom; free OSS/startup credits | Review depth credits, team analytics, self-host, SSO/RBAC, data residency | Solo plan around $100/mo is hard to justify for a local tool; enterprise pays for self-host and compliance. |
| **Qodo** | Multi-agent review / governance | Pro Team credit packs $30/$60/$240 per month ($0.015/credit, roughly $1.55 per review); Enterprise custom | Pooled credits, dashboard, Enterprise on-prem/air-gapped, BYOK, audit logs, SLA, MSA/DPA | Enterprise bundle = self-host + governance + legal/support. Their FAQ confirms no permanent free tier — an opening for Review Desk's free MIT core. |
| **GitHub Copilot** | Bundled AI coding + PR review | Free; Pro $10/user/mo; Pro+ $39; Max $100; code review included in paid plans | Bundled IDE + GitHub workflow + AI credits | Code review is becoming a checkbox inside larger subscriptions. Review Desk must differentiate on human-in-the-loop control, local privacy, and agent waiting loop — not on "AI comments". |
| **T3 Code (Theo / T3 Tools)** | Open-source agent control plane | Free/MIT; desktop downloads for macOS/Windows/Linux; "Nothing. We built T3 Code because..." | Not the core app; trust and distribution first | Reference model for open-source-first: MIT source, separate trademark/forks policy, no token resale, full-featured free app, explicit permission to fork. |

### Patterns

- **The category is crowded with AI reviewers** that run in the cloud on PRs and charge $10–$100 per user/month or ~$1–$1.55 per review. Review Desk is not another AI reviewer; it is the **human decision layer and waiting loop** for agents, working locally with the user's existing agent subscription.
- **Free tiers are standard** (Hobby, free OSS, limited CLI). A genuinely useful MIT core is table stakes, not a weakness.
- **Paid money sits in team workflow, governance, and enterprise controls**: SSO, audit logs, self-hosting, data residency, analytics, support/SLA.
- **Per-seat pricing for collaboration is normal** at roughly $20–$40 per developer/month for small teams, while per-review usage pricing appears where the vendor pays for model inference. Review Desk has no inference cost when it does not resell tokens.
- **Privacy is a wedge**: almost all competitors require uploading code or PR metadata to a cloud. A local-first product with optional encrypted/self-hosted team transport can charge security-conscious teams without asking them to upload source.

## Open-source-first model (T3 Code reference)

T3 Code's public README and site (accessed Dec 21, 2026) show a useful blueprint:

- Source is **MIT licensed**, with a separate **TRADEMARK.md / forks policy** that prevents confusing branded clones while explicitly allowing forks.
- The desktop app is **free on macOS, Windows, and Linux**, with no "what are you selling me?" bait-and-switch; the README says "Nothing" and explains the motivation is the best developer experience.
- It drives agents the user already subscribes to and **does not resell tokens**.
- The company keeps the right to build adjacent products later without taking away the core.

Applying that to Review Desk:

- Keep the Rust core, CLI, MCP server, and local desktop review loop **MIT forever**. If a future feature ships as a separate hosted/enterprise service, keep its boundaries clear and documented; never relicense existing MIT code or move an existing free feature behind a paywall.
- Add a **trademark and branding policy** (like T3 Code) so forks are welcome but cannot present themselves as official Review Desk builds. This protects paying customers and the brand without closing the code.
- Publish a plain-language **"Free vs Paid"** page early. State what is guaranteed free (human-only approval, local data, offline use, export) and what paid tiers add.
- Follow **no default telemetry, no account required for desktop, no code upload for cloud features unless the user explicitly opts in** — even paid features should preserve the local-first guarantee.

## Recommended packaging (hypotheses to validate)

### Free / Community — $0, MIT

Everything available locally today on macOS, Windows, and Linux:

- Unlimited local reviews, rounds, comments, snapshots, interdiff, range comments, line search, hunk navigation.
- CLI and agent-only MCP server, Claude Code Stop hook, AGENTS.md/CLAUDE.md setup.
- Human-only approvals, digest-bound approval verification, evidence import/check-approval CLI, JSON/HTML export.
- Optional local metrics, crash-free local storage, recovery/backups.
- No account, no seat limit, no review cap, no "Pro" badge nagging in the review flow.

### Team — target $25–$35 per reviewer/month (annual discount), or ~$199–$299/month per team up to 10

For 2–15 developer teams who want shared visibility without uploading code to an AI reviewer:

- Shared review queue across reviewers (#47) with assignment, requested-reviewer, and "waiting on me" views.
- Team-level policy/templates for `AGENTS.md`/`CLAUDE.md`, checklists, and review requirements.
- Audit trail + retention/export reports (CSV/JSON/HTML) for leads and compliance.
- GitHub/Slack notifications and exact-SHA approval gate reporting (building on RD-N08/RD-N09).
- Centralized license administration and priority support.

_Requires demand validation through #42 before building #47. Do not gate the single-user review loop behind Team._

### Business / Enterprise — custom annual (anchor $10k–$25k+/year, validate with procurement)

- SSO/SAML, SCIM, role-based access.
- Self-hosted relay / air-gapped deployment and data residency.
- Advanced audit logs, custom retention, DPA/MSA, security questionnaire support, SLA.
- Named onboarding and migration help.

_Only pursue after Team revenue or clear enterprise design-partner demand. Self-hosted/air-gapped is the highest-value enterprise ask in this category._

### Hosted convenience add-ons (validate separately)

- **Web companion / remote review** (priority before mobile): responsive browser access to the user's desktop-hosted review session over LAN/Tailscale or an opt-in relay. Free local desktop remains full-featured; hosted relay or managed web access can be a paid convenience (e.g., included in Team/Business or a $5–$10/month personal relay add-on). Keep source local unless encrypted end-to-end relay is built (#48).
- **Encrypted backup/sync** across machines: opt-in, end-to-end encrypted, no server-side code inspection. This is a convenience subscription, not a requirement for local use.
- **AI review assistant** (#50): only if customers ask and only with BYO-key/no-resale pricing; do not turn Review Desk into another cloud AI reviewer.

### Design-partner pilot (validation offer, not permanent pricing)

- Fixed-term paid pilot: suggested hypothesis $499–$1,500 one-time for a 4–6 week team onboarding and co-design engagement, or $199–$399/month for a small team; refundable/creditable toward annual if converted.
- Includes: assisted setup for the team, weekly feedback loop, early access to Team/relay features, priority support, and a written workflow report.
- Goal from RD-N12: 5 paid commitments before self-serve billing is approved. Collect real invoices/payment links manually first; do not build checkout until then.

## What must never be paywalled

- Human-only approval / verdict integrity and digest-bound snapshots.
- Local Git read-only safety, local SQLite storage, and data export/recovery.
- Core CLI, MCP server, and single-user review loop.
- Security fixes, platform updates, and accessibility fixes.
- Ability to run offline without an account or license server call.
- Export of the user's own data if a subscription lapses.

## Packaging rules and risks

- **License checks must not block local work.** Offline signed license files with a generous grace period; no mandatory phone-home; expired license degrades to Free, never locks the user out of their local reviews.
- **Keep the reviewer trusted.** Paid features must not introduce agent-reachable approval paths or weaken the human boundary.
- **Open-source trust is fragile.** Avoid open-core bait-and-switch, relicensing, CLA rug-pulls, or ads/telemetry; publish the free-vs-paid commitment and trademark policy before asking for money.
- **Small-team willingness to pay is unproven.** Solo developers may not pay for local tooling; team/enterprise governance and remote convenience are more likely budgets. Confirm with interviews before building.
- **Enterprise readiness is real work.** SSO, audit, DPAs, and support SLAs should be sold only when deliverable; don't advertise Enterprise controls that do not exist.
- **AI reviewer competition is price-anchored.** Don't compare on "AI review quality"; compare on local privacy, human control, agent-agnostic workflow, and no token resale. Consider positioning as "the review desk for agents you already pay for."

## Validation plan

1. **Interviews (15–20):** target solo agent users, 2–15 person product teams, and security-conscious/regulated teams. Screen for weekly agent use and current review process.
2. **Loop evidence (30+):** track whether the review loop becomes habitual before asking for payment (weekly active reviewers, rounds per review, time-to-decision, repeated use).
3. **Pricing tests:** after the product demo, ask segment-specific willingness to pay: $0, $10–$20/user, $25–$40/user, $500+ team/org, and which paid features they would actually use. Test the design-partner offer directly.
4. **Paid commitments (5):** collect payment/invoice for the pilot before writing billing code. Record segment, price, feature promised, and support expectation.
5. **Then and only then:** approve RD-N13 (#40) implementation with acceptance tests for purchase, activation, renewal, failure, cancellation, and recovery.

KPIs to define before experiments: design-partner offer acceptance rate, pilot-to-paid conversion, weekly active reviewers per team, reviews/rounds per week, seats per paying team, support hours per account, refund/churn reasons. Track them with the existing opt-in local metrics model (#39) or manual research notes; never add default telemetry.

## Agent workstreams

Each brief is scoped so a single agent can own it in parallel. All code/docs PRs target `dev`; never merge to `main`; do not build billing or gated features before founder approval from #42 evidence.

### PT-01 — Pricing and packaging researcher

- **Mission:** Turn the market map into a founder decision memo for the first paid offer.
- **Deliverables:** updated competitor pricing table with source dates; 2–3 packaging options with prices and guardrails; interview script and pricing-question guide; a one-page offer hypothesis for #42.
- **Acceptance:** options show what is free, what is paid, why, expected buyer, COGS, and what evidence would falsify each option. No claims presented as validated.
- **Depends on:** none (founder decides final terms).

### PT-02 — Open-source governance and trust

- **Mission:** Protect the MIT core while allowing a paid tier.
- **Deliverables:** `TRADEMARK.md` + forks policy inspired by T3 Code; `docs/pricing-commitments.md` ("Free vs Paid", no-relicensing and no-paywall-on-safety commitments); updates to README/LICENSE/CONTRIBUTING explaining contributions and trademarks; check no existing LICENSE promises are contradicted.
- **Acceptance:** legal-plain-language docs reviewed against repo; links from website/README; no code behavior changes.
- **Depends on:** founder approval of packaging principles.

### PT-03 — Website pricing and design-partner page

- **Mission:** Explain the open-source-first model and collect qualified design-partner applications without fake checkout.
- **Deliverables:** pricing/compare section or page on `docs/` with Free/Team/Enterprise hypotheses clearly marked "proposed" or "design partner"; honest FAQ ("what stays free", "where data lives", "no token resale"); CTA to apply for the design-partner program (email/mailto or GitHub discussion/form that actually works); accessibility and mobile pass.
- **Acceptance:** no non-functional "Buy" buttons; no public claim that billing exists; page can be enabled when founder chooses offer terms; JSON-LD/meta updated consistently.
- **Depends on:** PT-01 offer terms (draft can start from this doc).

### PT-04 — Design-partner program ops kit

- **Mission:** Make RD-N12 (#42) immediately executable by the founder.
- **Deliverables:** recruiter/outreach templates for 3 channels; screener; 45-minute interview script; observed-loop checklist; offer/invoice template; participant data handling and consent notes; tracker spreadsheet/markdown; weekly synthesis template.
- **Acceptance:** kit covers recruitment → interview → loop observation → paid offer → follow-up; no automated outreach without human approval; includes five-commitment scorecard.
- **Depends on:** founder selects cohort/offer terms.

### PT-05 — Entitlement architecture ADR (design only, no billing)

- **Mission:** Design offline-safe licensing for future paid features without compromising local-first or the human boundary.
- **Deliverables:** ADR covering license key format/signature verification, offline grace period, feature gating map (what is gated vs never gated), no-phone-home default, expiration/cancellation behavior degrading to Free, multi-device/team seat semantics, test matrix for purchase/renewal/failure/cancellation/recovery; threat model for bypass/tampering and what is server-side vs client-side.
- **Acceptance:** design review with security/human-boundary invariants checked; implementation ticket split for #40; **no billing or enforcement code merged** until #42 evidence approves it.
- **Depends on:** PT-01 / founder approval.

### PT-06 — Web companion / hosted relay design

- **Mission:** Advance the web version before mobile and define the likely paid convenience surface.
- **Deliverables:** ADR + threat model for a local-first web companion: desktop-hosted server bound to localhost/LAN/Tailscale, QR/pairing flow, short-lived tokens, TLS/relay options, read-only vs write scopes, revocation, no code upload by default, browser UI scope (inbox + round review + comments + verdict) built on existing JSON bridge endpoints; MVP milestone plan and out-of-scope list (no code editing, no approvals from unauthenticated devices, no cloud sync).
- **Acceptance:** security review passes against existing threat model; clear free vs paid split (local desktop free, managed relay/remote convenience optional paid); implementation only after MVP plan approved.
- **Depends on:** PT-01 (packaging), existing bridge/threat-model docs.

### PT-07 — Billing and license operations (blocked until 5 paid commitments)

- **Mission:** Implement RD-N13 (#40) acceptance criteria when founder unlocks it.
- **Deliverables:** merchant-of-record checkout (e.g., Paddle/Lemon Squeezy/Stripe comparison in ADR), license issuance/activation/renewal/failure/cancellation/recovery flows, customer portal link, tax/VAT handling, refund/cancellation policy hooks, integration with PT-05 entitlement verifier, privacy review (billing data never touches review content), end-to-end tests and runbook.
- **Acceptance:** all #40 criteria tested; offline core never blocked by billing outage; no secrets in repo; support runbook and refund path documented.
- **Depends on:** #42 five paid commitments + PT-05 ADR.

### PT-08 — Growth and pricing experiment analyst

- **Mission:** Instrument the design-partner pipeline and paid-tier experiments ethically.
- **Deliverables:** funnel definitions (application → interview → loop → offer → paid commitment → renewal), manual tracking template, optional opt-in local metrics additions only if privacy-safe, interview synthesis report after each cohort, pricing test readout with recommendation.
- **Acceptance:** no default telemetry, no code/path collection; every metric has a decision it informs; reports distinguish anecdotes from evidence.
- **Depends on:** PT-04 pipeline running.

### Suggested execution order

1. **Now:** PT-02 (trust docs), PT-03 (pricing/design-partner page using proposed offer), PT-04 (ops kit), PT-05 (ADR only), PT-06 (web companion ADR).
2. **Founder-led:** run #42 outreach and paid offers.
3. **After 5 paid commitments:** PT-07 billing + team features (#47/#40), pricing page goes live with real buy flow.
4. **Later / demand-gated:** cloud relay (#48), AI assistant (#50), more gates (#49).

## Sources

- CodeRabbit pricing: https://www.coderabbit.ai/pricing (accessed 2026-12-21)
- Graphite pricing: https://graphite.dev/pricing (accessed 2026-12-21)
- Greptile pricing: https://www.greptile.com/pricing (accessed 2026-12-21)
- Qodo pricing: https://www.qodo.ai/pricing/ (accessed 2026-12-21)
- GitHub Copilot plans: https://github.com/features/copilot/plans (accessed 2026-12-21)
- T3 Code README and site: https://github.com/pingdotgg/t3code and https://t3.codes (accessed 2026-12-21)
- Internal: `docs/readiness-2026-12-17.md`, issues #40 (RD-N13), #42 (RD-N12), #47 (RD-N19), #48 (RD-N20), #50 (RD-N21), #51 (ROADMAP)
