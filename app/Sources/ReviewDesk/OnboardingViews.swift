import SwiftUI

struct WelcomeView: View {
    @Environment(OnboardingModel.self) private var onboarding

    var body: some View {
        VStack(spacing: 0) {
            onboardingHeader(title: "Getting started", back: nil, close: onboarding.skip)
            Spacer(minLength: 24)
            HStack(alignment: .center, spacing: 64) {
                VStack(alignment: .leading, spacing: 24) {
                    Image(systemName: "checkmark.bubble")
                        .font(.system(size: 30, weight: .light))
                        .foregroundStyle(Theme.accent)
                        .frame(width: 64, height: 64).background(RoundedRectangle(cornerRadius: 16).fill(Theme.accentSoft))
                    VStack(alignment: .leading, spacing: 12) {
                        Eyebrow(text: "Welcome to Review Desk")
                        Text("Your first review,\nstep by step.")
                            .font(.system(size: 38, weight: .semibold)).tracking(-1.2)
                            .fixedSize(horizontal: false, vertical: true)
                            .foregroundStyle(Theme.ink)
                        Text("Read an agent’s changes, leave feedback, and review its next attempt. Try the whole loop with a small sample project.")
                            .font(.system(size: 15)).lineSpacing(5).fixedSize(horizontal: false, vertical: true)
                            .foregroundStyle(Theme.secondary)
                    }
                    VStack(alignment: .leading, spacing: 12) {
                        Button(action: onboarding.startTutorial) {
                            HStack { Text("Try a sample review"); Image(systemName: "arrow.right") }.padding(.vertical, 5)
                        }.buttonStyle(.primary)
                        Button("Set up my project", action: onboarding.showSetup).buttonStyle(.quiet)
                    }
                    Text("The tutorial runs locally. No agent or account needed.")
                        .font(.system(size: 12)).foregroundStyle(Theme.tertiary)
                }.frame(width: 400, alignment: .leading)
                sampleCard.frame(width: 390)
            }.padding(.horizontal, 40)
            if let error = onboarding.error { setupError(error).padding(.top, 20) }
            Spacer(minLength: 24)
            onboardingFooter
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.paper)
    }

    private var sampleCard: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Label("Sample review", systemImage: "doc.text")
                    .font(.system(size: 12, weight: .medium)).foregroundStyle(Theme.secondary)
                Spacer(); StatusPill(status: .needsReview)
            }.padding(20)
            Divider()
            VStack(alignment: .leading, spacing: 18) {
                Text("Paginate a list").font(.system(size: 20, weight: .semibold)).foregroundStyle(Theme.ink)
                Text("Page 1 should show the first ten items.")
                    .font(.system(size: 13)).foregroundStyle(Theme.secondary)
                VStack(alignment: .leading, spacing: 0) {
                    Text("src/pagination.js").font(Theme.codeSmall).foregroundStyle(Theme.secondary).padding(12)
                    Text("+ const start = page * pageSize;")
                        .font(Theme.code).foregroundStyle(Theme.green)
                        .padding(12).frame(maxWidth: .infinity, alignment: .leading).background(Theme.addedRow)
                }.overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.rule))
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: "text.bubble").foregroundStyle(Theme.accent)
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Your feedback").font(.system(size: 12, weight: .semibold))
                        Text("Page 1 should start at item 0.").font(.system(size: 13)).foregroundStyle(Theme.secondary)
                    }
                }.padding(14).frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 8).fill(Theme.accentSoft))
            }.padding(20)
            Divider()
            HStack(spacing: 8) {
                Label("Read", systemImage: "doc.text.magnifyingglass")
                Image(systemName: "chevron.right").font(.system(size: 8))
                Text("Comment")
                Image(systemName: "chevron.right").font(.system(size: 8))
                Text("Review again")
            }.font(.system(size: 11.5)).foregroundStyle(Theme.secondary).padding(20)
        }
        .background(RoundedRectangle(cornerRadius: 12).fill(Theme.raised))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Theme.rule))
        .shadow(color: .black.opacity(0.035), radius: 24, y: 12)
    }
}

struct ProjectSetupView: View {
    @Environment(OnboardingModel.self) private var onboarding
    @Environment(AppModel.self) private var model
    @Environment(AppearanceSettings.self) private var appearance
    @Environment(\.openSettings) private var openSettings
    @State private var copied = false

