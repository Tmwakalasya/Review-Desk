import XCTest
@testable import ReviewDesk

final class SyntaxTests: XCTestCase {
    func testFullFileStateColorsEachSideAcrossHiddenContext() async throws {
        let before = "/* starts outside the hunk\n" + String(repeating: "comment\n", count: 8) + "let value = 42;\n*/\n"
        let after = "/* starts outside the hunk\n" + String(repeating: "comment\n", count: 7) + "*/\nlet value = 43;\n"
        let result = await SyntaxHighlighter.shared.highlight(SyntaxInput(path: "example.rs", previousPath: nil, before: before, after: after))
        XCTAssertNil(result.failure)
        let rows = DiffParser.rows("@@ -10 +10 @@\n-let value = 42;\n+let value = 43;\n")
        let old = try XCTUnwrap(result.spans(for: rows[1]))
        let new = try XCTUnwrap(result.spans(for: rows[2]))
        XCTAssertEqual(old.map(\.text).joined(), "let value = 42;")
        XCTAssertTrue(old.allSatisfy { $0.kind == .comment })
        XCTAssertTrue(new.contains { $0.kind == .keyword && $0.text == "let" })
        XCTAssertTrue(new.contains { $0.kind == .number && $0.text == "43" })
    }

    func testBundledLanguagesPreserveUnicodeMarkupAndSourceIsNeverExecuted() async throws {
        let samples = [
            "a.rs": "fn main() { let café = \"🍵 & <span>\"; }",
            "a.swift": "let greeting = \"hello 👨‍👩‍👧‍👦\" // café",
            "a.go": "package main\nfunc main() { println(\"hi\") }",
            "a.tsx": "const label: string = \"<span class='hljs-keyword'>&amp; &lt;\";\nglobalThis.reviewDeskTokens = () => \"executed\";",
            "a.py": "def greet():\n\treturn 'café <tea> & sugar'",
            "a.json": "{\"title\": \"你好\", \"enabled\": true}",
            "a.html": "<div title=\"a &amp; b\">🦀</div>",
            "Cargo.toml": "[package]\nname = \"desk\"\nversion = \"1.0.0\"",
            "a.yaml": "name: desk\nenabled: true",
        ]
        for (path, source) in samples.sorted(by: { $0.key < $1.key }) {
            let result = await SyntaxHighlighter.shared.highlight(SyntaxInput(path: path, previousPath: nil, before: nil, after: source))
            XCTAssertNil(result.failure, path)
            XCTAssertEqual(result.after.map { $0.map(\.text).joined() }.joined(separator: "\n"), source.replacingOccurrences(of: "\t", with: "    "), path)
            XCTAssertTrue(result.after.flatMap { $0 }.contains { $0.kind != .plain }, path)
        }
        let probe = await SyntaxHighlighter.shared.highlight(SyntaxInput(path: "safe.js", previousPath: nil, before: nil, after: "const answer = 42;"))
        XCTAssertNil(probe.failure)
        XCTAssertEqual(probe.after.flatMap { $0 }.map(\.text).joined(), "const answer = 42;")
    }

    func testCRLFAndTabsKeepDiffLinesAndCommentCoordinates() async throws {
        let before = "let x = 1;\r\n\t// before\r\n"
        let after = "let x = 2;\r\n\t// after\r\n"
        let patch = "@@ -1,2 +1,2 @@\r\n-let x = 1;\r\n-\t// before\r\n+let x = 2;\r\n+\t// after\r\n\\ No newline at end of file\r\n"
        let rows = DiffParser.rows(patch)
        XCTAssertEqual(rows.count, 6)
        XCTAssertEqual(rows[2].old, 2)
        XCTAssertEqual(rows[4].new, 2)
        XCTAssertEqual(rows[4].text, "    // after")
        let highlighted = await SyntaxHighlighter.shared.highlight(SyntaxInput(path: "a.rs", previousPath: nil, before: before, after: after))
        for row in rows where row.kind == .removed || row.kind == .added {
            XCTAssertNotNil(highlighted.spans(for: row))
        }
        let changed = DiffRow(id: 4, kind: .added, old: nil, new: 2, text: "a different snapshot")
        XCTAssertNil(highlighted.spans(for: changed))
    }

    func testUnknownMissingLargeAndRenamedFilesKeepPlainFallback() async {
        for input in [
            SyntaxInput(path: "notes.unknown", previousPath: nil, before: nil, after: "let x = 1;"),
            SyntaxInput(path: "a.rs", previousPath: nil, before: nil, after: nil),
            SyntaxInput(path: "a.rs", previousPath: nil, before: nil, after: String(repeating: "// comment\n", count: 30_000)),
            SyntaxInput(path: "a.js", previousPath: nil, before: nil, after: String(repeating: "x", count: 10_001))
        ] {
            let result = await SyntaxHighlighter.shared.highlight(input)
            XCTAssertNil(result.failure)
            XCTAssertTrue(result.after.isEmpty)
        }
        let renamed = await SyntaxHighlighter.shared.highlight(SyntaxInput(path: "example.txt", previousPath: "example.rs", before: "let x = 1;", after: "let x = 1;"))
        XCTAssertFalse(renamed.before.isEmpty)
        XCTAssertTrue(renamed.after.isEmpty)
    }

