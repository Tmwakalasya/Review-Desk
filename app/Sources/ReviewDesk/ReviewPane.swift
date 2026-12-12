import SwiftUI

/// The middle column: what was asked, what the agent says it did, the files,
/// and the decision.
struct ReviewPane: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var model = model
        Group {
            if let review = model.review, let round = model.round {
                // Size the scrollable area from the actual column. Long gate messages
                // must not push decision controls below the window's bottom edge.
                GeometryReader { geometry in
                    VStack(spacing: 0) {
                        ScrollView {
                            VStack(alignment: .leading, spacing: 20) {
                                ReviewHeader(review: review)
                                if model.hasEvidenceContext {
                                    Picker("Context", selection: $model.activeContextTab) {
                                        ForEach(ReviewContextTab.allCases, id: \.self) { tab in
                                            Text(tabLabel(tab)).tag(tab)
                                        }
                                    }
                                    .pickerStyle(.segmented)
                                    .labelsHidden()
                                    .controlSize(.small)
                                }
                                if model.activeContextTab == .evidence, let bundle = model.evidenceBundle {
                                    EvidenceContextView(bundle: bundle)
                                } else {
                                    if let bundle = model.evidenceBundle, model.hasEvidenceContext {
                                        EvidenceSummaryBanner(bundle: bundle)
                                    }
                                    if review.request != nil || !review.lookFor.isEmpty {
                                        RequestSection(review: review)
                                    }
                                    RoundSection(review: review, round: round)
                                    FilesSection(round: round)
                                    if !round.evidence.isEmpty {
                                        EvidenceSection(evidence: round.evidence)
                                    }
                                    let notableSignals = round.attention.filter { $0.level != .info }
                                    if !notableSignals.isEmpty {
                                        AttentionSection(signals: notableSignals)
                                    }
                                }
                            }
                            .padding(.horizontal, 18)
                            .padding(.top, 16)
                            .padding(.bottom, 24)
                        }
                        .frame(minHeight: 0, maxHeight: .infinity)
                        Divider()
                        DecisionBar(review: review, round: round)
                            .fixedSize(horizontal: false, vertical: true)
                            .layoutPriority(1)
                    }
                    .frame(width: geometry.size.width, height: geometry.size.height)
                }
            } else {
                Placeholder(
                    symbol: "tray",
                    text: model.reviews.isEmpty ? "Nothing to review" : "Select a review")
            }
        }
        .background(Theme.paper)
    }

    private func tabLabel(_ tab: ReviewContextTab) -> String {
        guard tab == .evidence, let bundle = model.evidenceBundle else { return tab.label }
        let findings = bundle.runs.flatMap(\.findings).count
        return findings > 0 ? "Evidence (\(findings))" : tab.label
    }
}

private struct AttentionSection: View {
    let signals: [AttentionSignal]

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Eyebrow(text: "Attention map", trailing: "advisory")
                Spacer()
                Image(systemName: "info.circle")
                    .foregroundStyle(Theme.tertiary)
                    .help("Rule-based cues only. They do not judge correctness or change review state.")
            }
            ForEach(signals) { signal in
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: signal.level.symbol)
                        .foregroundStyle(signal.level.color)
                        .frame(width: 16)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(signal.title)
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(Theme.ink)
                        Text(signal.detail)
                            .font(.system(size: 11.5))
                            .foregroundStyle(Theme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(9)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 7).fill(signal.level.softColor))
                .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(Theme.rule))
            }
        }
    }
}

extension AttentionLevel {
    var symbol: String {
        switch self {
        case .info: "info.circle.fill"
        case .caution: "exclamationmark.triangle.fill"
        case .high: "exclamationmark.octagon.fill"
        }
    }

    var color: Color {
        switch self {
        case .info: Theme.accent
        case .caution: Theme.amber
        case .high: Theme.red
        }
    }

    var softColor: Color {
        switch self {
        case .info: Theme.accentSoft
        case .caution: Theme.amberSoft
        case .high: Theme.redSoft
        }
    }
}