    var body: some View {
        @Bindable var setup = onboarding.setup
        VStack(spacing: 0) {
            onboardingHeader(title: "Set up a project", back: onboarding.showWelcome, close: onboarding.skip)
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    VStack(alignment: .leading, spacing: 8) {
                        Eyebrow(text: setup.configured ? "Ready for your agent" : "Project setup")
                        Text(setup.configured ? "Bring in your first review." : "Connect your coding agent.")
                            .font(.system(size: 30, weight: .semibold)).tracking(-0.7).foregroundStyle(Theme.ink)
                        Text(setup.configured
                             ? "Start a new agent session in this project so it reads the updated instructions."
                             : "Choose a project and preview its instruction changes. The app includes the CLI, so you can get started without configuring your terminal.")
                            .font(.system(size: 14)).lineSpacing(3).foregroundStyle(Theme.secondary)
                    }
                    if setup.configured { handoff(setup) }
                    else {
                        VStack(alignment: .leading, spacing: 16) {
                            Eyebrow(text: "1 · Your project")
                            HStack {
                                Image(systemName: "folder").foregroundStyle(Theme.accent)
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(setup.project?.lastPathComponent ?? "Choose a Git project")
                                        .font(.system(size: 14, weight: .medium))
                                    Text(setup.project?.path ?? "The folder your agent works in")
                                        .font(.system(size: 12)).foregroundStyle(Theme.secondary).textSelection(.enabled)
                                }
                                Spacer()
                                Button(setup.project == nil ? "Choose folder…" : "Change…", action: setup.chooseProject).buttonStyle(.secondary)
                            }
                            Divider()
                            Eyebrow(text: "2 · Your coding agent")
                            Picker("Coding agent", selection: $setup.agent) {
                                ForEach(SetupAgent.allCases) { agent in Text(agent.label).tag(agent) }
                            }.pickerStyle(.segmented).labelsHidden().frame(maxWidth: 360)
                            if setup.agent != .codex {
                                Divider()
                                Toggle(isOn: $setup.requireApproval) {
                                    VStack(alignment: .leading, spacing: 3) {
                                        Text("Require approval before Claude Code finishes")
                                            .font(.system(size: 14, weight: .medium))
                                        Text("Adds two hooks to your Claude Code user settings, for all projects. A session that submitted a review keeps checking for your decision and can't finish until you approve. Press Esc in Claude Code to take over at any time.")
                                            .font(.system(size: 12)).foregroundStyle(Theme.secondary)
                                            .fixedSize(horizontal: false, vertical: true)
                                    }
                                }.toggleStyle(.switch).tint(Theme.accent)
                            }
                            Divider()
                            Toggle(isOn: $setup.includeMCP) {
                                VStack(alignment: .leading, spacing: 3) {
                                    Text("Configure MCP server")
                                        .font(.system(size: 14, weight: .medium))
                                    Text("Adds the Review Desk MCP server to this project's .mcp.json (Claude Code) and your Codex config, scoped to this repository.")
                                        .font(.system(size: 12)).foregroundStyle(Theme.secondary)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }.toggleStyle(.switch).tint(Theme.accent)
                        }.padding(22).background(card)
                        if let plan = setup.plan {
                            VStack(alignment: .leading, spacing: 14) {
                                Eyebrow(text: "3 · Review the setup changes")
                                Label("Bundled CLI ready · \(setup.cliVersion ?? "")", systemImage: "checkmark.circle.fill")
                                    .font(.system(size: 12)).foregroundStyle(Theme.green)
                                Text(Self.previewSummary(for: plan))
                                    .font(.system(size: 13)).foregroundStyle(Theme.secondary)
                                    .fixedSize(horizontal: false, vertical: true)
                                ForEach(plan.steps) { file in
                                    DisclosureGroup {
                                        ScrollView([.horizontal, .vertical]) {
                                            VStack(alignment: .leading, spacing: 12) {
                                                if file.action == "removed" {
                                                    Text("WILL REMOVE").font(Theme.codeSmall).foregroundStyle(Theme.red)
                                                    Text(file.before ?? "").font(Theme.code).textSelection(.enabled)
                                                } else {
                                                    if let before = file.before, file.after != nil {
                                                        Text("CURRENT").font(Theme.codeSmall).foregroundStyle(Theme.secondary)
                                                        Text(before).font(Theme.code).textSelection(.enabled)
                                                    }
                                                    Text(file.action == "unchanged" ? "UNCHANGED" : "AFTER SETUP").font(Theme.codeSmall).foregroundStyle(Theme.accent)
                                                    Text(file.after ?? file.before ?? "").font(Theme.code).textSelection(.enabled)
                                                }
                                            }.padding(12)
                                        }.frame(height: 190).background(Theme.paper)
                                    } label: {
                                        VStack(alignment: .leading, spacing: 4) {
                                            HStack {
                                                Text(URL(fileURLWithPath: file.path).lastPathComponent).fontWeight(.medium)
                                                Spacer()
                                                Text(Self.stepActionLabel(for: file))
                                                    .foregroundStyle(file.action == "removed" ? Theme.red : Theme.accent)
                                            }
                                            Text(file.path).font(.system(size: 11)).foregroundStyle(Theme.secondary).textSelection(.enabled)
                                            Text(file.detail).font(.system(size: 12)).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
                                        }.font(.system(size: 13))
                                    }
                                    Divider()
                                }
                                Button(plan.steps.allSatisfy { $0.action == "unchanged" } ? "Use this setup" : "Apply setup changes") {
                                    model.refreshList()
                                    guard model.loaded else { return }
                                    setup.apply(existingReviews: model.reviews)
                                }.buttonStyle(.primary)
                            }.padding(22).background(card)
                        } else {
                            Button("Preview setup changes", action: setup.preview).buttonStyle(.primary).disabled(setup.project == nil)
                        }
                    }
                    if let error = setup.error { setupError(error) }
                }.frame(maxWidth: 740).padding(.vertical, 40).padding(.horizontal, 32)
                    .frame(maxWidth: .infinity)
            }
            onboardingFooter
        }.background(Theme.paper)
            .onAppear { setup.observe(model.reviews) }
            .onChange(of: model.reviews) { _, reviews in setup.observe(reviews) }
    }

    static func previewSummary(for plan: SetupPlan) -> String {
        switch (plan.mcp, plan.requireApproval) {
        case (true, true):
            "Only these files will change: the project's instructions and MCP configuration, plus your Claude Code user settings. Existing instructions and settings are kept. Agent permissions stay as they are."
        case (true, false):
            "Only these instruction files and agent MCP configuration will change. Existing instructions and settings are kept. Agent permissions stay as they are."
        case (false, true):
            "Only these files will change: the project's instructions and your Claude Code user settings. Existing instructions and settings are kept. Agent permissions stay as they are."
        case (false, false):
            "Only these instruction files will change. Existing instructions are kept. Agent permissions stay as they are."
        }
    }

    static func stepActionLabel(for file: SetupFile) -> String {
        switch file.action {
        case "removed": "Will remove"
        case "unchanged": "Up to date"
        default: file.before == nil ? "Will create" : "Will update"
        }
    }

    private var card: some View {
        RoundedRectangle(cornerRadius: 10).fill(Theme.raised)
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Theme.rule))
    }

    private func handoff(_ setup: ProjectSetup) -> some View {
        VStack(alignment: .leading, spacing: 20) {
            Label("CLI verified", systemImage: "checkmark.circle.fill").foregroundStyle(Theme.green)
            Label("Instructions installed in \(setup.project?.lastPathComponent ?? "your project")", systemImage: "checkmark.circle.fill").foregroundStyle(Theme.green)
            if setup.plan?.mcp == true {
                Label("MCP server configured for this repository", systemImage: "checkmark.circle.fill").foregroundStyle(Theme.green)
            }
            if setup.plan?.requireApproval == true {
                Label("Claude Code waits for your approval before finishing", systemImage: "checkmark.circle.fill").foregroundStyle(Theme.green)
            }
            Divider()
            Text("Paste this into a new agent session, then give it a small task.")
                .font(.system(size: 13, weight: .medium))
            Text(setup.prompt).font(.system(size: 13)).lineSpacing(3).textSelection(.enabled)
                .padding(16).background(RoundedRectangle(cornerRadius: 8).fill(Theme.paper))
            Button(copied ? "Copied" : "Copy prompt") {
                NSPasteboard.general.clearContents(); NSPasteboard.general.setString(setup.prompt, forType: .string); copied = true
            }.buttonStyle(.secondary)
            Text("Your agent may ask permission to run the bundled CLI. If you move Review Desk.app later, run setup again to update its path.")
                .font(.system(size: 12)).foregroundStyle(Theme.secondary)
            Button {
                appearance.tab = .notifications
                openSettings()
            } label: {
                Label("Set up review notifications…", systemImage: "bell")
            }.buttonStyle(.quiet)
            Divider()
            if let id = setup.receivedReviewID {
                Label("First review received. Your connection works.", systemImage: "checkmark.circle.fill").foregroundStyle(Theme.green)
                Button("Open review #\(id)") { model.select(review: id); onboarding.skip() }.buttonStyle(.primary)
            } else {
                Label("Waiting for your agent’s first review", systemImage: "clock").foregroundStyle(Theme.secondary)
                Text("This updates when a new review arrives from this project. You can also go to your inbox and come back through Review → Set Up Project.")
                    .font(.system(size: 12)).foregroundStyle(Theme.secondary)
                Button("Go to inbox", action: onboarding.skip).buttonStyle(.secondary)
            }
        }.font(.system(size: 13)).padding(24).background(card)
    }
}

