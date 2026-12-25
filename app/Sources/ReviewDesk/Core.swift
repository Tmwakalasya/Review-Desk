import CReviewDesk
import Foundation

// Mirrors of the Rust types in src/store.rs, src/snapshot.rs and src/interdiff.rs.

enum ReviewStatus: String, Codable, Hashable {
    case needsReview = "needs_review"
    case changesRequested = "changes_requested"
    case approved
    case closed
}

enum Verdict: String, Codable, Hashable {
    case changesRequested = "changes_requested"
    case approved
}

enum Side: String, Codable, Hashable {
    case new
    case old
}

enum ChangeKind: String, Codable, Hashable {
    case added, modified, deleted, renamed
    case typeChanged = "type_changed"
}

struct ReviewSummary: Codable, Identifiable, Hashable {
    let id: Int64
    let title: String
    let repoRoot: String
    let agent: String?
    let status: ReviewStatus
    let rounds: Int64
    let files: Int64
    let viewedFiles: Int64
    let addedLines: Int64
    let removedLines: Int64
    let updatedAt: Int64

    init(
        id: Int64,
        title: String,
        repoRoot: String,
        agent: String?,
        status: ReviewStatus,
        rounds: Int64,
        files: Int64,
        viewedFiles: Int64 = 0,
        addedLines: Int64 = 0,
        removedLines: Int64 = 0,
        updatedAt: Int64
    ) {
        self.id = id
        self.title = title
        self.repoRoot = repoRoot
        self.agent = agent
        self.status = status
        self.rounds = rounds
        self.files = files
        self.viewedFiles = viewedFiles
        self.addedLines = addedLines
        self.removedLines = removedLines
        self.updatedAt = updatedAt
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(Int64.self, forKey: .id)
        title = try container.decode(String.self, forKey: .title)
        repoRoot = try container.decode(String.self, forKey: .repoRoot)
        agent = try container.decodeIfPresent(String.self, forKey: .agent)
        status = try container.decode(ReviewStatus.self, forKey: .status)
        rounds = try container.decode(Int64.self, forKey: .rounds)
        files = try container.decode(Int64.self, forKey: .files)
        viewedFiles = try container.decodeIfPresent(Int64.self, forKey: .viewedFiles) ?? 0
        addedLines = try container.decodeIfPresent(Int64.self, forKey: .addedLines) ?? 0
        removedLines = try container.decodeIfPresent(Int64.self, forKey: .removedLines) ?? 0
        updatedAt = try container.decode(Int64.self, forKey: .updatedAt)
    }

    var repoName: String { URL(fileURLWithPath: repoRoot).lastPathComponent }
}

struct Review: Codable, Hashable {
    let id: Int64
    let title: String
    let request: String?
    let lookFor: [String]
    let repoRoot: String
    let agent: String?
    let createdAt: Int64
    let updatedAt: Int64
    let closedAt: Int64?
    let status: ReviewStatus
    let rounds: [RoundInfo]

    var repoName: String { URL(fileURLWithPath: repoRoot).lastPathComponent }
    var latestNumber: Int64 { rounds.last?.number ?? 1 }
}

struct RoundInfo: Codable, Hashable, Identifiable {
    let id: Int64
    let number: Int64
    let summary: String?
    let base: String
    let head: String?
    let branch: String?
    let verdict: Verdict?
    let verdictAt: Int64?
    let submittedAt: Int64
    let fileCount: Int64
    let snapshotDigest: String?
}

struct RoundFile: Codable, Hashable, Identifiable {
    let path: String
    let previousPath: String?
    let change: ChangeKind
    let patch: String?
    let notice: String?
    let before: String?
    let after: String?
    var viewed: Bool

    var id: String { path }

    /// True when the diff could not be rendered as text because one or both
    /// required sides were omitted (oversized > 512 KiB, binary, symlink, submodule, etc.).
    var isDiffOmitted: Bool {
        patch == nil && ((change != .added && before == nil) || (change != .deleted && after == nil))
    }
}

struct Comment: Codable, Hashable, Identifiable {
    let id: Int64
    let path: String?
    let line: Int64?
    let endLine: Int64?
    let side: Side?
    let body: String
    let createdAt: Int64

    init(
        id: Int64,
        path: String?,
        line: Int64?,
        endLine: Int64? = nil,
        side: Side?,
        body: String,
        createdAt: Int64
    ) {
        self.id = id
        self.path = path
        self.line = line
        self.endLine = endLine
        self.side = side
        self.body = body
        self.createdAt = createdAt
    }

    var isRange: Bool {
        guard let line, let endLine else { return false }
        return endLine > line
    }
}

struct Round: Codable, Hashable {
    let info: RoundInfo
    var files: [RoundFile]
    let comments: [Comment]
    let evidence: [Evidence]
    let currentSnapshotDigest: String?
    let attention: [AttentionSignal]

    var omittedFiles: [RoundFile] {
        files.filter(\.isDiffOmitted)
    }
}

