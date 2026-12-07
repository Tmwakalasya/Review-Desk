import XCTest
@testable import ReviewDesk

@MainActor
final class NotificationTests: XCTestCase {
    private func review(_ id: Int64, round: Int64 = 1, status: ReviewStatus = .needsReview,
                        updatedAt: Int64 = 100, agent: String? = "Codex") -> ReviewSummary {
        ReviewSummary(id: id, title: "Fix pagination", repoRoot: "/projects/desk", agent: agent,
                      status: status, rounds: round, files: 2, updatedAt: updatedAt)
    }

    func testInitialInboxIsQuietButAllWaitingReviewsCount() {
        var activity = ReviewActivity()
        XCTAssertTrue(activity.observe([review(1), review(2), review(3, status: .approved)]).isEmpty)
        XCTAssertEqual(activity.waitingIDs, [1, 2])
        XCTAssertTrue(activity.observe([review(1), review(2), review(3, status: .approved)]).isEmpty)
    }

    func testNewAgentsAndRevisionsAlertOnceEvenWithinTheSameTimestamp() {
        var activity = ReviewActivity()
        _ = activity.observe([review(1)])
        let arrivals = [review(1, round: 2), review(2, agent: "Claude Code"), review(3)]
        XCTAssertEqual(activity.observe(arrivals).map(\.id), [1, 2, 3])
        XCTAssertEqual(activity.waitingIDs.count, 3)
        XCTAssertTrue(activity.observe(arrivals).isEmpty)
        XCTAssertFalse(activity.isWaiting(1, round: 1))
        XCTAssertTrue(activity.isWaiting(1, round: 2))
    }

    func testCommentsAndViewedChangesDoNotAlertAndDecisionsReduceBadge() {
        var activity = ReviewActivity()
        _ = activity.observe([review(1), review(2), review(3), review(4)])
        XCTAssertTrue(activity.observe([review(1, updatedAt: 101), review(2), review(3), review(4)]).isEmpty)
        XCTAssertEqual(activity.waitingIDs.count, 4)
        XCTAssertTrue(activity.observe([
            review(1, status: .changesRequested), review(2, status: .approved), review(3, status: .closed)
        ]).isEmpty)
        XCTAssertTrue(activity.waitingIDs.isEmpty)
        XCTAssertEqual(activity.observe([review(1, round: 2)]).map(\.id), [1])
    }

    func testNotificationContainsReviewContextAndScopesClicksToItsDatabase() {
        let database = "/private/tmp/inbox-a.db"
        let request = ReviewNotification.request(for: review(12, round: 2), database: database)
        XCTAssertEqual(request.content.title, "New revision ready")
        XCTAssertEqual(request.content.subtitle, "desk")
        XCTAssertTrue(request.content.body.contains("Codex"))
        XCTAssertTrue(request.content.body.contains("Fix pagination"))
        XCTAssertTrue(request.content.body.contains("round 2"))
        let id = request.content.userInfo["reviewID"] as? String
        let source = request.content.userInfo["database"] as? String
        XCTAssertEqual(ReviewNotification.reviewID(database: source, id: id, currentDatabase: database), 12)
        XCTAssertNil(ReviewNotification.reviewID(database: source, id: id, currentDatabase: "/private/tmp/inbox-b.db"))
        XCTAssertNil(ReviewNotification.reviewID(database: source, id: "bad", currentDatabase: database))
        XCTAssertNil(ReviewNotification.reviewID(database: source, id: "-1", currentDatabase: database))
        XCTAssertNotEqual(request.identifier, ReviewNotification.request(for: review(12, round: 1), database: database).identifier)
        XCTAssertNotEqual(request.identifier, ReviewNotification.request(for: review(12, round: 2), database: "/private/tmp/inbox-b.db").identifier)
        XCTAssertTrue(ReviewNotification.request(for: review(1, agent: nil), database: database).content.body.hasPrefix("An agent"))
    }

    func testRealCLIRefreshesNotifyButFailedReadsAndTutorialsDoNot() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("review-desk-notifications-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        defer { do { try FileManager.default.removeItem(at: directory) } catch { XCTFail("Cleanup failed: \(error)") } }
        let cli = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("target/release/review-desk").path
        let database = directory.appendingPathComponent(".git/reviews.db")
        func run(_ command: String, _ arguments: [String]) throws {
            let process = Process(); process.executableURL = URL(fileURLWithPath: command); process.arguments = arguments
            var environment = ProcessInfo.processInfo.environment; environment["REVIEW_DESK_DB"] = database.path
            process.environment = environment
            let output = Pipe(); process.standardOutput = output; process.standardError = output
            try process.run(); let data = output.fileHandleForReading.readDataToEndOfFile(); process.waitUntilExit()
            guard process.terminationStatus == 0 else { throw CoreError(message: String(decoding: data, as: UTF8.self)) }
        }
        try run("/usr/bin/git", ["init", "--quiet", directory.path])
        try "A change\n".write(to: directory.appendingPathComponent("example.txt"), atomically: true, encoding: .utf8)
        let model = AppModel(database: database.path)
        var activity = ReviewActivity()
        var arrivals: [ReviewSummary] = []
        var reads = 0
        model.onReviewsChanged = { reads += 1; arrivals += activity.observe($0) }
        model.refreshList()
        try run(cli, ["submit", "--repo", directory.path, "--title", "First review", "--agent", "Codex"])
        model.poll()
        XCTAssertEqual(arrivals.map(\.id), [1]); XCTAssertEqual(activity.waitingIDs.count, 1)
        model.poll(); XCTAssertEqual(arrivals.count, 1)
        try run(cli, ["submit", "--review", "1", "--summary", "Revision"])
        model.poll(); XCTAssertEqual(arrivals.map(\.rounds), [1, 2])
        try run(cli, ["approve", "1", "--round", "2"])
        model.poll(); XCTAssertTrue(activity.waitingIDs.isEmpty)

        let backup = directory.appendingPathComponent("saved.db")
        try FileManager.default.moveItem(at: database, to: backup)
        try FileManager.default.createDirectory(at: database, withIntermediateDirectories: false)
        let beforeFailure = reads
        model.poll()
        XCTAssertEqual(reads, beforeFailure)
        XCTAssertEqual(model.reviews.count, 1)
        XCTAssertEqual(model.toast?.kind, .error)
        try FileManager.default.removeItem(at: database)
        try FileManager.default.moveItem(at: backup, to: database)
        model.poll(); XCTAssertEqual(reads, beforeFailure + 1)

        let tutorial = AppModel(database: database.path, isTutorial: true)
        tutorial.onReviewsChanged = { _ in XCTFail("Tutorial leaked into notification effects") }
        tutorial.refreshList(); XCTAssertTrue(tutorial.loaded)
    }
}
