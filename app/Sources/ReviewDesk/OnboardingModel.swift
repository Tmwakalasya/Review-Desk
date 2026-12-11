import AppKit
import Foundation
import Observation

enum SetupAgent: String, CaseIterable, Codable, Identifiable {
    case claude, codex, both
    var id: String { rawValue }
    var label: String {
        switch self { case .claude: "Claude Code"; case .codex: "Codex"; case .both: "Both" }
    }
}

struct SetupFile: Codable, Identifiable {
    let path: String
    let action: String
    let detail: String
    let before: String?
    let after: String?
    var id: String { path }
}

struct SetupPlan: Codable {
    let repoRoot: String
    let steps: [SetupFile]
    let agent: SetupAgent
    let command: String
    let allowClaude: Bool
    let requireApproval: Bool
    let database: String?
    let mcp: Bool
    let removeMcp: Bool

    func requestValue() throws -> Any {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        return try JSONSerialization.jsonObject(with: encoder.encode(self))
    }
}

/// Project setup owns a preview until it is applied. Receiving a new review is
/// the end-to-end connection check; installing instructions alone isn't one.
@Observable @MainActor
final class ProjectSetup {
    var agent: SetupAgent = .claude {
        didSet { if agent == .codex { requireApproval = false }; invalidate() }
    }
    /// Claude Code hooks that keep a session from finishing until its review
    /// is approved. They go in Claude Code's user settings, so they cover every project.
    var requireApproval = false { didSet { invalidate() } }
    /// Configure the Review Desk MCP server for the selected agent(s).
    var includeMCP = false { didSet { invalidate() } }
    var project: URL? { didSet { invalidate() } }
    var plan: SetupPlan?
    var configured = false
    var receivedReviewID: Int64?
    var cliVersion: String?
    var error: String?
    let command: String
    let database: String?
    private var baseline: [Int64: Int64] = [:]

    init(command: String? = nil, database: String? = nil) {
        self.database = database
        self.command = command ?? Bundle.main.bundleURL
            .appendingPathComponent("Contents/MacOS/review-desk").path
    }

    func invalidate() {
        plan = nil; configured = false; receivedReviewID = nil; error = nil
    }

    func chooseProject() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true; panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.message = "Choose the Git project your coding agent works in."
        panel.prompt = "Choose project"
        if panel.runModal() == .OK { project = panel.url }
    }

    func checkCLI() throws {
        if command.contains("/AppTranslocation/") {
            throw CoreError(message: "Move Review Desk.app to Applications and reopen it before setting up a project. This copy is running from a temporary macOS location.")
        }
        guard FileManager.default.isExecutableFile(atPath: command) else {
            throw CoreError(message: "The bundled CLI is missing. Open Review Desk from its complete app download, then try again.")
        }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: command)
        process.arguments = ["--version"]
        let output = Pipe(); process.standardOutput = output; process.standardError = output
        try process.run()
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        let version = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
        guard process.terminationStatus == 0, version.hasPrefix("review-desk ") else {
            throw CoreError(message: "The bundled CLI could not start: \(version)")
        }
        cliVersion = version
    }

    func preview() {
        error = nil; plan = nil; cliVersion = nil
        guard let project else { error = "Choose a project first."; return }
        do {
            try checkCLI()
            plan = try Core.call(["op": "setup_preview", "path": project.path,
                                  "agent": agent.rawValue, "command": command,
                                  "require_approval": requireApproval,
                                  "mcp": includeMCP], database: database)
        } catch { self.error = error.localizedDescription }
    }

    func apply(existingReviews: [ReviewSummary]) {
        guard let plan else { return }
        error = nil
        do {
            let _: SetupPlan = try Core.call(["op": "setup_apply", "plan": plan.requestValue()], database: database)
            baseline = Dictionary(uniqueKeysWithValues: existingReviews.map { ($0.id, $0.rounds) })
            configured = true
        } catch {
            self.error = error.localizedDescription
            self.plan = nil // force a fresh, visible preview before another apply
        }
    }

    func observe(_ reviews: [ReviewSummary]) {
        guard configured, receivedReviewID == nil, let plan else { return }
        receivedReviewID = reviews.first {
            $0.rounds > (baseline[$0.id] ?? 0) && URL(fileURLWithPath: $0.repoRoot).resolvingSymlinksInPath().path
                == URL(fileURLWithPath: plan.repoRoot).resolvingSymlinksInPath().path
        }?.id
    }

    var prompt: String {
        "For the next task I give you in this project, follow the Review Desk instructions in \(agent == .claude ? "CLAUDE.md" : "AGENTS.md"). Submit your changes for review, wait for my feedback, and address requested changes before calling the task finished."
    }
}

enum TutorialStep: Int {
    case inspect, comment, send, revision, compare, complete
}

@Observable @MainActor
final class OnboardingModel {
    enum Page { case desk, welcome, setup, tutorial }
    var page: Page = .desk
    var tutorial: AppModel?
    var error: String?
    var setup: ProjectSetup
    private var tutorialDirectory: URL?
    private let defaults: UserDefaults
    private var offered = false
    private static let welcomeKey = "reviewDeskWelcomeDismissed"

    init(defaults: UserDefaults = .standard, command: String? = nil) {
        self.defaults = defaults; setup = ProjectSetup(command: command)
    }

    func offerIfNeeded(hasReviews: Bool) {
        guard !offered else { return }; offered = true
        if !hasReviews && !defaults.bool(forKey: Self.welcomeKey) { page = .welcome }
    }

    func skip() {
        endTutorial()
        defaults.set(true, forKey: Self.welcomeKey)
        page = .desk
    }

    func showWelcome() { endTutorial(); page = .welcome }
    func showSetup() { endTutorial(); page = .setup }

    func startTutorial() {
        endTutorial(); error = nil
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("review-desk-tutorial-\(UUID().uuidString)", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
            tutorialDirectory = directory
            let model = AppModel(database: directory.appendingPathComponent("tutorial.db").path, isTutorial: true)
            let result: CommentAdded = try model.call(["op": "tutorial_start"])
            tutorial = model; model.start(); model.select(review: result.id)
            page = .tutorial
        } catch {
            endTutorial(); self.error = error.localizedDescription
        }
    }

    var step: TutorialStep {
        guard let model = tutorial else { return .inspect }
        if model.review?.status == .approved { return .complete }
        if (model.review?.latestNumber ?? 0) > 1 { return .compare }
        if model.review?.status == .changesRequested { return .revision }
        if !(model.round?.comments.isEmpty ?? true) { return .send }
        if model.currentFile?.viewed == true { return .comment }
        return .inspect
    }

    func composeTutorialComment() {
        guard let model = tutorial else { return }
        model.startComment(path: "src/pagination.js", line: 2, side: .new,
                           text: "Page 1 should start at item 0. Subtract 1 from the page before multiplying.")
    }

    func showRevision() {
        guard let model = tutorial, let id = model.selectedReviewID else { return }
        do {
            let _: VerdictRecorded = try model.call(["op": "tutorial_advance", "id": id])
            model.refreshList(); model.reload(keepPosition: false)
        } catch { self.error = error.localizedDescription }
    }

    func endTutorial() {
        tutorial?.stop(); tutorial = nil
        if let directory = tutorialDirectory {
            do { try FileManager.default.removeItem(at: directory); tutorialDirectory = nil }
            catch { self.error = "Could not remove tutorial files: \(error.localizedDescription)" }
        }
    }
}
