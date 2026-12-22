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
    private func isolateAgentConfigHomes(in root: URL) throws -> (claude: URL, codex: URL, restore: () -> Void) {
        let claude = root.appendingPathComponent(".git/claude-config", isDirectory: true)
        let codex = root.appendingPathComponent(".git/codex-home", isDirectory: true)
        try FileManager.default.createDirectory(at: claude, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: codex, withIntermediateDirectories: true)
        let previousClaude = getenv("CLAUDE_CONFIG_DIR").map { String(cString: $0) }
        let previousCodex = getenv("CODEX_HOME").map { String(cString: $0) }
        setenv("CLAUDE_CONFIG_DIR", claude.path, 1)
        setenv("CODEX_HOME", codex.path, 1)
        let restore = {
            if let previousClaude { setenv("CLAUDE_CONFIG_DIR", previousClaude, 1) }
            else { unsetenv("CLAUDE_CONFIG_DIR") }
            if let previousCodex { setenv("CODEX_HOME", previousCodex, 1) }
            else { unsetenv("CODEX_HOME") }
        }
        return (claude, codex, restore)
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
        model.setOnlySinceLastRound(false)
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
        let homes = try isolateAgentConfigHomes(in: dir); defer { homes.restore() }
        let rules = dir.appendingPathComponent("AGENTS.md")
        let original = "# Existing instructions\nKeep these.\nThis project implements `review-desk submit` and `review-desk feedback`.\n"
        try original.write(to: rules, atomically: true, encoding: .utf8)
        let db = dir.appendingPathComponent(".git/reviews.db").path
        let real = AppModel(database: db)
        _ = try run(cli, ["submit", "--repo", dir.path, "--title", "Existing review"], db: db)
        real.refreshList()
        let setup = ProjectSetup(command: cli, database: db); setup.agent = .both; setup.project = dir
        XCTAssertFalse(setup.includeMCP)
        setup.preview()
        XCTAssertNil(setup.error); XCTAssertNotNil(setup.plan); XCTAssertNotNil(setup.cliVersion)
        XCTAssertEqual(setup.plan?.mcp, false)
        XCTAssertEqual(try String(contentsOf: rules, encoding: .utf8), original)
        XCTAssertFalse(FileManager.default.fileExists(atPath: dir.appendingPathComponent("CLAUDE.md").path))
        setup.apply(existingReviews: real.reviews)
        XCTAssertNil(setup.error); XCTAssertTrue(setup.configured)
        XCTAssertTrue(try String(contentsOf: rules, encoding: .utf8).hasPrefix(original))
        XCTAssertFalse(FileManager.default.fileExists(atPath: dir.appendingPathComponent(".mcp.json").path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: homes.codex.appendingPathComponent("config.toml").path))
        setup.observe(real.reviews); XCTAssertNil(setup.receivedReviewID)
        _ = try run(cli, ["submit", "--repo", dir.path, "--title", "First connected review"], db: db)
        real.refreshList(); setup.observe(real.reviews)
        XCTAssertEqual(setup.receivedReviewID, 2)
    }

    func testSetupRefusesStalePreviewAndReportsMissingCLI() throws {
        let dir = try temporary(); defer { do { try FileManager.default.removeItem(at: dir) } catch { XCTFail("Cleanup failed: \(error)") } }
        _ = try run("/usr/bin/git", ["init", "--quiet", dir.path])
        let homes = try isolateAgentConfigHomes(in: dir); defer { homes.restore() }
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

    func testApprovalSetupPreviewsUserSettingsAndRejectsStaleChanges() throws {
        let dir = try temporary()
        defer { do { try FileManager.default.removeItem(at: dir) } catch { XCTFail("Cleanup failed: \(error)") } }
        _ = try run("/usr/bin/git", ["init", "--quiet", dir.path])
        let homes = try isolateAgentConfigHomes(in: dir); defer { homes.restore() }
        let settings = homes.claude.appendingPathComponent("settings.json")
        let original = #"{"model":"sonnet","permissions":{"allow":["Bash(git status)"]},"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo existing"}]}]}}"#
        try original.write(to: settings, atomically: true, encoding: .utf8)
        let db = dir.appendingPathComponent(".git/reviews.db").path
        let setup = ProjectSetup(command: cli, database: db)
        setup.project = dir
        setup.requireApproval = true
        setup.preview()
        XCTAssertNil(setup.error)
        let plan = try XCTUnwrap(setup.plan)
        XCTAssertTrue(plan.requireApproval)
        XCTAssertEqual(plan.database, db)
        XCTAssertTrue(plan.steps.contains { $0.path == settings.path })
        XCTAssertEqual(try String(contentsOf: settings, encoding: .utf8), original)
        XCTAssertFalse(FileManager.default.fileExists(atPath: db))

        // A user's edit after preview must block the entire setup, including
        // the repository instructions, until they see a new preview.
        let changed = original.replacingOccurrences(of: "sonnet", with: "opus")
        try changed.write(to: settings, atomically: true, encoding: .utf8)
        setup.apply(existingReviews: [])
        XCTAssertFalse(setup.configured)
        XCTAssertNil(setup.plan)
        XCTAssertTrue(setup.error?.contains("changed since the preview") == true)
        XCTAssertFalse(FileManager.default.fileExists(atPath: dir.appendingPathComponent("CLAUDE.md").path))
        XCTAssertEqual(try String(contentsOf: settings, encoding: .utf8), changed)

        setup.preview()
        setup.apply(existingReviews: [])
        XCTAssertNil(setup.error)
        XCTAssertTrue(setup.configured)
        let installed = try Data(contentsOf: settings)
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: installed) as? [String: Any])
        XCTAssertEqual(json["model"] as? String, "opus")
        XCTAssertEqual((json["permissions"] as? [String: [String]])?["allow"], ["Bash(git status)"])
        let hooks = try XCTUnwrap(json["hooks"] as? [String: [[String: Any]]])
        let stop = try XCTUnwrap(hooks["Stop"])
        XCTAssertEqual(stop.count, 2)
        let command = try XCTUnwrap((stop[1]["hooks"] as? [[String: Any]])?.first?["command"] as? String)
        XCTAssertTrue(command.contains("hook stop --db '\(db)'"))
        XCTAssertEqual(hooks["SessionStart"]?.count, 1)
        setup.preview()
        XCTAssertTrue(setup.plan?.steps.allSatisfy { $0.action == "unchanged" } == true)

        setup.agent = .codex
        XCTAssertFalse(setup.requireApproval)
        XCTAssertNil(setup.plan)
        setup.preview()
        XCTAssertFalse(try XCTUnwrap(setup.plan).steps.contains { $0.path == settings.path })
        XCTAssertEqual(try Data(contentsOf: settings), installed)
    }

    func testMCPSetupIsOptInWritesBothConfigsAndIsIdempotent() throws {
        let dir = try temporary()
        defer { do { try FileManager.default.removeItem(at: dir) } catch { XCTFail("Cleanup failed: \(error)") } }
        _ = try run("/usr/bin/git", ["init", "--quiet", dir.path])
        let homes = try isolateAgentConfigHomes(in: dir); defer { homes.restore() }
        let db = dir.appendingPathComponent(".git/reviews.db").path
        let mcpJSON = dir.appendingPathComponent(".mcp.json")
        let codexConfig = homes.codex.appendingPathComponent("config.toml")

        let setup = ProjectSetup(command: cli, database: db)
        setup.agent = .both
        setup.project = dir
        XCTAssertFalse(setup.includeMCP)

        // Default preview does not include MCP files and preview copy does not claim MCP changes.
        setup.preview()
        XCTAssertNil(setup.error)
        let defaultPlan = try XCTUnwrap(setup.plan)
        XCTAssertFalse(defaultPlan.mcp)
        XCTAssertFalse(ProjectSetupView.previewSummary(for: defaultPlan).contains("MCP"))
        XCTAssertFalse(defaultPlan.steps.contains { URL(fileURLWithPath: $0.path).lastPathComponent == ".mcp.json" })
        XCTAssertFalse(defaultPlan.steps.contains { URL(fileURLWithPath: $0.path).lastPathComponent == "config.toml" })

        // Opting in invalidates the previous preview and plans both .mcp.json and $CODEX_HOME/config.toml.
        setup.includeMCP = true
        XCTAssertNil(setup.plan)
        setup.preview()
        XCTAssertNil(setup.error)
        let mcpPlan = try XCTUnwrap(setup.plan)
        XCTAssertTrue(mcpPlan.mcp)
        XCTAssertTrue(ProjectSetupView.previewSummary(for: mcpPlan).contains("MCP"))
        func canonicalPath(_ url: URL) -> String {
            url.deletingLastPathComponent().resolvingSymlinksInPath()
                .appendingPathComponent(url.lastPathComponent).path
        }
        let mcpPaths = Set(mcpPlan.steps.map { canonicalPath(URL(fileURLWithPath: $0.path)) })
        XCTAssertTrue(mcpPaths.contains(canonicalPath(mcpJSON)))
        XCTAssertTrue(mcpPaths.contains(canonicalPath(codexConfig)))
        XCTAssertFalse(FileManager.default.fileExists(atPath: mcpJSON.path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: codexConfig.path))

        // Applying writes both MCP configs, and a subsequent preview is completely unchanged for both agents.
        setup.apply(existingReviews: [])
        XCTAssertNil(setup.error)
        XCTAssertTrue(setup.configured)
        XCTAssertTrue(FileManager.default.fileExists(atPath: mcpJSON.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: codexConfig.path))
        let mcpData = try Data(contentsOf: mcpJSON)
        let mcpObject = try XCTUnwrap(JSONSerialization.jsonObject(with: mcpData) as? [String: Any])
        let servers = try XCTUnwrap(mcpObject["mcpServers"] as? [String: Any])
        XCTAssertNotNil(servers["review-desk"])
        let codexText = try String(contentsOf: codexConfig, encoding: .utf8)
        XCTAssertTrue(codexText.contains("review-desk"))

        setup.preview()
        XCTAssertNil(setup.error)
        let rerunPlan = try XCTUnwrap(setup.plan)
        XCTAssertTrue(rerunPlan.mcp)
        XCTAssertTrue(rerunPlan.steps.allSatisfy { $0.action == "unchanged" })

        // Step action badge handles all actions including "removed".
        XCTAssertEqual(ProjectSetupView.stepActionLabel(for: SetupFile(path: "/tmp/.mcp.json", action: "removed", detail: "", before: "{}", after: nil)), "Will remove")
        XCTAssertEqual(ProjectSetupView.stepActionLabel(for: SetupFile(path: "/tmp/.mcp.json", action: "unchanged", detail: "", before: "{}", after: nil)), "Up to date")
        XCTAssertEqual(ProjectSetupView.stepActionLabel(for: SetupFile(path: "/tmp/.mcp.json", action: "created", detail: "", before: nil, after: "{}")), "Will create")
        XCTAssertEqual(ProjectSetupView.stepActionLabel(for: SetupFile(path: "/tmp/.mcp.json", action: "updated", detail: "", before: "{}", after: "{}")), "Will update")
    }
}
