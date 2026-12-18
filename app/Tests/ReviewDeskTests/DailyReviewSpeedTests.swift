import XCTest
@testable import ReviewDesk

final class DiffTriageHelpersTests: XCTestCase {
    func testCommentDecodesWithAndWithoutEndLine() throws {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase

        let withRangeJSON = #"{"id":1,"path":"src/lib.rs","line":42,"end_line":51,"side":"new","body":"Extract helper","created_at":1000}"#
        let ranged = try decoder.decode(Comment.self, from: Data(withRangeJSON.utf8))
        XCTAssertEqual(ranged.line, 42)
        XCTAssertEqual(ranged.endLine, 51)
        XCTAssertTrue(ranged.isRange)
        XCTAssertEqual(DiffParser.lineRangeLabel(line: 42, endLine: 51, side: .new), "Lines 42–51")
        XCTAssertEqual(DiffParser.lineRangeLabel(line: 42, endLine: 51, side: .old), "Lines 42–51 · base version")

        let singleLineJSON = #"{"id":2,"path":"src/lib.rs","line":42,"side":"old","body":"Why remove?","created_at":1001}"#
        let single = try decoder.decode(Comment.self, from: Data(singleLineJSON.utf8))
        XCTAssertEqual(single.line, 42)
        XCTAssertNil(single.endLine)
        XCTAssertFalse(single.isRange)
        XCTAssertEqual(DiffParser.lineRangeLabel(line: 42, endLine: nil, side: .new), "Line 42")
        XCTAssertEqual(DiffParser.lineRangeLabel(line: 42, endLine: 42, side: .old), "Line 42 · base version")
    }

    func testRangeCommentAnchorsBelowEndLineWithFallbackToStartLine() throws {
        let patch = """
        @@ -1,4 +1,5 @@
         let a = 1;
        +let b = 2;
        +let c = 3;
         let d = 4;
         let e = 5;
        """
        let rows = DiffParser.rows(patch)
        let row2 = try XCTUnwrap(DiffParser.rowIndex(side: .new, line: 2, rows: rows))
        let row4 = try XCTUnwrap(DiffParser.rowIndex(side: .new, line: 4, rows: rows))

        // Both start and end visible -> anchors under endLine.
        XCTAssertEqual(DiffParser.anchorRowIndex(side: .new, line: 2, endLine: 4, rows: rows), row4)
        // endLine outside visible diff -> falls back cleanly to start line.
        XCTAssertEqual(DiffParser.anchorRowIndex(side: .new, line: 2, endLine: 99, rows: rows), row2)
        // Single line -> anchors under start line.
        XCTAssertEqual(DiffParser.anchorRowIndex(side: .new, line: 2, endLine: nil, rows: rows), row2)

        let file = FileContext(
            path: "src/lib.rs", previousPath: nil, change: .modified, interdiffKind: nil,
            backToBase: false, patch: patch, notice: nil, viewed: false, comments: [],
            earlierComments: [], canCommentNew: true, canCommentOld: true, canToggleViewed: true,
            beforeText: nil, afterText: nil
        )
        XCTAssertEqual(file.commentRow(side: .new, line: 2, endLine: 4, rows: rows), row4)
        XCTAssertEqual(file.commentRow(side: .new, line: 2, endLine: 99, rows: rows), row2)
    }

    func testIsGeneratedOrLockfileMatchesExpectedPatterns() {
        let positive = [
            "Cargo.lock",
            "nested/dir/Cargo.lock",
            "package-lock.json",
            "web/package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
            "app/Package.resolved",
            "ios/Podfile.lock",
            "poetry.lock",
            "uv.lock",
            "composer.lock",
            "Gemfile.lock",
            "go.sum",
            "dist/bundle.min.js",
            "public/styles.min.css",
            "api/v1/service.pb.go",
            "src/schema.generated.ts",
            "Sources/Models/Query.generated.swift",
            "lib/models/user.g.dart",
        ]
        for path in positive {
            XCTAssertTrue(DiffParser.isGeneratedOrLockfile(path), "Expected \(path) to be collapsed")
        }

        let negative = [
            "src/main.rs",
            "Cargo.toml",
            "package.json",
            "Package.swift",
            "go.mod",
            "web/app.js",
            "web/styles.css",
            "src/generated.rs",
            "src/lockfile.swift",
            "lib/user.dart",
            "proto/service.go",
            "README.md",
        ]
        for path in negative {
            XCTAssertFalse(DiffParser.isGeneratedOrLockfile(path), "Expected \(path) not to be collapsed")
        }
    }

