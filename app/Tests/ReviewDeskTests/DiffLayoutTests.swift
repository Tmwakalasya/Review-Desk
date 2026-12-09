import XCTest
import SwiftUI
@testable import ReviewDesk

final class DiffLayoutTests: XCTestCase {
    private let baseLines = (1...80).map { "let line\($0) = \($0);" }
    private var before: String { baseLines.joined(separator: "\n") + "\n" }
    private var after: String {
        var lines = baseLines
        lines[39] = "let line40 = 400;"
        lines.insert("let inserted = true;", at: 40)
        lines[70] = "let line70 = 700;"
        return lines.joined(separator: "\n") + "\n"
    }
    private func context(_ range: Range<Int>) -> String {
        baseLines[range].map { " \($0)\n" }.joined()
    }
    // Built in steps: one long `+` chain is too slow for the compiler on CI.
    private var patch: String {
        var text = "@@ -37,7 +37,8 @@\n"
        text += context(36..<39)
        text += "-let line40 = 40;\n+let line40 = 400;\n+let inserted = true;\n"
        text += context(40..<43)
        text += "@@ -67,7 +68,7 @@\n"
        text += context(66..<69)
        text += "-let line70 = 70;\n+let line70 = 700;\n"
        text += context(70..<73)
        return text
    }

    func testExpansionPreservesEveryLineAndCoordinateAcrossMultipleHunks() throws {
        let collapsed = DiffParser.contextualRows(patch, before: before, after: after)
        let gaps = collapsed.filter { $0.kind == .gap }
        XCTAssertEqual(gaps.map(\.hiddenLines), [36, 23, 7])
        XCTAssertNil(DiffParser.rowIndex(side: .new, line: 20, rows: collapsed))
        let partial = DiffParser.contextualRows(patch, before: before, after: after, expanded: [gaps[0].id: 20, gaps[1].id: 20])
        XCTAssertEqual(partial.first(where: { $0.kind == .context })?.new, 17)
        XCTAssertNotNil(DiffParser.rowIndex(side: .new, line: 20, rows: partial))
        XCTAssertNil(DiffParser.rowIndex(side: .new, line: 16, rows: partial))
        let expanded = DiffParser.contextualRows(patch, before: before, after: after,
            expanded: Dictionary(uniqueKeysWithValues: gaps.map { ($0.id, Int.max) }))
        XCTAssertFalse(expanded.contains { $0.kind == .gap })
        XCTAssertEqual(Set(expanded.map(\.id)).count, expanded.count)
        for row in partial where row.id < 0 { XCTAssertTrue(expanded.contains(row)) }
        let old = expanded.filter { [.context, .removed].contains($0.kind) }
        let new = expanded.filter { [.context, .added].contains($0.kind) }
        XCTAssertEqual(old.map(\.text).joined(separator: "\n") + "\n", before)
        XCTAssertEqual(new.map(\.text).joined(separator: "\n") + "\n", after)
        XCTAssertEqual(old.compactMap(\.old), (1...80).map(Int64.init))
        XCTAssertEqual(new.compactMap(\.new), (1...81).map(Int64.init))
        // Hunk coordinates must never steal comments from actual code rows.
        let row = try XCTUnwrap(DiffParser.rowIndex(side: .new, line: 37, rows: collapsed))
        XCTAssertEqual(collapsed.first(where: { $0.id == row })?.kind, .context)
    }

    func testEmptyRangesAtStartAndEndDoNotInventOrDropContext() {
        for (old, new, patch) in [
            ("a\nb\nc\n", "intro\na\nb\nc\nend\n", "@@ -0,0 +1 @@\n+intro\n@@ -3,0 +5 @@\n+end\n"),
            ("intro\na\nb\nc\nend\n", "a\nb\nc\n", "@@ -1 +0,0 @@\n-intro\n@@ -5 +3,0 @@\n-end\n")
        ] {
            let collapsed = DiffParser.contextualRows(patch, before: old, after: new)
            XCTAssertEqual(collapsed.filter { $0.kind == .gap }.map(\.hiddenLines), [3])
            let expanded = DiffParser.contextualRows(patch, before: old, after: new,
                expanded: Dictionary(uniqueKeysWithValues: collapsed.filter { $0.kind == .gap }.map { ($0.id, 20) }))
            XCTAssertEqual(expanded.filter { [.context, .removed].contains($0.kind) }.map(\.text).joined(separator: "\n") + "\n", old)
            XCTAssertEqual(expanded.filter { [.context, .added].contains($0.kind) }.map(\.text).joined(separator: "\n") + "\n", new)
        }
    }

