import XCTest
@testable import ReviewDesk

@MainActor
final class RefreshDraftTests: XCTestCase {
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

}
