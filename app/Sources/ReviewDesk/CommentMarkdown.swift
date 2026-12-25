import Foundation

/// A parsed piece of a comment body: either plain prose or a fenced `suggestion` replacement block.
enum CommentSegment: Equatable {
    case text(String)
    case suggestion(String)
}

/// Parses ` ```suggestion ` / `~~~suggestion` blocks and formats review feedback as Markdown.
enum CommentMarkdown {
    static func parse(_ body: String) -> [CommentSegment] {
        let lines = body.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")
        var segments: [CommentSegment] = []
        var textLines: [String] = []
        var index = 0

        func flushText() {
            while textLines.first?.trimmingCharacters(in: .whitespaces).isEmpty == true {
                textLines.removeFirst()
            }
            while textLines.last?.trimmingCharacters(in: .whitespaces).isEmpty == true {
                textLines.removeLast()
            }
            if !textLines.isEmpty {
                segments.append(.text(textLines.joined(separator: "\n")))
                textLines.removeAll(keepingCapacity: true)
            }
        }

        while index < lines.count {
            let line = lines[index]
            if let fence = parseSuggestionFence(trimUpToThreeSpaces(line)) {
                // Look ahead for a matching closing fence; unclosed blocks remain plain text.
                var closeIndex: Int?
                var scan = index + 1
                while scan < lines.count {
                    if isClosingFence(trimUpToThreeSpaces(lines[scan]), char: fence.char, minLength: fence.length) {
                        closeIndex = scan
                        break
                    }
                    scan += 1
                }
                if let closeIndex {
                    flushText()
                    let codeLines = Array(lines[(index + 1)..<closeIndex])
                    segments.append(.suggestion(codeLines.joined(separator: "\n")))
                    index = closeIndex + 1
                    continue
                }
            }
            textLines.append(line)
            index += 1
        }

        flushText()
        if segments.isEmpty && !body.isEmpty {
            return [.text(body)]
        }
        return segments
    }

    static func containsSuggestion(_ body: String) -> Bool {
        parse(body).contains {
            if case .suggestion = $0 { return true }
            return false
        }
    }

    /// Extract the 1-based inclusive `[line ... (endLine ?? line)]` lines from file text.
    static func extractOriginalLines(text: String?, line: Int64?, endLine: Int64?) -> [String]? {
        guard let text, let line, line >= 1 else { return nil }
        let normalized = text.replacingOccurrences(of: "\r\n", with: "\n")
        var all = normalized.components(separatedBy: "\n")
        if all.last == "" { all.removeLast() }
        let startIdx = Int(line - 1)
        let resolvedEnd = max(line, endLine ?? line)
        let endIdx = Int(resolvedEnd - 1)
        guard startIdx >= 0, endIdx < all.count, startIdx <= endIdx else { return nil }
        return Array(all[startIdx...endIdx])
    }

    /// Append a pre-populated ` ```suggestion ` block to a comment draft.
    static func appendSuggestionTemplate(to existing: String, originalLines: [String]?) -> String {
        let code = originalLines?.joined(separator: "\n") ?? ""
        let longestBackticks = longestRun(of: "`", in: code)
        let fence = String(repeating: "`", count: max(3, longestBackticks + 1))
        let block = "\(fence)suggestion\n\(code)\n\(fence)"
        let trimmed = existing.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            return block
        }
        if existing.hasSuffix("\n\n") {
            return existing + block
        }
        if existing.hasSuffix("\n") {
            return existing + "\n" + block
        }
        return existing + "\n\n" + block
    }

    private static func trimUpToThreeSpaces(_ line: String) -> Substring {
        var rest = line[...]
        for _ in 0..<3 {
            if rest.first == " " {
                rest = rest.dropFirst()
            } else {
                break
            }
        }
        return rest
    }

    private static func parseSuggestionFence(_ line: Substring) -> (char: Character, length: Int)? {
        guard let first = line.first, first == "`" || first == "~" else { return nil }
        let count = line.prefix(while: { $0 == first }).count
        guard count >= 3 else { return nil }
        let info = line.dropFirst(count).trimmingCharacters(in: .whitespaces)
        guard info.caseInsensitiveCompare("suggestion") == .orderedSame else { return nil }
        return (first, count)
    }

    private static func isClosingFence(_ line: Substring, char: Character, minLength: Int) -> Bool {
        let count = line.prefix(while: { $0 == char }).count
        guard count >= minLength else { return false }
        return line.dropFirst(count).trimmingCharacters(in: .whitespaces).isEmpty
    }

    private static func longestRun(of target: Character, in text: String) -> Int {
        var best = 0
        var current = 0
        for ch in text {
            if ch == target {
                current += 1
                if current > best { best = current }
            } else {
                current = 0
            }
        }
        return best
    }
}

