import AppKit
import SwiftUI

struct DiffRow: Identifiable, Hashable {
    enum Kind { case hunk, context, added, removed, note, gap }
    let id: Int
    let kind: Kind
    let old: Int64?
    let new: Int64?
    let text: String
    var hiddenLines: Int = 0
}

/// Turns a unified diff into rows with line numbers. Git's file headers are
/// dropped: the file header above the diff already says what they say.
enum DiffParser {
    static func rows(_ patch: String?) -> [DiffRow] {
        guard let patch else { return [] }
        var rows: [DiffRow] = []
        var old: Int64 = 0
        var new: Int64 = 0
        var inHunk = false
        for raw in patch.components(separatedBy: "\n") {
            let line = raw.hasSuffix("\r") ? String(raw.dropLast()) : raw
            if line.hasPrefix("@@ ") {
                let parts = line.split(separator: " ", maxSplits: 4)
                guard parts.count >= 4 else { continue }
                let oldRange = parts[1].dropFirst().split(separator: ",")
                let newRange = parts[2].dropFirst().split(separator: ",")
                old = Int64(oldRange.first ?? "") ?? 0
                new = Int64(newRange.first ?? "") ?? 0
                // An empty range names the line BEFORE the insertion point.
                if oldRange.last == "0" && oldRange.count == 2 { old += 1 }
                if newRange.last == "0" && newRange.count == 2 { new += 1 }
                inHunk = true
                let context = parts.count > 4 ? String(parts[4]) : ""
                rows.append(DiffRow(id: rows.count, kind: .hunk, old: old, new: new, text: hunkLabel(old: old, new: new, context: context)))
            } else if line.hasPrefix("diff --git ") {
                inHunk = false
            } else if inHunk, line.hasPrefix("+") {
                rows.append(DiffRow(id: rows.count, kind: .added, old: nil, new: new, text: code(line)))
                new += 1
            } else if inHunk, line.hasPrefix("-") {
                rows.append(DiffRow(id: rows.count, kind: .removed, old: old, new: nil, text: code(line)))
                old += 1
            } else if inHunk, line.hasPrefix(" ") {
                rows.append(DiffRow(id: rows.count, kind: .context, old: old, new: new, text: code(line)))
                old += 1
                new += 1
            } else if inHunk, line.hasPrefix("\\") {
                rows.append(DiffRow(id: rows.count, kind: .note, old: nil, new: nil, text: "No newline at end of file"))
            }
        }
        return rows
    }

    static func stats(_ patch: String?) -> (added: Int, removed: Int) {
        guard let patch else { return (0, 0) }
        var added = 0
        var removed = 0
        var inHunk = false
        for raw in patch.components(separatedBy: "\n") {
            if raw.hasPrefix("@@ ") {
                let parts = raw.split(separator: " ", maxSplits: 4)
                if parts.count >= 4 { inHunk = true }
            } else if raw.hasPrefix("diff --git ") {
                inHunk = false
            } else if inHunk, raw.hasPrefix("+") {
                added += 1
            } else if inHunk, raw.hasPrefix("-") {
                removed += 1
            }
        }
        return (added, removed)
    }

    private static func code(_ line: String) -> String {
        String(line.dropFirst()).replacingOccurrences(of: "\t", with: "    ")
    }

    private static func hunkLabel(old: Int64, new: Int64, context: String) -> String {
        // New and deleted files start at line 0 on their missing side.
        let place = old == new || old == 0 || new == 0 ? "Line \(max(old, new))" : "Line \(new), was \(old)"
        return context.isEmpty ? place : "\(place) · \(context)"
    }
}

/// The right column: one file's diff, with comments where they were left.
struct DiffPane: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Group {
            if let file = model.currentFile {
                FileDiff(file: file)
                    .id("\(model.selectedReviewID ?? 0)-\(model.selectedRound ?? 0)-\(model.showingInterdiff)-\(file.path)")
            } else if model.loaded && model.reviews.isEmpty {
                NoReviewsView()
            } else {
                Placeholder(symbol: "doc.text.magnifyingglass",
                            text: model.review == nil ? "Select a review" : "Select a file")
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.canvas)
    }
}

private let gutterWidth: CGFloat = 44
private let codeInset: CGFloat = gutterWidth * 2 + 18

private struct FileDiff: View {
    @Environment(AppModel.self) private var model
    @Environment(AppearanceSettings.self) private var appearance
    let file: FileContext
    @State private var highlighted: HighlightedFile?
    @State private var expanded: [Int: Int] = [:]
    @State private var showCollapsedDiff = false
    @State private var searchVisible = false
    @State private var searchQuery = ""
    @State private var activeMatchIndex = 0
    @State private var activeHunkID: Int?
    @State private var isSplitLayout = false
    @FocusState private var searchFocused: Bool

