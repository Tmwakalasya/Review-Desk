import XCTest
@testable import ReviewDesk

@MainActor
final class RefreshDraftTests: XCTestCase {
    func testApprovalRequiresFullSubmissionView() async throws {
        let setup = OnboardingModel(defaults: UserDefaults(suiteName: UUID().uuidString)!)
        setup.startTutorial(); defer { setup.endTutorial() }
        let model = try XCTUnwrap(setup.tutorial)
        let id = try XCTUnwrap(model.selectedReviewID)
        let _: CommentAdded = try model.call(["op": "comment", "id": id, "round": 1, "body": "Fix this"])
        let _: VerdictRecorded = try model.call(["op": "verdict", "id": id, "round": 1, "verdict": "changes_requested"])
        let _: VerdictRecorded = try model.call(["op": "tutorial_advance", "id": id])
        model.reload(keepPosition: false)
        model.setOnlySinceLastRound(true)
        XCTAssertTrue(model.showingInterdiff)
        XCTAssertFalse(model.canApprove)
        model.decide(.approved)
        model.reload(keepPosition: true)
        XCTAssertNil(model.round?.info.verdict)
        model.setOnlySinceLastRound(false)
        XCTAssertTrue(model.canApprove)
        model.decide(.approved)
        XCTAssertEqual(model.round?.info.verdict, .approved)
    }

    func testPollingRefreshesDetailsEvenWhenInboxTimestampIsAlreadyCurrent() async throws {
        let setup = OnboardingModel(defaults: UserDefaults(suiteName: UUID().uuidString)!)
        setup.startTutorial(); defer { setup.endTutorial() }
        let model = try XCTUnwrap(setup.tutorial)
        let id = try XCTUnwrap(model.selectedReviewID)
        let number = try XCTUnwrap(model.selectedRound)
        let path = try XCTUnwrap(model.selectedFile)
        let _: Nothing = try model.call(["op": "viewed", "id": id, "round": number, "path": path, "viewed": true])
        let _: CommentAdded = try model.call(["op": "comment", "id": id, "round": number, "body": "external comment"])
        model.refreshList() // Consume the timestamp before polling, as other app actions do.
        model.poll()
        XCTAssertEqual(model.round?.files.first(where: { $0.path == path })?.viewed, true)
        XCTAssertTrue(model.round?.comments.contains(where: { $0.body == "external comment" }) == true)
        let _: VerdictRecorded = try model.call(["op": "verdict", "id": id, "round": number, "verdict": "changes_requested"])
        model.refreshList(); model.poll()
        XCTAssertEqual(model.review?.status, .changesRequested)
        XCTAssertFalse(model.canComment)
    }

    func testDraftSurvivesNavigationReplacementRefreshAndDecisionAttempts() async throws {
        let setup = OnboardingModel(defaults: UserDefaults(suiteName: UUID().uuidString)!)
        setup.startTutorial(); defer { setup.endTutorial() }
        let model = try XCTUnwrap(setup.tutorial)
        let id = model.selectedReviewID, number = model.selectedRound, path = model.selectedFile
        model.startComment(path: path, line: 1, side: .new)
        model.draft?.text = "Keep this exact anchor and text"
        let draft = model.draft
        model.select(review: nil); XCTAssertEqual(model.selectedReviewID, id)
        model.choose(round: 99); XCTAssertEqual(model.selectedRound, number)
        model.selectFile("elsewhere"); XCTAssertEqual(model.selectedFile, path)
        model.startComment(path: nil); XCTAssertEqual(model.draft, draft)
        setup.composeTutorialComment(); XCTAssertEqual(model.draft, draft)
        model.setOnlySinceLastRound(true); XCTAssertEqual(model.draft, draft)
        model.reload(keepPosition: false); XCTAssertEqual(model.draft, draft)
        model.poll(); XCTAssertEqual(model.draft, draft)
        model.decide(.changesRequested); XCTAssertEqual(model.review?.status, .needsReview)
        XCTAssertEqual(model.draft, draft)
        model.submitDraft(); XCTAssertNil(model.draft)
        XCTAssertTrue(model.round?.comments.contains(where: { $0.body == draft?.text && $0.path == path }) == true)
    }
    func testFailedRoundReadDoesNotChangeDisplayedSelection() async throws {
        let setup = OnboardingModel(defaults: UserDefaults(suiteName: UUID().uuidString)!)
        setup.startTutorial(); defer { setup.endTutorial() }
        let model = try XCTUnwrap(setup.tutorial)
        let number = model.selectedRound, path = model.selectedFile
        model.choose(round: 999)
        XCTAssertEqual(model.selectedRound, number)
        XCTAssertEqual(model.round?.info.number, number)
        XCTAssertEqual(model.selectedFile, path)
        XCTAssertEqual(model.toast?.kind, .error)
    }

    func testExternalRevisionPinsDraftAndStaleSubmissionRetainsText() async throws {
        let setup = OnboardingModel(defaults: UserDefaults(suiteName: UUID().uuidString)!)
        setup.startTutorial(); defer { setup.endTutorial() }
        let model = try XCTUnwrap(setup.tutorial)
        let id = try XCTUnwrap(model.selectedReviewID)
        model.startComment(path: nil, text: "Still writing on round one")
        let draft = model.draft
        let _: CommentAdded = try model.call(["op": "comment", "id": id, "round": 1, "body": "external feedback"])
        let _: VerdictRecorded = try model.call(["op": "verdict", "id": id, "round": 1, "verdict": "changes_requested"])
        let _: VerdictRecorded = try model.call(["op": "tutorial_advance", "id": id])
        model.refreshList(); model.poll()
        XCTAssertEqual(model.review?.latestNumber, 2)
        XCTAssertEqual(model.selectedRound, 1)
        XCTAssertEqual(model.draft, draft)
        model.submitDraft()
        XCTAssertEqual(model.draft, draft)
        XCTAssertEqual(model.toast?.kind, .error)
        model.poll(); XCTAssertEqual(model.selectedRound, 1)
    }