/// Formats a round's comments into clean, agent-ready Markdown (matching `src/feedback.rs`)
/// so reviewers can paste feedback into any coding agent with one click.
enum FeedbackFormatter {
    private static let contextLines = 2

    static func markdown(review: Review, round: Round) -> String {
        var out = "# Review #\(review.id) · \(review.title)\n\n"
        out += "Repository: \(review.repoRoot)\n"
        if let branch = round.info.branch {
            out += "Branch: \(branch)\n"
        }
        out += "Base: \(shortID(round.info.base)) (round \(round.info.number))\n"
        if let request = review.request {
            let oneLine = request.split(whereSeparator: \.isWhitespace).joined(separator: " ")
            out += "Original request: \(oneLine)\n"
        }

        let ordered = orderedComments(in: round)
        if ordered.isEmpty {
            out += "\nNo comments on this round.\n"
            return out
        }

        for (index, comment) in ordered.enumerated() {
            out += "\n## \(index + 1). \(heading(for: comment))\n\n"
            if let snippet = excerpt(for: comment, in: round) {
                out += snippet
                out += "\n"
            }
            out += comment.body
            out += "\n"
        }

        if ordered.contains(where: { CommentMarkdown.containsSuggestion($0.body) }) {
            out += "\nNote: fenced `suggestion` blocks contain concrete replacement code for the referenced lines.\n"
        }
        return out
    }

    private static func orderedComments(in round: Round) -> [Comment] {
        let filePositions = Dictionary(
            uniqueKeysWithValues: round.files.enumerated().map { ($0.element.path, $0.offset + 1) }
        )
        return round.comments.sorted { lhs, rhs in
            let lPos = lhs.path.flatMap { filePositions[$0] } ?? 0
            let rPos = rhs.path.flatMap { filePositions[$0] } ?? 0
            if lPos != rPos { return lPos < rPos }
            let lLine = lhs.line ?? 0
            let rLine = rhs.line ?? 0
            if lLine != rLine { return lLine < rLine }
            let lEnd = lhs.endLine ?? 0
            let rEnd = rhs.endLine ?? 0
            if lEnd != rEnd { return lEnd < rEnd }
            return lhs.id < rhs.id
        }
    }

    private static func heading(for comment: Comment) -> String {
        guard let path = comment.path else { return "General" }
        guard let start = comment.line else { return "\(path) (whole file)" }
        if let end = comment.endLine, end > start {
            if comment.side == .old {
                return "\(path), lines \(start)-\(end) of the base version"
            }
            return "\(path):\(start)-\(end)"
        }
        if comment.side == .old {
            return "\(path), line \(start) of the base version (a removed line)"
        }
        return "\(path):\(start)"
    }

    private static func excerpt(for comment: Comment, in round: Round) -> String? {
        guard let path = comment.path,
              let rawStart = comment.line, rawStart >= 1,
              let file = round.files.first(where: { $0.path == path })
        else { return nil }
        let startLine = Int(rawStart)
        let endLine = max(startLine, Int(comment.endLine ?? rawStart))
        let sourceText = comment.side == .old ? file.before : file.after
        guard let sourceText else { return nil }
        var lines = sourceText.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")
        if lines.last == "" { lines.removeLast() }
        guard !lines.isEmpty else { return nil }

        let low = min(max(0, startLine - contextLines - 1), lines.count)
        let high = min(endLine + contextLines, lines.count)
        guard low < high else { return nil }

        let width = String(high).count
        var body = ""
        for idx in low..<high {
            let lineNum = idx + 1
            let marker = (startLine...endLine).contains(lineNum) ? ">" : " "
            let padded = String(repeating: " ", count: max(0, width - String(lineNum).count)) + String(lineNum)
            body += "\(marker) \(padded) | \(lines[idx])\n"
        }
        let longestTilde = longestRun(of: "~", in: body)
        let fence = String(repeating: "~", count: max(2, longestTilde) + 1)
        return "\(fence)\n\(body)\(fence)\n"
    }

    private static func longestRun(of target: Character, in text: String) -> Int {
        var best = 0
        var current = 0
        for ch in text {
            if ch == target {
                current += 1
                if current > best { best = current }
            } else {
                current = 0
            }
        }
        return best
    }
}