    var body: some View {
        @Bindable var appearance = appearance
        let stats = DiffParser.stats(file.patch)
        let isGeneratedOrLockfile = DiffParser.isGeneratedOrLockfile(file.path)
        let hasPatch = file.patch?.isEmpty == false
        let isCollapsed = isGeneratedOrLockfile && hasPatch && !showCollapsedDiff
        let rows = isCollapsed ? [] : DiffParser.contextualRows(file.patch, before: file.beforeText, after: file.afterText, expanded: expanded)
        let intraline: [Int: [WordDiff.Span]] = isCollapsed ? [:] : WordDiff.highlights(for: rows)
        let anchored = anchor(file.comments, to: rows)
        let hunkIDs = rows.filter { $0.kind == .hunk }.map(\.id)
        let matchIDs = (searchVisible && !isCollapsed) ? DiffParser.matchingRowIDs(query: searchQuery, in: rows) : []
        let matchSet = Set(matchIDs)
        let safeMatchIndex = matchIDs.isEmpty ? 0 : ((activeMatchIndex % matchIDs.count) + matchIDs.count) % matchIDs.count
        let activeMatchRowID: Int? = matchIDs.isEmpty ? nil : matchIDs[safeMatchIndex]

        ScrollViewReader { proxy in
            VStack(spacing: 0) {
                FileHeader(file: file, added: stats.added, removed: stats.removed)
                Divider()
                HStack(spacing: 10) {
                    Picker("Diff layout", selection: $appearance.diffLayout) {
                        ForEach(DiffLayout.allCases, id: \.self) { layout in Text(layout.label).tag(layout) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(width: 220)

                    if !isCollapsed && !hunkIDs.isEmpty {
                        HStack(spacing: 4) {
                            Text(hunkStatusText(hunkIDs: hunkIDs))
                                .font(.system(size: 11).monospacedDigit())
                                .foregroundStyle(Theme.secondary)
                                .padding(.leading, 4)
                            Button {
                                jumpHunk(by: -1, rows: rows, isCollapsed: false, proxy: proxy)
                            } label: {
                                Image(systemName: "chevron.up")
                                    .font(.system(size: 10, weight: .semibold))
                                    .frame(width: 20, height: 20)
                            }
                            .buttonStyle(.plain)
                            .foregroundStyle(Theme.secondary)
                            .help("Previous hunk (⌥⌘↑)")
                            .accessibilityLabel("Previous hunk")

                            Button {
                                jumpHunk(by: 1, rows: rows, isCollapsed: false, proxy: proxy)
                            } label: {
                                Image(systemName: "chevron.down")
                                    .font(.system(size: 10, weight: .semibold))
                                    .frame(width: 20, height: 20)
                            }
                            .buttonStyle(.plain)
                            .foregroundStyle(Theme.secondary)
                            .help("Next hunk (⌥⌘↓)")
                            .accessibilityLabel("Next hunk")
                        }
                        .padding(.horizontal, 4)
                        .padding(.vertical, 1)
                        .background(RoundedRectangle(cornerRadius: 5).fill(Theme.paper))
                        .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(Theme.rule))
                    }

                    if !isCollapsed {
                        Button {
                            if searchVisible {
                                closeSearch()
                            } else {
                                searchVisible = true
                                searchFocused = true
                            }
                        } label: {
                            Image(systemName: "magnifyingglass")
                                .font(.system(size: 11, weight: .medium))
                                .foregroundStyle(searchVisible ? Theme.accent : Theme.secondary)
                                .frame(width: 24, height: 22)
                                .background(RoundedRectangle(cornerRadius: 5).fill(searchVisible ? Theme.accentSoft : Theme.paper))
                                .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(searchVisible ? Theme.accent.opacity(0.45) : Theme.rule))
                        }
                        .buttonStyle(.plain)
                        .help("Find in diff (⌘F)")
                        .accessibilityLabel("Find in diff")
                    }

                    Spacer()

                    if isGeneratedOrLockfile && hasPatch && showCollapsedDiff {
                        Button("Hide diff") {
                            showCollapsedDiff = false
                            closeSearch()
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(Theme.secondary)
                    }

                    if !expanded.isEmpty && !isCollapsed {
                        Button("Collapse context") { expanded = [:] }
                            .buttonStyle(.plain).foregroundStyle(Theme.accent)
                    }
                }
                .font(.system(size: 11.5))
                .padding(.horizontal, 16).padding(.vertical, 8)
                Divider()
                if searchVisible && !isCollapsed {
                    searchBar(
                        matchIDs: matchIDs,
                        safeMatchIndex: safeMatchIndex,
                        rows: rows,
                        proxy: proxy
                    )
                    Divider()
                }
                if isCollapsed {
                    collapsedDiffView(stats: stats, anchored: anchored, rows: rows)
                } else {
                    GeometryReader { geometry in
                        let split = appearance.diffLayout == .sideBySide && geometry.size.width >= 720
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 0) {
                                if appearance.diffLayout == .sideBySide && !split {
                                    NoticeBanner(text: "Showing unified diff. Widen the diff pane to see both versions side by side.")
                                }
                                if split {
                                    HStack(spacing: 0) {
                                        Text(model.showingInterdiff ? splitEarlierHeader : "Before")
                                            .frame(maxWidth: .infinity, alignment: .leading)
                                        Text(model.showingInterdiff ? "Round \(model.selectedRound ?? 1)" : "After")
                                            .frame(maxWidth: .infinity, alignment: .leading)
                                    }
                                    .font(.system(size: 11, weight: .semibold))
                                    .foregroundStyle(Theme.secondary)
                                    .padding(.horizontal, gutterWidth).padding(.vertical, 8)
                                    .background(Theme.paper)
                                }
                                if let notice = file.notice {
                                    NoticeBanner(text: notice)
                                }
                                if appearance.syntaxHighlighting, highlighted?.input == file.syntaxInput, let failure = highlighted?.failure {
                                    NoticeBanner(text: failure)
                                }
                                if !anchored.loose.isEmpty || !anchored.earlierLoose.isEmpty || looseDraft(rows: rows) != nil {
                                    VStack(alignment: .leading, spacing: 8) {
                                        ForEach(anchored.earlierLoose) { comment in
                                            CommentCard(comment: comment, canDelete: false, place: place(of: comment), round: model.interdiff?.earlier, originalText: file.beforeText)
                                        }
                                        ForEach(anchored.loose) { comment in
                                            CommentCard(comment: comment, canDelete: model.canComment, place: place(of: comment), originalText: originalText(for: comment))
                                        }
                                        if let draft = looseDraft(rows: rows) {
                                            Composer(anchor: anchorLabel(draft))
                                        }
                                    }
                                    .padding(16)
                                }
                                if split {
                                    ForEach(DiffParser.pairs(rows)) { pair in
                                        if let heading = pair.heading {
                                            codeRow(heading, intraline: intraline, matchSet: matchSet, activeMatchRowID: activeMatchRowID)
                                                .id(heading.id)
                                        } else {
                                            HStack(alignment: .top, spacing: 0) {
                                                splitCell(pair.left, side: .old, intraline: intraline, matchSet: matchSet, activeMatchRowID: activeMatchRowID)
                                                splitCell(pair.right, side: .new, intraline: intraline, matchSet: matchSet, activeMatchRowID: activeMatchRowID)
                                            }
                                            .id(pair.id)
                                            .fixedSize(horizontal: false, vertical: true)
                                            .overlay { Rectangle().fill(Theme.rule).frame(width: 1) }
                                            ForEach(pair.rows) { row in
                                                annotations(row, anchored: anchored, rows: rows, split: true)
                                            }
                                        }
                                    }
                                } else {
                                    ForEach(rows) { row in
                                        codeRow(row, intraline: intraline, matchSet: matchSet, activeMatchRowID: activeMatchRowID)
                                            .id(row.id)
                                        annotations(row, anchored: anchored, rows: rows, split: false)
                                    }
                                }
                                if rows.isEmpty && file.notice == nil {
                                    Text("No textual changes.")
                                        .font(.system(size: 12))
                                        .foregroundStyle(Theme.tertiary)
                                        .padding(20)
                                }
                            }
                            .padding(.bottom, 60)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            // Rebuild layout-dependent annotations when switching
                            // modes; the draft itself remains owned by AppModel.
                            .id(split)
                        }
                        .defaultScrollAnchor(.topLeading, for: .alignment)
                        .onChange(of: split, initial: true) { _, newValue in
                            isSplitLayout = newValue
                        }
                    }
                }
            }
            .onChange(of: model.searchRequestToken) { _, _ in
                if isGeneratedOrLockfile && !showCollapsedDiff {
                    showCollapsedDiff = true
                }
                searchVisible = true
                searchFocused = true
            }
            .onChange(of: model.hunkJumpToken) { _, _ in
                jumpHunk(by: model.hunkJumpDelta, rows: rows, isCollapsed: isCollapsed, proxy: proxy)
            }
            .onChange(of: searchQuery) { _, _ in
                activeMatchIndex = 0
                let updatedMatches = searchVisible && !isCollapsed ? DiffParser.matchingRowIDs(query: searchQuery, in: rows) : []
                if let first = updatedMatches.first {
                    scrollToRow(first, rows: rows, anchor: .center, proxy: proxy)
                }
            }
        }
        .task(id: HighlightRequest(input: file.syntaxInput, enabled: appearance.syntaxHighlighting, collapsed: isCollapsed)) {
            highlighted = nil
            guard appearance.syntaxHighlighting, !isCollapsed else { return }
            let result = await SyntaxHighlighter.shared.highlight(file.syntaxInput)
            guard !Task.isCancelled else { return }
            highlighted = result
        }
    }

    private struct HighlightRequest: Equatable {
        let input: SyntaxInput
        let enabled: Bool
        let collapsed: Bool
    }

    @ViewBuilder
    private func searchBar(matchIDs: [Int], safeMatchIndex: Int, rows: [DiffRow], proxy: ScrollViewProxy) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 11.5))
                .foregroundStyle(Theme.tertiary)
            TextField("Find in diff…", text: $searchQuery)
                .textFieldStyle(.plain)
                .font(.system(size: 12))
                .focused($searchFocused)
                .onSubmit {
                    stepMatch(by: 1, matchIDs: matchIDs, safeMatchIndex: safeMatchIndex, rows: rows, proxy: proxy)
                }
                .onKeyPress(.escape) {
                    closeSearch()
                    return .handled
                }
                .onKeyPress(keys: [.return]) { press in
                    guard press.modifiers.contains(.shift) else { return .ignored }
                    stepMatch(by: -1, matchIDs: matchIDs, safeMatchIndex: safeMatchIndex, rows: rows, proxy: proxy)
                    return .handled
                }
            if !searchQuery.isEmpty {
                Text(matchIDs.isEmpty ? "No matches" : "\(safeMatchIndex + 1) of \(matchIDs.count)")
                    .font(.system(size: 11).monospacedDigit())
                    .foregroundStyle(matchIDs.isEmpty ? Theme.tertiary : Theme.secondary)
                    .fixedSize()
            }
            HStack(spacing: 2) {
                Button {
                    stepMatch(by: -1, matchIDs: matchIDs, safeMatchIndex: safeMatchIndex, rows: rows, proxy: proxy)
                } label: {
                    Image(systemName: "chevron.up")
                        .font(.system(size: 10, weight: .semibold))
                        .frame(width: 22, height: 22)
                }
                .buttonStyle(.plain)
                .foregroundStyle(matchIDs.isEmpty ? Theme.tertiary : Theme.secondary)
                .disabled(matchIDs.isEmpty)
                .help("Previous match (⇧↩)")
                .accessibilityLabel("Previous match")

                Button {
                    stepMatch(by: 1, matchIDs: matchIDs, safeMatchIndex: safeMatchIndex, rows: rows, proxy: proxy)
                } label: {
                    Image(systemName: "chevron.down")
                        .font(.system(size: 10, weight: .semibold))
                        .frame(width: 22, height: 22)
                }
                .buttonStyle(.plain)
                .foregroundStyle(matchIDs.isEmpty ? Theme.tertiary : Theme.secondary)
                .disabled(matchIDs.isEmpty)
                .help("Next match (↩)")
                .accessibilityLabel("Next match")
            }
            Button {
                closeSearch()
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .semibold))
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .foregroundStyle(Theme.tertiary)
            .help("Close search (Esc)")
            .accessibilityLabel("Close search")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
        .background(Theme.paper)
    }

    @ViewBuilder
    private func collapsedDiffView(stats: (added: Int, removed: Int), anchored: Anchored, rows: [DiffRow]) -> some View {
        ScrollView {
            VStack(spacing: 16) {
                if !anchored.loose.isEmpty || !anchored.earlierLoose.isEmpty || looseDraft(rows: rows) != nil {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(anchored.earlierLoose) { comment in
                            CommentCard(comment: comment, canDelete: false, place: place(of: comment), round: model.interdiff?.earlier, originalText: file.beforeText)
                        }
                        ForEach(anchored.loose) { comment in
                            CommentCard(comment: comment, canDelete: model.canComment, place: place(of: comment), originalText: originalText(for: comment))
                        }
                        if let draft = looseDraft(rows: rows) {
                            Composer(anchor: anchorLabel(draft))
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
                    .padding(.top, 16)
                }
                VStack(spacing: 12) {
                    Image(systemName: "doc.text")
                        .font(.system(size: 24, weight: .light))
                        .foregroundStyle(Theme.tertiary)
                    Text("Generated or lockfile collapsed")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(Theme.ink)
                    HStack(spacing: 6) {
                        LineStats(added: stats.added, removed: stats.removed)
                        Text("lines")
                            .font(.system(size: 11.5))
                            .foregroundStyle(Theme.secondary)
                    }
                    Button("Show diff") {
                        showCollapsedDiff = true
                    }
                    .buttonStyle(.secondary)
                    .padding(.top, 2)
                }
                .padding(.horizontal, 28)
                .padding(.vertical, 24)
                .background(RoundedRectangle(cornerRadius: 6).fill(Theme.paper))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.rule, lineWidth: 1))
                .padding(.top, 48)
            }
            .frame(maxWidth: .infinity)
            .padding(.bottom, 40)
        }
    }

    private func closeSearch() {
        searchVisible = false
        searchFocused = false
    }

    private func stepMatch(by delta: Int, matchIDs: [Int], safeMatchIndex: Int, rows: [DiffRow], proxy: ScrollViewProxy) {
        guard !matchIDs.isEmpty else { return }
        let nextIndex = ((safeMatchIndex + delta) % matchIDs.count + matchIDs.count) % matchIDs.count
        activeMatchIndex = nextIndex
        scrollToRow(matchIDs[nextIndex], rows: rows, anchor: .center, proxy: proxy)
    }

    private func jumpHunk(by delta: Int, rows: [DiffRow], isCollapsed: Bool, proxy: ScrollViewProxy) {
        if isCollapsed {
            showCollapsedDiff = true
            let expandedRows = DiffParser.contextualRows(file.patch, before: file.beforeText, after: file.afterText, expanded: expanded)
            guard let next = DiffParser.nextHunkID(in: expandedRows, current: nil, delta: delta) else { return }
            activeHunkID = next
            Task { @MainActor in
                await Task.yield()
                withAnimation(.easeInOut(duration: 0.15)) {
                    proxy.scrollTo(next, anchor: .top)
                }
            }
            return
        }
        guard let next = DiffParser.nextHunkID(in: rows, current: activeHunkID, delta: delta) else { return }
        activeHunkID = next
        withAnimation(.easeInOut(duration: 0.15)) {
            proxy.scrollTo(next, anchor: .top)
        }
    }

    private func scrollToRow(_ rowID: Int, rows: [DiffRow], anchor: UnitPoint, proxy: ScrollViewProxy) {
        let target: Int
        if isSplitLayout {
            let pairs = DiffParser.pairs(rows)
            target = pairs.first(where: { $0.heading?.id == rowID || $0.left?.id == rowID || $0.right?.id == rowID })?.id ?? rowID
        } else {
            target = rowID
        }
        withAnimation(.easeInOut(duration: 0.15)) {
            proxy.scrollTo(target, anchor: anchor)
        }
    }

    private func hunkStatusText(hunkIDs: [Int]) -> String {
        if let activeHunkID, let idx = hunkIDs.firstIndex(of: activeHunkID) {
            return "Hunk \(idx + 1)/\(hunkIDs.count)"
        }
        return hunkIDs.count == 1 ? "1 hunk" : "\(hunkIDs.count) hunks"
    }

    private func looseDraft(rows: [DiffRow]) -> Draft? {
        guard let draft = model.draft, draft.path == file.path, draftRow(draft, rows: rows) == nil else { return nil }
        return draft
    }

    private func isInDraftRange(_ row: DiffRow, displaySide: Side?) -> Bool {
        guard [.context, .added, .removed].contains(row.kind),
              let draft = model.draft,
              draft.path == file.path,
              let start = draft.line
        else { return false }
        let draftSide = draft.side ?? .new
        if let displaySide, displaySide != draftSide { return false }
        let end = max(start, draft.endLine ?? start)
        switch draftSide {
        case .old:
            guard row.kind != .added, let line = row.old else { return false }
            return line >= start && line <= end
        case .new:
            guard row.kind != .removed, let line = row.new else { return false }
            return line >= start && line <= end
        }
    }

    private func searchMatchState(for row: DiffRow, matchSet: Set<Int>, activeMatchRowID: Int?) -> SearchMatchState {
        guard searchVisible, !searchQuery.isEmpty else { return .none }
        if activeMatchRowID == row.id { return .active }
        if matchSet.contains(row.id) { return .match }
        return .none
    }

    private var splitEarlierHeader: String {
        guard let interdiff = model.interdiff else { return "Before" }
        return interdiff.baselineReason == .lastReviewed
            ? "Round \(interdiff.earlier) · last reviewed"
            : "Round \(interdiff.earlier)"
    }

    private func originalText(for comment: Comment) -> String? {
        comment.side == .old ? file.beforeText : file.afterText
    }

    @ViewBuilder
    private func codeRow(_ row: DiffRow, intraline: [Int: [WordDiff.Span]], matchSet: Set<Int>, activeMatchRowID: Int?) -> some View {
        if row.kind == .gap {
            HStack(spacing: 10) {
                Button {
                    expanded[row.id, default: 0] += min(20, row.hiddenLines)
                } label: {
                    Label("Show \(min(20, row.hiddenLines)) more lines", systemImage: "arrow.up.and.down")
                }
                .buttonStyle(.plain).foregroundStyle(Theme.accent)
                Text("\(row.hiddenLines) hidden").foregroundStyle(Theme.tertiary)
                Spacer()
            }
            .font(.system(size: 11.5))
            .padding(.horizontal, 16).padding(.vertical, 9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.paper)
        } else {
            DiffRowView(
                row: row,
                spans: spans(row),
                intralineSpans: intraline[row.id],
                commentSide: commentSide(for: row),
                onComment: { side, line, extendRange in
                    model.selectCommentLine(path: file.path, line: line, side: side, extendRange: extendRange)
                },
                isInDraftRange: isInDraftRange(row, displaySide: nil),
                searchMatch: searchMatchState(for: row, matchSet: matchSet, activeMatchRowID: activeMatchRowID),
                searchQuery: searchVisible ? searchQuery : "",
                isActiveHunk: row.kind == .hunk && row.id == activeHunkID
            )
        }
    }

    private func spans(_ row: DiffRow, side: Side? = nil) -> [SyntaxSpan]? {
        appearance.syntaxHighlighting && highlighted?.input == file.syntaxInput ? highlighted?.spans(for: row, side: side) : nil
    }

    @ViewBuilder
    private func splitCell(_ row: DiffRow?, side: Side, intraline: [Int: [WordDiff.Span]], matchSet: Set<Int>, activeMatchRowID: Int?) -> some View {
        if let row {
            let inDraft = isInDraftRange(row, displaySide: side)
            let matchState = searchMatchState(for: row, matchSet: matchSet, activeMatchRowID: activeMatchRowID)
            let cellBackground: Color = switch matchState {
            case .active: Theme.amberSoft
            case .match: inDraft ? Theme.accentSoft : Theme.amberSoft.opacity(0.45)
            case .none:
                inDraft ? Theme.accentSoft : (row.kind == .added ? Theme.addedRow : row.kind == .removed ? Theme.removedRow : Theme.canvas)
            }
            DiffRowView(
                row: row,
                spans: spans(row, side: side),
                intralineSpans: intraline[row.id],
                commentSide: side == .old ? (file.canCommentOld ? row.old.map { (.old, $0) } : nil)
                    : (file.canCommentNew ? row.new.map { (.new, $0) } : nil),
                onComment: { side, line, extendRange in
                    model.selectCommentLine(path: file.path, line: line, side: side, extendRange: extendRange)
                },
                displaySide: side,
                isInDraftRange: inDraft,
                searchMatch: matchState,
                searchQuery: searchVisible ? searchQuery : ""
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(cellBackground)
        } else {
            Theme.paper.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder
    private func annotations(_ row: DiffRow, anchored: Anchored, rows: [DiffRow], split: Bool) -> some View {
        ForEach(anchored.earlierByRow[row.id] ?? []) { comment in
            CommentCard(
                comment: comment,
                canDelete: false,
                place: (split || comment.isRange) ? earlierPlace(of: comment) : nil,
                round: model.interdiff?.earlier,
                originalText: file.beforeText
            )
            .padding(.leading, split ? 16 : codeInset).padding(.trailing, 20).padding(.vertical, 6)
        }
        ForEach(anchored.byRow[row.id] ?? []) { comment in
            CommentCard(
                comment: comment,
                canDelete: model.canComment,
                place: (split || comment.isRange) ? place(of: comment) : nil,
                originalText: originalText(for: comment)
            )
            .padding(.leading, split ? 16 : codeInset).padding(.trailing, 20).padding(.vertical, 6)
        }
        if let draft = model.draft, draftRow(draft, rows: rows) == row.id {
            Composer(anchor: anchorLabel(draft))
                .padding(.leading, split ? 16 : codeInset).padding(.trailing, 20).padding(.vertical, 6)
        }
    }

    private func commentSide(for row: DiffRow) -> (Side, Int64)? {
        switch row.kind {
        case .added, .context:
            if file.canCommentNew, let line = row.new { return (.new, line) }
            if row.kind == .context, file.canCommentOld, let line = row.old { return (.old, line) }
            return nil
        case .removed:
            if file.canCommentOld, let line = row.old { return (.old, line) }
            return nil
        case .hunk, .note, .gap:
            return nil
        }
    }

    private func draftRow(_ draft: Draft, rows: [DiffRow]) -> Int? {
        guard draft.path == file.path, let line = draft.line else { return nil }
        return file.commentRow(side: draft.side, line: line, endLine: draft.endLine, rows: rows)
    }

    /// Comments placed under their line (or end line for a range); the rest
    /// (whole-file, or lines the diff does not show) go above the diff.
    private struct Anchored {
        var byRow: [Int: [Comment]] = [:]
        var loose: [Comment] = []
        var earlierByRow: [Int: [Comment]] = [:]
        var earlierLoose: [Comment] = []
    }

    private func anchor(_ comments: [Comment], to rows: [DiffRow]) -> Anchored {
        var result = Anchored()
        for comment in comments {
            if let line = comment.line,
               let row = file.commentRow(side: comment.side, line: line, endLine: comment.endLine, rows: rows) {
                result.byRow[row, default: []].append(comment)
            } else {
                result.loose.append(comment)
            }
        }
        // The old side of an interdiff is the previous round's text, which is
        // what those comments' line numbers refer to.
        for comment in file.earlierComments {
            if comment.side != .old, let line = comment.line,
               let row = DiffParser.anchorRowIndex(side: .old, line: line, endLine: comment.endLine, rows: rows) {
                result.earlierByRow[row, default: []].append(comment)
            } else {
                result.earlierLoose.append(comment)
            }
        }
        return result
    }

    private func place(of comment: Comment) -> String? {
        guard let line = comment.line else { return nil }
        return DiffParser.lineRangeLabel(line: line, endLine: comment.endLine, side: comment.side)
    }

    private func earlierPlace(of comment: Comment) -> String? {
        guard let line = comment.line else { return nil }
        let span = DiffParser.lineRangeLabel(line: line, endLine: comment.endLine, side: .new)
        return "\(span) · before"
    }

    private func anchorLabel(_ draft: Draft) -> String {
        guard let line = draft.line else { return "On \(file.path)" }
        return DiffParser.lineRangeLabel(line: line, endLine: draft.endLine, side: draft.side)
    }
}

private struct FileHeader: View {
    @Environment(AppModel.self) private var model
    let file: FileContext
    let added: Int
    let removed: Int

    var body: some View {
        HStack(spacing: 10) {
            if let change = file.change { ChangeBadge(change: change) }
            VStack(alignment: .leading, spacing: 2) {
                PathLabel(path: file.path, size: 13)
                    .textSelection(.enabled)
                if let subtitle {
                    Text(subtitle)
                        .font(.system(size: 11))
                        .foregroundStyle(file.interdiffKind != nil ? Theme.accent : Theme.tertiary)
                }
            }
            Spacer(minLength: 12)
            LineStats(added: added, removed: removed)
            if file.canCommentNew || file.canCommentOld {
                Button {
                    model.startComment(path: file.path)
                } label: {
                    Label("Comment on file", systemImage: "text.bubble")
                }
                .buttonStyle(.secondary)
            }
            if file.canToggleViewed {
                Toggle("Viewed", isOn: Binding(get: { file.viewed }, set: { _ in model.toggleViewed(file.path) }))
                    .toggleStyle(.checkbox)
                    .font(.system(size: 12.5))
                    .help("Mark this file as viewed (⇧⌘V)")
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(Theme.canvas)
    }

    private var subtitle: String? {
        if let kind = file.interdiffKind, let interdiff = model.interdiff {
            let baseline = interdiff.shortBaselineLabel
            switch kind {
            case .changed: return file.backToBase ? "Reverted to the base version since \(baseline)" : "Changes since \(baseline)"
            case .created: return "New since \(baseline)"
            case .removed: return "Removed since \(baseline)"
            case .unreadable: return "Changed since \(baseline)"
            }
        }
        if let previous = file.previousPath { return "Renamed from \(previous)" }
        return nil
    }
}

private enum SearchMatchState {
    case none, match, active
}

private struct DiffRowView: View {
    let row: DiffRow
    let spans: [SyntaxSpan]?
    var intralineSpans: [WordDiff.Span]? = nil
    @State private var hovered = false
    let commentSide: (Side, Int64)?
    let onComment: (Side, Int64, Bool) -> Void
    var displaySide: Side? = nil
    var isInDraftRange: Bool = false
    var searchMatch: SearchMatchState = .none
    var searchQuery: String = ""
    var isActiveHunk: Bool = false

    var body: some View {
        switch row.kind {
        case .hunk:
            Text(row.text)
                .font(Theme.codeSmall)
                .foregroundStyle(Theme.secondary)
                .lineLimit(1)
                .padding(.leading, codeInset)
                .padding(.vertical, 5)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Theme.hunkRow)
                .overlay(alignment: .leading) {
                    if isActiveHunk {
                        Rectangle().fill(Theme.accent).frame(width: 3)
                    }
                }
                .padding(.top, row.id == 0 ? 0 : 10)
        case .note:
            Text(row.text)
                .font(.system(size: 11).italic())
                .foregroundStyle(Theme.tertiary)
                .padding(.leading, codeInset)
                .padding(.vertical, 2)
        default:
            HStack(alignment: .top, spacing: 0) {
                if let displaySide {
                    number(displaySide == .old ? row.old : row.new)
                } else {
                    number(row.old)
                    number(row.new)
                }
                Text(marker)
                    .font(Theme.code)
                    .foregroundStyle(markerColor)
                    .frame(width: 18)
                Text(styledCode)
                    .font(Theme.code)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .textSelection(.enabled)
                    .padding(.trailing, 16)
            }
            .padding(.vertical, 1.5)
            .background(rowBackground)
            .overlay(alignment: .leading) {
                if isInDraftRange {
                    Rectangle().fill(Theme.accent).frame(width: 3)
                } else if searchMatch == .active {
                    Rectangle().fill(Theme.amber).frame(width: 3)
                }
            }
            .overlay(alignment: .leading) {
                if hovered, let (side, line) = commentSide {
                    Button {
                        let extendRange = NSEvent.modifierFlags.contains(.shift)
                        onComment(side, line, extendRange)
                    } label: {
                        Image(systemName: "plus")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(.white)
                            .frame(width: 18, height: 18)
                            .background(RoundedRectangle(cornerRadius: 5).fill(Theme.accent))
                    }
                    .buttonStyle(.plain)
                    .help("Comment on this line (⇧-click to extend range)")
                    .accessibilityLabel("Comment on \(side == .old ? "before" : "after") line \(line)")
                    .offset(x: gutterWidth * (displaySide == nil ? 2 : 1) - 9)
                }
            }
            .onHover { hovered = $0 }
        }
    }

    private var styledCode: AttributedString {
        var result = AttributedString()
        let tokens = spans?.isEmpty == false ? spans! : [SyntaxSpan(text: row.text.isEmpty ? " " : row.text, kind: .plain)]
        for token in tokens {
            var part = AttributedString(token.text)
            part.foregroundColor = token.kind.color
            result.append(part)
        }
        if let intralineSpans, !intralineSpans.isEmpty, row.kind == .added || row.kind == .removed {
            let plain = String(result.characters)
            if plain == row.text {
                let intralineColor = row.kind == .added ? Theme.addedInline : Theme.removedInline
                for span in intralineSpans {
                    guard span.lowerBound >= 0,
                          span.lowerBound < span.upperBound,
                          let startStr = plain.index(plain.startIndex, offsetBy: span.lowerBound, limitedBy: plain.endIndex),
                          let endStr = plain.index(plain.startIndex, offsetBy: span.upperBound, limitedBy: plain.endIndex),
                          let lower = AttributedString.Index(startStr, within: result),
                          let upper = AttributedString.Index(endStr, within: result)
                    else { continue }
                    result[lower..<upper].backgroundColor = intralineColor
                }
            }
        }
        if searchMatch != .none, !searchQuery.isEmpty {
            let plain = String(result.characters)
            var cursor = plain.startIndex
            let highlightColor = searchMatch == .active ? Theme.amber.opacity(0.35) : Theme.amber.opacity(0.16)
            while cursor < plain.endIndex,
                  let range = plain.range(of: searchQuery, options: .caseInsensitive, range: cursor..<plain.endIndex) {
                guard !range.isEmpty else { break }
                if let lower = AttributedString.Index(range.lowerBound, within: result),
                   let upper = AttributedString.Index(range.upperBound, within: result) {
                    result[lower..<upper].backgroundColor = highlightColor
                }
                cursor = range.upperBound
            }
        }
        return result
    }

    private func number(_ value: Int64?) -> some View {
        Text(value.map(String.init) ?? "")
            .font(Theme.codeSmall)
            .foregroundStyle(Theme.tertiary)
            .frame(width: gutterWidth - 8, alignment: .trailing)
            .padding(.trailing, 8)
            .padding(.top, 1)
            .background(gutterBackground)
    }

    private var marker: String {
        switch row.kind {
        case .added: "+"
        case .removed: "−"
        default: ""
        }
    }

    private var markerColor: Color {
        row.kind == .added ? Theme.green : Theme.red
    }

    private var rowBackground: Color {
        if searchMatch == .active { return Theme.amberSoft }
        if isInDraftRange { return Theme.accentSoft }
        if searchMatch == .match { return Theme.amberSoft.opacity(0.45) }
        switch row.kind {
        case .added: return Theme.addedRow
        case .removed: return Theme.removedRow
        default: return .clear
        }
    }

    private var gutterBackground: Color {
        if isInDraftRange { return Theme.accentSoft }
        if searchMatch == .active { return Theme.amberSoft }
        switch row.kind {
        case .added: return Theme.addedGutter
        case .removed: return Theme.removedGutter
        default: return .clear
        }
    }
}

private struct NoticeBanner: View {
    let text: String

    var body: some View {
        Label(text, systemImage: "info.circle")
            .font(.system(size: 12))
            .foregroundStyle(Theme.secondary)
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 6).fill(Theme.paper))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.rule))
            .padding(16)
    }
}

