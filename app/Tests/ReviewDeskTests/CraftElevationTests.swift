import AppKit
import XCTest
@testable import ReviewDesk

final class CraftElevationTests: XCTestCase {
    // MARK: - WordDiff

    func testWordDiffHighlightsOnlyChangedTokensInPairedLines() {
        let old = "let retries = 1;"
        let new = "let retries = 3;"
        let (oldSpans, newSpans) = WordDiff.diffLines(old: old, new: new)
        XCTAssertEqual(oldSpans, [WordDiff.Span(lowerBound: 14, upperBound: 15)])
        XCTAssertEqual(newSpans, [WordDiff.Span(lowerBound: 14, upperBound: 15)])
    }

    func testWordDiffSkipsUnrelatedRewritesAndOversizedLines() {
        let (oldSpans, newSpans) = WordDiff.diffLines(
            old: "completely different original sentence",
            new: "12345 67890"
        )
        XCTAssertTrue(oldSpans.isEmpty)
        XCTAssertTrue(newSpans.isEmpty)

        let hugeOld = String(repeating: "a", count: WordDiff.maxLineLength + 10)
        let hugeNew = String(repeating: "a", count: WordDiff.maxLineLength + 9) + "b"
        let (bigOld, bigNew) = WordDiff.diffLines(old: hugeOld, new: hugeNew)
        XCTAssertTrue(bigOld.isEmpty)
        XCTAssertTrue(bigNew.isEmpty)
    }

    func testWordDiffHighlightsPairsAcrossPatchWithUnequalBlocks() {
        let patch = """
        @@ -1,4 +1,3 @@
         fn main() {
        -    let count = 10;
        -    let extra = 20;
        +    let count = 42;
         }
        """
        let rows = DiffParser.rows(patch)
        let highlights = WordDiff.highlights(for: rows)
        // Row 2 ("    let count = 10;") pairs with Row 4 ("    let count = 42;"); Row 3 has no partner.
        XCTAssertEqual(highlights[2], [WordDiff.Span(lowerBound: 16, upperBound: 18)])
        XCTAssertNil(highlights[3])
        XCTAssertEqual(highlights[4], [WordDiff.Span(lowerBound: 16, upperBound: 18)])
    }

    // MARK: - FileTreeBuilder

    func testFileTreeCompactsSingleChildChainsCollapsesAndAutoExpandsOnFilter() {
        let entries = [
            FileTreeEntry(path: "app/Sources/ReviewDesk/DiffPane.swift", viewed: true, commentCount: 2, isOmitted: false),
            FileTreeEntry(path: "app/Sources/ReviewDesk/ReviewPane.swift", viewed: false, commentCount: 1, isOmitted: false),
            FileTreeEntry(path: "src/interdiff.rs", viewed: false, commentCount: 0, isOmitted: true),
            FileTreeEntry(path: "Cargo.toml", viewed: true, commentCount: 0, isOmitted: false),
        ]

        XCTAssertTrue(FileTreeBuilder.hasDirectories(entries))
        let expanded = FileTreeBuilder.build(entries: entries)
        XCTAssertEqual(expanded.count, 6)
        guard case .folder(let appFolder) = expanded[0] else {
            return XCTFail("Expected compacted app/Sources/ReviewDesk folder first")
        }
        XCTAssertEqual(appFolder.path, "app/Sources/ReviewDesk")
        XCTAssertEqual(appFolder.name, "app/Sources/ReviewDesk")
        XCTAssertEqual(appFolder.fileCount, 2)
        XCTAssertEqual(appFolder.viewedCount, 1)
        XCTAssertEqual(appFolder.commentCount, 3)
        XCTAssertEqual(appFolder.omittedCount, 0)
        XCTAssertFalse(appFolder.isCollapsed)

        // Collapsing hides its children.
        let collapsed = FileTreeBuilder.build(
            entries: entries,
            collapsedFolders: ["app/Sources/ReviewDesk"]
        )
        XCTAssertEqual(collapsed.count, 4)
        XCTAssertFalse(collapsed.contains {
            if case .file(let f) = $0 { return f.path == "app/Sources/ReviewDesk/DiffPane.swift" }
            return false
        })

        // Filtering ignores collapsed state so matches remain immediately visible.
        let filtered = FileTreeBuilder.build(
            entries: entries,
            filter: "diffpane",
            collapsedFolders: ["app/Sources/ReviewDesk"]
        )
        XCTAssertEqual(filtered.count, 2)
        XCTAssertTrue(filtered.contains {
            if case .file(let f) = $0 { return f.path == "app/Sources/ReviewDesk/DiffPane.swift" }
            return false
        })

        XCTAssertEqual(
            FileTreeBuilder.ancestorPaths(of: "app/Sources/ReviewDesk/DiffPane.swift"),
            ["app", "app/Sources", "app/Sources/ReviewDesk"]
        )
        XCTAssertFalse(FileTreeBuilder.hasDirectories([
            FileTreeEntry(path: "README.md", viewed: false, commentCount: 0, isOmitted: false)
        ]))
    }