private struct ReviewHeader: View {
    let review: Review

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text("#\(review.id)")
                    .font(.system(size: 12, weight: .medium, design: .monospaced))
                    .foregroundStyle(Theme.tertiary)
                StatusPill(status: review.status)
                Spacer()
                Text("opened \(ago(review.createdAt))")
                    .font(.system(size: 11))
                    .foregroundStyle(Theme.tertiary)
            }
            Text(review.title)
                .font(.system(size: 18, weight: .semibold))
                .foregroundStyle(Theme.ink)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            FlowFacts(facts: facts)
        }
    }

    private var facts: [(String, String)] {
        var facts = [("folder", review.repoName)]
        if let branch = review.rounds.last?.branch { facts.append(("arrow.triangle.branch", branch)) }
        if let agent = review.agent { facts.append(("cpu", agent)) }
        return facts
    }
}

private struct FlowFacts: View {
    let facts: [(String, String)]

    var body: some View {
        // One row when it fits; otherwise one fact per line, never truncated.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { labels }
            VStack(alignment: .leading, spacing: 4) { labels }
        }
        .font(.system(size: 11.5))
        .foregroundStyle(Theme.secondary)
        .lineLimit(1)
    }

    private var labels: some View {
        ForEach(facts, id: \.1) { symbol, text in
            Label(text, systemImage: symbol)
                .labelStyle(FactLabelStyle())
                .fixedSize()
        }
    }
}

private struct FactLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 4) {
            configuration.icon.font(.system(size: 10)).foregroundStyle(Theme.tertiary)
            configuration.title
        }
    }
}

private struct RequestSection: View {
    let review: Review

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let request = review.request {
                VStack(alignment: .leading, spacing: 6) {
                    Eyebrow(text: "Request")
                    Text(request)
                        .font(.system(size: 13))
                        .foregroundStyle(Theme.ink)
                        .lineSpacing(2)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                        .padding(.leading, 10)
                        .overlay(alignment: .leading) {
                            RoundedRectangle(cornerRadius: 1).fill(Theme.accent).frame(width: 2)
                        }
                }
            }
            if !review.lookFor.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Eyebrow(text: "Look for")
                    ForEach(Array(review.lookFor.enumerated()), id: \.offset) { _, item in
                        HStack(alignment: .firstTextBaseline, spacing: 7) {
                            Image(systemName: "eye")
                                .font(.system(size: 9.5))
                                .foregroundStyle(Theme.tertiary)
                            Text(item)
                                .font(.system(size: 12.5))
                                .foregroundStyle(Theme.ink)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
        }
    }
}

private struct RoundSection: View {
    @Environment(AppModel.self) private var model
    let review: Review
    let round: Round

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Eyebrow(text: "Round \(round.info.number)", trailing: "· \(ago(round.info.submittedAt))")
                Spacer()
                if review.rounds.count > 1 { roundPicker }
            }
            if let digest = round.info.snapshotDigest {
                let short = String(digest.prefix(12))
                if let current = round.currentSnapshotDigest {
                    let matches = current == digest
                    Label(matches ? "Snapshot \(short) · matches working tree" : "Snapshot \(short) · working tree changed",
                          systemImage: matches ? "checkmark.circle" : "exclamationmark.triangle")
                        .font(.caption)
                        .foregroundStyle(matches ? Theme.tertiary : Theme.amber)
                        .help(matches ? "The working tree matches this round's captured snapshot." : "The working tree differs from this round's captured snapshot; submit a new round before approving.")
                } else {
                    Label("Snapshot \(short)", systemImage: "number")
                        .font(.caption)
                        .foregroundStyle(Theme.tertiary)
                        .help("Captured snapshot digest for this round.")
                }
            }
            if let summary = round.info.summary {
                Text(summary)
                    .font(.system(size: 12.5))
                    .foregroundStyle(Theme.secondary)
                    .lineSpacing(2)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            } else {
                Text("The agent left no summary for this round.")
                    .font(.system(size: 12.5))
                    .foregroundStyle(Theme.tertiary)
            }
            if let verdict = round.info.verdict, let at = round.info.verdictAt {
                Label(
                    verdict == .approved ? "You approved this round \(ago(at))" : "You requested changes \(ago(at))",
                    systemImage: verdict == .approved ? "checkmark.circle" : "arrow.uturn.backward.circle")
                    .font(.system(size: 11.5))
                    .foregroundStyle(verdict == .approved ? Theme.green : Theme.amber)
            }
            if let interdiff = model.interdiff {
                Toggle(isOn: Binding(get: { model.onlySinceLastRound }, set: { model.setOnlySinceLastRound($0) })) {
                    Text("Only changes since round \(interdiff.earlier)")
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.ink)
                }
                .toggleStyle(.switch)
                .controlSize(.mini)
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 6).fill(model.onlySinceLastRound ? Theme.accentSoft : Theme.raised))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.rule))
            }
            GeneralComments()
        }
    }

    private var roundPicker: some View {
        Picker("Round", selection: Binding(get: { model.selectedRound ?? 1 }, set: { model.choose(round: $0) })) {
            ForEach(review.rounds) { round in
                Text("\(round.number)").tag(round.number)
            }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .controlSize(.small)
        .fixedSize()
        .help("Show another round")
    }
}

