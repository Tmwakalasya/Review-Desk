import XCTest
@testable import ReviewDesk

@MainActor
final class OnboardingTests: XCTestCase {
    private func preferences() -> UserDefaults {
        UserDefaults(suiteName: "review-desk-test-\(UUID().uuidString)")!
    }
    private var cli: String {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("target/release/review-desk").path
    }
    private func temporary() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("review-desk-swift-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: false)
        return url
    }
    private func run(_ executable: String, _ args: [String], db: String? = nil) throws -> String {
        let process = Process(); process.executableURL = URL(fileURLWithPath: executable); process.arguments = args
        if let db { var env = ProcessInfo.processInfo.environment; env["REVIEW_DESK_DB"] = db; process.environment = env }
        let output = Pipe(); process.standardOutput = output; process.standardError = output
        try process.run(); let data = output.fileHandleForReading.readDataToEndOfFile(); process.waitUntilExit()
        let text = String(decoding: data, as: UTF8.self)
        guard process.terminationStatus == 0 else { throw CoreError(message: text) }
        return text
    }

    func testWelcomeCanBeSkippedAndReplayedWithoutInterruptingExistingUsers() {
        let defaults = preferences()
        defer { defaults.removeObject(forKey: "reviewDeskWelcomeDismissed") }
        let first = OnboardingModel(defaults: defaults)
        first.offerIfNeeded(hasReviews: false); XCTAssertEqual(first.page, .welcome)
        first.skip(); XCTAssertEqual(first.page, .desk)
        let next = OnboardingModel(defaults: defaults)
        next.offerIfNeeded(hasReviews: false); XCTAssertEqual(next.page, .desk)
        next.showWelcome(); XCTAssertEqual(next.page, .welcome)
        next.showSetup(); XCTAssertEqual(next.page, .setup)
        let existing = OnboardingModel(defaults: preferences())
        existing.offerIfNeeded(hasReviews: true); XCTAssertEqual(existing.page, .desk)
    }

    func testTutorialUsesRealReviewActionsAndNeverWritesToTheMainDatabase() async throws {
        let directory = try temporary(); defer { do { try FileManager.default.removeItem(at: directory) } catch { XCTFail("Cleanup failed: \(error)") } }
        let real = AppModel(database: directory.appendingPathComponent("real.db").path)
        real.refreshList(); XCTAssertTrue(real.reviews.isEmpty)
        let onboarding = OnboardingModel(defaults: preferences())
        onboarding.startTutorial(); defer { onboarding.endTutorial() }
        let model = try XCTUnwrap(onboarding.tutorial)
        let sampleDB = try XCTUnwrap(model.database)
        XCTAssertNotEqual(model.database, real.database)
        XCTAssertEqual(onboarding.step, .inspect)
        model.decide(.approved); XCTAssertEqual(model.review?.status, .needsReview)
        model.toggleViewedCurrent(); XCTAssertEqual(onboarding.step, .comment)
        onboarding.composeTutorialComment(); model.submitDraft()
        XCTAssertEqual(onboarding.step, .send)
        model.decide(.changesRequested); XCTAssertEqual(onboarding.step, .revision)
        onboarding.showRevision(); XCTAssertEqual(onboarding.step, .compare)
        XCTAssertEqual(model.round?.info.number, 2); XCTAssertTrue(model.showingInterdiff)
        XCTAssertEqual(model.earlierComments.count, 1)
        model.decide(.approved); XCTAssertEqual(onboarding.step, .complete)
        real.refreshList(); XCTAssertTrue(real.reviews.isEmpty)
        onboarding.endTutorial()
        await Task.yield()
        XCTAssertFalse(FileManager.default.fileExists(atPath: sampleDB))
        onboarding.startTutorial()
        XCTAssertEqual(onboarding.step, .inspect)
        XCTAssertNotEqual(onboarding.tutorial?.database, sampleDB)
    }

    func testProjectSetupPreviewsPreservesRulesAndWaitsForANewReview() throws {
        let dir = try temporary(); defer { do { try FileManager.default.removeItem(at: dir) } catch { XCTFail("Cleanup failed: \(error)") } }
        _ = try run("/usr/bin/git", ["init", "--quiet", dir.path])
        let rules = dir.appendingPathComponent("AGENTS.md")
        let original = "# Existing instructions\nKeep these.\nThis project implements `review-desk submit` and `review-desk feedback`.\n"
        try original.write(to: rules, atomically: true, encoding: .utf8)
        let db = dir.appendingPathComponent(".git/reviews.db").path
        let real = AppModel(database: db)
        _ = try run(cli, ["submit", "--repo", dir.path, "--title", "Existing review"], db: db)
        real.refreshList()
        let setup = ProjectSetup(command: cli, database: db); setup.agent = .both; setup.project = dir
        setup.preview()
        XCTAssertNil(setup.error); XCTAssertNotNil(setup.plan); XCTAssertNotNil(setup.cliVersion)
        XCTAssertEqual(try String(contentsOf: rules, encoding: .utf8), original)
        XCTAssertFalse(FileManager.default.fileExists(atPath: dir.appendingPathComponent("CLAUDE.md").path))
        setup.apply(existingReviews: real.reviews)
        XCTAssertNil(setup.error); XCTAssertTrue(setup.configured)
        XCTAssertTrue(try String(contentsOf: rules, encoding: .utf8).hasPrefix(original))
        setup.observe(real.reviews); XCTAssertNil(setup.receivedReviewID)
        _ = try run(cli, ["submit", "--repo", dir.path, "--title", "First connected review"], db: db)
        real.refreshList(); setup.observe(real.reviews)
        XCTAssertEqual(setup.receivedReviewID, 2)
    }

    func testSetupRefusesStalePreviewAndReportsMissingCLI() throws {
        let dir = try temporary(); defer { do { try FileManager.default.removeItem(at: dir) } catch { XCTFail("Cleanup failed: \(error)") } }
        _ = try run("/usr/bin/git", ["init", "--quiet", dir.path])
        let setup = ProjectSetup(command: cli); setup.agent = .codex; setup.project = dir
        setup.preview(); XCTAssertNotNil(setup.plan)
        try "New user instructions\n".write(to: dir.appendingPathComponent("AGENTS.md"), atomically: true, encoding: .utf8)
        setup.apply(existingReviews: [])
        XCTAssertFalse(setup.configured); XCTAssertNil(setup.plan)
        XCTAssertTrue(setup.error?.contains("changed since the preview") == true)
        let broken = ProjectSetup(command: dir.appendingPathComponent("missing-cli").path); broken.project = dir
        broken.preview(); XCTAssertNil(broken.plan)
        XCTAssertTrue(broken.error?.contains("bundled CLI is missing") == true)
        let transient = ProjectSetup(command: "/private/tmp/AppTranslocation/session/Review Desk.app/Contents/MacOS/review-desk")
        transient.project = dir; transient.preview()
        XCTAssertTrue(transient.error?.contains("Move Review Desk.app to Applications") == true)
    }
}
