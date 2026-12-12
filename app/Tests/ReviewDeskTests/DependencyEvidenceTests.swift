import XCTest
@testable import ReviewDesk

@MainActor
final class DependencyEvidenceTests: XCTestCase {
    private var cli: String {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("target/release/review-desk").path
    }

    private func temporary() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("review-desk-evidence-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: false)
        return url
    }

    @discardableResult
    private func run(_ executable: String, _ args: [String], env: [String: String] = [:]) throws -> String {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: executable)
        process.arguments = args
        var fullEnv = ProcessInfo.processInfo.environment
        for (k, v) in env { fullEnv[k] = v }
        process.environment = fullEnv
        let output = Pipe()
        process.standardOutput = output
        process.standardError = output
        try process.run()
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        let text = String(decoding: data, as: UTF8.self)
        guard process.terminationStatus == 0 else { throw CoreError(message: text) }
        return text
    }

    func testAppearanceSettingsNetworkOptInDefaultsOffAndPersists() {
        let defaults = UserDefaults(suiteName: "review-desk-evidence-settings-\(UUID().uuidString)")!
        let first = AppearanceSettings(defaults: defaults)
        XCTAssertFalse(first.deadcheckAllowNetwork)
        first.deadcheckAllowNetwork = true

        let second = AppearanceSettings(defaults: defaults)
        XCTAssertTrue(second.deadcheckAllowNetwork)
    }

    func testAppModelDecodesEvidenceBundleAndEnforcesProgressiveDisclosure() throws {
        let dir = try temporary()
        defer { try? FileManager.default.removeItem(at: dir) }

        let repo = dir.appendingPathComponent("repo")
        try FileManager.default.createDirectory(at: repo, withIntermediateDirectories: false)
        let db = dir.appendingPathComponent("reviews.db").path

        try run("/usr/bin/git", ["init", "--quiet", repo.path])
        try run("/usr/bin/git", ["-C", repo.path, "config", "user.name", "Test"])
        try run("/usr/bin/git", ["-C", repo.path, "config", "user.email", "t@e.invalid"])
        try "hello\n".write(to: repo.appendingPathComponent("notes.txt"), atomically: true, encoding: .utf8)
        try run("/usr/bin/git", ["-C", repo.path, "add", "-A"])
        try run("/usr/bin/git", ["-C", repo.path, "commit", "-qm", "init"])

        // 1) Non-manifest review: progressive disclosure hides Evidence context.
        try "hello world\n".write(to: repo.appendingPathComponent("notes.txt"), atomically: true, encoding: .utf8)
        _ = try run(cli, ["submit", "--repo", repo.path, "--title", "Edit notes"], env: [
            "REVIEW_DESK_DB": db,
            "REVIEW_DESK_NO_USER_DEFAULTS": "1"
        ])

        let model = AppModel(database: db)
        model.refreshList()
        model.select(review: 1)
        XCTAssertFalse(model.hasEvidenceContext)
        XCTAssertEqual(model.activeContextTab, .overview)

        // 2) Manifest review with offline ceiling in .review-desk.toml.
        try "[providers.deadcheck]\nallow_network = false\n[review_policy]\nrequire_complete_coverage = true\n".write(
            to: repo.appendingPathComponent(".review-desk.toml"),
            atomically: true,
            encoding: .utf8
        )
        try "{\"name\":\"demo\",\"dependencies\":{\"lodash\":\"4.17.20\"}}\n".write(
            to: repo.appendingPathComponent("package.json"),
            atomically: true,
            encoding: .utf8
        )
        _ = try run(cli, ["submit", "--repo", repo.path, "--title", "Add dependency", "--allow-network"], env: [
            "REVIEW_DESK_DB": db,
            "REVIEW_DESK_NO_USER_DEFAULTS": "1"
        ])

        model.userAllowNetwork = true
        model.refreshList()
        model.select(review: 2)
        XCTAssertTrue(model.hasEvidenceContext)
        let bundle = try XCTUnwrap(model.evidenceBundle)
        XCTAssertTrue(bundle.hasManifests)
        XCTAssertFalse(bundle.networkDecision.allowed)
        XCTAssertTrue(bundle.networkDecision.enforcedOfflineByRepo)
        XCTAssertEqual(bundle.runs.first?.status, .skippedOfflinePolicy)
        XCTAssertTrue(bundle.runs.first?.digestMatches ?? false)
        XCTAssertTrue(bundle.snapshotVerified)
        XCTAssertTrue(bundle.approval.enforced)
        XCTAssertTrue(bundle.approval.blocked)
        XCTAssertFalse(model.canApprove)
        model.decide(.approved)
        XCTAssertNil(model.round?.info.verdict)
        XCTAssertTrue(model.canComment)
    }
}
