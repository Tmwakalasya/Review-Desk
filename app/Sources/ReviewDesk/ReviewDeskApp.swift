import AppKit
import SwiftUI

/// Command-line options. `--db` picks a database; the rest render a screenshot
/// of a given state, which is how the UI is checked without clicking.
struct LaunchOptions {
    var database: String?
    var snapshot: String?
    var size = CGSize(width: 1440, height: 900)
    var appearance: String?
    var review: Int64?
    var round: Int64?
    var onlySince: Bool?
    var file: String?
    var draftLine: Int64?
    var draftText: String?
    var submitDraft = false
    var decide: Verdict?

    static let current = LaunchOptions(arguments: CommandLine.arguments)

    init(arguments: [String]) {
        var iterator = arguments.dropFirst().makeIterator()
        while let flag = iterator.next() {
            guard flag.hasPrefix("--") else { continue }
            let value = iterator.next()
            switch flag {
            case "--db": database = value
            case "--snapshot": snapshot = value
            case "--appearance": appearance = value
            case "--review": review = value.flatMap { Int64($0) }
            case "--round": round = value.flatMap { Int64($0) }
            case "--only-since": onlySince = value == "on"
            case "--file": file = value
            case "--draft-line": draftLine = value.flatMap { Int64($0) }
            case "--draft-text": draftText = value
            case "--submit-draft": submitDraft = value == "yes"
            case "--decide": decide = value == "approve" ? .approved : value == "request" ? .changesRequested : nil
            case "--size":
                let parts = value?.split(separator: "x").compactMap { Double($0) } ?? []
                if parts.count == 2 { size = CGSize(width: parts[0], height: parts[1]) }
            default: break
            }
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        let options = LaunchOptions.current
        Core.databasePath = options.database
        if options.snapshot != nil {
            // Render in the background without taking focus.
            NSApp.setActivationPolicy(.accessory)
        }
        if let appearance = options.appearance {
            NSApp.appearance = NSAppearance(named: appearance == "dark" ? .darkAqua : .aqua)
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

@main
struct ReviewDeskApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var model = AppModel()

    var body: some Scene {
        Window("Review Desk", id: "main") {
            ContentView()
                .environment(model)
                .frame(minWidth: 1040, minHeight: 640)
        }
        .defaultSize(width: 1440, height: 900)
        .commands { ReviewCommands(model: model) }
    }
}

struct ContentView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        NavigationSplitView {
            Sidebar()
                .navigationSplitViewColumnWidth(min: 230, ideal: 270, max: 360)
        } content: {
            ReviewPane()
                .navigationSplitViewColumnWidth(min: 340, ideal: 380, max: 500)
        } detail: {
            DiffPane()
        }
        .navigationTitle("Review Desk")
        .navigationSubtitle(subtitle)
        .overlay(alignment: .bottom) {
            if let toast = model.toast { ToastView(toast: toast) }
        }
        .animation(.easeOut(duration: 0.2), value: model.toast)
        .task {
            model.start()
            await Snapshot.runIfRequested(model: model)
        }
    }

    private var subtitle: String {
        let waiting = model.reviews.filter { $0.status == .needsReview }.count
        let count = waiting == 0 ? "Nothing waiting" : "\(waiting) waiting for you"
        // Make it obvious when this window is not showing your real reviews.
        // Screenshots (for docs and demos) show the window as a user would see it.
        guard let path = Core.databasePath, LaunchOptions.current.snapshot == nil else { return count }
        let label = path.contains("review-desk-demo") ? "Demo data" : "Database: \(path)"
        return "\(label) · \(count)"
    }
}

struct ReviewCommands: Commands {
    let model: AppModel

    var body: some Commands {
        CommandMenu("Review") {
            Button("Next File") { model.moveFile(by: 1) }
                .keyboardShortcut("]", modifiers: .command)
            Button("Previous File") { model.moveFile(by: -1) }
                .keyboardShortcut("[", modifiers: .command)
            Button("Mark File Viewed") { model.toggleViewedCurrent() }
                .keyboardShortcut("v", modifiers: [.command, .shift])
            Divider()
            Button("Only Changes Since Last Round") { model.setOnlySinceLastRound(!model.onlySinceLastRound) }
                .keyboardShortcut("i", modifiers: [.command, .shift])
                .disabled(model.interdiff == nil)
            Button("Comment on File") { model.startComment(path: model.selectedFile) }
                .keyboardShortcut("c", modifiers: [.command, .shift])
                .disabled(!model.canComment || model.selectedFile == nil)
            Divider()
            Button("Request Changes") { model.decide(.changesRequested) }
                .keyboardShortcut("r", modifiers: [.command, .shift])
                .disabled(!model.canRequestChanges)
            Button("Approve") { model.decide(.approved) }
                .keyboardShortcut("a", modifiers: [.command, .shift])
                .disabled(!model.canDecide)
            Divider()
            Button("Copy Agent Instructions") { model.copyAgentGuide() }
            Button("Refresh") { model.poll() }
                .keyboardShortcut("r", modifiers: .command)
        }
    }
}

@MainActor
enum Snapshot {
    static func runIfRequested(model: AppModel) async {
        let options = LaunchOptions.current
        guard let output = options.snapshot else { return }
        try? await Task.sleep(for: .milliseconds(300))
        guard let window = NSApp.windows.first(where: { $0.contentView != nil && $0.canBecomeMain }) else {
            FileHandle.standardError.write(Data("No window to capture\n".utf8))
            exit(2)
        }
        window.setContentSize(options.size)
        if let review = options.review { model.select(review: review) }
        if let round = options.round { model.choose(round: round) }
        if let onlySince = options.onlySince { model.setOnlySinceLastRound(onlySince) }
        if let file = options.file { model.selectFile(file) }
        if let line = options.draftLine {
            model.startComment(path: model.selectedFile, line: line, side: .new)
            model.draft?.text = options.draftText ?? ""
            if options.submitDraft { model.submitDraft() }
        }
        if let verdict = options.decide { model.decide(verdict) }
        try? await Task.sleep(for: .milliseconds(1500))
        // The frame view includes the title bar and toolbar.
        let view = window.contentView?.superview ?? window.contentView!
        guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { exit(3) }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        guard let png = bitmap.representation(using: .png, properties: [:]) else { exit(4) }
        do {
            try png.write(to: URL(fileURLWithPath: output))
        } catch {
            FileHandle.standardError.write(Data("\(error)\n".utf8))
            exit(5)
        }
        exit(0)
    }
}