    func testMatchingRowIDsIsCaseInsensitiveAndSkipsHunksGapsAndNotes() {
        let rows: [DiffRow] = [
            DiffRow(id: 0, kind: .gap, old: nil, new: nil, text: "Token in gap", hiddenLines: 10),
            DiffRow(id: 1, kind: .hunk, old: 10, new: 10, text: "Line 10 · fn TokenHandler()"),
            DiffRow(id: 2, kind: .context, old: 10, new: 10, text: "let token = fetch();"),
            DiffRow(id: 3, kind: .removed, old: 11, new: nil, text: "validate(TOKEN);"),
            DiffRow(id: 4, kind: .added, old: nil, new: 11, text: "verify(token_value);"),
            DiffRow(id: 5, kind: .context, old: 12, new: 12, text: "return ok;"),
            DiffRow(id: 6, kind: .note, old: nil, new: nil, text: "No newline at end of file"),
        ]
        XCTAssertEqual(DiffParser.matchingRowIDs(query: "TOKEN", in: rows), [2, 3, 4])
        XCTAssertEqual(DiffParser.matchingRowIDs(query: "newline", in: rows), [])
        XCTAssertEqual(DiffParser.matchingRowIDs(query: "", in: rows), [])
        XCTAssertEqual(DiffParser.matchingRowIDs(query: "missing", in: rows), [])
    }

    func testNextHunkIDNavigatesForwardBackwardAndWraps() {
        let rows: [DiffRow] = [
            DiffRow(id: 0, kind: .hunk, old: 1, new: 1, text: "Line 1"),
            DiffRow(id: 1, kind: .added, old: nil, new: 1, text: "a"),
            DiffRow(id: 2, kind: .hunk, old: 20, new: 21, text: "Line 21"),
            DiffRow(id: 3, kind: .added, old: nil, new: 21, text: "b"),
            DiffRow(id: 4, kind: .hunk, old: 50, new: 52, text: "Line 52"),
            DiffRow(id: 5, kind: .removed, old: 50, new: nil, text: "c"),
        ]
        // Starting with no active hunk
        XCTAssertEqual(DiffParser.nextHunkID(in: rows, current: nil, delta: 1), 0)
        XCTAssertEqual(DiffParser.nextHunkID(in: rows, current: nil, delta: -1), 4)
        // Forward traversal + wrap
        XCTAssertEqual(DiffParser.nextHunkID(in: rows, current: 0, delta: 1), 2)
        XCTAssertEqual(DiffParser.nextHunkID(in: rows, current: 2, delta: 1), 4)
        XCTAssertEqual(DiffParser.nextHunkID(in: rows, current: 4, delta: 1), 0)
        // Backward traversal + wrap
        XCTAssertEqual(DiffParser.nextHunkID(in: rows, current: 4, delta: -1), 2)
        XCTAssertEqual(DiffParser.nextHunkID(in: rows, current: 2, delta: -1), 0)
        XCTAssertEqual(DiffParser.nextHunkID(in: rows, current: 0, delta: -1), 4)
        // Empty / no hunks
        XCTAssertNil(DiffParser.nextHunkID(in: [], current: nil, delta: 1))
        XCTAssertNil(DiffParser.nextHunkID(in: [DiffRow(id: 1, kind: .added, old: nil, new: 1, text: "x")], current: nil, delta: 1))
    }

    func testReviewSummaryDecodesDiffstatsAndBackwardsCompatibleDefaults() throws {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase

        let v08JSON = """
        {"id":7,"title":"Speed up diff","repo_root":"/tmp/repo","agent":"Codex","status":"needs_review","rounds":2,"files":5,"viewed_files":3,"added_lines":142,"removed_lines":38,"updated_at":1700000000}
        """
        let summary = try decoder.decode(ReviewSummary.self, from: Data(v08JSON.utf8))
        XCTAssertEqual(summary.id, 7)
        XCTAssertEqual(summary.files, 5)
        XCTAssertEqual(summary.viewedFiles, 3)
        XCTAssertEqual(summary.addedLines, 142)
        XCTAssertEqual(summary.removedLines, 38)

        let legacyJSON = """
        {"id":8,"title":"Legacy payload","repo_root":"/tmp/repo","agent":null,"status":"approved","rounds":1,"files":2,"updated_at":1700000001}
        """
        let legacy = try decoder.decode(ReviewSummary.self, from: Data(legacyJSON.utf8))
        XCTAssertEqual(legacy.viewedFiles, 0)
        XCTAssertEqual(legacy.addedLines, 0)
        XCTAssertEqual(legacy.removedLines, 0)
    }
}

@MainActor
final class DailyReviewSpeedModelTests: XCTestCase {
    private var cli: String {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("target/release/review-desk").path
    }