enum AttentionLevel: String, CaseIterable, Codable, Hashable {
    case info, caution, high
}

struct AttentionSignal: Codable, Hashable, Identifiable {
    let code: String
    let level: AttentionLevel
    let title: String
    let detail: String
    let advisory: Bool

    var id: String { code }
}

struct Evidence: Codable, Hashable, Identifiable {
    let id: Int64
    let digest: String
    let provider: String
    let check: String
    let result: String
    let startedAt: Int64
    let finishedAt: Int64
    let provenance: String
    let runId: String?
    let verified: Bool
    let stale: Bool

    var provenanceLabel: String {
        provenance.replacingOccurrences(of: "_", with: " ")
    }
}

enum InterdiffKind: String, Codable, Hashable {
    case changed, created, removed, unreadable
}

struct InterdiffFile: Codable, Hashable, Identifiable {
    let path: String
    let kind: InterdiffKind
    let patch: String?
    let backToBase: Bool

    var id: String { path }

    /// True when the diff could not be rendered as text because one or both
    /// required sides were omitted (oversized > 512 KiB, binary, symlink, submodule, etc.).
    var isDiffOmitted: Bool {
        patch == nil && ((change != .added && before == nil) || (change != .deleted && after == nil))
    }
}

enum InterdiffBaselineReason: String, Codable, Hashable {
    case lastReviewed = "last_reviewed"
    case previousRound = "previous_round"
    case explicit
}

struct Interdiff: Codable, Hashable {
    let earlier: Int64
    let later: Int64?
    let baselineReason: InterdiffBaselineReason
    let cumulative: Bool
    let skippedRounds: Int64
    let baseMoved: Bool
    let files: [InterdiffFile]

    init(
        earlier: Int64,
        later: Int64? = nil,
        baselineReason: InterdiffBaselineReason = .previousRound,
        cumulative: Bool = false,
        skippedRounds: Int64 = 0,
        baseMoved: Bool,
        files: [InterdiffFile]
    ) {
        self.earlier = earlier
        self.later = later
        self.baselineReason = baselineReason
        self.cumulative = cumulative
        self.skippedRounds = skippedRounds
        self.baseMoved = baseMoved
        self.files = files
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        earlier = try container.decode(Int64.self, forKey: .earlier)
        later = try container.decodeIfPresent(Int64.self, forKey: .later)
        baselineReason = try container.decodeIfPresent(InterdiffBaselineReason.self, forKey: .baselineReason) ?? .previousRound
        cumulative = try container.decodeIfPresent(Bool.self, forKey: .cumulative) ?? false
        skippedRounds = try container.decodeIfPresent(Int64.self, forKey: .skippedRounds) ?? 0
        baseMoved = try container.decode(Bool.self, forKey: .baseMoved)
        files = try container.decode([InterdiffFile].self, forKey: .files)
    }

    var shortBaselineLabel: String {
        baselineReason == .lastReviewed ? "round \(earlier) (last reviewed)" : "round \(earlier)"
    }
}

struct StoreRevision: Decodable { let revision: String }
struct CommentAdded: Decodable { let id: Int64 }
struct VerdictRecorded: Decodable { let round: Int64 }
struct DeleteVerification: Decodable {
    let deletedReviews: Int64
    let deletedRounds: Int64
    let deletedFiles: Int64
    let deletedComments: Int64
    let deletedEvidence: Int64
}
struct Nothing: Decodable {}

struct CoreError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

/// Calls into the Rust core (src/bridge.rs) with a JSON request.
enum Core {
    /// `nil` uses the same database as the command-line tool.
    static var databasePath: String?

    private struct Success<T: Decodable>: Decodable { let ok: T }
    private struct Failure: Decodable { let error: String }

    static func call<T: Decodable>(_ request: [String: Any], as type: T.Type = T.self, database: String? = nil) throws -> T {
        let databasePath = database ?? self.databasePath
        let json = String(decoding: try JSONSerialization.data(withJSONObject: request), as: UTF8.self)
        let response: UnsafeMutablePointer<CChar>? = json.withCString { request in
            guard let databasePath else { return review_desk_call(nil, request) }
            return databasePath.withCString { review_desk_call($0, request) }
        }
        guard let response else { throw CoreError(message: "The Review Desk core returned nothing.") }
        defer { review_desk_free(response) }
        let data = Data(bytes: response, count: strlen(response))
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        if let failure = try? decoder.decode(Failure.self, from: data) {
            throw CoreError(message: failure.error)
        }
        return try decoder.decode(Success<T>.self, from: data).ok
    }
}

func ago(_ timestamp: Int64) -> String {
    let seconds = max(0, Int64(Date().timeIntervalSince1970) - timestamp)
    switch seconds {
    case ..<60: return "just now"
    case ..<3600: return "\(seconds / 60)m ago"
    case ..<86400: return "\(seconds / 3600)h ago"
    default: return "\(seconds / 86400)d ago"
    }
}

func shortID(_ id: String) -> String { String(id.prefix(7)) }
