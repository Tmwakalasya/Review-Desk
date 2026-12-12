import AppKit
import Observation
import SwiftUI

/// A comment being written: on a line, on a file, or on the whole change.
struct Draft: Equatable {
    /// The round on screen when writing began; the core rejects the comment if
    /// a newer round has arrived since.
    var round: Int64
    var path: String?
    var line: Int64?
    var endLine: Int64? = nil
    var side: Side?
    var text = ""
}

struct Toast: Equatable {
    enum Kind { case info, error }
    let kind: Kind
    let message: String
}

enum ReviewContextTab: String, CaseIterable, Hashable {
    case overview
    case evidence

    var label: String {
        switch self {
        case .overview: "Overview"
        case .evidence: "Evidence"
        }
    }
}

/// Everything the detail column needs to draw one file.
struct FileContext {
    let path: String
    let previousPath: String?
    let change: ChangeKind?
    let interdiffKind: InterdiffKind?
    let backToBase: Bool
    let patch: String?
    let notice: String?
    let viewed: Bool
    let comments: [Comment]
    /// Comments from the previous round, placed on the old side of an interdiff.
    let earlierComments: [Comment]
    let canCommentNew: Bool
    let canCommentOld: Bool
    let canToggleViewed: Bool
    let beforeText: String?
    let afterText: String?

    var syntaxInput: SyntaxInput {
        SyntaxInput(path: path, previousPath: interdiffKind == nil ? previousPath : nil,
                    before: beforeText, after: afterText)
    }

    func commentRow(side: Side?, line: Int64, endLine: Int64? = nil, rows: [DiffRow]) -> Int? {
        // A current-round old-side comment names the BASE file, not the
        // previous round shown on the left of a round comparison.
        guard side != .old || interdiffKind == nil else { return nil }
        return DiffParser.anchorRowIndex(side: side, line: line, endLine: endLine, rows: rows)
    }
}

@Observable @MainActor
final class AppModel {
    let database: String?
    let isTutorial: Bool

    init(database: String? = nil, isTutorial: Bool = false) {
        self.database = database
        self.isTutorial = isTutorial
    }

    func call<T: Decodable>(_ request: [String: Any], as type: T.Type = T.self) throws -> T {
        try Core.call(request, as: type, database: database)
    }

    func stop() { polling?.cancel(); polling = nil }

    var reviews: [ReviewSummary] = []
    var review: Review?
    var round: Round?
    var interdiff: Interdiff?
    var earlierRound: Round?
    /// Comments on the previous round, shown beside what changed since.
    var earlierComments: [Comment] = []
    var selectedReviewID: Int64?
    var selectedRound: Int64?
    var selectedFile: String?
    var onlySinceLastRound = false
    var activeContextTab: ReviewContextTab = .overview
    var evidenceBundle: RoundEvidenceBundle?
    var isRunningEvidence = false
    var userAllowNetwork = false
    var draft: Draft?
    var toast: Toast?
    var loaded = false
    var searchRequestToken: Int = 0
    var hunkJumpToken: Int = 0
    var hunkJumpDelta: Int = 0
    var pendingDeleteReview: ReviewSummary? = nil

    @ObservationIgnored private var polling: Task<Void, Never>?
    @ObservationIgnored private var lastRevision: String?
    @ObservationIgnored private var detailReloadNeeded = false
    @ObservationIgnored private(set) var pollReloadCount = 0
    /// App-level effects receive only successful inbox reads. Tutorial models
    /// have no listener, so their sample reviews never affect system alerts.
    @ObservationIgnored var onReviewsChanged: (([ReviewSummary]) -> Void)?

    // MARK: Derived state

    var isLatestRound: Bool {
        guard let review, let round else { return false }
        return round.info.number == review.latestNumber
    }