/// A comment as the agent will receive it.
struct CommentCard: View {
    @Environment(AppModel.self) private var model
    let comment: Comment
    let canDelete: Bool
    var place: String? = nil
    /// Set for comments from an earlier round.
    var round: Int64? = nil
    /// Source text for the commented file side, used to render red `−` lines in suggestion cards.
    var originalText: String? = nil
    @State private var hovering = false

    var body: some View {
        let segments = CommentMarkdown.parse(comment.body)
        let originalLines = CommentMarkdown.extractOriginalLines(
            text: originalText,
            line: comment.line,
            endLine: comment.endLine
        )
        HStack(alignment: .top, spacing: 10) {
            Text("Y")
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(Theme.accent)
                .frame(width: 22, height: 22)
                .background(Circle().fill(Theme.accentSoft))
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    Text("You").font(.system(size: 12, weight: .semibold)).foregroundStyle(Theme.ink)
                    if let round {
                        Text("ROUND \(round)")
                            .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                            .tracking(0.4)
                            .foregroundStyle(Theme.amber)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 1.5)
                            .background(RoundedRectangle(cornerRadius: 4).fill(Theme.amberSoft))
                    }
                    if let place {
                        Text(place).font(.system(size: 11)).foregroundStyle(Theme.secondary)
                    }
                    Text(ago(comment.createdAt)).font(.system(size: 11)).foregroundStyle(Theme.tertiary)
                    Spacer()
                    if canDelete {
                        Button {
                            model.delete(comment)
                        } label: {
                            Image(systemName: "trash").font(.system(size: 11))
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(Theme.tertiary)
                        .opacity(hovering ? 1 : 0)
                        .help("Delete comment")
                    }
                }
                ForEach(Array(segments.enumerated()), id: \.offset) { _, segment in
                    switch segment {
                    case .text(let prose):
                        Text(prose)
                            .font(.system(size: 13))
                            .foregroundStyle(Theme.ink)
                            .lineSpacing(2)
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                    case .suggestion(let suggestedCode):
                        SuggestionDiffCard(
                            originalLines: originalLines,
                            suggestedCode: suggestedCode
                        )
                    }
                }
            }
        }
        .padding(12)
        .frame(maxWidth: 680, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 6).fill(round == nil ? Theme.raised : Theme.paper))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.rule, lineWidth: 1))
        .shadow(color: .black.opacity(round == nil ? 0.04 : 0), radius: 2, y: 1)
        .onHover { hovering = $0 }
    }
}