/// Comments about the whole change, plus a way to add one.
private struct GeneralComments: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(model.earlierGeneralComments) { comment in
                CommentCard(comment: comment, canDelete: false, round: model.interdiff?.earlier)
            }
            ForEach(model.generalComments) { comment in
                CommentCard(comment: comment, canDelete: model.canComment)
            }
            if let draft = model.draft, draft.path == nil {
                Composer(anchor: "On the whole change")
            } else if model.canComment {
                Button {
                    model.startComment(path: nil)
                } label: {
                    Label("Comment on the whole change", systemImage: "text.bubble")
                }
                .buttonStyle(.quiet)
                .padding(.leading, -8)
            }
        }
    }
}

private struct EvidenceSection: View {
    let evidence: [Evidence]

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Eyebrow(text: "Checks", trailing: "\(evidence.count)")
            ForEach(evidence) { item in
                VStack(alignment: .leading, spacing: 5) {
                    HStack(spacing: 7) {
                        Image(systemName: item.verified ? "checkmark.seal.fill" : "exclamationmark.triangle.fill")
                            .foregroundStyle(item.verified ? Theme.green : Theme.amber)
                        Text(item.check)
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(Theme.ink)
                        Spacer()
                        Text(item.verified ? "Verified" : "Agent reported · unverified")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(item.verified ? Theme.green : Theme.amber)
                    }
                    HStack(spacing: 8) {
                        Text("\(item.provider) · \(item.result)")
                        Text(item.provenanceLabel)
                        if let run = item.runId { Text("run \(run)") }
                        Text("captured \(String(item.digest.prefix(12)))")
                        if item.stale { Text("stale").foregroundStyle(Theme.amber) }
                    }
                    .font(.system(size: 11))
                    .foregroundStyle(Theme.secondary)
                    .textSelection(.enabled)
                    HStack(spacing: 8) {
                        Text("started \(date(item.startedAt))")
                        Text("finished \(date(item.finishedAt))")
                    }
                    .font(.system(size: 10.5))
                    .foregroundStyle(Theme.tertiary)
                }
                .padding(10)
                .background(RoundedRectangle(cornerRadius: 7).fill(Theme.raised))
                .overlay(RoundedRectangle(cornerRadius: 7).strokeBorder(Theme.rule))
            }
        }
    }

    private func date(_ timestamp: Int64) -> String {
        Date(timeIntervalSince1970: TimeInterval(timestamp))
            .formatted(date: .abbreviated, time: .shortened)
    }
}