    /// Comments belong to the latest round, and only until it is decided:
    /// the agent acts on a decision the moment it appears.
    var canComment: Bool {
        isLatestRound && review?.status != .closed && round?.info.verdict == nil
    }
    var canDecide: Bool { canComment && review?.status == .needsReview }
    var canApprove: Bool {
        canDecide && evidenceBundle?.roundId == round?.info.id
            && evidenceBundle?.approval.blocked == false
            && (!isRunningEvidence || evidenceBundle?.approval.enforced == false)
            && (!isTutorial || (round?.info.number ?? 0) > 1)
    }
    var canRequestChanges: Bool { canDecide && !(round?.comments.isEmpty ?? true) }
    var showingInterdiff: Bool { onlySinceLastRound && interdiff != nil }
    var hasEvidenceContext: Bool {
        guard let bundle = evidenceBundle else { return false }
        return bundle.hasManifests || !bundle.runs.isEmpty
    }

    var visiblePaths: [String] {
        if showingInterdiff, let interdiff { return interdiff.files.map(\.path) }
        return round?.files.map(\.path) ?? []
    }

    /// The round on screen. Every write sends it, like an HTTP If-Match header.
    private var shownRound: Int64 { round?.info.number ?? 0 }

    var generalComments: [Comment] { round?.comments.filter { $0.path == nil } ?? [] }
    var earlierGeneralComments: [Comment] { showingInterdiff ? earlierComments.filter { $0.path == nil } : [] }

    func commentCount(for path: String) -> Int {
        round?.comments.filter { $0.path == path }.count ?? 0
    }

    var currentFile: FileContext? {
        guard let path = selectedFile, let round else { return nil }
        let file = round.files.first { $0.path == path }
        let comments = round.comments.filter { $0.path == path }
        if showingInterdiff, let change = interdiff?.files.first(where: { $0.path == path }) {
            // Resolve rename sources and destinations exactly as the Rust interdiff does.
            func text(at path: String, in source: Round?, other: Round?) -> String? {
                if let value = source?.files.first(where: { $0.path == path }) {
                    return value.change == .deleted ? nil : value.after
                }
                if source?.files.contains(where: { $0.previousPath == path }) == true { return nil }
                for value in other?.files ?? [] {
                    if value.previousPath == path { return value.before }
                    if value.path == path {
                        return value.change == .added || value.change == .renamed ? nil : value.before
                    }
                }
                return nil
            }
            let beforeText = text(at: path, in: earlierRound, other: round)
            let afterText = text(at: path, in: round, other: earlierRound)
            // The later side of an interdiff uses the same line numbers as this round.
            return FileContext(
                path: path, previousPath: file?.previousPath, change: file?.change,
                interdiffKind: change.kind, backToBase: change.backToBase, patch: change.patch,
                notice: change.kind == .unreadable ? "Content unavailable; changes cannot be ruled out." : (change.patch == nil ? "File metadata or path changed; no textual changes." : nil),
                viewed: file?.viewed ?? false, comments: comments,
                earlierComments: earlierComments.filter { $0.path == path },
                canCommentNew: canComment && file?.after != nil, canCommentOld: false,
                canToggleViewed: isLatestRound && file != nil,
                beforeText: beforeText, afterText: afterText)
        }
        guard let file else { return nil }
        return FileContext(
            path: path, previousPath: file.previousPath, change: file.change,
            interdiffKind: nil, backToBase: false, patch: file.patch, notice: file.notice,
            viewed: file.viewed, comments: comments, earlierComments: [],
            canCommentNew: canComment && file.after != nil,
            canCommentOld: canComment && file.before != nil,
            canToggleViewed: isLatestRound, beforeText: file.before, afterText: file.after)
    }

    // MARK: Loading