    private func makeRepoAndDB() throws -> (dir: URL, db: String) {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("review-desk-v08-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false)
        let db = dir.appendingPathComponent(".git/reviews.db").path
        try run("/usr/bin/git", ["init", "--quiet"], in: dir, db: db)
        let source = dir.appendingPathComponent("service.rs")
        let base = (1...20).map { "let line\($0) = \($0);" }.joined(separator: "\n") + "\n"
        try base.write(to: source, atomically: true, encoding: .utf8)
        try run("/usr/bin/git", ["add", "."], in: dir, db: db)
        try run("/usr/bin/git", [
            "-c", "user.name=Test",
            "-c", "user.email=test@example.invalid",
            "-c", "commit.gpgsign=false",
            "-c", "core.hooksPath=/dev/null",
            "commit", "--quiet", "-m", "base",
        ], in: dir, db: db)
        return (dir, db)
    }

    private func run(_ command: String, _ arguments: [String], in directory: URL, db: String) throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: command)
        process.arguments = arguments
        process.currentDirectoryURL = directory
        var env = ProcessInfo.processInfo.environment
        env["REVIEW_DESK_DB"] = db
        process.environment = env
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = pipe
        try process.run()
        let output = pipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            throw CoreError(message: String(decoding: output, as: UTF8.self))
        }
    }

    func testDraftRangeExtensionPreservesTextNormalizesAndSubmitsEndLine() throws {
        let (dir, db) = try makeRepoAndDB()
        defer { do { try FileManager.default.removeItem(at: dir) } catch { XCTFail("Cleanup failed: \(error)") } }

        var lines = (1...20).map { "let line\($0) = \($0);" }
        lines[4] = "let line5 = 500;"
        lines[5] = "let line6 = 600;"
        lines[6] = "let line7 = 700;"
        try (lines.joined(separator: "\n") + "\n").write(
            to: dir.appendingPathComponent("service.rs"), atomically: true, encoding: .utf8)
        try run(cli, ["submit", "--title", "Range comments test"], in: dir, db: db)

        let model = AppModel(database: db)
        model.refreshList()
        model.select(review: 1)
        let path = try XCTUnwrap(model.selectedFile)

        // Start a comment on line 6 and type text before extending range.
        model.selectCommentLine(path: path, line: 6, side: .new, extendRange: false)
        model.draft?.text = "Consolidate these assignments."
        XCTAssertEqual(model.draft?.line, 6)
        XCTAssertNil(model.draft?.endLine)

        // Shift-clicking the exact same line keeps endLine normalized to nil.
        model.selectCommentLine(path: path, line: 6, side: .new, extendRange: true)
        XCTAssertEqual(model.draft?.line, 6)
        XCTAssertNil(model.draft?.endLine)
        XCTAssertEqual(model.draft?.text, "Consolidate these assignments.")

        // Shift-click line 9 -> extends downward without triggering protectDraft().
        model.selectCommentLine(path: path, line: 9, side: .new, extendRange: true)
        XCTAssertEqual(model.draft?.line, 6)
        XCTAssertEqual(model.draft?.endLine, 9)
        XCTAssertEqual(model.draft?.text, "Consolidate these assignments.")
        XCTAssertNil(model.toast)

        // Shift-click line 4 -> extends upward and keeps existing endLine + text.
        model.selectCommentLine(path: path, line: 4, side: .new, extendRange: true)
        XCTAssertEqual(model.draft?.line, 4)
        XCTAssertEqual(model.draft?.endLine, 9)
        XCTAssertEqual(model.draft?.text, "Consolidate these assignments.")

        // Shift-click on a different side does NOT silently retarget non-empty draft.
        model.selectCommentLine(path: path, line: 5, side: .old, extendRange: true)
        XCTAssertEqual(model.draft?.line, 4)
        XCTAssertEqual(model.draft?.endLine, 9)
        XCTAssertEqual(model.draft?.side, .new)
        XCTAssertEqual(model.draft?.text, "Consolidate these assignments.")

        // adjustDraftEndLine clamps to [start, maxLine] and normalizes end == start to nil.
        model.adjustDraftEndLine(by: 50)
        XCTAssertEqual(model.draft?.endLine, 20)
        model.adjustDraftEndLine(by: -100)
        XCTAssertNil(model.draft?.endLine)
        model.adjustDraftEndLine(by: 3)
        XCTAssertEqual(model.draft?.line, 4)
        XCTAssertEqual(model.draft?.endLine, 7)

        // Submit through the Rust bridge and verify end_line round-trips.
        model.submitDraft()
        XCTAssertNil(model.draft)
        let saved = try XCTUnwrap(model.round?.comments.first)
        XCTAssertEqual(saved.path, "service.rs")
        XCTAssertEqual(saved.line, 4)
        XCTAssertEqual(saved.endLine, 7)
        XCTAssertEqual(saved.side, .new)
        XCTAssertEqual(saved.body, "Consolidate these assignments.")

        // Also check diffstats & viewed progress on ReviewSummary.
        let summaryBefore = try XCTUnwrap(model.reviews.first)
        XCTAssertEqual(summaryBefore.addedLines, 3)
        XCTAssertEqual(summaryBefore.removedLines, 3)
        XCTAssertEqual(summaryBefore.viewedFiles, 0)

        model.toggleViewed("service.rs")
        let summaryAfter = try XCTUnwrap(model.reviews.first)
        XCTAssertEqual(summaryAfter.viewedFiles, 1)

        // Search and hunk command triggers increment tokens when a file is selected.
        let searchBefore = model.searchRequestToken
        let hunkBefore = model.hunkJumpToken
        model.requestDiffSearch()
        model.moveHunk(by: 1)
        XCTAssertEqual(model.searchRequestToken, searchBefore + 1)
        XCTAssertEqual(model.hunkJumpToken, hunkBefore + 1)
        XCTAssertEqual(model.hunkJumpDelta, 1)

        // startComment normalizes reversed ranges and single-line endLine == line.
        model.startComment(path: path, line: 12, endLine: 8, side: .new)
        XCTAssertEqual(model.draft?.line, 8)
        XCTAssertEqual(model.draft?.endLine, 12)
        model.draft = nil
        model.startComment(path: path, line: 8, endLine: 8, side: .new)
        XCTAssertEqual(model.draft?.line, 8)
        XCTAssertNil(model.draft?.endLine)
    }

    func testDeleteReviewRemovesFromDatabaseClearsSelectionAndIsBlockedInTutorial() throws {
        let (dir, db) = try makeRepoAndDB()
        defer { do { try FileManager.default.removeItem(at: dir) } catch { XCTFail("Cleanup failed: \(error)") } }

        try "let changed = 1;\n".write(
            to: dir.appendingPathComponent("first.rs"), atomically: true, encoding: .utf8)
        try run(cli, ["submit", "--title", "First review"], in: dir, db: db)
        try "let second = 2;\n".write(
            to: dir.appendingPathComponent("second.rs"), atomically: true, encoding: .utf8)
        try run(cli, ["submit", "--title", "Second review"], in: dir, db: db)

        let model = AppModel(database: db)
        model.refreshList()
        XCTAssertEqual(Set(model.reviews.map(\.id)), Set([1, 2]))

        model.select(review: 1)
        model.startComment(path: model.selectedFile, line: 1, side: .new, text: "Unsaved draft on deleted review")
        XCTAssertNotNil(model.draft)

        model.requestDeleteReview(1)
        XCTAssertEqual(model.pendingDeleteReview?.id, 1)

        model.deleteReview(1)
        XCTAssertNil(model.pendingDeleteReview)
        XCTAssertEqual(model.reviews.map(\.id), [2])
        XCTAssertNil(model.selectedReviewID)
        XCTAssertNil(model.review)
        XCTAssertNil(model.round)
        XCTAssertNil(model.draft)
        XCTAssertEqual(model.toast?.kind, .info)
        XCTAssertEqual(model.toast?.message, "Deleted review #1.")

        // Verify the review is genuinely gone from SQLite.
        XCTAssertThrowsError(try model.call(["op": "review", "id": Int64(1)], as: Review.self))

        // Deleting an unselected review preserves the currently selected review and draft.
        try "let third = 3;\n".write(
            to: dir.appendingPathComponent("third.rs"), atomically: true, encoding: .utf8)
        try run(cli, ["submit", "--title", "Third review"], in: dir, db: db)
        model.refreshList()
        model.select(review: 2)
        model.startComment(path: model.selectedFile, line: 1, side: .new, text: "Keep this draft")
        model.deleteReview(3)
        XCTAssertEqual(model.reviews.map(\.id), [2])
        XCTAssertEqual(model.selectedReviewID, 2)
        XCTAssertEqual(model.draft?.text, "Keep this draft")

        // Verify tutorial mode refuses deletion.
        let tutorial = AppModel(database: db, isTutorial: true)
        tutorial.refreshList()
        XCTAssertEqual(tutorial.reviews.map(\.id), [2])
        tutorial.requestDeleteReview(2)
        XCTAssertNil(tutorial.pendingDeleteReview)
        tutorial.deleteReview(2)
        tutorial.refreshList()
        XCTAssertEqual(tutorial.reviews.map(\.id), [2])
    }
}
