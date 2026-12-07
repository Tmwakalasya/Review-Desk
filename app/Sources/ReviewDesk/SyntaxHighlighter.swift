import Foundation
import JavaScriptCore
import SwiftUI

enum SyntaxKind: String, Decodable, Sendable {
    case plain, keyword, string, number, type, property, comment, meta

    var colors: (light: UInt32, dark: UInt32) {
        switch self {
        case .plain: (0x23212B, 0xEEEAF6)
        case .keyword: (0x6939AD, 0xC9A7FF)
        case .string: (0x17643D, 0xA1D5AF)
        case .number, .meta: (0x8F490A, 0xF0BF87)
        case .type: (0x1A5F9C, 0x8CC7F0)
        case .property: (0x0C6672, 0x7ECED4)
        case .comment: (0x60636B, 0xAEA9B8)
        }
    }
    var color: Color { Color(light: colors.light, dark: colors.dark) }
}

struct SyntaxSpan: Decodable, Equatable, Sendable {
    var text: String
    let kind: SyntaxKind
}

struct SyntaxInput: Equatable, Sendable {
    let path: String
    let previousPath: String?
    let before: String?
    let after: String?
}

struct HighlightedFile: Sendable {
    let input: SyntaxInput
    var before: [[SyntaxSpan]] = []
    var after: [[SyntaxSpan]] = []
    var failure: String?

    func spans(for row: DiffRow, side: Side? = nil) -> [SyntaxSpan]? {
        let isOld = side == .old || (side == nil && row.kind == .removed)
        let lines = isOld ? before : after
        guard let number = isOld ? row.old : row.new,
              number > 0, number <= lines.count else { return nil }
        let spans = lines[Int(number - 1)]
        // A stale snapshot or an unexpected diff format must never change code
        // or attach colors to a different line. Plain text is always available.
        return spans.map(\.text).joined() == row.text ? spans : nil
    }
}

/// One actor owns the JS engine. Highlighting runs away from the UI executor;
/// cancelled file selections cannot publish their results into the next file.
actor SyntaxHighlighter {
    static let shared = SyntaxHighlighter()
    private var context: JSContext?

    static func language(for path: String) -> String? {
        let name = URL(fileURLWithPath: path).lastPathComponent.lowercased()
        if ["makefile", "gnumakefile"].contains(name) { return "makefile" }
        if [".bashrc", ".bash_profile", ".zshrc", ".zprofile"].contains(name) { return "bash" }
        let ext = URL(fileURLWithPath: name).pathExtension
        return ["rs": "rust", "swift": "swift", "go": "go", "py": "python", "pyi": "python",
                "js": "javascript", "jsx": "javascript", "mjs": "javascript", "cjs": "javascript",
                "ts": "typescript", "tsx": "typescript", "mts": "typescript", "cts": "typescript",
                "json": "json", "jsonc": "json", "css": "css", "scss": "scss", "less": "less",
                "html": "xml", "htm": "xml", "xml": "xml", "svg": "xml", "vue": "xml",
                "yml": "yaml", "yaml": "yaml", "toml": "ini", "ini": "ini",
                "sh": "bash", "bash": "bash", "zsh": "bash", "sql": "sql",
                "c": "c", "h": "c", "cc": "cpp", "cpp": "cpp", "hpp": "cpp", "cxx": "cpp",
                "m": "objectivec", "mm": "objectivec", "cs": "csharp", "java": "java",
                "kt": "kotlin", "kts": "kotlin", "rb": "ruby", "php": "php", "lua": "lua",
                "pl": "perl", "r": "r", "md": "markdown", "markdown": "markdown",
                "graphql": "graphql", "gql": "graphql"][ext]
    }

    func highlight(_ input: SyntaxInput) -> HighlightedFile {
        var result = HighlightedFile(input: input)
        do {
            try Task.checkCancellation()
            result.before = try lines(input.before, path: input.previousPath ?? input.path)
            try Task.checkCancellation()
            result.after = try lines(input.after, path: input.path)
        } catch is CancellationError {
            return HighlightedFile(input: input)
        } catch {
            result.failure = error.localizedDescription
        }
        return result
    }

    private func engine() throws -> JSContext {
        if let context { return context }
        guard let engine = JSContext() else { throw CoreError(message: "Could not start syntax highlighting.") }
        // SwiftPM's generated lookup covers tests and swift run. Packaged apps
        // explicitly use their embedded resource bundle, never the build tree.
        let bundle: Bundle
        if Bundle.main.bundleURL.pathExtension == "app" {
            guard let url = Bundle.main.url(forResource: "ReviewDesk_ReviewDesk", withExtension: "bundle"),
                  let embedded = Bundle(url: url) else {
                throw CoreError(message: "The app's syntax-highlighting resources are missing. Showing plain text.")
            }
            bundle = embedded
        } else {
            bundle = Bundle.module
        }
        for name in ["highlight.min", "tokenize"] {
            guard let url = bundle.url(forResource: name, withExtension: "js", subdirectory: "Resources/Syntax") else {
                throw CoreError(message: "The app's syntax-highlighting resources are missing.")
            }
            engine.evaluateScript(try String(contentsOf: url, encoding: .utf8))
            if engine.exception != nil { throw CoreError(message: "Could not load syntax highlighting.") }
        }
        context = engine
        return engine
    }

    private func lines(_ source: String?, path: String) throws -> [[SyntaxSpan]] {
        guard let source, let language = Self.language(for: path), source.utf8.count <= 256 * 1024 else { return [] }
        let normalized = source.replacingOccurrences(of: "\r\n", with: "\n")
        guard !normalized.components(separatedBy: "\n").contains(where: { $0.utf16.count > 10_000 }) else { return [] }
        let engine = try engine()
        engine.exception = nil
        let value = engine.objectForKeyedSubscript("reviewDeskTokens")?.call(withArguments: [normalized, language])
        guard engine.exception == nil, let json = value?.toString(), let data = json.data(using: .utf8) else {
            throw CoreError(message: "Syntax highlighting could not read this file. Showing plain text.")
        }
        let spans = try JSONDecoder().decode([SyntaxSpan].self, from: data)
        guard spans.map(\.text).joined() == normalized else {
            throw CoreError(message: "Syntax highlighting returned different text. Showing the original code.")
        }
        var lines: [[SyntaxSpan]] = [[]]
        for span in spans {
            try Task.checkCancellation()
            let parts = span.text.components(separatedBy: "\n")
            for (index, part) in parts.enumerated() {
                if index > 0 { lines.append([]) }
                if !part.isEmpty {
                    lines[lines.count - 1].append(SyntaxSpan(text: part.replacingOccurrences(of: "\t", with: "    "), kind: span.kind))
                }
            }
        }
        return lines
    }
}
