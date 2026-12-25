import SwiftUI

/// The middle column: what was asked, what the agent says it did, the files,
/// and the decision.
struct ReviewPane: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Group {
            if let review = model.review, let round = model.round {
                VStack(spacing: 0) {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 20) {
                            ReviewHeader(review: review, round: round)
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
                        .padding(.horizontal, 18)
                        .padding(.top, 16)
                        .padding(.bottom, 24)
                    }
                    Divider()
                    DecisionBar(review: review, round: round)
                }
            } else {
                Placeholder(
                    symbol: "tray",
                    text: model.reviews.isEmpty ? "Nothing to review" : "Select a review")
            }
        }
        .background(Theme.paper)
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
                .background(RoundedRectangle(cornerRadius: 5).fill(signal.level.softColor))
                .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(Theme.rule, lineWidth: 1))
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
    let round: Round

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
        if let branch = round.info.branch ?? review.rounds.last?.branch {
            facts.append(("arrow.triangle.branch", branch))
        }
        facts.append(("number", "base \(shortID(round.info.base))"))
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
                VStack(alignment: .leading, spacing: 5) {
                    Toggle(isOn: Binding(get: { model.onlySinceLastRound }, set: { model.setOnlySinceLastRound($0) })) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Changes since \(interdiff.shortBaselineLabel)")
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(Theme.ink)
                            if interdiff.cumulative {
                                Text("Cumulative across rounds \(interdiff.earlier + 1)–\(round.info.number) (includes unreviewed rounds)")
                                    .font(.system(size: 10.5))
                                    .foregroundStyle(Theme.secondary)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                    .toggleStyle(.switch)
                    .controlSize(.mini)
                    if interdiff.baseMoved {
                        Label("Base moved since round \(interdiff.earlier); some differences may come from the new base.", systemImage: "exclamationmark.triangle")
                            .font(.system(size: 10.5))
                            .foregroundStyle(Theme.amber)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 5).fill(model.onlySinceLastRound ? Theme.accentSoft : Theme.raised))
                .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(model.onlySinceLastRound ? Theme.accent.opacity(0.35) : Theme.rule, lineWidth: 1))
            }
            if model.showingInterdiff {
                Text("This comparison can omit changes from earlier rounds. Turn off Changes since \(model.interdiff?.shortBaselineLabel ?? "round 1") to review the full submission before approving.")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.secondary)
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
                .background(RoundedRectangle(cornerRadius: 5).fill(Theme.raised))
                .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(Theme.rule, lineWidth: 1))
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
    @State private var fileFilter = ""
    @State private var collapsedFolders: Set<String> = []

    var body: some View {
        let filesByPath = Dictionary(uniqueKeysWithValues: round.files.map { ($0.path, $0) })
        let interdiffByPath: [String: InterdiffFile] = model.showingInterdiff
            ? Dictionary(uniqueKeysWithValues: (model.interdiff?.files ?? []).map { ($0.path, $0) })
            : [:]
        let entries: [FileTreeEntry] = model.visiblePaths.map { path in
            let file = filesByPath[path]
            return FileTreeEntry(
                path: path,
                viewed: file?.viewed ?? false,
                commentCount: model.commentCount(for: path),
                isOmitted: file?.isDiffOmitted ?? false
            )
        }
        let hasDirs = FileTreeBuilder.hasDirectories(entries)
        let allFolders = hasDirs ? FileTreeBuilder.allFolderPaths(entries: entries) : Set<String>()
        let allCollapsed = !allFolders.isEmpty && allFolders.isSubset(of: collapsedFolders)
        let treeRows = FileTreeBuilder.build(
            entries: entries,
            filter: fileFilter,
            collapsedFolders: collapsedFolders
        )

        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Eyebrow(
                    text: model.showingInterdiff
                        ? "Changed since \(model.interdiff?.shortBaselineLabel ?? "round 1")"
                        : "Files",
                    trailing: "\(model.visiblePaths.count)"
                )
                Spacer()
                if hasDirs && fileFilter.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Button(allCollapsed ? "Expand" : "Collapse") {
                        collapsedFolders = allCollapsed ? [] : allFolders
                    }
                    .buttonStyle(.plain)
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(Theme.tertiary)
                    .help(allCollapsed ? "Expand all folders" : "Collapse all folders")
                }
                if model.isLatestRound && !model.showingInterdiff {
                    let viewed = round.files.filter(\.viewed).count
                    Text("\(viewed) of \(round.files.count) viewed")
                        .font(.system(size: 11).monospacedDigit())
                        .foregroundStyle(Theme.tertiary)
                }
            }
            if model.visiblePaths.count > 1 {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 10.5))
                        .foregroundStyle(Theme.tertiary)
                    TextField("Filter files…", text: $fileFilter)
                        .textFieldStyle(.plain)
                        .font(.system(size: 11.5))
                    if !fileFilter.isEmpty {
                        Button {
                            fileFilter = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(Theme.tertiary)
                        }
                        .buttonStyle(.plain)
                        .help("Clear file filter")
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(RoundedRectangle(cornerRadius: 5).fill(Theme.raised))
                .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(Theme.rule, lineWidth: 1))
            }
            if model.visiblePaths.isEmpty {
                Text(model.showingInterdiff ? "No file changed since \(model.interdiff?.shortBaselineLabel ?? "the earlier round")." : "No files in this round.")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.tertiary)
                    .padding(.vertical, 6)
            } else if treeRows.isEmpty {
                Text("No files match “\(fileFilter)”.")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.tertiary)
                    .padding(.vertical, 6)
            } else {
                VStack(spacing: 1) {
                    ForEach(treeRows) { row in
                        switch row {
                        case .folder(let folder):
                            FolderRow(folder: folder) {
                                if collapsedFolders.contains(folder.path) {
                                    collapsedFolders.remove(folder.path)
                                } else {
                                    collapsedFolders.insert(folder.path)
                                }
                            }
                        case .file(let fileNode):
                            FileRow(
                                path: fileNode.path,
                                displayName: fileNode.name,
                                depth: fileNode.depth,
                                file: filesByPath[fileNode.path],
                                interdiff: interdiffByPath[fileNode.path]
                            )
                        }
                    }
                }
            }
        }
        .onChange(of: model.selectedFile) { _, newPath in
            guard let newPath else { return }
            for ancestor in FileTreeBuilder.ancestorPaths(of: newPath) {
                collapsedFolders.remove(ancestor)
            }
        }
        .onChange(of: model.selectedReviewID) { _, _ in
            fileFilter = ""
            collapsedFolders = []
        }
    }
}