private struct FilesSection: View {
    @Environment(AppModel.self) private var model
    let round: Round

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Eyebrow(text: model.showingInterdiff ? "Changed since round \(model.interdiff?.earlier ?? 1)" : "Files",
                        trailing: "\(model.visiblePaths.count)")
                Spacer()
                if model.isLatestRound && !model.showingInterdiff {
                    let viewed = round.files.filter(\.viewed).count
                    Text("\(viewed) of \(round.files.count) viewed")
                        .font(.system(size: 11).monospacedDigit())
                        .foregroundStyle(Theme.tertiary)
                }
            }
            if model.visiblePaths.isEmpty {
                Text(model.showingInterdiff ? "No file changed since the previous round." : "No files in this round.")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.tertiary)
                    .padding(.vertical, 6)
            }
            VStack(spacing: 1) {
                ForEach(model.visiblePaths, id: \.self) { path in
                    FileRow(path: path, file: round.files.first { $0.path == path },
                            interdiff: model.showingInterdiff ? model.interdiff?.files.first { $0.path == path } : nil)
                }
            }
        }
    }
}

private struct FileRow: View {
    @Environment(AppModel.self) private var model
    let path: String
    let file: RoundFile?
    let interdiff: InterdiffFile?
    @State private var hovering = false

    var body: some View {
        let selected = model.selectedFile == path
        let comments = model.commentCount(for: path)
        HStack(spacing: 8) {
            if let change = file?.change {
                ChangeBadge(change: change)
            } else {
                ChangeBadge(change: .modified).opacity(0.4)
            }
            PathLabel(path: path, size: 11.5)
            Spacer(minLength: 4)
            if comments > 0 {
                Label("\(comments)", systemImage: "text.bubble.fill")
                    .labelStyle(FactLabelStyle())
                    .font(.system(size: 11, weight: .medium).monospacedDigit())
                    .foregroundStyle(Theme.accent)
            }
            if let interdiff {
                Text(interdiffLabel(interdiff))
                    .font(.system(size: 10.5))
                    .foregroundStyle(Theme.tertiary)
            } else if let file {
                let stats = DiffParser.stats(file.patch)
                LineStats(added: stats.added, removed: stats.removed)
            }
            if model.isLatestRound, let file {
                Button {
                    model.toggleViewed(path)
                } label: {
                    Image(systemName: file.viewed ? "checkmark.circle.fill" : "circle")
                        .font(.system(size: 12))
                        .foregroundStyle(file.viewed ? Theme.green : Theme.tertiary.opacity(hovering || selected ? 1 : 0.5))
                }
                .buttonStyle(.plain)
                .help(file.viewed ? "Mark as not viewed" : "Mark as viewed")
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(
            RoundedRectangle(cornerRadius: 6)
                .fill(selected ? Theme.accentSoft : hovering ? Theme.rule.opacity(0.5) : .clear))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .onTapGesture { model.selectFile(path) }
        .opacity(file?.viewed == true && !selected && interdiff == nil ? 0.6 : 1)
    }

    private func interdiffLabel(_ file: InterdiffFile) -> String {
        switch file.kind {
        case .changed: file.backToBase ? "reverted" : "changed"
        case .created: "new"
        case .removed: "removed"
        case .unreadable: "binary"
        }
    }
}

private struct DecisionBar: View {
    @Environment(AppModel.self) private var model
    let review: Review
    let round: Round

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(Theme.ink)
                Text(detail)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Theme.secondary)
            }
            .lineLimit(1)
            if model.canDecide {
                if let gate = model.evidenceBundle?.approval, gate.enforced {
                    Button {
                        if model.hasEvidenceContext { model.activeContextTab = .evidence }
                    } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            Label(gate.blocked ? "Approval blocked" : "Approval policy passed",
                                  systemImage: gate.blocked ? "lock.fill" : "checkmark.shield")
                                .font(.system(size: 12.5, weight: .semibold))
                                .foregroundStyle(gate.blocked ? Theme.red : Theme.green)
                            Text(gate.message)
                                .font(.system(size: 11.5))
                                .foregroundStyle(Theme.ink)
                                .lineLimit(3)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                        .background(RoundedRectangle(cornerRadius: 8).fill(gate.blocked ? Theme.redSoft : Theme.greenSoft))
                    }
                    .buttonStyle(.plain)
                    .help(gate.message)
                }
                HStack(spacing: 8) {
                    Button { model.decide(.changesRequested) } label: {
                        Text("Request changes").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.secondary)
                    .disabled(!model.canRequestChanges)
                    .help(model.canRequestChanges ? "Send your comments to the agent (⇧⌘R)" : "Add a comment first")
                    Button { model.decide(.approved) } label: {
                        Text("Approve").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.primary)
                    .disabled(!model.canApprove)
                    .help(model.canApprove ? "Accept this round (⇧⌘A)" : (model.isTutorial ? "In the tutorial, request a fix before approving" : model.evidenceBundle?.approval.message ?? "Waiting for evidence"))
                }
                .lineLimit(1)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(Theme.paper)
    }

    private var title: String {
        if !model.isLatestRound { return "Viewing round \(round.info.number) of \(review.latestNumber)" }
        switch review.status {
        case .needsReview:
            let count = round.comments.count
            return count == 0 ? "No comments yet" : "\(count) \(count == 1 ? "comment" : "comments") on round \(round.info.number)"
        case .changesRequested:
            return "Sent to the agent \(round.info.verdictAt.map(ago) ?? "")"
        case .approved:
            return "Approved \(round.info.verdictAt.map(ago) ?? "")"
        case .closed:
            return "Closed \(review.closedAt.map(ago) ?? "")"
        }
    }

    private var detail: String {
        if !model.isLatestRound { return "Decisions apply to the latest round." }
        switch review.status {
        case .needsReview:
            if model.evidenceBundle?.approval.blocked == true {
                return round.comments.isEmpty ? "Add a comment to request a fix." : "Request changes sends comments to the agent."
            }
            return round.comments.isEmpty ? "Comment on lines, or approve as is." : "Request changes sends them to the agent."
        case .changesRequested: return "Waiting for round \(round.info.number + 1)."
        case .approved: return "The agent can finish up."
        case .closed: return "No further rounds."
        }
    }
}