    // MARK: - CommentMarkdown & FeedbackFormatter

    func testCommentMarkdownParsesSuggestionsTemplatesAndUnclosedFences() {
        let body = """
        Prefer a clearer timeout:

        ```suggestion
        let timeout = 30
        ```

        Also avoid magic numbers.
        """
        let segments = CommentMarkdown.parse(body)
        XCTAssertEqual(segments, [
            .text("Prefer a clearer timeout:"),
            .suggestion("let timeout = 30"),
            .text("Also avoid magic numbers."),
        ])
        XCTAssertTrue(CommentMarkdown.containsSuggestion(body))

        // Empty suggestion (deletion) and tilde fence.
        let deletion = CommentMarkdown.parse("~~~suggestion\n~~~")
        XCTAssertEqual(deletion, [.suggestion("")])

        // Unclosed fence stays plain text.
        let unclosed = "```suggestion\nnot closed"
        XCTAssertEqual(CommentMarkdown.parse(unclosed), [.text(unclosed)])

        // Extracting original lines & building template (handles backtick collision).
        let source = "line1\r\nlet code = ```hi```\r\nline3\r\n"
        let extracted = CommentMarkdown.extractOriginalLines(text: source, line: 2, endLine: 2)
        XCTAssertEqual(extracted, ["let code = ```hi```"])

        let templated = CommentMarkdown.appendSuggestionTemplate(to: "Try this:", originalLines: extracted)
        XCTAssertTrue(templated.contains("````suggestion\nlet code = ```hi```\n````"), templated)
    }

    func testInterdiffDecodesCumulativeAndLegacyPayloadsAndOmittedDetection() throws {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase

        let cumulativeJSON = """
        {"earlier":1,"later":3,"baseline_reason":"last_reviewed","cumulative":true,"skipped_rounds":1,"base_moved":false,"files":[]}
        """
        let cumulative = try decoder.decode(Interdiff.self, from: Data(cumulativeJSON.utf8))
        XCTAssertEqual(cumulative.earlier, 1)
        XCTAssertEqual(cumulative.later, 3)
        XCTAssertEqual(cumulative.baselineReason, .lastReviewed)
        XCTAssertTrue(cumulative.cumulative)
        XCTAssertEqual(cumulative.skippedRounds, 1)
        XCTAssertEqual(cumulative.shortBaselineLabel, "round 1 (last reviewed)")

        let legacyJSON = #"{"earlier":1,"base_moved":false,"files":[]}"#
        let legacy = try decoder.decode(Interdiff.self, from: Data(legacyJSON.utf8))
        XCTAssertEqual(legacy.baselineReason, .previousRound)
        XCTAssertFalse(legacy.cumulative)
        XCTAssertEqual(legacy.skippedRounds, 0)
        XCTAssertEqual(legacy.shortBaselineLabel, "round 1")

        let oversized = RoundFile(
            path: "huge.txt", previousPath: nil, change: .added, patch: nil,
            notice: "Working tree version is 600 KiB, over the 512 KiB limit — diff omitted.",
            before: nil, after: nil, viewed: false
        )
        let empty = RoundFile(
            path: "empty.txt", previousPath: nil, change: .added, patch: nil,
            notice: "Empty file.", before: nil, after: "", viewed: false
        )
        let renameOnly = RoundFile(
            path: "new.txt", previousPath: "old.txt", change: .renamed, patch: nil,
            notice: "Renamed with no content changes.", before: "same\n", after: "same\n", viewed: false
        )
        XCTAssertTrue(oversized.isDiffOmitted)
        XCTAssertFalse(empty.isDiffOmitted)
        XCTAssertFalse(renameOnly.isDiffOmitted)
    }

