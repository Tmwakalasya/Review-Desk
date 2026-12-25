import AppKit
import CoreText
import SwiftUI

/// Registers the bundled SIL OFL-1.1 Geist and Geist Mono typefaces at app startup
/// so every surface uses authentic Factory-inspired typography offline, falling back
/// cleanly to system fonts if resources are unavailable in a test harness.
enum DeskFonts {
    static let bundledFontNames = [
        "Geist-Regular",
        "Geist-Medium",
        "Geist-SemiBold",
        "Geist-Bold",
        "GeistMono-Regular",
        "GeistMono-Medium",
        "GeistMono-SemiBold",
        "GeistMono-Bold",
    ]

    private static let lock = NSLock()
    private static var didRegister = false
    private static var registeredNames: Set<String> = []

    @discardableResult
    static func registerIfNeeded() -> Int {
        lock.lock()
        defer { lock.unlock() }
        if didRegister { return registeredNames.count }
        didRegister = true
        guard let bundle = resourceBundle() else { return 0 }
        for name in bundledFontNames {
            guard let url = bundle.url(forResource: name, withExtension: "ttf", subdirectory: "Resources/Fonts") else {
                continue
            }
            var error: Unmanaged<CFError>?
            let ok = CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error)
            if ok || NSFont(name: name, size: 12) != nil {
                registeredNames.insert(name)
            }
        }
        return registeredNames.count
    }

    static func isAvailable(_ postScriptName: String) -> Bool {
        _ = registerIfNeeded()
        lock.lock()
        let known = registeredNames.contains(postScriptName)
        lock.unlock()
        return known || NSFont(name: postScriptName, size: 12) != nil
    }

    private static func resourceBundle() -> Bundle? {
        if Bundle.main.bundleURL.pathExtension == "app" {
            guard let url = Bundle.main.url(forResource: "ReviewDesk_ReviewDesk", withExtension: "bundle") else {
                return nil
            }
            return Bundle(url: url)
        }
        return Bundle.module
    }
}

extension NSColor {
    convenience init(hex: UInt32) {
        self.init(
            srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
            green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1)
    }
}

extension Color {
    /// A color that follows the window's light or dark appearance.
    init(light: UInt32, dark: UInt32) {
        self.init(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            return NSColor(hex: isDark ? dark : light)
        })
    }
}

/// Factory Sessions-inspired palette: Warm Obsidian (dark), Warm Stone (light),
/// and Surgical Signal Orange accent for focus and active status.
enum Theme {
    static let canvas = Color(light: 0xFDFCFB, dark: 0x0C0B0A)
    static let paper = Color(light: 0xF4F1EF, dark: 0x121110)
    static let raised = Color(light: 0xFFFFFF, dark: 0x1D1A18)
    static let rule = Color(light: 0xE9E4E1, dark: 0x2E2926)
    static let ink = Color(light: 0x0C0B0A, dark: 0xF4F1EF)
    static let secondary = Color(light: 0x564E4A, dark: 0xB5ADA7)
    static let tertiary = Color(light: 0x80756F, dark: 0x80756F)

    static let accent = Color(light: 0xE54F00, dark: 0xFF5A00)
    static let accentSoft = Color(light: 0xFFF0E8, dark: 0x2A170D)
    static let onAccent = Color(light: 0xFFFFFF, dark: 0x0C0B0A)
    static let green = Color(light: 0x1E7B4E, dark: 0x6FD49E)
    static let greenSoft = Color(light: 0xE7F5EE, dark: 0x162920)
    static let amber = Color(light: 0xA66207, dark: 0xF2BE68)
    static let amberSoft = Color(light: 0xFDF2E0, dark: 0x2D2214)
    static let red = Color(light: 0xBD3128, dark: 0xF38B82)
    static let redSoft = Color(light: 0xFDECEB, dark: 0x331B1A)

    static let addedRow = Color(light: 0xEEF8F2, dark: 0x122219)
    static let addedGutter = Color(light: 0xDCF0E4, dark: 0x192E22)
    static let addedInline = Color(light: 0xBCE5CE, dark: 0x244B35)
    static let removedRow = Color(light: 0xFDF0EE, dark: 0x281615)
    static let removedGutter = Color(light: 0xF9DDD9, dark: 0x361D1C)
    static let removedInline = Color(light: 0xF5BEB6, dark: 0x572624)
    static let hunkRow = Color(light: 0xF4F1EF, dark: 0x171513)

    static func ui(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
        let name = geistName(for: weight)
        if DeskFonts.isAvailable(name) {
            return .custom(name, size: size)
        }
        return .system(size: size, weight: weight)
    }

    static func mono(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
        let name = geistMonoName(for: weight)
        if DeskFonts.isAvailable(name) {
            return .custom(name, size: size)
        }
        return .system(size: size, weight: weight, design: .monospaced)
    }

    static var code: Font { mono(12) }
    static var codeSmall: Font { mono(11) }

    private static func geistName(for weight: Font.Weight) -> String {
        switch weight {
        case .bold, .heavy, .black: return "Geist-Bold"
        case .semibold: return "Geist-SemiBold"
        case .medium: return "Geist-Medium"
        default: return "Geist-Regular"
        }
    }

    private static func geistMonoName(for weight: Font.Weight) -> String {
        switch weight {
        case .bold, .heavy, .black: return "GeistMono-Bold"
        case .semibold: return "GeistMono-SemiBold"
        case .medium: return "GeistMono-Medium"
        default: return "GeistMono-Regular"
        }
    }
}

/// Tight monospaced uppercase section label.
struct Eyebrow: View {
    let text: String
    var trailing: String? = nil