private struct EvidenceSummaryBanner: View {
    @Environment(AppModel.self) private var model
    let bundle: RoundEvidenceBundle

    var body: some View {
        let findings = bundle.runs.flatMap(\.findings)
        let critical = findings.filter { $0.severity == .critical }.count
        let warning = findings.filter { $0.severity == .warning }.count
        let incomplete = bundle.runs.contains { $0.status != .completed } || bundle.runs.isEmpty

        Button {
            model.activeContextTab = .evidence
        } label: {
            HStack(spacing: 8) {
                Image(systemName: critical > 0 ? "exclamationmark.shield.fill" : warning > 0 ? "exclamationmark.triangle.fill" : "shield.lefthalf.filled")
                    .font(.system(size: 13))
                    .foregroundStyle(critical > 0 ? Theme.red : warning > 0 ? Theme.amber : Theme.accent)
                VStack(alignment: .leading, spacing: 2) {
                    Text(headline(critical: critical, warning: warning, total: findings.count, incomplete: incomplete))
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(Theme.ink)
                    Text(subline)
                        .font(.system(size: 11))
                        .foregroundStyle(Theme.secondary)
                        .lineLimit(1)
                }
                Spacer()
                Image(systemName: "chevron.right")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(Theme.tertiary)
            }
            .padding(10)
            .background(RoundedRectangle(cornerRadius: 8).fill(critical > 0 ? Theme.redSoft : warning > 0 ? Theme.amberSoft : Theme.raised))
            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Theme.rule))
        }
        .buttonStyle(.plain)
    }

    private func headline(critical: Int, warning: Int, total: Int, incomplete: Bool) -> String {
        if !bundle.snapshotVerified { return "Unverified snapshot · resubmit to scan" }
        if bundle.pending { return "Scan pending · previous results may be stale" }
        if critical > 0 { return "\(critical) critical dependency \(critical == 1 ? "finding" : "findings")" }
        if warning > 0 { return "\(warning) dependency \(warning == 1 ? "warning" : "warnings")" }
        if total > 0 { return "\(total) informational \(total == 1 ? "note" : "notes")" }
        if incomplete { return "Dependency manifests changed · scan incomplete" }
        return "Dependency checks passed"
    }

    private var subline: String {
        if let first = bundle.runs.first {
            switch first.status {
            case .skippedOfflinePolicy: return "Skipped: offline policy active"
            case .unavailable: return "Deadcheck binary not found"
            case .failed, .timedOut: return "Scan did not complete"
            case .partial: return "Partial coverage · view Evidence tab"
            case .completed: return "View coverage & findings in Evidence"
            }
        }
        return "Open Evidence tab to run dependency checks"
    }
}

