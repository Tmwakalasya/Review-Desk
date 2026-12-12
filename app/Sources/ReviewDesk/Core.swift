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
    let evidenceCritical: Int64
    let evidenceWarning: Int64
    let evidenceIncomplete: Bool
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
        self.evidenceCritical = 0
        self.evidenceWarning = 0
        self.evidenceIncomplete = false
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
        evidenceCritical = try container.decodeIfPresent(Int64.self, forKey: .evidenceCritical) ?? 0
        evidenceWarning = try container.decodeIfPresent(Int64.self, forKey: .evidenceWarning) ?? 0
        evidenceIncomplete = try container.decodeIfPresent(Bool.self, forKey: .evidenceIncomplete) ?? false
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
}

struct Interdiff: Codable, Hashable {
    let earlier: Int64
    let baseMoved: Bool
    let files: [InterdiffFile]
}

struct StoreRevision: Decodable { let revision: String }

enum ProviderKind: String, Codable, Hashable {
    case dependency, sast, secrets, tests
}

enum EvidenceExecutionStatus: String, Codable, Hashable {
    case completed, partial, failed
    case timedOut = "timed_out"
    case unavailable
    case skippedOfflinePolicy = "skipped_offline_policy"
}

enum CoverageStatus: String, Codable, Hashable {
    case complete, partial, unsupported, failed, skipped
}

enum FindingCategory: String, Codable, Hashable {
    case vulnerability, deprecation, maintenance, license, sast, secret
    case testFailure = "test_failure"
}

enum FindingSeverity: String, Codable, Hashable {
    case critical, warning, info
}

enum VerificationStatus: String, Codable, Hashable {
    case confirmed, unverified, heuristic
}

struct NetworkDecision: Codable, Hashable {
    let allowed: Bool
    let enforcedOfflineByRepo: Bool
    let userOptedIn: Bool
    let reason: String
}

struct CoverageEntry: Codable, Hashable, Identifiable {
    let scope: String
    let ecosystem: String?
    let checkType: String
    let status: CoverageStatus
    let checkedCount: Int64
    let unverifiedCount: Int64
    let reason: String?

    var id: String { "\(scope)-\(checkType)" }
}

struct EvidenceFinding: Codable, Hashable, Identifiable {
    let fingerprint: String
    let category: FindingCategory
    let severity: FindingSeverity
    let verification: VerificationStatus
    let title: String
    let description: String?
    let filePath: String?
    let line: Int64?
    let packageName: String?
    let ecosystem: String?
    let affectedVersion: String?
    let suggestedVersion: String?
    let advisoryId: String?
    let dependencyPath: [String]
    let metadataJson: String

    var id: String { "\(fingerprint)-\(filePath ?? "")-\(line ?? 0)" }
}

struct EvidenceRunRecord: Codable, Hashable, Identifiable {
    let id: Int64
    let providerId: String
    let providerVersion: String?
    let kind: ProviderKind
    let snapshotDigest: String
    let digestMatches: Bool
    let status: EvidenceExecutionStatus
    let networkUsed: Bool
    let durationMs: Int64?
    let warnings: [String]
    let startedAt: Int64
    let completedAt: Int64?
    let coverage: [CoverageEntry]
    let findings: [EvidenceFinding]
}

struct ApprovalStatus: Codable, Hashable {
    let enforced: Bool
    let blocked: Bool
    let message: String
}

struct RoundEvidenceBundle: Codable, Hashable {
    let approval: ApprovalStatus
    let snapshotVerified: Bool
    let pending: Bool
    let roundId: Int64
    let roundNumber: Int64
    let snapshotDigest: String?
    let hasManifests: Bool
    let networkDecision: NetworkDecision
    let runs: [EvidenceRunRecord]
}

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