private struct SuggestionDiffCard: View {
    @Environment(AppModel.self) private var model
    let originalLines: [String]?
    let suggestedCode: String

    var body: some View {
        let removed = (originalLines ?? []).map { $0.replacingOccurrences(of: "\t", with: "    ") }
        let added = suggestedCode.isEmpty
            ? []
            : suggestedCode.components(separatedBy: "\n").map { $0.replacingOccurrences(of: "\t", with: "    ") }
        let pairCount = min(removed.count, added.count)
        let pairedSpans: [(old: [WordDiff.Span], new: [WordDiff.Span])] = (0..<pairCount).map { idx in
            WordDiff.diffLines(old: removed[idx], new: added[idx])
        }

        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Image(systemName: "arrow.left.arrow.right")
                    .font(.system(size: 9.5, weight: .semibold))
                    .foregroundStyle(Theme.green)
                Text("Suggested change")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(Theme.secondary)
                Spacer()
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(suggestedCode, forType: .string)
                    model.show("Suggested code copied.")
                } label: {
                    Label("Copy", systemImage: "doc.on.doc")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(Theme.secondary)
                }
                .buttonStyle(.plain)
                .help("Copy suggested replacement code")
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .background(Theme.paper)

            Divider()

            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(removed.enumerated()), id: \.offset) { idx, line in
                    suggestionLine(
                        marker: "−",
                        text: line,
                        spans: idx < pairCount ? pairedSpans[idx].old : [],
                        isAdded: false
                    )
                }
                if added.isEmpty {
                    Text("Delete selected line(s)")
                        .font(.system(size: 11).italic())
                        .foregroundStyle(Theme.tertiary)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 4)
                } else {
                    ForEach(Array(added.enumerated()), id: \.offset) { idx, line in
                        suggestionLine(
                            marker: "+",
                            text: line,
                            spans: idx < pairCount ? pairedSpans[idx].new : [],
                            isAdded: true
                        )
                    }
                }
            }
            .padding(.vertical, 3)
        }
        .background(RoundedRectangle(cornerRadius: 6).fill(Theme.canvas))
        .clipShape(RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.rule))
    }

    private func suggestionLine(marker: String, text: String, spans: [WordDiff.Span], isAdded: Bool) -> some View {
        HStack(alignment: .top, spacing: 0) {
            Text(marker)
                .font(Theme.codeSmall)
                .foregroundStyle(isAdded ? Theme.green : Theme.red)
                .frame(width: 18)
            Text(attributed(text: text, spans: spans, isAdded: isAdded))
                .font(Theme.codeSmall)
                .foregroundStyle(Theme.ink)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)
                .padding(.trailing, 8)
        }
        .padding(.vertical, 1.5)
        .background(isAdded ? Theme.addedRow : Theme.removedRow)
    }

    private func attributed(text: String, spans: [WordDiff.Span], isAdded: Bool) -> AttributedString {
        let display = text.isEmpty ? " " : text
        var result = AttributedString(display)
        guard !spans.isEmpty, !text.isEmpty else { return result }
        let color = isAdded ? Theme.addedInline : Theme.removedInline
        for span in spans {
            guard span.lowerBound >= 0,
                  span.lowerBound < span.upperBound,
                  let startStr = text.index(text.startIndex, offsetBy: span.lowerBound, limitedBy: text.endIndex),
                  let endStr = text.index(text.startIndex, offsetBy: span.upperBound, limitedBy: text.endIndex),
                  let lower = AttributedString.Index(startStr, within: result),
                  let upper = AttributedString.Index(endStr, within: result)
            else { continue }
            result[lower..<upper].backgroundColor = color
        }
        return result
    }
}

