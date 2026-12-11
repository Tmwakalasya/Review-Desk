import Foundation

// Both layouts use the same numbered rows. Only unchanged, verified snapshot
// text may fill a gap; layout never creates a new comment coordinate system.
extension DiffParser {
    static func contextualRows(_ patch: String?, before: String?, after: String?, expanded: [Int: Int] = [:]) -> [DiffRow] {
        let original = rows(patch)
        guard patch != nil, let before, let after else { return original }
        let oldLines = sourceLines(before), newLines = sourceLines(after)
        func matches(_ line: Int64?, _ text: String, in source: [String]) -> Bool {
            guard let line, line > 0, line <= source.count else { return false }
            return display(source[Int(line - 1)]) == text
        }
        for row in original {
            switch row.kind {
            case .removed:
                guard matches(row.old, row.text, in: oldLines) else { return original }
            case .added:
                guard matches(row.new, row.text, in: newLines) else { return original }
            case .context:
                guard matches(row.old, row.text, in: oldLines), matches(row.new, row.text, in: newLines) else { return original }
            default: break
            }
        }
        var result: [DiffRow] = []
        var oldCursor = 1, newCursor = 1, gapID = original.count
        func appendGap(until oldEnd: Int, _ newEnd: Int, leading: Bool) -> Bool {
            guard oldEnd >= oldCursor, newEnd >= newCursor,
                  oldEnd <= oldLines.count + 1, newEnd <= newLines.count + 1,
                  oldEnd - oldCursor == newEnd - newCursor else { return false }
            let count = oldEnd - oldCursor
            guard count > 0 else { return true }
            guard oldLines[(oldCursor - 1)..<(oldEnd - 1)].elementsEqual(newLines[(newCursor - 1)..<(newEnd - 1)]) else { return false }
            let id = gapID
            gapID += 1
            let shown = min(count, max(0, expanded[id] ?? 0))
            let hidden = count - shown
            func gap() {
                result.append(DiffRow(id: id, kind: .gap, old: nil, new: nil, text: "", hiddenLines: hidden))
            }
            // Leading context grows upwards from the first hunk. Interior and
            // trailing context grows downwards from the preceding hunk.
            if leading && hidden > 0 { gap() }
            let start = leading ? count - shown : 0
            for offset in start..<(start + shown) {
                let old = oldCursor + offset, new = newCursor + offset
                // Original patch IDs are nonnegative; revealed lines use their
                // negative new-side coordinate, stable across further expansion.
                result.append(DiffRow(id: -new, kind: .context, old: Int64(old), new: Int64(new), text: display(newLines[new - 1])))
            }
            if !leading && hidden > 0 { gap() }
            return true
        }
        for row in original {
            if row.kind == .hunk {
                guard let old = row.old, let new = row.new,
                      old >= 1, old <= oldLines.count + 1, new >= 1, new <= newLines.count + 1,
                      appendGap(until: Int(old), Int(new), leading: result.isEmpty) else { return original }
                oldCursor = Int(old); newCursor = Int(new)
            }
            result.append(row)
            if [.context, .removed].contains(row.kind), let old = row.old { oldCursor = Int(old) + 1 }
            if [.context, .added].contains(row.kind), let new = row.new { newCursor = Int(new) + 1 }
        }
        guard appendGap(until: oldLines.count + 1, newLines.count + 1, leading: result.isEmpty) else { return original }
        return result
    }

    static func rowIndex(side: Side?, line: Int64, rows: [DiffRow]) -> Int? {
        rows.first { row in
            switch side ?? .new {
            case .old: [.context, .removed].contains(row.kind) && row.old == line
            case .new: [.context, .added].contains(row.kind) && row.new == line
            }
        }?.id
    }

    static func anchorRowIndex(side: Side?, line: Int64, endLine: Int64?, rows: [DiffRow]) -> Int? {
        if let endLine, endLine > line, let endRow = rowIndex(side: side, line: endLine, rows: rows) {
            return endRow
        }
        return rowIndex(side: side, line: line, rows: rows)
    }