private struct EvidenceContextView: View {
    @Environment(AppModel.self) private var model
    let bundle: RoundEvidenceBundle

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .center) {
                VStack(alignment: .leading, spacing: 3) {
                    Eyebrow(text: "Snapshot binding")
                    Text(bundle.snapshotDigest.map { shortID($0.replacingOccurrences(of: "sha256:", with: "")) } ?? "Legacy round (no digest)")
                        .font(Theme.codeSmall)
                        .foregroundStyle(Theme.secondary)
                }
                Spacer()
                Button {
                    model.runEvidence()
                } label: {
                    if model.isRunningEvidence {
                        HStack(spacing: 6) {
                            ProgressView().controlSize(.small)
                            Text("Scanning…")
                        }
                    } else {
                        Label("Re-run checks", systemImage: "arrow.clockwise")
                    }
                }
                .buttonStyle(.secondary)
                .disabled(model.isRunningEvidence || !bundle.snapshotVerified)
            }

            if !bundle.snapshotVerified {
                Text("This round lacks verified scan inputs. Submit a new round. Earlier findings are for reference only.")
                    .font(.callout).foregroundStyle(Theme.amber)
            } else if bundle.pending {
                Text("Scan pending. Earlier results are historical. Retry if the scan was interrupted.")
                    .font(.callout).foregroundStyle(Theme.amber)
            }

            if bundle.snapshotVerified && !bundle.networkDecision.allowed {
                VStack(alignment: .leading, spacing: 8) {
                    Label(
                        bundle.networkDecision.enforcedOfflineByRepo
                            ? "Offline-only enforced by .review-desk.toml"
                            : "Network lookups disabled",
                        systemImage: "wifi.slash"
                    )
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Theme.amber)
                    Text(bundle.networkDecision.reason)
                        .font(.system(size: 11.5))
                        .foregroundStyle(Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    if !bundle.networkDecision.enforcedOfflineByRepo {
                        Text("Deadcheck sends package names and versions, including private and development packages, to public registries and OSV. Policy comparisons can include base versions.")
                            .font(.system(size: 11.5)).foregroundStyle(Theme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                        Button("Allow once and scan") {
                            model.runEvidence(allowNetworkOverride: true)
                        }
                        .buttonStyle(.primary)
                        .disabled(model.isRunningEvidence)
                    }
                }
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 8).fill(Theme.amberSoft))
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Theme.rule))
            }

            if bundle.runs.isEmpty {
                Text("No evidence runs recorded for this round yet.")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.tertiary)
            }

            ForEach(bundle.runs) { run in
                ProviderRunCard(run: run)
            }

            let allFindings = bundle.runs.flatMap(\.findings)
            if !allFindings.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    Eyebrow(text: "Findings", trailing: "\(allFindings.count)")
                    ForEach(allFindings) { finding in
                        FindingCard(finding: finding)
                    }
                }
            }
        }
    }
}