    func testCancelledHighlightDoesNotReturnColors() async {
        let task = Task {
            withUnsafeCurrentTask { $0?.cancel() }
            return await SyntaxHighlighter.shared.highlight(SyntaxInput(path: "a.rs", previousPath: nil, before: nil, after: "let x = 1;"))
        }
        let result = await task.value
        XCTAssertTrue(result.before.isEmpty)
        XCTAssertTrue(result.after.isEmpty)
        XCTAssertNil(result.failure)
    }
}

@MainActor
final class AppearanceTests: XCTestCase {
    func testChoicesPersistAndSystemAndSnapshotModesRemainIndependent() {
        let name = "review-desk-appearance-test-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defer { defaults.removePersistentDomain(forName: name) }
        let first = AppearanceSettings(defaults: defaults)
        XCTAssertEqual(first.theme, .system)
        XCTAssertNil(first.theme.colorScheme)
        XCTAssertTrue(first.syntaxHighlighting)
        first.theme = .midnight
        first.syntaxHighlighting = false
        let reopened = AppearanceSettings(defaults: defaults)
        XCTAssertEqual(reopened.theme, .midnight)
        XCTAssertEqual(reopened.theme.colorScheme, .dark)
        XCTAssertFalse(reopened.syntaxHighlighting)
        XCTAssertEqual(reopened.colorScheme(snapshotAppearance: "light"), .light)
        XCTAssertEqual(reopened.theme, .midnight)
        reopened.theme = .studio
        XCTAssertEqual(reopened.colorScheme(snapshotAppearance: nil), .light)
        reopened.theme = .system
        XCTAssertNil(AppearanceSettings(defaults: defaults).theme.colorScheme)
        defaults.set("an unknown future theme", forKey: "deskAppearance")
        XCTAssertEqual(AppearanceSettings(defaults: defaults).theme, .system)
    }

    func testRealInterdiffUsesEarlierTextAndRestoresBaseForRevertedFiles() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("review-desk-syntax-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        defer { do { try FileManager.default.removeItem(at: directory) } catch { XCTFail("Cleanup failed: \(error)") } }
        let cli = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("target/release/review-desk").path
        let db = directory.appendingPathComponent(".git/reviews.db").path
        func run(_ command: String, _ arguments: [String]) throws {
            let process = Process(); process.executableURL = URL(fileURLWithPath: command); process.arguments = arguments
            process.currentDirectoryURL = directory
            var env = ProcessInfo.processInfo.environment; env["REVIEW_DESK_DB"] = db; process.environment = env
            let pipe = Pipe(); process.standardOutput = pipe; process.standardError = pipe
            try process.run(); let output = pipe.fileHandleForReading.readDataToEndOfFile(); process.waitUntilExit()
            guard process.terminationStatus == 0 else { throw CoreError(message: String(decoding: output, as: UTF8.self)) }
        }
        func write(_ name: String, _ text: String) throws {
            try text.write(to: directory.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        let base = "let count = 1\n"
        let revision = "let count = 2\n"
        try run("/usr/bin/git", ["init", "--quiet"])
        try write("a.swift", base)
        try write("b.go", "package main\n")
        try run("/usr/bin/git", ["add", "."])
        try run("/usr/bin/git", ["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "--quiet", "-m", "base"])
        try write("a.swift", revision)
        try write("new.rs", "let created = true;\n")
        try run(cli, ["submit", "--title", "A revision"])
        try write("a.swift", base)
        try FileManager.default.removeItem(at: directory.appendingPathComponent("new.rs"))
        try write("b.go", "package main\nfunc main() {}\n")
        try run(cli, ["submit", "--review", "1", "--summary", "Revert and revise"])
        let model = AppModel(database: db)
        model.refreshList(); model.select(review: 1)
        XCTAssertTrue(model.showingInterdiff)
        for path in model.visiblePaths {
            model.selectFile(path)
            let file = try XCTUnwrap(model.currentFile)
            let highlight = await SyntaxHighlighter.shared.highlight(file.syntaxInput)
            XCTAssertNil(highlight.failure)
            for row in DiffParser.rows(file.patch) where [.added, .removed, .context].contains(row.kind) {
                XCTAssertNotNil(highlight.spans(for: row), "\(path): \(row.text)")
            }
            if path == "a.swift" {
                XCTAssertTrue(file.backToBase)
                XCTAssertEqual(file.beforeText, revision)
                XCTAssertEqual(file.afterText, base)
            }
            if path == "new.rs" { XCTAssertNil(file.afterText) }
        }
        model.setOnlySinceLastRound(false)
        model.selectFile("b.go")
        XCTAssertEqual(model.currentFile?.beforeText, "package main\n")
        XCTAssertEqual(model.currentFile?.afterText, "package main\nfunc main() {}\n")
    }
}