    func testUnknownOrInconsistentSnapshotsCannotOfferInventedContext() {
        for (old, new) in [(nil, Optional(after)), (Optional(before), nil),
                           (Optional(before), Optional(after.replacingOccurrences(of: "line1 = 1", with: "line1 = 999"))),
                           (Optional(before), Optional(after.replacingOccurrences(of: "line40 = 400", with: "line40 = 999")))] {
            XCTAssertEqual(DiffParser.contextualRows(patch, before: old, after: new), DiffParser.rows(patch))
        }
        XCTAssertTrue(DiffParser.contextualRows(nil, before: before, after: after).isEmpty)
        let unchanged = DiffParser.contextualRows("", before: "a\r\n\tb\r\n", after: "a\r\n\tb\r\n", expanded: [0: 20])
        XCTAssertEqual(unchanged.map(\.text), ["a", "    b"])
        XCTAssertEqual(unchanged.compactMap(\.new), [1, 2])
        XCTAssertTrue(DiffParser.contextualRows("", before: "", after: "").isEmpty)
    }

    func testSplitPairsPreserveUnequalChangesNotesAndCommentTargets() throws {
        let rows = DiffParser.rows("@@ -1,4 +1,3 @@\n first\n-old one\n-old two\n+new one\n last\n")
        let pairs = DiffParser.pairs(rows)
        XCTAssertEqual(pairs.count, 5)
        XCTAssertEqual(pairs[2].left?.text, "old one")
        XCTAssertEqual(pairs[2].right?.text, "new one")
        XCTAssertEqual(pairs[3].left?.text, "old two")
        XCTAssertNil(pairs[3].right)
        XCTAssertEqual(pairs[4].left?.old, 4)
        XCTAssertEqual(pairs[4].right?.new, 3)
        XCTAssertEqual(Set(pairs.map(\.id)).count, pairs.count)
        for side in [Side.old, .new] {
            for row in rows where [.context, .removed, .added].contains(row.kind) {
                guard let line = side == .old ? row.old : row.new else { continue }
                let id = try XCTUnwrap(DiffParser.rowIndex(side: side, line: line, rows: rows))
                XCTAssertEqual(pairs.filter { $0.rows.contains(where: { $0.id == id }) }.count, 1)
            }
        }
        let eof = DiffParser.pairs(DiffParser.rows("@@ -1 +1 @@\n-old\n\\ No newline at end of file\n+new\n\\ No newline at end of file\n"))
        XCTAssertEqual(eof[1].left?.text, "old")
        XCTAssertEqual(eof[1].right?.text, "new")
        XCTAssertEqual(eof.compactMap(\.heading).filter { $0.kind == .note }.map(\.text),
            ["Before: No newline at end of file", "After: No newline at end of file"])
        let added = DiffParser.pairs(DiffParser.rows("@@ -0,0 +1 @@\n+new\n"))
        XCTAssertNil(added.last?.left)
        XCTAssertEqual(added.last?.right?.new, 1)
    }

    func testExpandedAndSplitContextUsesHighlightingFromTheSelectedSide() async throws {
        let collapsed = DiffParser.contextualRows(patch, before: before, after: after)
        let rows = DiffParser.contextualRows(patch, before: before, after: after,
            expanded: Dictionary(uniqueKeysWithValues: collapsed.filter { $0.kind == .gap }.map { ($0.id, 20) }))
        let highlighted = await SyntaxHighlighter.shared.highlight(SyntaxInput(path: "example.rs", previousPath: nil, before: before, after: after))
        for pair in DiffParser.pairs(rows) where pair.heading == nil {
            if let row = pair.left { XCTAssertNotNil(highlighted.spans(for: row, side: .old)) }
            if let row = pair.right { XCTAssertNotNil(highlighted.spans(for: row, side: .new)) }
        }
        // Identical context text can be inside a comment on just one side.
        let input = SyntaxInput(path: "a.rs", previousPath: nil, before: "/*\nlet x = 1;\n*/\n", after: "//\nlet x = 1;\n//\n")
        let tokens = await SyntaxHighlighter.shared.highlight(input)
        let row = DiffRow(id: 0, kind: .context, old: 2, new: 2, text: "let x = 1;")
        XCTAssertTrue(try XCTUnwrap(tokens.spans(for: row, side: .old)).allSatisfy { $0.kind == .comment })
        XCTAssertTrue(try XCTUnwrap(tokens.spans(for: row, side: .new)).contains { $0.kind == .keyword })
    }
}