    func testIdlePollingSkipsReloadsUntilDatabaseChanges() async throws {
        let setup = OnboardingModel(defaults: UserDefaults(suiteName: UUID().uuidString)!)
        setup.startTutorial(); defer { setup.endTutorial() }
        let model = try XCTUnwrap(setup.tutorial)
        model.stop() // Drive poll() deterministically without background timer races.
        let id = try XCTUnwrap(model.selectedReviewID)
        let number = try XCTUnwrap(model.selectedRound)
        let path = try XCTUnwrap(model.selectedFile)

        // First poll establishes the baseline revision.
        model.poll()
        let afterBaseline = model.pollReloadCount
        XCTAssertEqual(afterBaseline, 1)

        // Consecutive idle polls with no database mutations must not reload.
        model.poll()
        model.poll()
        XCTAssertEqual(model.pollReloadCount, afterBaseline)

        // External viewed toggle bumps revision and triggers one reload.
        let _: Nothing = try model.call(["op": "viewed", "id": id, "round": number, "path": path, "viewed": true])
        model.poll()
        XCTAssertEqual(model.pollReloadCount, afterBaseline + 1)
        XCTAssertEqual(model.round?.files.first(where: { $0.path == path })?.viewed, true)
        model.poll()
        XCTAssertEqual(model.pollReloadCount, afterBaseline + 1)

        // External comment bumps revision and triggers one reload.
        let _: CommentAdded = try model.call(["op": "comment", "id": id, "round": number, "body": "idle poll check"])
        model.poll()
        XCTAssertEqual(model.pollReloadCount, afterBaseline + 2)
        XCTAssertTrue(model.round?.comments.contains(where: { $0.body == "idle poll check" }) == true)
        model.poll()
        XCTAssertEqual(model.pollReloadCount, afterBaseline + 2)

        // External verdict bumps revision and triggers one reload.
        let _: VerdictRecorded = try model.call(["op": "verdict", "id": id, "round": number, "verdict": "changes_requested"])
        model.poll()
        XCTAssertEqual(model.pollReloadCount, afterBaseline + 3)
        XCTAssertEqual(model.review?.status, .changesRequested)
        XCTAssertFalse(model.canDecide)
        model.poll()
        XCTAssertEqual(model.pollReloadCount, afterBaseline + 3)

        // A failed detail reload forces the next poll to retry even if the DB revision is unchanged.
        let dbURL = URL(fileURLWithPath: try XCTUnwrap(model.database))
        let backupURL = dbURL.deletingLastPathComponent().appendingPathComponent("saved.db")
        try FileManager.default.moveItem(at: dbURL, to: backupURL)
        try FileManager.default.createDirectory(at: dbURL, withIntermediateDirectories: false)
        XCTAssertFalse(model.reload(keepPosition: true))
        XCTAssertEqual(model.toast?.kind, .error)
        try FileManager.default.removeItem(at: dbURL)
        try FileManager.default.moveItem(at: backupURL, to: dbURL)
        model.poll()
        XCTAssertEqual(model.pollReloadCount, afterBaseline + 4)
        model.poll()
        XCTAssertEqual(model.pollReloadCount, afterBaseline + 4)
    }

    func testCanDecideIsFalseOnceRoundHasVerdict() async throws {
        let setup = OnboardingModel(defaults: UserDefaults(suiteName: UUID().uuidString)!)
        setup.startTutorial(); defer { setup.endTutorial() }
        let model = try XCTUnwrap(setup.tutorial)
        model.stop()
        XCTAssertTrue(model.canDecide)

        // Even if review.status were stale (.needsReview), a decided round must never allow decisions.
        let decidedInfo = RoundInfo(
            id: 1, number: 1, summary: nil, base: "abc", head: nil, branch: nil,
            verdict: .approved, verdictAt: 100, submittedAt: 50, fileCount: 0, snapshotDigest: nil
        )
        let synthetic = AppModel()
        synthetic.review = Review(
            id: 1, title: "Already decided", request: nil, lookFor: [], repoRoot: "/tmp/repo",
            agent: nil, createdAt: 50, updatedAt: 100, closedAt: nil, status: .needsReview,
            rounds: [decidedInfo]
        )
        synthetic.round = Round(
            info: decidedInfo, files: [], comments: [], evidence: [],
            currentSnapshotDigest: nil, attention: []
        )
        XCTAssertFalse(synthetic.canComment)
        XCTAssertFalse(synthetic.canDecide)
        XCTAssertFalse(synthetic.canApprove)
        XCTAssertFalse(synthetic.canRequestChanges)

        // Real verdict transitions also disable canDecide.
        setup.composeTutorialComment()
        model.submitDraft()
        model.decide(.changesRequested)
        XCTAssertFalse(model.canDecide)
        setup.showRevision()
        model.setOnlySinceLastRound(false)
        XCTAssertTrue(model.canDecide)
        XCTAssertTrue(model.canApprove)
        model.decide(.approved)
        XCTAssertFalse(model.canDecide)
        XCTAssertFalse(model.canApprove)
    }

}