private struct ProviderRunCard: View {
    let run: EvidenceRunRecord

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text(run.providerId)
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(Theme.ink)
                if let version = run.providerVersion {
                    Text(version)
                        .font(Theme.codeSmall)
                        .foregroundStyle(Theme.tertiary)
                }
                Spacer()
                Text(statusLabel)
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(statusColor.0)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2)
                    .background(Capsule().fill(statusColor.1))
            }
            HStack(spacing: 10) {
                Label(run.networkUsed ? "Package metadata lookup" : "Offline", systemImage: run.networkUsed ? "network" : "lock.shield")
                if let ms = run.durationMs {
                    Text("· \(ms) ms").monospacedDigit()
                }
                Text(run.digestMatches ? "· Snapshot verified" : "· Snapshot mismatch")
                    .foregroundStyle(run.digestMatches ? Theme.green : Theme.amber)
            }
            .font(.system(size: 11))
            .foregroundStyle(Theme.secondary)

            ForEach(Array(run.warnings.prefix(5).enumerated()), id: \.offset) { _, warning in
                Text(warning).font(.system(size: 11.5)).foregroundStyle(Theme.amber)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !run.coverage.isEmpty {
                Divider()
                VStack(alignment: .leading, spacing: 5) {
                    ForEach(run.coverage) { cov in
                        HStack(alignment: .firstTextBaseline, spacing: 6) {
                            Image(systemName: coverageIcon(cov.status))
                                .font(.system(size: 10))
                                .foregroundStyle(coverageColor(cov.status))
                            VStack(alignment: .leading, spacing: 1) {
                                HStack(spacing: 4) {
                                    Text(cov.scope).font(Theme.codeSmall).foregroundStyle(Theme.ink)
                                    Text("[\(cov.checkType)]").font(.system(size: 10.5)).foregroundStyle(Theme.tertiary)
                                    Spacer()
                                    Text(cov.status.rawValue)
                                        .font(.system(size: 10.5, weight: .medium))
                                        .foregroundStyle(coverageColor(cov.status))
                                }
                                if let reason = cov.reason {
                                    Text(reason)
                                        .font(.system(size: 10.5))
                                        .foregroundStyle(Theme.secondary)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }
                        }
                    }
                }
            }
        }
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 8).fill(Theme.raised))
        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Theme.rule))
    }

    private var statusLabel: String {
        switch run.status {
        case .completed: "Completed"
        case .partial: "Partial"
        case .failed: "Failed"
        case .timedOut: "Timed out"
        case .unavailable: "Unavailable"
        case .skippedOfflinePolicy: "Skipped (offline)"
        }
    }

    private var statusColor: (Color, Color) {
        switch run.status {
        case .completed: (Theme.green, Theme.greenSoft)
        case .partial, .skippedOfflinePolicy: (Theme.amber, Theme.amberSoft)
        case .failed, .timedOut, .unavailable: (Theme.red, Theme.redSoft)
        }
    }

    private func coverageIcon(_ status: CoverageStatus) -> String {
        switch status {
        case .complete: "checkmark.circle.fill"
        case .partial, .skipped: "exclamationmark.circle"
        case .unsupported: "minus.circle"
        case .failed: "xmark.circle.fill"
        }
    }

    private func coverageColor(_ status: CoverageStatus) -> Color {
        switch status {
        case .complete: Theme.green
        case .partial, .skipped: Theme.amber
        case .unsupported: Theme.tertiary
        case .failed: Theme.red
        }
    }
}

private struct FindingCard: View {
    @Environment(AppModel.self) private var model
    let finding: EvidenceFinding

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(finding.severity.rawValue.uppercased())
                    .font(.system(size: 9.5, weight: .bold))
                    .foregroundStyle(severityColors.0)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 2)
                    .background(RoundedRectangle(cornerRadius: 4).fill(severityColors.1))
                Text(finding.title)
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Theme.ink)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let description = finding.description {
                Text(description)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 8) {
                if let file = finding.filePath {
                    Button {
                        model.selectFile(file)
                    } label: {
                        Text(finding.line.map { "\(file):\($0)" } ?? file)
                            .font(Theme.codeSmall)
                            .foregroundStyle(Theme.accent)
                    }
                    .buttonStyle(.plain)
                }
                if let fixed = finding.suggestedVersion {
                    Text("Fix: \(fixed)")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(Theme.green)
                }
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 8).fill(Theme.raised))
        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Theme.rule))
    }

    private var severityColors: (Color, Color) {
        switch finding.severity {
        case .critical: (Theme.red, Theme.redSoft)
        case .warning: (Theme.amber, Theme.amberSoft)
        case .info: (Theme.secondary, Theme.rule)
        }
    }
}