    static func lineRangeLabel(line: Int64, endLine: Int64?, side: Side?) -> String {
        let span: String
        if let endLine, endLine > line {
            span = "Lines \(line)–\(endLine)"
        } else {
            span = "Line \(line)"
        }
        return side == .old ? "\(span) · base version" : span
    }

    static func matchingRowIDs(query: String, in rows: [DiffRow]) -> [Int] {
        guard !query.isEmpty else { return [] }
        return rows.compactMap { row in
            guard [.context, .added, .removed].contains(row.kind) else { return nil }
            return row.text.range(of: query, options: .caseInsensitive) != nil ? row.id : nil
        }
    }

    static func nextHunkID(in rows: [DiffRow], current: Int?, delta: Int) -> Int? {
        let hunks = rows.filter { $0.kind == .hunk }.map(\.id)
        guard !hunks.isEmpty else { return nil }
        guard delta != 0 else {
            return current.flatMap { hunks.contains($0) ? $0 : nil } ?? hunks.first
        }
        guard let current, let index = hunks.firstIndex(of: current) else {
            return delta > 0 ? hunks.first : hunks.last
        }
        let count = hunks.count
        let nextIndex = ((index + delta) % count + count) % count
        return hunks[nextIndex]
    }

    private static let lockfileNames: Set<String> = [
        "cargo.lock",
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "package.resolved",
        "podfile.lock",
        "poetry.lock",
        "uv.lock",
        "composer.lock",
        "gemfile.lock",
        "go.sum",
    ]

    private static let generatedSuffixes: [String] = [
        ".min.js",
        ".min.css",
        ".pb.go",
        ".g.dart",
    ]

    static func isGeneratedOrLockfile(_ path: String) -> Bool {
        let name = URL(fileURLWithPath: path).lastPathComponent.lowercased()
        guard !name.isEmpty else { return false }
        if lockfileNames.contains(name) { return true }
        if generatedSuffixes.contains(where: { name.hasSuffix($0) && name.count > $0.count }) {
            return true
        }
        if let range = name.range(of: ".generated."),
           range.lowerBound > name.startIndex,
           range.upperBound < name.endIndex {
            return true
        }
        return false
    }

    private static func sourceLines(_ text: String) -> [String] {
        guard !text.isEmpty else { return [] }
        var lines = text.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")
        if lines.last == "" { lines.removeLast() }
        return lines
    }

    private static func display(_ line: String) -> String {
        line.replacingOccurrences(of: "\t", with: "    ")
    }

    struct Pair: Identifiable {
        let id: Int
        let left: DiffRow?
        let right: DiffRow?
        let heading: DiffRow?
        var rows: [DiffRow] {
            if left?.id == right?.id { return left.map { [$0] } ?? [] }
            return [left, right].compactMap { $0 }
        }
    }

    /// Pair replacements by position, with blank cells for unequal blocks.
    /// Context and hunk boundaries always realign the two versions.
    static func pairs(_ rows: [DiffRow]) -> [Pair] {
        var result: [Pair] = []
        var removed: [DiffRow] = [], added: [DiffRow] = [], notes: [DiffRow] = []
        var lastChange: DiffRow.Kind?
        func flush() {
            for index in 0..<max(removed.count, added.count) {
                let left = index < removed.count ? removed[index] : nil
                let right = index < added.count ? added[index] : nil
                result.append(Pair(id: left?.id ?? right!.id, left: left, right: right, heading: nil))
            }
            result += notes.map { Pair(id: $0.id, left: nil, right: nil, heading: $0) }
            removed = []; added = []; notes = []; lastChange = nil
        }
        for row in rows {
            switch row.kind {
            case .removed: removed.append(row); lastChange = .removed
            case .added: added.append(row); lastChange = .added
            case .note where lastChange != nil:
                notes.append(DiffRow(id: row.id, kind: .note, old: nil, new: nil,
                    text: "\(lastChange == .removed ? "Before" : "After"): \(row.text)"))
            case .context:
                flush()
                result.append(Pair(id: row.id, left: row, right: row, heading: nil))
            default:
                flush()
                result.append(Pair(id: row.id, left: nil, right: nil, heading: row))
            }
        }
        flush()
        return result
    }
}