struct TutorialView: View {
    @Environment(OnboardingModel.self) private var onboarding
    @Environment(AppModel.self) private var model

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Label("Guided review", systemImage: "graduationcap").font(.system(size: 13, weight: .semibold))
                Text("Sample data · simulated agent").font(.system(size: 12)).foregroundStyle(Theme.secondary)
                Spacer()
                Button("Exit tutorial", action: onboarding.showWelcome).buttonStyle(.quiet)
            }.padding(.horizontal, 24).padding(.vertical, 12).background(Theme.paper)
            Divider()
            HStack(alignment: .center, spacing: 20) {
                Text(onboarding.step == .complete ? "✓" : "\(min(onboarding.step.rawValue + 1, 5))")
                    .font(.system(size: 15, weight: .semibold)).foregroundStyle(Theme.accent)
                    .frame(width: 36, height: 36).background(Circle().fill(Theme.accentSoft))
                VStack(alignment: .leading, spacing: 4) {
                    Text(title).font(.system(size: 14, weight: .semibold)).foregroundStyle(Theme.ink)
                    Text(detail).font(.system(size: 12.5)).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 12)
                action
            }.padding(.horizontal, 24).padding(.vertical, 16).background(Theme.raised)
            if let error = onboarding.error { setupError(error).padding(12) }
            Divider()
            ReviewWorkspace()
        }
    }

    private var title: String {
        switch onboarding.step {
        case .inspect: "Read the change"
        case .comment: "Leave feedback on the line"
        case .send: "Send the feedback to the agent"
        case .revision: "See how the agent responds"
        case .compare: "Review only what changed"
        case .complete: "You completed a review"
        }
    }
    private var detail: String {
        switch onboarding.step {
        case .inspect: "Page 1 should start at item 0. The new offset starts at item 10. Read the diff, then mark the file viewed."
        case .comment: "Click + beside line 2, or use the button to draft a comment. Save it with Add comment."
        case .send: "Comments stay private until you decide. Click Request changes in the review pane to send them together."
        case .revision: "In a real project, your agent reads the decision and submits a new round. This tutorial has a scripted response ready."
        case .compare: "Round 2 fixes the offset. Only changes since last round is on; your earlier comment stays beside the fix. Read it, then turn off the comparison to check the full submission before approving."
        case .complete: "You read a change, requested a fix, and approved the next round. Set up a project to use this loop with your agent."
        }
    }
    @ViewBuilder private var action: some View {
        switch onboarding.step {
        case .inspect: Button("Mark file viewed", action: model.toggleViewedCurrent).buttonStyle(.secondary)
        case .comment: Button("Comment on line 2", action: onboarding.composeTutorialComment).buttonStyle(.primary)
        case .send: Text("Request changes ↓").font(.system(size: 12, weight: .medium)).foregroundStyle(Theme.accent)
        case .revision: Button("Show agent’s revision", action: onboarding.showRevision).buttonStyle(.primary)
        case .compare: Text("Switch to the full diff, then approve ↓").font(.system(size: 12, weight: .medium)).foregroundStyle(Theme.accent)
        case .complete: Button("Set up my project", action: onboarding.showSetup).buttonStyle(.primary)
        }
    }
}