    func testBundledGeistFontsRegisterOffline() {
        let count = DeskFonts.registerIfNeeded()
        XCTAssertEqual(count, DeskFonts.bundledFontNames.count)
        for name in DeskFonts.bundledFontNames {
            XCTAssertTrue(DeskFonts.isAvailable(name), "Expected bundled font \(name) to be registered")
        }
    }
}

@MainActor
final class CumulativeInterdiffAndCopyFeedbackModelTests: XCTestCase {
    private var cli: String {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("target/release/review-desk").path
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

    func testCumulativeInterdiffLoadsLastReviewedBaselineAndCopyFeedbackFormatsMarkdown() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("review-desk-craft-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false)
        defer { do { try FileManager.default.removeItem(at: dir) } catch { XCTFail("Cleanup failed: \(error)") } }
        let db = dir.appendingPathComponent(".git/reviews.db").path

        try run("/usr/bin/git", ["init", "--quiet"], in: dir, db: db)
        try "let alpha = 1;\n".write(to: dir.appendingPathComponent("alpha.rs"), atomically: true, encoding: .utf8)
        try "let beta = 1;\n".write(to: dir.appendingPathComponent("beta.rs"), atomically: true, encoding: .utf8)
        try run("/usr/bin/git", ["add", "."], in: dir, db: db)
        try run("/usr/bin/git", [
            "-c", "user.name=Test",
            "-c", "user.email=test@example.invalid",
            "-c", "commit.gpgsign=false",
            "-c", "core.hooksPath=/dev/null",
            "commit", "--quiet", "-m", "base",
        ], in: dir, db: db)

        // Round 1: edits alpha.rs
        try "let alpha = 2;\n".write(to: dir.appendingPathComponent("alpha.rs"), atomically: true, encoding: .utf8)
        try run(cli, ["submit", "--title", "Cumulative & feedback test"], in: dir, db: db)

        let model = AppModel(database: db)
        model.refreshList()
        model.select(review: 1)

        // Insert a suggestion on alpha.rs line 1 and verify template + copy feedback.
        model.startComment(path: "alpha.rs", line: 1, side: .new)
        model.insertSuggestionTemplate()
        XCTAssertTrue(model.draft?.text.contains("```suggestion\nlet alpha = 2;\n```") == true)
        model.draft?.text = "Bump to 3:\n\n```suggestion\nlet alpha = 3;\n```"
        model.submitDraft()

        let markdown = try XCTUnwrap(model.formattedFeedbackMarkdown)
        XCTAssertTrue(markdown.contains("# Review #1 · Cumulative & feedback test"), markdown)
        XCTAssertTrue(markdown.contains("alpha.rs:1"), markdown)
        XCTAssertTrue(markdown.contains("> 1 | let alpha = 2;"), markdown)
        XCTAssertTrue(markdown.contains("```suggestion\nlet alpha = 3;\n```"), markdown)
        XCTAssertTrue(model.copyFeedback())
        XCTAssertEqual(NSPasteboard.general.string(forType: .string), markdown)

        // Request changes on Round 1, then submit Round 2 (edits alpha) and Round 3 (edits beta).
        model.decide(.changesRequested)
        try "let alpha = 3;\n".write(to: dir.appendingPathComponent("alpha.rs"), atomically: true, encoding: .utf8)
        try run(cli, ["submit", "--review", "1", "--summary", "Round 2 alpha"], in: dir, db: db)
        try "let beta = 2;\n".write(to: dir.appendingPathComponent("beta.rs"), atomically: true, encoding: .utf8)
        try run(cli, ["submit", "--review", "1", "--summary", "Round 3 beta"], in: dir, db: db)

        model.reload(keepPosition: false)
        XCTAssertEqual(model.selectedRound, 3)
        XCTAssertTrue(model.showingInterdiff)
        XCTAssertEqual(model.interdiff?.earlier, 1)
        XCTAssertEqual(model.interdiff?.baselineReason, .lastReviewed)
        XCTAssertEqual(model.interdiff?.cumulative, true)
        XCTAssertEqual(model.interdiff?.skippedRounds, 1)
        XCTAssertEqual(Set(model.visiblePaths), Set(["alpha.rs", "beta.rs"]))
        // Earlier comments come from Round 1 (the last reviewed round), not Round 2!
        XCTAssertEqual(model.earlierComments.count, 1)
        XCTAssertEqual(model.earlierComments.first?.path, "alpha.rs")
    }
}
