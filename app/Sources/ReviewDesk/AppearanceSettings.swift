import SwiftUI
import Observation

enum DeskAppearance: String, CaseIterable, Identifiable {
    case system, studio, midnight
    var id: String { rawValue }
    var label: String {
        switch self { case .system: "System"; case .studio: "Studio"; case .midnight: "Midnight" }
    }
    var detail: String {
        switch self { case .system: "Follow your Mac"; case .studio: "Light appearance"; case .midnight: "Dark appearance" }
    }
    var colorScheme: ColorScheme? {
        switch self { case .system: nil; case .studio: .light; case .midnight: .dark }
    }
}

enum DiffLayout: String, CaseIterable {
    case unified, sideBySide
    var label: String { self == .unified ? "Unified" : "Side by side" }
}

@Observable @MainActor
final class AppearanceSettings {
    enum Tab { case appearance, notifications, evidence }
    private let defaults: UserDefaults
    var tab: Tab = .appearance
    var theme: DeskAppearance { didSet { defaults.set(theme.rawValue, forKey: "deskAppearance") } }
    var syntaxHighlighting: Bool { didSet { defaults.set(syntaxHighlighting, forKey: "syntaxHighlighting") } }
    var diffLayout: DiffLayout { didSet { defaults.set(diffLayout.rawValue, forKey: "diffLayout") } }
    var deadcheckAllowNetwork: Bool { didSet { defaults.set(deadcheckAllowNetwork, forKey: "deadcheckAllowNetwork") } }

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        theme = DeskAppearance(rawValue: defaults.string(forKey: "deskAppearance") ?? "") ?? .system
        syntaxHighlighting = defaults.object(forKey: "syntaxHighlighting") as? Bool ?? true
        diffLayout = DiffLayout(rawValue: defaults.string(forKey: "diffLayout") ?? "") ?? .unified
        deadcheckAllowNetwork = defaults.object(forKey: "deadcheckAllowNetwork") as? Bool ?? false
    }

    func colorScheme(snapshotAppearance: String?) -> ColorScheme? {
        switch snapshotAppearance {
        case "light": .light
        case "dark": .dark
        default: theme.colorScheme
        }
    }
}

struct DeskSettingsView: View {
    @Environment(AppearanceSettings.self) private var settings

    var body: some View {
        @Bindable var settings = settings
        TabView(selection: $settings.tab) {
            AppearanceSettingsView()
                .tabItem { Label("Appearance", systemImage: "paintpalette") }
                .tag(AppearanceSettings.Tab.appearance)
            NotificationSettingsView()
                .tabItem { Label("Notifications", systemImage: "bell") }
                .tag(AppearanceSettings.Tab.notifications)
            EvidenceSettingsView()
                .tabItem { Label("Evidence", systemImage: "shield.lefthalf.filled") }
                .tag(AppearanceSettings.Tab.evidence)
        }
        .padding(16)
        .frame(width: 560, height: 510)
        .tint(Theme.accent)
    }
}

struct AppearanceSettingsView: View {
    @Environment(AppearanceSettings.self) private var settings

    var body: some View {
        @Bindable var settings = settings
        VStack(alignment: .leading, spacing: 24) {
            VStack(alignment: .leading, spacing: 6) {
                Text("Appearance").font(.title2.weight(.semibold)).foregroundStyle(Theme.ink)
                Text("Choose how Review Desk looks on your Mac.").foregroundStyle(Theme.secondary)
            }
            HStack(spacing: 12) {
                ForEach(DeskAppearance.allCases) { appearance in
                    Button { settings.theme = appearance } label: {
                        VStack(alignment: .leading, spacing: 10) {
                            ThemePreview(appearance: appearance).frame(height: 82)
                            HStack {
                                Text(appearance.label).fontWeight(.semibold)
                                Spacer(minLength: 0)
                                Image(systemName: settings.theme == appearance ? "checkmark.circle.fill" : "circle")
                                    .foregroundStyle(settings.theme == appearance ? Theme.accent : Theme.tertiary)
                            }
                            Text(appearance.detail).font(.caption).foregroundStyle(Theme.secondary)
                        }
                        .padding(10)
                        .background(RoundedRectangle(cornerRadius: 10).fill(Theme.raised))
                        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(
                            settings.theme == appearance ? Theme.accent : Theme.rule, lineWidth: settings.theme == appearance ? 2 : 1))
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(appearance.label)
                    .accessibilityValue(settings.theme == appearance ? "Selected" : "Not selected")
                    .help(appearance.detail)
                }
            }
            Divider()
            VStack(alignment: .leading, spacing: 8) {
                Toggle("Syntax highlighting", isOn: $settings.syntaxHighlighting)
                Text("Color code by language. Added and removed lines keep their diff colors.")
                    .font(.callout).foregroundStyle(Theme.secondary)
            }
            Spacer(minLength: 0)
        }
        .padding(20)
        .background(Theme.paper)
    }
}

struct EvidenceSettingsView: View {
    @Environment(AppearanceSettings.self) private var settings

    var body: some View {
        @Bindable var settings = settings
        Form {
            Section {
                Toggle("Allow Deadcheck lookups for all projects", isOn: $settings.deadcheckAllowNetwork)
                Text("Off by default. Deadcheck can send names and versions of direct dependencies, including private and development packages, to npm, PyPI, the Go proxy and OSV. Policy comparisons can include base versions. Use Allow once in Evidence for a single scan.")
                    .font(.callout).foregroundStyle(.secondary)
            } header: { Text("Dependency intelligence") }
            Section {
                Text("Repositories can enforce offline-only mode by setting allow_network = false under [providers.deadcheck] in .review-desk.toml. Repository offline rules always override this preference.")
                    .font(.callout).foregroundStyle(.secondary)
            } header: { Text("Repository policy ceiling") }
        }
        .formStyle(.grouped)
        .tint(Theme.accent)
        .frame(width: 510, height: 430)
    }
}

private struct ThemePreview: View {
    let appearance: DeskAppearance

    var body: some View {
        GeometryReader { geometry in
            ZStack {
                preview(dark: appearance == .midnight)
                if appearance == .system {
                    preview(dark: true).mask(alignment: .trailing) {
                        Rectangle().frame(width: geometry.size.width / 2)
                    }
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: 6))
        }
        .accessibilityHidden(true)
    }

    private func preview(dark: Bool) -> some View {
        HStack(spacing: 0) {
            Rectangle().fill(Color(nsColor: NSColor(hex: dark ? 0x24222B : 0xF0EBFC))).frame(width: 27)
            VStack(alignment: .leading, spacing: 7) {
                RoundedRectangle(cornerRadius: 2).fill(Color(nsColor: NSColor(hex: dark ? 0xBFA6FA : 0x6648C2))).frame(width: 48, height: 5)
                RoundedRectangle(cornerRadius: 2).fill(Color(nsColor: NSColor(hex: dark ? 0x86D1AE : 0x23784F))).frame(height: 5)
                RoundedRectangle(cornerRadius: 2).fill(Color(nsColor: NSColor(hex: dark ? 0xA9A4B6 : 0x9B98A3))).frame(width: 32, height: 5)
            }.padding(10)
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(nsColor: NSColor(hex: dark ? 0x18171D : 0xFFFFFF)))
    }
}
