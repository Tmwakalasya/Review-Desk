import AppKit
import SwiftUI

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

/// Palette from the Studio / Midnight concepts, tightened for a dense app.
enum Theme {
    static let canvas = Color(light: 0xFFFFFF, dark: 0x18171D)
    static let paper = Color(light: 0xFAF9F7, dark: 0x1D1C23)
    static let raised = Color(light: 0xFFFFFF, dark: 0x24222B)
    static let rule = Color(light: 0xE6E3DE, dark: 0x302D38)
    static let ink = Color(light: 0x23212B, dark: 0xEEEAF6)
    static let secondary = Color(light: 0x6A6774, dark: 0xA9A4B6)
    static let tertiary = Color(light: 0x9B98A3, dark: 0x787385)

    static let accent = Color(light: 0x6648C2, dark: 0xBFA6FA)
    static let accentSoft = Color(light: 0xF0EBFC, dark: 0x2D2543)
    static let onAccent = Color(light: 0xFFFFFF, dark: 0x1C1430)
    static let green = Color(light: 0x23784F, dark: 0x86D1AE)
    static let greenSoft = Color(light: 0xE5F4EB, dark: 0x1D3328)
    static let amber = Color(light: 0x9A5B06, dark: 0xF0C27A)
    static let amberSoft = Color(light: 0xFCF1DF, dark: 0x382C19)
    static let red = Color(light: 0xB2372D, dark: 0xF2A49C)
    static let redSoft = Color(light: 0xFCEBE8, dark: 0x3A2225)

    static let addedRow = Color(light: 0xEDF7F1, dark: 0x1B2E24)
    static let addedGutter = Color(light: 0xD9EFE2, dark: 0x22392C)
    static let removedRow = Color(light: 0xFDF0EE, dark: 0x332023)
    static let removedGutter = Color(light: 0xF8DEDA, dark: 0x41282C)
    static let hunkRow = Color(light: 0xF5F2FC, dark: 0x221E2E)

    static let code = Font.system(size: 12, design: .monospaced)
    static let codeSmall = Font.system(size: 11, design: .monospaced)
}

/// Small uppercase section label.
struct Eyebrow: View {
    let text: String
    var trailing: String? = nil

    var body: some View {
        HStack(spacing: 6) {
            Text(text.uppercased())
                .font(.system(size: 10.5, weight: .semibold))
                .tracking(0.7)
                .foregroundStyle(Theme.tertiary)
            if let trailing {
                Text(trailing)
                    .font(.system(size: 10.5, weight: .medium).monospacedDigit())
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
            Circle().fill(status.strong).frame(width: 6, height: 6)
            Text(status.label)
        }
        .font(.system(size: 11, weight: .medium))
        .foregroundStyle(status.strong)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(Capsule().fill(status.soft))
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
            .font(.system(size: 9.5, weight: .bold, design: .monospaced))
            .foregroundStyle(change.colors.0)
            .frame(width: 17, height: 17)
            .background(RoundedRectangle(cornerRadius: 4).fill(change.colors.1))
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
        .font(.system(size: 11, weight: .medium, design: .monospaced))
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
        let directoryText = Text(directory).foregroundColor(Theme.tertiary)
        let nameText = Text(name).foregroundColor(Theme.ink).fontWeight(.medium)
        Text("\(directoryText)\(nameText)")
            .font(.system(size: size, design: .monospaced))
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
                .font(.system(size: 12.5, weight: kind == .primary ? .semibold : .medium))
                .foregroundStyle(foreground)
                .padding(.horizontal, kind == .quiet ? 8 : 12)
                .padding(.vertical, 6)
                .background(
                    RoundedRectangle(cornerRadius: 6)
                        .fill(background)
                        .overlay(
                            RoundedRectangle(cornerRadius: 6)
                                .strokeBorder(kind == .secondary ? Theme.rule : .clear)))
                .opacity(isEnabled ? (configuration.isPressed ? 0.8 : 1) : 0.45)
                .contentShape(RoundedRectangle(cornerRadius: 6))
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