    var body: some View {
        HStack(spacing: 6) {
            Text(text.uppercased())
                .font(Theme.mono(10, weight: .semibold))
                .tracking(0.8)
                .foregroundStyle(Theme.tertiary)
            if let trailing {
                Text(trailing)
                    .font(Theme.mono(10, weight: .medium).monospacedDigit())
                    .foregroundStyle(Theme.tertiary)
            }
        }
    }
}

extension ReviewStatus {
    var label: String {
        switch self {
        case .needsReview: "Needs review"
        case .changesRequested: "Changes requested"
        case .approved: "Approved"
        case .closed: "Closed"
        }
    }

    var strong: Color {
        switch self {
        case .needsReview: Theme.accent
        case .changesRequested: Theme.amber
        case .approved: Theme.green
        case .closed: Theme.tertiary
        }
    }

    var soft: Color {
        switch self {
        case .needsReview: Theme.accentSoft
        case .changesRequested: Theme.amberSoft
        case .approved: Theme.greenSoft
        case .closed: Theme.rule
        }
    }
}

struct StatusPill: View {
    let status: ReviewStatus

    var body: some View {
        HStack(spacing: 5) {
            Circle().fill(status.strong).frame(width: 5.5, height: 5.5)
            Text(status.label.uppercased())
                .tracking(0.4)
        }
        .font(Theme.mono(10, weight: .semibold))
        .foregroundStyle(status.strong)
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(RoundedRectangle(cornerRadius: 4).fill(status.soft))
        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(status.strong.opacity(0.22), lineWidth: 1))
    }
}

extension ChangeKind {
    var letter: String {
        switch self {
        case .added: "A"
        case .modified: "M"
        case .deleted: "D"
        case .renamed: "R"
        case .typeChanged: "T"
        }
    }

    var label: String {
        switch self {
        case .added: "Added"
        case .modified: "Modified"
        case .deleted: "Deleted"
        case .renamed: "Renamed"
        case .typeChanged: "Type changed"
        }
    }

    var colors: (Color, Color) {
        switch self {
        case .added: (Theme.green, Theme.greenSoft)
        case .modified: (Theme.accent, Theme.accentSoft)
        case .deleted: (Theme.red, Theme.redSoft)
        case .renamed, .typeChanged: (Theme.amber, Theme.amberSoft)
        }
    }
}

struct ChangeBadge: View {
    let change: ChangeKind

    var body: some View {
        Text(change.letter)
            .font(Theme.mono(9.5, weight: .bold))
            .foregroundStyle(change.colors.0)
            .frame(width: 17, height: 17)
            .background(RoundedRectangle(cornerRadius: 4).fill(change.colors.1))
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(change.colors.0.opacity(0.2), lineWidth: 0.75))
            .help(change.label)
    }
}

/// "+12 −3" in green and red.
struct LineStats: View {
    let added: Int
    let removed: Int

    var body: some View {
        HStack(spacing: 5) {
            Text("+\(added)").foregroundStyle(added == 0 ? Theme.tertiary : Theme.green)
            Text("−\(removed)").foregroundStyle(removed == 0 ? Theme.tertiary : Theme.red)
        }
        .font(Theme.mono(11, weight: .medium).monospacedDigit())
    }
}

/// Directory in grey, file name in ink.
struct PathLabel: View {
    let path: String
    var size: CGFloat = 12

    var body: some View {
        let slash = path.lastIndex(of: "/")
        let directory = slash.map { String(path[...$0]) } ?? ""
        let name = slash.map { String(path[path.index(after: $0)...]) } ?? path
        let directoryText = Text(directory).foregroundColor(Theme.tertiary).font(Theme.mono(size))
        let nameText = Text(name).foregroundColor(Theme.ink).font(Theme.mono(size, weight: .medium))
        Text("\(directoryText)\(nameText)")
            .lineLimit(1)
            .truncationMode(.head)
    }
}

struct DeskButtonStyle: ButtonStyle {
    enum Kind { case primary, secondary, quiet }
    var kind: Kind = .secondary

    func makeBody(configuration: Configuration) -> some View {
        StyledLabel(configuration: configuration, kind: kind)
    }

    private struct StyledLabel: View {
        let configuration: Configuration
        let kind: Kind
        @Environment(\.isEnabled) private var isEnabled

        var body: some View {
            configuration.label
                .font(Theme.ui(12, weight: kind == .primary ? .semibold : .medium))
                .foregroundStyle(foreground)
                .padding(.horizontal, kind == .quiet ? 8 : 11)
                .padding(.vertical, 5.5)
                .background(
                    RoundedRectangle(cornerRadius: 5)
                        .fill(background)
                        .overlay(
                            RoundedRectangle(cornerRadius: 5)
                                .strokeBorder(kind == .secondary ? Theme.rule : .clear, lineWidth: 1)))
                .opacity(isEnabled ? (configuration.isPressed ? 0.8 : 1) : 0.45)
                .contentShape(RoundedRectangle(cornerRadius: 5))
        }

        private var foreground: Color {
            switch kind {
            case .primary: Theme.onAccent
            case .secondary: Theme.ink
            case .quiet: Theme.secondary
            }
        }

        private var background: Color {
            switch kind {
            case .primary: Theme.accent
            case .secondary: Theme.raised
            case .quiet: .clear
            }
        }
    }
}

extension ButtonStyle where Self == DeskButtonStyle {
    static var primary: DeskButtonStyle { DeskButtonStyle(kind: .primary) }
    static var secondary: DeskButtonStyle { DeskButtonStyle(kind: .secondary) }
    static var quiet: DeskButtonStyle { DeskButtonStyle(kind: .quiet) }
}
