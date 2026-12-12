import AppKit
import SwiftUI

/// Command-line options. `--db` picks a database; the rest render a screenshot
/// of a given state, which is how the UI is checked without clicking.
struct LaunchOptions {
    var database: String?
    var snapshot: String?
    var onboarding: String?
    var setupProject: String?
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
    /// Draw the window as focused (colored controls). Briefly takes focus; for website images.
    var active = false
    /// Snapshot of project setup with the approval hooks switched on.
    var requireApproval = false

    static let current = LaunchOptions(arguments: CommandLine.arguments)

    init(arguments: [String]) {
        var iterator = arguments.dropFirst().makeIterator()
        while let flag = iterator.next() {
            guard flag.hasPrefix("--") else { continue }
            let value = iterator.next()
            switch flag {
            case "--db": database = value
            case "--snapshot": snapshot = value
            case "--onboarding": onboarding = value
            case "--setup-project": setupProject = value
            case "--appearance": appearance = value
            case "--review": review = value.flatMap { Int64($0) }
            case "--round": round = value.flatMap { Int64($0) }
            case "--only-since": onlySince = value == "on"
            case "--file": file = value
            case "--draft-line": draftLine = value.flatMap { Int64($0) }
            case "--draft-text": draftText = value
            case "--submit-draft": submitDraft = value == "yes"
            case "--decide": decide = value == "approve" ? .approved : value == "request" ? .changesRequested : nil
            case "--active": active = value == "yes"
            case "--require-approval": requireApproval = value == "yes"
            case "--size":
                let parts = value?.split(separator: "x").compactMap { Double($0) } ?? []
                if parts.count == 2 { size = CGSize(width: parts[0], height: parts[1]) }
            default: break
            }
        }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let notifications = ReviewNotifications(defaults: LaunchOptions.current.database == nil
        ? .standard : UserDefaults(suiteName: "io.github.tmwakalasya.ReviewDesk.preview")!)
    var cleanup: (() -> Void)?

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
        if options.snapshot == nil {
            notifications.start()
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
    func applicationDidBecomeActive(_ notification: Notification) { notifications.refreshAuthorization() }
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag { notifications.openWindow?() }
        return true
    }
    func applicationWillTerminate(_ notification: Notification) { cleanup?() }
}

@main
struct ReviewDeskApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var model = AppModel()
    @State private var appearance = AppearanceSettings(defaults: LaunchOptions.current.database == nil
        ? .standard : UserDefaults(suiteName: "io.github.tmwakalasya.ReviewDesk.preview")!)
    // Explicit scratch databases use separate preferences as well as separate data.
    @State private var onboarding = OnboardingModel(defaults: LaunchOptions.current.database == nil
        ? .standard : UserDefaults(suiteName: "io.github.tmwakalasya.ReviewDesk.preview")!)

    var body: some Scene {
        Window("Review Desk", id: "main") {
            ContentView(delegate: delegate)
                .environment(model)
                .environment(onboarding)
                .environment(delegate.notifications)
                .environment(appearance)
                .preferredColorScheme(appearance.colorScheme(snapshotAppearance:
                    LaunchOptions.current.snapshot == nil ? nil : LaunchOptions.current.appearance))
                .frame(minWidth: isAppearanceSnapshot ? 560 : 1040, minHeight: isAppearanceSnapshot ? 510 : 640)
        }
        .defaultSize(width: 1440, height: 900)
        .commands { ReviewCommands(model: onboarding.tutorial ?? model, onboarding: onboarding) }
        Settings {
            DeskSettingsView().environment(delegate.notifications).environment(appearance)
                .preferredColorScheme(appearance.theme.colorScheme)
        }
    }

    private var isAppearanceSnapshot: Bool {
        LaunchOptions.current.snapshot != nil && LaunchOptions.current.onboarding == "appearance"
    }
}

struct ContentView: View {
    let delegate: AppDelegate
    @Environment(\.openWindow) private var openWindow
    @Environment(AppModel.self) private var model
    @Environment(OnboardingModel.self) private var onboarding
    @Environment(AppearanceSettings.self) private var appearance