/// Where a new comment is written.
struct Composer: View {
    @Environment(AppModel.self) private var model
    let anchor: String
    @FocusState private var focused: Bool

    var body: some View {
        let text = Binding(get: { model.draft?.text ?? "" }, set: { model.draft?.text = $0 })
        let empty = text.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        VStack(alignment: .leading, spacing: 8) {
            ZStack(alignment: .topLeading) {
                TextEditor(text: text)
                    .font(.system(size: 13))
                    .scrollContentBackground(.hidden)
                    .focused($focused)
                    .frame(minHeight: 64, maxHeight: 180)
                    .fixedSize(horizontal: false, vertical: true)
                if text.wrappedValue.isEmpty {
                    Text("What should the agent change?")
                        .font(.system(size: 13))
                        .foregroundStyle(Theme.tertiary)
                        .padding(.leading, 5)
                        .allowsHitTesting(false)
                }
            }
            .padding(8)
            .background(RoundedRectangle(cornerRadius: 6).fill(Theme.canvas))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.accent.opacity(focused ? 0.8 : 0.35), lineWidth: 1))
            HStack(spacing: 8) {
                Text(anchor)
                    .font(.system(size: 11))
                    .foregroundStyle(Theme.secondary)
                    .fixedSize()
                if let draft = model.draft, let start = draft.line {
                    let currentEnd = draft.endLine ?? start
                    let maxLine = model.draftMaxLine ?? currentEnd
                    HStack(spacing: 2) {
                        Button {
                            model.adjustDraftEndLine(by: -1)
                        } label: {
                            Image(systemName: "minus")
                                .font(.system(size: 9, weight: .semibold))
                                .frame(width: 18, height: 18)
                                .background(RoundedRectangle(cornerRadius: 4).fill(Theme.paper))
                                .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Theme.rule))
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(currentEnd <= start ? Theme.tertiary : Theme.secondary)
                        .disabled(currentEnd <= start)
                        .help("Shrink line range")
                        .accessibilityLabel("Shrink line range")

                        Button {
                            model.adjustDraftEndLine(by: 1)
                        } label: {
                            Image(systemName: "plus")
                                .font(.system(size: 9, weight: .semibold))
                                .frame(width: 18, height: 18)
                                .background(RoundedRectangle(cornerRadius: 4).fill(Theme.paper))
                                .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Theme.rule))
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(currentEnd >= maxLine ? Theme.tertiary : Theme.secondary)
                        .disabled(currentEnd >= maxLine)
                        .help("Extend line range")
                        .accessibilityLabel("Extend line range")
                    }
                    .fixedSize()
                    Button {
                        model.insertSuggestionTemplate()
                    } label: {
                        HStack(spacing: 3) {
                            Text("±")
                                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            Text("Suggestion")
                                .font(.system(size: 10.5, weight: .medium))
                        }
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(RoundedRectangle(cornerRadius: 4).fill(Theme.paper))
                        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Theme.rule))
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(Theme.secondary)
                    .help("Insert a suggested code edit for the selected line(s)")
                    .accessibilityLabel("Insert suggestion")
                    .fixedSize()
                    ViewThatFits(in: .horizontal) {
                        Text("Shift-click another line to extend range")
                            .fixedSize()
                        Text("⇧-click to extend")
                            .fixedSize()
                        EmptyView()
                    }
                    .font(.system(size: 10.5))
                    .foregroundStyle(Theme.tertiary)
                }
                Spacer(minLength: 4)
                Text("⌘↩").font(.system(size: 11)).foregroundStyle(Theme.tertiary).fixedSize()
                Button("Cancel") { model.draft = nil }
                    .buttonStyle(.quiet)
                    .keyboardShortcut(.cancelAction)
                    .fixedSize()
                Button("Add comment") { model.submitDraft() }
                    .buttonStyle(.primary)
                    .keyboardShortcut(.return, modifiers: .command)
                    .disabled(empty)
                    .fixedSize()
            }
        }
        .padding(12)
        .frame(maxWidth: 680, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 6).fill(Theme.raised))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.rule, lineWidth: 1))
        .shadow(color: .black.opacity(0.06), radius: 6, y: 2)
        .onAppear { focused = true }
    }
}
