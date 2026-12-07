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
        let rows = rows(patch)
        return (rows.filter { $0.kind == .added }.count, rows.filter { $0.kind == .removed }.count)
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

    var body: some View {
        @Bindable var appearance = appearance
        let rows = DiffParser.contextualRows(file.patch, before: file.beforeText, after: file.afterText, expanded: expanded)
        let anchored = anchor(file.comments, to: rows)
        VStack(spacing: 0) {
            FileHeader(file: file, rows: rows)
            Divider()
            HStack {
                Picker("Diff layout", selection: $appearance.diffLayout) {
                    ForEach(DiffLayout.allCases, id: \.self) { layout in Text(layout.label).tag(layout) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 220)
                Spacer()
                if !expanded.isEmpty {
                    Button("Collapse context") { expanded = [:] }
                        .buttonStyle(.plain).foregroundStyle(Theme.accent)
                }
            }
            .font(.system(size: 11.5))
            .padding(.horizontal, 16).padding(.vertical, 8)
            Divider()
            GeometryReader { geometry in
                let split = appearance.diffLayout == .sideBySide && geometry.size.width >= 720
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if appearance.diffLayout == .sideBySide && !split {
                            NoticeBanner(text: "Showing unified diff. Widen the diff pane to see both versions side by side.")
                        }
                        if split {
                            HStack(spacing: 0) {
                                Text(model.showingInterdiff ? "Round \(model.interdiff?.earlier ?? 1)" : "Before")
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
                                    CommentCard(comment: comment, canDelete: false, place: place(of: comment), round: model.interdiff?.earlier)
                                }
                                ForEach(anchored.loose) { comment in
                                    CommentCard(comment: comment, canDelete: model.canComment, place: place(of: comment))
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
                                    codeRow(heading)
                                } else {
                                    HStack(alignment: .top, spacing: 0) {
                                        splitCell(pair.left, side: .old)
                                        splitCell(pair.right, side: .new)
                                    }
                                    .fixedSize(horizontal: false, vertical: true)
                                    .overlay { Rectangle().fill(Theme.rule).frame(width: 1) }
                                    ForEach(pair.rows) { row in
                                        annotations(row, anchored: anchored, rows: rows, split: true)
                                    }
                                }
                            }
                        } else {
                            ForEach(rows) { row in
                                codeRow(row)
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
            }
        }
        .task(id: HighlightRequest(input: file.syntaxInput, enabled: appearance.syntaxHighlighting)) {
            highlighted = nil
            guard appearance.syntaxHighlighting else { return }
            let result = await SyntaxHighlighter.shared.highlight(file.syntaxInput)
            guard !Task.isCancelled else { return }
            highlighted = result
        }
    }

    private struct HighlightRequest: Equatable {
        let input: SyntaxInput
        let enabled: Bool
    }

    private func looseDraft(rows: [DiffRow]) -> Draft? {
        guard let draft = model.draft, draft.path == file.path, draftRow(draft, rows: rows) == nil else { return nil }
        return draft
    }

    @ViewBuilder
    private func codeRow(_ row: DiffRow) -> some View {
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
            DiffRowView(row: row, spans: spans(row),
                        commentSide: commentSide(for: row),
                        onComment: { side, line in model.startComment(path: file.path, line: line, side: side) })
        }
    }

    private func spans(_ row: DiffRow, side: Side? = nil) -> [SyntaxSpan]? {
        appearance.syntaxHighlighting && highlighted?.input == file.syntaxInput ? highlighted?.spans(for: row, side: side) : nil
    }

    @ViewBuilder
    private func splitCell(_ row: DiffRow?, side: Side) -> some View {
        if let row {
            DiffRowView(row: row, spans: spans(row, side: side),
                        commentSide: side == .old ? (file.canCommentOld ? row.old.map { (.old, $0) } : nil)
                            : (file.canCommentNew ? row.new.map { (.new, $0) } : nil),
                        onComment: { side, line in model.startComment(path: file.path, line: line, side: side) },
                        displaySide: side)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(row.kind == .added ? Theme.addedRow : row.kind == .removed ? Theme.removedRow : Theme.canvas)
        } else {
            Theme.paper.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    @ViewBuilder
    private func annotations(_ row: DiffRow, anchored: Anchored, rows: [DiffRow], split: Bool) -> some View {
        ForEach(anchored.earlierByRow[row.id] ?? []) { comment in
            CommentCard(comment: comment, canDelete: false, place: split ? "Line \(comment.line ?? 0) · before" : nil, round: model.interdiff?.earlier)
                .padding(.leading, split ? 16 : codeInset).padding(.trailing, 20).padding(.vertical, 6)
        }
        ForEach(anchored.byRow[row.id] ?? []) { comment in
            CommentCard(comment: comment, canDelete: model.canComment, place: split ? place(of: comment) : nil)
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
        return file.commentRow(side: draft.side, line: line, rows: rows)
    }

    /// Comments placed under their line; the rest (whole-file, or lines the
    /// diff does not show) go above the diff.
    private struct Anchored {
        var byRow: [Int: [Comment]] = [:]
        var loose: [Comment] = []
        var earlierByRow: [Int: [Comment]] = [:]
        var earlierLoose: [Comment] = []
    }

    private func anchor(_ comments: [Comment], to rows: [DiffRow]) -> Anchored {
        var result = Anchored()
        for comment in comments {
            if let line = comment.line, let row = file.commentRow(side: comment.side, line: line, rows: rows) {
                result.byRow[row, default: []].append(comment)
            } else {
                result.loose.append(comment)
            }
        }
        // The old side of an interdiff is the previous round's text, which is
        // what those comments' line numbers refer to.
        for comment in file.earlierComments {
            if comment.side != .old, let line = comment.line,
               let row = DiffParser.rowIndex(side: .old, line: line, rows: rows) {
                result.earlierByRow[row, default: []].append(comment)
            } else {
                result.earlierLoose.append(comment)
            }
        }
        return result
    }

    private func place(of comment: Comment) -> String? {
        guard let line = comment.line else { return nil }
        return comment.side == .old ? "Line \(line) of the base version" : "Line \(line)"
    }

    private func anchorLabel(_ draft: Draft) -> String {
        guard let line = draft.line else { return "On \(file.path)" }
        return draft.side == .old ? "Line \(line) · base version" : "Line \(line)"
    }
}

private struct FileHeader: View {
    @Environment(AppModel.self) private var model
    let file: FileContext
    let rows: [DiffRow]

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
            LineStats(added: rows.filter { $0.kind == .added }.count,
                      removed: rows.filter { $0.kind == .removed }.count)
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
        if let kind = file.interdiffKind, let earlier = model.interdiff?.earlier {
            switch kind {
            case .changed: return file.backToBase ? "Reverted to the base version since round \(earlier)" : "Changes since round \(earlier)"
            case .created: return "New since round \(earlier)"
            case .removed: return "Removed since round \(earlier)"
            case .unreadable: return "Changed since round \(earlier)"
            }
        }
        if let previous = file.previousPath { return "Renamed from \(previous)" }
        return nil
    }
}

private struct DiffRowView: View {
    let row: DiffRow
    let spans: [SyntaxSpan]?
    @State private var hovered = false
    let commentSide: (Side, Int64)?
    let onComment: (Side, Int64) -> Void
    var displaySide: Side? = nil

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
                if hovered, let (side, line) = commentSide {
                    Button {
                        onComment(side, line)
                    } label: {
                        Image(systemName: "plus")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(.white)
                            .frame(width: 18, height: 18)
                            .background(RoundedRectangle(cornerRadius: 5).fill(Theme.accent))
                    }
                    .buttonStyle(.plain)
                    .help("Comment on this line")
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
        switch row.kind {
        case .added: Theme.addedRow
        case .removed: Theme.removedRow
        default: .clear
        }
    }

    private var gutterBackground: Color {
        switch row.kind {
        case .added: Theme.addedGutter
        case .removed: Theme.removedGutter
        default: .clear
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
    @State private var hovering = false

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Text("Y")
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(Theme.accent)
                .frame(width: 22, height: 22)
                .background(Circle().fill(Theme.accentSoft))
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text("You").font(.system(size: 12, weight: .semibold)).foregroundStyle(Theme.ink)
                    if let round {
                        Text("Round \(round)")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(Theme.amber)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 1)
                            .background(Capsule().fill(Theme.amberSoft))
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
                Text(comment.body)
                    .font(.system(size: 13))
                    .foregroundStyle(Theme.ink)
                    .lineSpacing(2)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
        }
        .padding(12)
        .frame(maxWidth: 680, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 8).fill(round == nil ? Theme.raised : Theme.paper))
        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Theme.rule))
        .shadow(color: .black.opacity(round == nil ? 0.04 : 0), radius: 2, y: 1)
        .onHover { hovering = $0 }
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
                Text(anchor).font(.system(size: 11)).foregroundStyle(Theme.secondary)
                Spacer()
                Text("⌘↩").font(.system(size: 11)).foregroundStyle(Theme.tertiary)
                Button("Cancel") { model.draft = nil }
                    .buttonStyle(.quiet)
                    .keyboardShortcut(.cancelAction)
                Button("Add comment") { model.submitDraft() }
                    .buttonStyle(.primary)
                    .keyboardShortcut(.return, modifiers: .command)
                    .disabled(empty)
            }
        }
        .padding(12)
        .frame(maxWidth: 680, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 8).fill(Theme.raised))
        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Theme.rule))
        .shadow(color: .black.opacity(0.06), radius: 6, y: 2)
        .onAppear { focused = true }
    }
}