private func onboardingHeader(title: String, back: (() -> Void)?, close: @escaping () -> Void) -> some View {
    HStack(spacing: 12) {
        if let back { Button(action: back) { Image(systemName: "chevron.left") }.buttonStyle(.quiet).help("Back to getting started") }
        Text(title).font(.system(size: 13, weight: .medium)).foregroundStyle(Theme.secondary)
        Spacer()
        Button("Skip for now", action: close).buttonStyle(.quiet)
    }.padding(.horizontal, 32).padding(.vertical, 18)
}

private var onboardingFooter: some View {
    HStack {
        Label("Reviews stay on your Mac", systemImage: "internaldrive")
        Spacer()
        Text("Replay anytime from the Review menu")
        Link("Report a problem ↗", destination: URL(string: "https://github.com/Tmwakalasya/Review-Desk/issues/new")!)
            .foregroundStyle(Theme.accent).padding(.leading, 16)
    }.font(.system(size: 11.5)).foregroundStyle(Theme.tertiary)
        .padding(.horizontal, 32).padding(.vertical, 20)
}

private func setupError(_ message: String) -> some View {
    Label(message, systemImage: "exclamationmark.triangle")
        .font(.system(size: 13)).foregroundStyle(Theme.red).textSelection(.enabled)
        .padding(14).frame(maxWidth: 740, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 8).fill(Theme.redSoft))
}