    var body: some View {
        Group {
            if LaunchOptions.current.snapshot != nil && LaunchOptions.current.onboarding == "notifications" {
                NotificationSettingsView()
            } else if LaunchOptions.current.snapshot != nil && LaunchOptions.current.onboarding == "appearance" {
                DeskSettingsView()
            } else {
                switch onboarding.page {
                case .welcome: WelcomeView()
                case .setup: ProjectSetupView()
                case .tutorial:
                    if let tutorial = onboarding.tutorial { TutorialView().environment(tutorial) }
                case .desk: ReviewWorkspace()
                }
            }
        }
        .navigationTitle("Review Desk")
        .navigationSubtitle(onboarding.page == .tutorial ? "Tutorial · sample data" : onboarding.page == .desk ? subtitle : "")
        .task {
            let notifications = delegate.notifications
            notifications.reportError = { model.show($0) }
            notifications.openWindow = { openWindow(id: "main"); NSApp.activate(ignoringOtherApps: true) }
            notifications.openReview = { id in
                openWindow(id: "main")
                NSApp.activate(ignoringOtherApps: true)
                onboarding.skip()
                model.poll()
                guard model.reviews.contains(where: { $0.id == id }) else {
                    model.show("That review is no longer in this inbox."); return
                }
                model.select(review: id)
                model.reload(keepPosition: false)
            }
            delegate.cleanup = { onboarding.endTutorial(); model.stop() }
            model.onReviewsChanged = { notifications.observe($0) }
            model.userAllowNetwork = appearance.deadcheckAllowNetwork
            model.start()
            if model.loaded { onboarding.offerIfNeeded(hasReviews: !model.reviews.isEmpty) }
            let options = LaunchOptions.current
            if let screen = options.onboarding, options.snapshot != nil {
                if screen.hasPrefix("tutorial") {
                    onboarding.startTutorial()
                    if screen == "tutorial-comment" {
                        onboarding.tutorial?.toggleViewedCurrent()
                        onboarding.composeTutorialComment()
                    }
                    if screen == "tutorial-revision" || screen == "tutorial-complete" {
                        onboarding.composeTutorialComment(); onboarding.tutorial?.submitDraft()
                        onboarding.tutorial?.decide(.changesRequested); onboarding.showRevision()
                        if screen == "tutorial-complete" { onboarding.tutorial?.decide(.approved) }
                    }
                } else if screen == "welcome" { onboarding.showWelcome() }
                else if screen == "setup" { onboarding.showSetup() }
            }
            if let project = options.setupProject, options.snapshot != nil {
                onboarding.showSetup()
                onboarding.setup.project = URL(fileURLWithPath: project)
                onboarding.setup.requireApproval = options.requireApproval
                onboarding.setup.preview()
            }
            await Snapshot.runIfRequested(model: onboarding.tutorial ?? model)
        }
        .onChange(of: appearance.deadcheckAllowNetwork) { _, newValue in
            model.userAllowNetwork = newValue
            if model.selectedReviewID != nil { model.reload(keepPosition: true) }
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

struct ReviewWorkspace: View {
    @Environment(AppModel.self) private var model
    var body: some View {
        let deleteTitle = model.pendingDeleteReview.map { "Delete review #\($0.id)?" } ?? "Delete review?"
        NavigationSplitView {
            Sidebar().navigationSplitViewColumnWidth(min: model.isTutorial ? 180 : 230,
                ideal: model.isTutorial ? 210 : 270, max: model.isTutorial ? 230 : 360)
        } content: {
            ReviewPane().navigationSplitViewColumnWidth(min: model.isTutorial ? 260 : 340,
                ideal: model.isTutorial ? 300 : 380, max: model.isTutorial ? 340 : 500)
        } detail: { DiffPane() }
        .overlay(alignment: .bottom) { if let toast = model.toast { ToastView(toast: toast) } }
        .animation(.easeOut(duration: 0.2), value: model.toast)
        .alert(
            deleteTitle,
            isPresented: Binding(
                get: { model.pendingDeleteReview != nil },
                set: { if !$0 { model.pendingDeleteReview = nil } }
            ),
            presenting: model.pendingDeleteReview
        ) { target in
            Button("Delete", role: .destructive) {
                model.deleteReview(target.id)
            }
            Button("Cancel", role: .cancel) {
                model.pendingDeleteReview = nil
            }
        } message: { target in
            Text("“\(target.title)” and its captured rounds, comments, and evidence will be permanently deleted from the local database. This cannot be undone.")
        }
    }
}

struct ReviewCommands: Commands {
    let model: AppModel
    let onboarding: OnboardingModel

    var body: some Commands {
        CommandMenu("Review") {
            Button("Next File") { model.moveFile(by: 1) }
                .keyboardShortcut("]", modifiers: .command)
            Button("Previous File") { model.moveFile(by: -1) }
                .keyboardShortcut("[", modifiers: .command)
            Button("Next Hunk") { model.moveHunk(by: 1) }
                .keyboardShortcut(.downArrow, modifiers: [.option, .command])
                .disabled(model.selectedFile == nil)
            Button("Previous Hunk") { model.moveHunk(by: -1) }
                .keyboardShortcut(.upArrow, modifiers: [.option, .command])
                .disabled(model.selectedFile == nil)
            Button("Find in Diff") { model.requestDiffSearch() }
                .keyboardShortcut("f", modifiers: .command)
                .disabled(model.selectedFile == nil)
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
                .disabled(!model.canApprove)
            Divider()
            Button("Delete Review…") {
                if let id = model.selectedReviewID { model.requestDeleteReview(id) }
            }
            .disabled(model.isTutorial || model.selectedReviewID == nil)
            Divider()
            Button("Getting Started", action: onboarding.showWelcome)
            Button("Try Sample Review", action: onboarding.startTutorial)
            Button("Set Up Project", action: onboarding.showSetup)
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
        if options.active {
            NSApp.activate()
            window.makeKeyAndOrderFront(nil)
        }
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