private struct FolderRow: View {
    let folder: FileTreeFolder
    let onToggle: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: onToggle) {
            HStack(spacing: 5) {
                Image(systemName: folder.isCollapsed ? "chevron.right" : "chevron.down")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(Theme.tertiary)
                    .frame(width: 11)
                Image(systemName: folder.isCollapsed ? "folder" : "folder.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(Theme.secondary)
                Text(folder.name)
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(Theme.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 4)
                if folder.omittedCount > 0 {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 10))
                        .foregroundStyle(Theme.amber)
                        .help("\(folder.omittedCount) file(s) with omitted diff in this folder")
                }
                if folder.commentCount > 0 && folder.isCollapsed {
                    Label("\(folder.commentCount)", systemImage: "text.bubble.fill")
                        .labelStyle(FactLabelStyle())
                        .font(.system(size: 10.5, weight: .medium).monospacedDigit())
                        .foregroundStyle(Theme.accent)
                }
                Text("\(folder.fileCount)")
                    .font(.system(size: 10.5).monospacedDigit())
                    .foregroundStyle(Theme.tertiary)
            }
            .padding(.leading, 6 + CGFloat(folder.depth) * 12)
            .padding(.trailing, 8)
            .padding(.vertical, 4)
            .background(
                RoundedRectangle(cornerRadius: 5)
                    .fill(hovering ? Theme.rule.opacity(0.45) : .clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

private struct FileRow: View {
    @Environment(AppModel.self) private var model
    let path: String
    let displayName: String
    let depth: Int
    let file: RoundFile?
    let interdiff: InterdiffFile?
    @State private var hovering = false

    var body: some View {
        let selected = model.selectedFile == path
        let comments = model.commentCount(for: path)
        HStack(spacing: 7) {
            if let change = file?.change {
                ChangeBadge(change: change)
            } else {
                ChangeBadge(change: .modified).opacity(0.4)
            }
            if depth > 0 {
                Text(displayName)
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(Theme.ink)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(path)
            } else {
                PathLabel(path: path, size: 11.5)
            }
            Spacer(minLength: 4)
            if file?.isDiffOmitted == true {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 10))
                    .foregroundStyle(Theme.amber)
                    .help(file?.notice ?? "Diff omitted; inspect directly in repository.")
            }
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
        .padding(.leading, 8 + CGFloat(depth) * 12)
        .padding(.trailing, 8)
        .padding(.vertical, 5.5)
        .background(
            RoundedRectangle(cornerRadius: 5)
                .fill(selected ? Theme.accentSoft : hovering ? Theme.rule.opacity(0.5) : .clear)
                .overlay(
                    RoundedRectangle(cornerRadius: 5)
                        .strokeBorder(selected ? Theme.accent.opacity(0.28) : .clear, lineWidth: 1)
                ))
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
        let omitted = round.omittedFiles
        VStack(alignment: .leading, spacing: 10) {
            if model.canDecide && !omitted.isEmpty {
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.amber)
                        .padding(.top, 1)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(omitted.count == 1 ? "1 file has an omitted or truncated diff" : "\(omitted.count) files have omitted or truncated diffs")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(Theme.ink)
                        Text("\(omittedSummary(omitted)) — inspect directly in the repository before approving.")
                            .font(.system(size: 11))
                            .foregroundStyle(Theme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 4)
                    if let first = omitted.first {
                        Button("Inspect") {
                            if model.showingInterdiff { model.setOnlySinceLastRound(false) }
                            model.selectFile(first.path)
                        }
                        .buttonStyle(.plain)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(Theme.amber)
                    }
                }
                .padding(9)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 5).fill(Theme.amberSoft))
                .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(Theme.amber.opacity(0.35), lineWidth: 1))
            }
            HStack(alignment: .center, spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(Theme.ink)
                    Text(detail)
                        .font(.system(size: 11.5))
                        .foregroundStyle(Theme.secondary)
                }
                .lineLimit(1)
                Spacer(minLength: 4)
                if !round.comments.isEmpty {
                    Button {
                        model.copyFeedback()
                    } label: {
                        Label("Copy feedback", systemImage: "doc.on.doc")
                            .font(.system(size: 11.5, weight: .medium))
                    }
                    .buttonStyle(.secondary)
                    .fixedSize()
                    .help("Copy round comments as Markdown for any coding agent (⌥⌘C)")
                }
            }
            if model.canDecide {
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
                    .help(model.canApprove ? "Accept this round (⇧⌘A)" : (model.showingInterdiff ? "Switch to the full diff before approving" : "In the tutorial, request a fix before approving"))
                }
                .lineLimit(1)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(Theme.paper)
    }

    private func omittedSummary(_ files: [RoundFile]) -> String {
        let names = files.prefix(2).map { URL(fileURLWithPath: $0.path).lastPathComponent }
        if files.count <= 2 {
            return names.joined(separator: ", ")
        }
        return "\(names.joined(separator: ", ")) +\(files.count - 2) more"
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
        case .needsReview: return round.comments.isEmpty ? "Comment on lines, or approve as is." : "Request changes sends them to the agent."
        case .changesRequested: return "Waiting for round \(round.info.number + 1)."
        case .approved: return "The agent can finish up."
        case .closed: return "No further rounds."
        }
    }
}