@MainActor
final class DiffReviewTests: XCTestCase {
    func testLayoutPreferencePersistsWithoutChangingAppearanceOrHighlighting() {
        let name = "review-desk-layout-test-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defer { defaults.removePersistentDomain(forName: name) }
        let settings = AppearanceSettings(defaults: defaults)
        XCTAssertEqual(settings.diffLayout, .unified)
        settings.diffLayout = .sideBySide
        let reopened = AppearanceSettings(defaults: defaults)
        XCTAssertEqual(reopened.diffLayout, .sideBySide)
        XCTAssertEqual(reopened.theme, .system)
        XCTAssertTrue(reopened.syntaxHighlighting)
        defaults.set("unknown future layout", forKey: "diffLayout")
        XCTAssertEqual(AppearanceSettings(defaults: defaults).diffLayout, .unified)
    }

    func testExpandedCommentsReachTheCoreWithTheirOriginalSideAndRound() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("review-desk-context-test-\(UUID().uuidString)")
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
        let source = directory.appendingPathComponent("example.rs")
        var lines = (1...60).map { "let line\($0) = \($0);" }
        try run("/usr/bin/git", ["init", "--quiet"])
        try (lines.joined(separator: "\n") + "\n").write(to: source, atomically: true, encoding: .utf8)
        try run("/usr/bin/git", ["add", "."])
        try run("/usr/bin/git", ["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "--quiet", "-m", "base"])
        lines[29] = "let line30 = 300;"
        try (lines.joined(separator: "\n") + "\n").write(to: source, atomically: true, encoding: .utf8)
        try run(cli, ["submit", "--title", "Context review"])
        let model = AppModel(database: db)
        model.refreshList(); model.select(review: 1)
        let file = try XCTUnwrap(model.currentFile)
        let collapsed = DiffParser.contextualRows(file.patch, before: file.beforeText, after: file.afterText)
        let expanded = DiffParser.contextualRows(file.patch, before: file.beforeText, after: file.afterText,
            expanded: Dictionary(uniqueKeysWithValues: collapsed.filter { $0.kind == .gap }.map { ($0.id, 20) }))
        XCTAssertNil(DiffParser.rowIndex(side: .new, line: 20, rows: collapsed))
        for side in [Side.old, .new] {
            let id = try XCTUnwrap(DiffParser.rowIndex(side: side, line: 20, rows: expanded))
            XCTAssertTrue(DiffParser.pairs(expanded).contains { $0.rows.contains(where: { $0.id == id }) })
            model.startComment(path: file.path, line: 20, side: side)
            model.draft?.text = "Check the \(side.rawValue) version of line 20."
            model.submitDraft()
            XCTAssertNil(model.draft)
        }
        XCTAssertEqual(model.round?.comments.count, 2)
        XCTAssertEqual(Set(model.round?.comments.compactMap(\.side) ?? []), Set([.old, .new]))
        XCTAssertTrue(model.round?.comments.allSatisfy { $0.line == 20 } == true)
        try await exerciseContextControls(model)
        // A stale comment must still fail after another agent submits a round.
        model.startComment(path: file.path, line: 21, side: .new)
        model.draft?.text = "Stale draft"
        lines[29] = "let line30 = 301;"
        try (lines.joined(separator: "\n") + "\n").write(to: source, atomically: true, encoding: .utf8)
        try run(cli, ["submit", "--review", "1", "--summary", "Next round"])
        model.submitDraft()
        XCTAssertEqual(model.draft?.round, 1)
        XCTAssertEqual(model.toast?.kind, .error)
        model.reload(keepPosition: true)
        XCTAssertEqual(model.selectedRound, 1) // Keep the stale draft on its original round.
        model.choose(round: 2)
        XCTAssertEqual(model.selectedRound, 1) // Navigation cannot silently discard this draft.
        XCTAssertEqual(model.draft?.text, "Stale draft")
        model.draft = nil // Explicitly cancel before leaving its context.
        model.choose(round: 2)
        model.setOnlySinceLastRound(true)
        let revision = try XCTUnwrap(model.currentFile)
        XCTAssertFalse(revision.canCommentOld)
        XCTAssertTrue(revision.canCommentNew)
        let gaps = DiffParser.contextualRows(revision.patch, before: revision.beforeText, after: revision.afterText).filter { $0.kind == .gap }
        let revisedRows = DiffParser.contextualRows(revision.patch, before: revision.beforeText, after: revision.afterText,
            expanded: Dictionary(uniqueKeysWithValues: gaps.map { ($0.id, 20) }))
        XCTAssertNotNil(DiffParser.rowIndex(side: .old, line: 20, rows: revisedRows))
        XCTAssertNil(revision.commentRow(side: .old, line: 20, rows: revisedRows))
        XCTAssertNotNil(revision.commentRow(side: .new, line: 20, rows: revisedRows))
        XCTAssertEqual(model.earlierComments.count, 2)
        XCTAssertEqual(model.round?.comments.count, 0)
    }

    // Exercise our own hosted SwiftUI controls in-process. This uses no desktop
    // automation service or Accessibility permission, and touches only fixtures.
    private func exerciseContextControls(_ model: AppModel) async throws {
        let name = "review-desk-context-ui-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defer { defaults.removePersistentDomain(forName: name) }
        let settings = AppearanceSettings(defaults: defaults)
        NSApplication.shared.finishLaunching()
        let view = NSHostingView(rootView: DiffPane().environment(model).environment(settings))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1100, height: 1000),
            styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .aqua)
        window.contentView = view
        window.orderBack(nil)
        window.makeKey()
        defer { window.close() }
        func settle() async throws {
            try await Task.sleep(for: .milliseconds(150))
            view.layoutSubtreeIfNeeded()
        }
        // Send local mouse events only to this fixed-size test window. SwiftUI
        // does not vend all virtual buttons to an in-process AX query.
        func press(_ label: String) throws {
            let point: NSPoint
            switch label {
            case "Show 20 more lines": point = NSPoint(x: 100, y: 410)
            case "Side by side": point = NSPoint(x: 175, y: 68)
            case "Unified": point = NSPoint(x: 70, y: 68)
            case "Collapse context": point = NSPoint(x: 1035, y: 68)
            default: XCTFail("Unknown test control: \(label)"); return
            }
            let local = NSPoint(x: point.x, y: view.isFlipped ? point.y : view.bounds.height - point.y)
            XCTAssertNotNil(view.hitTest(local), label)
            let location = view.convert(local, to: nil)
            func event(_ type: NSEvent.EventType) throws -> NSEvent {
                try XCTUnwrap(NSEvent.mouseEvent(with: type, location: location, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                    context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
            }
            // A control that tracks the mouse reads the mouse-up from the event
            // queue while it handles the mouse-down. Queue it first so tracking
            // always ends, and deliver it directly if nothing took it.
            NSApp.postEvent(try event(.leftMouseUp), atStart: false)
            window.sendEvent(try event(.leftMouseDown))
            let pending = NSApp.nextEvent(matching: .leftMouseUp, until: .distantPast, inMode: .default, dequeue: true)
            if let pending { window.sendEvent(pending) }
        }
        func draftFrame() throws -> NSRect {
            func textViews(_ node: NSView) -> [NSTextView] {
                (node as? NSTextView).map { [$0] } ?? node.subviews.flatMap(textViews)
            }
            let editor = try XCTUnwrap(textViews(view).first { $0.string == model.draft?.text })
            return view.convert(editor.bounds, from: editor)
        }
        func snapshot(_ name: String) throws {
            guard let directory = ProcessInfo.processInfo.environment["REVIEW_DESK_TEST_SNAPSHOTS"] else { return }
            let url = URL(fileURLWithPath: directory).appendingPathComponent(name + ".png")
            let bitmap = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
            view.cacheDisplay(in: view.bounds, to: bitmap)
            try XCTUnwrap(bitmap.representation(using: .png, properties: [:])).write(to: url)
        }
        model.startComment(path: "example.rs", line: 20, side: .new)
        model.draft?.text = "Keep this draft when context collapses."
        let draft = model.draft
        try await settle()
        let originalFrame = try draftFrame()
        try snapshot("context-test-initial")
        try press("Show 20 more lines")
        try await settle()
        XCTAssertNotEqual(try draftFrame().origin.y, originalFrame.origin.y, "Expansion moves the draft under its revealed line")
        let expandedFrame = try draftFrame()
        XCTAssertEqual(model.draft, draft)
        try snapshot("context-expanded-unified")
        try press("Side by side")
        try await settle()
        XCTAssertEqual(settings.diffLayout, .sideBySide)
        XCTAssertEqual(model.draft, draft)
        XCTAssertLessThan(try draftFrame().minX, expandedFrame.minX, "Side-by-side annotations use the full diff width")
        try snapshot("context-expanded-split")
        try press("Collapse context")
        try await settle()
        XCTAssertEqual(model.draft, draft)
        try snapshot("context-collapsed-draft")
        try press("Unified")
        try await settle()
        XCTAssertEqual(settings.diffLayout, .unified)
        XCTAssertEqual(try draftFrame().origin.y, originalFrame.origin.y, accuracy: 1,
            "Collapsing returns the preserved draft to the file-level area")
    }
}