    func start() {
        refreshList()
        polling?.cancel()
        // Agents write from other processes; checking every two seconds is cheap.
        polling = Task { [weak self] in
            while !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(2)) }
                catch { return } // cancellation must not poll a tutorial DB after cleanup
                guard !Task.isCancelled else { return }
                self?.poll()
            }
        }
    }

    @discardableResult
    func refreshList() -> Bool {
        do {
            reviews = try call(["op": "list", "all": true])
            loaded = true
            if !isTutorial { onReviewsChanged?(reviews) }
            return true
        } catch {
            show(error)
            return false
        }
    }

    func poll() {
        do {
            let current: StoreRevision = try call(["op": "revision"])
            if loaded && !detailReloadNeeded && current.revision == lastRevision {
                return
            }
            pollReloadCount += 1
            let listOK = refreshList()
            // Timestamps have second precision, and viewed changes do not bump them.
            // Refresh the selected detail whenever the store revision changed or a prior load failed.
            let detailOK = selectedReviewID == nil ? true : reload(keepPosition: true)
            if listOK && detailOK {
                lastRevision = current.revision
                detailReloadNeeded = false
            } else {
                detailReloadNeeded = true
            }
        } catch {
            detailReloadNeeded = true
            show(error)
        }
    }

    /// Navigation and decisions must never silently discard or retarget text.
    private func protectDraft() -> Bool {
        guard let draft, !draft.text.isEmpty else { return false }
        show("Add or cancel your comment before leaving its context.")
        return true
    }

    func select(review id: Int64?) {
        guard id != selectedReviewID else { return }
        guard !protectDraft() else { return }
        selectedReviewID = id
        review = nil
        round = nil
        interdiff = nil
        earlierRound = nil
        earlierComments = []
        selectedRound = nil
        selectedFile = nil
        evidenceBundle = nil
        activeContextTab = .overview
        draft = nil
        if id != nil { reload(keepPosition: false) }
        else { detailReloadNeeded = false }
    }

    @discardableResult
    func reload(keepPosition: Bool) -> Bool {
        guard let id = selectedReviewID else { return true }
        if !keepPosition && protectDraft() { return false }
        let previousReview = review, previousRound = selectedRound
        let previousMode = onlySinceLastRound
        do {
            let fresh: Review = try call(["op": "review", "id": id])
            let previousLatest = review?.latestNumber
            let wasOnLatest = selectedRound == nil || selectedRound == previousLatest
            let newRound = previousLatest != nil && previousLatest != fresh.latestNumber
            review = fresh
            // Never pull the screen away from a comment being written. The draft
            // stays on its round, and the core refuses it if that round is stale.
            if keepPosition, newRound, let draft {
                show("Round \(fresh.latestNumber) arrived while you were writing on round \(draft.round).")
                try loadRound(keepFile: selectedFile)
                detailReloadNeeded = false
                return true
            }
            if !keepPosition || wasOnLatest { selectedRound = fresh.latestNumber }
            // A new round opens on what changed since the last one you saw.
            if !keepPosition || (newRound && wasOnLatest) {
                onlySinceLastRound = fresh.latestNumber > 1
            }
            try loadRound(keepFile: keepPosition && !newRound ? selectedFile : nil)
            detailReloadNeeded = false
            return true
        } catch {
            review = previousReview; selectedRound = previousRound
            onlySinceLastRound = previousMode
            detailReloadNeeded = true
            show(error)
            return false
        }
    }

    private func loadRound(keepFile: String?) throws {
        guard let id = selectedReviewID, let number = selectedRound else { return }
        let freshRound: Round = try call(["op": "round", "id": id, "number": number])
        let freshInterdiff: Interdiff? = number > 1 ? try call(["op": "interdiff", "id": id, "number": number]) : nil
        let freshEarlierRound: Round? = number > 1 ? try call(["op": "round", "id": id, "number": number - 1]) : nil
        let freshEvidence: RoundEvidenceBundle = try call([
            "op": "dependency_evidence", "id": id, "round": number, "allow_network": userAllowNetwork
        ])
        // Publish together only after every read succeeds.
        round = freshRound; interdiff = freshInterdiff; earlierRound = freshEarlierRound
        earlierComments = freshEarlierRound?.comments ?? []
        evidenceBundle = freshEvidence
        if !hasEvidenceContext { activeContextTab = .overview }
        if interdiff == nil { onlySinceLastRound = false }
        let paths = visiblePaths
        selectedFile = keepFile.flatMap { paths.contains($0) ? $0 : nil } ?? paths.first
    }

    // MARK: Navigation

    func choose(round number: Int64) {
        guard number != selectedRound else { return }
        guard !protectDraft() else { return }
        let previousRound = selectedRound
        selectedRound = number
        do {
            try loadRound(keepFile: selectedFile)
            draft = nil
        } catch { selectedRound = previousRound; show(error) }
    }

    func setOnlySinceLastRound(_ on: Bool) {
        guard on != onlySinceLastRound else { return }
        guard !protectDraft() else { return }
        onlySinceLastRound = on && interdiff != nil
        let paths = visiblePaths
        if !(selectedFile.map(paths.contains) ?? false) { selectedFile = paths.first }
    }

    func selectFile(_ path: String) {
        guard path != selectedFile else { return }
        if draft?.path != nil {
            guard !protectDraft() else { return }
            draft = nil
        }
        selectedFile = path
    }

    func moveFile(by offset: Int) {
        let paths = visiblePaths
        guard !paths.isEmpty else { return }
        let index = selectedFile.flatMap(paths.firstIndex(of:)) ?? (offset > 0 ? -1 : paths.count)
        selectFile(paths[min(max(index + offset, 0), paths.count - 1)])
    }

    func requestDiffSearch() {
        guard currentFile != nil else { return }
        searchRequestToken += 1
    }

    func moveHunk(by delta: Int) {
        guard currentFile != nil else { return }
        hunkJumpDelta = delta
        hunkJumpToken += 1
    }

    // MARK: Actions

    func toggleViewed(_ path: String) {
        guard let id = selectedReviewID, isLatestRound,
              let index = round?.files.firstIndex(where: { $0.path == path }),
              let viewed = round.map({ !$0.files[index].viewed })
        else { return }
        do {
            let _: Nothing = try call(
                ["op": "viewed", "id": id, "round": shownRound, "path": path, "viewed": viewed])
            round?.files[index].viewed = viewed
            refreshList()
        } catch {
            show(error)
        }
    }

    func toggleViewedCurrent() {
        if let selectedFile { toggleViewed(selectedFile) }
    }

    func startComment(path: String?, line: Int64? = nil, endLine: Int64? = nil, side: Side? = nil, text: String = "") {
        guard canComment else { return }
        guard let number = round?.info.number else { return }
        guard !protectDraft() else { return }
        if let line, let endLine {
            let low = min(line, endLine)
            let high = max(line, endLine)
            draft = Draft(round: number, path: path, line: low, endLine: high > low ? high : nil, side: side, text: text)
        } else {
            draft = Draft(round: number, path: path, line: line, endLine: nil, side: side, text: text)
        }
    }

    @discardableResult
    func extendCommentRange(path: String, line: Int64, side: Side) -> Bool {
        guard canComment,
              var current = draft,
              current.path == path,
              let existingStart = current.line,
              (current.side ?? .new) == side
        else { return false }
        let existingEnd = current.endLine ?? existingStart
        let newStart = min(existingStart, line)
        let newEnd = max(existingEnd, line)
        current.line = newStart
        current.endLine = newEnd > newStart ? newEnd : nil
        draft = current
        return true
    }

    func selectCommentLine(path: String, line: Int64, side: Side, extendRange: Bool) {
        if extendRange, extendCommentRange(path: path, line: line, side: side) {
            return
        }
        startComment(path: path, line: line, side: side)
    }

    var draftMaxLine: Int64? {
        guard let draft, let path = draft.path, let start = draft.line else { return nil }
        let side = draft.side ?? .new
        if let file = round?.files.first(where: { $0.path == path }) {
            let text = side == .old ? file.before : file.after
            if let text {
                let count = Self.lineCount(of: text)
                if count >= start { return count }
            }
            let patchMax = DiffParser.rows(file.patch).compactMap { side == .old ? $0.old : $0.new }.max()
            if let patchMax, patchMax >= start { return patchMax }
        }
        return max(start, draft.endLine ?? start)
    }

    func adjustDraftEndLine(by delta: Int64) {
        guard var current = draft, let start = current.line else { return }
        let maxLine = draftMaxLine ?? max(start, current.endLine ?? start)
        let currentEnd = current.endLine ?? start
        let candidate = min(max(currentEnd + delta, start), maxLine)
        current.endLine = candidate > start ? candidate : nil
        draft = current
    }

    private static func lineCount(of text: String) -> Int64 {
        guard !text.isEmpty else { return 0 }
        var lines = text.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")
        if lines.last == "" { lines.removeLast() }
        return Int64(lines.count)
    }

    func submitDraft() {
        guard let id = selectedReviewID, let draft else { return }
        var request: [String: Any] = ["op": "comment", "id": id, "round": draft.round, "body": draft.text]
        if let path = draft.path { request["path"] = path }
        if let line = draft.line {
            request["line"] = line
            if let endLine = draft.endLine, endLine > line {
                request["end_line"] = endLine
            }
            request["side"] = (draft.side ?? .new).rawValue
        }
        do {
            let _: CommentAdded = try call(request)
            self.draft = nil
            reload(keepPosition: true)
            refreshList()
        } catch {
            show(error)
        }
    }

    func requestDeleteReview(_ id: Int64) {
        guard !isTutorial else { return }
        if let summary = reviews.first(where: { $0.id == id }) {
            pendingDeleteReview = summary
        } else if let review, review.id == id {
            pendingDeleteReview = ReviewSummary(
                id: review.id,
                title: review.title,
                repoRoot: review.repoRoot,
                agent: review.agent,
                status: review.status,
                rounds: Int64(review.rounds.count),
                files: round.map { Int64($0.files.count) } ?? 0,
                updatedAt: review.updatedAt
            )
        }
    }

    func deleteReview(_ id: Int64) {
        guard !isTutorial else { return }
        pendingDeleteReview = nil
        do {
            let _: DeleteVerification = try call(["op": "delete_review", "id": id])
            reviews.removeAll { $0.id == id }
            if selectedReviewID == id {
                selectedReviewID = nil
                review = nil
                round = nil
                interdiff = nil
                earlierRound = nil
                earlierComments = []
                selectedRound = nil
                selectedFile = nil
                onlySinceLastRound = false
                draft = nil
                detailReloadNeeded = false
            }
            if let revision: StoreRevision = try? call(["op": "revision"]) {
                lastRevision = revision.revision
            }
            refreshList()
            show("Deleted review #\(id).")
        } catch {
            show(error)
        }
    }

    func delete(_ comment: Comment) {
        guard let id = selectedReviewID else { return }
        do {
            let _: Nothing = try call(
                ["op": "delete_comment", "id": id, "round": shownRound, "comment": comment.id])
            reload(keepPosition: true)
            refreshList()
        } catch {
            show(error)
        }
    }

    func decide(_ verdict: Verdict) {
        guard let id = selectedReviewID, canDecide else { return }
        guard verdict != .approved || canApprove else { return }
        guard !protectDraft() else { return }
        do {
            let _: VerdictRecorded = try call(
                ["op": "verdict", "id": id, "round": shownRound, "verdict": verdict.rawValue])
            draft = nil
            reload(keepPosition: true)
            refreshList()
            show(verdict == .approved ? "Approved. The agent sees it on its next check." : "Sent to the agent.")
        } catch {
            reload(keepPosition: true)
            show(error)
        }
    }

    func runEvidence(allowNetworkOverride: Bool? = nil) {
        guard let id = selectedReviewID, let number = round?.info.number, !isRunningEvidence else { return }
        let allowNetwork = allowNetworkOverride ?? userAllowNetwork
        let db = database
        isRunningEvidence = true
        Task {
            defer { isRunningEvidence = false }
            do {
                let updated: RoundEvidenceBundle = try await Task.detached(priority: .userInitiated) {
                    try Core.call(
                        ["op": "run_evidence", "id": id, "round": number, "allow_network": allowNetwork],
                        database: db
                    )
                }.value
                if selectedReviewID == id, selectedRound == number {
                    if allowNetworkOverride == true && !userAllowNetwork {
                        // The grant belongs only to the completed invocation.
                        evidenceBundle = try call(["op": "dependency_evidence", "id": id, "round": number, "allow_network": false])
                    } else {
                        evidenceBundle = updated
                    }
                }
                refreshList()
            } catch {
                if selectedReviewID == id { reload(keepPosition: true) }
                show(error)
            }
        }
    }

    func copyAgentGuide() {
        do {
            let guide: String = try call(["op": "guide"])
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(guide, forType: .string)
            show("Agent instructions copied.")
        } catch {
            show(error)
        }
    }

    // MARK: Messages

    func show(_ message: String) { present(Toast(kind: .info, message: message)) }
    func show(_ error: Error) { present(Toast(kind: .error, message: error.localizedDescription)) }

    private func present(_ toast: Toast) {
        self.toast = toast
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(toast.kind == .error ? 6 : 3))
            if self?.toast == toast { self?.toast = nil }
        }
    }
}
