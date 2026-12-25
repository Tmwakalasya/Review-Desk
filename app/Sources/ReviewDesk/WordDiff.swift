import Foundation

/// Word-level (intraline) diff highlighter for paired removed/added lines.
/// Produces character-offset spans into each row's `text` so syntax-highlighting
/// foreground colors stay intact when applying background tints.
enum WordDiff {
    struct Span: Equatable, Hashable {
        let lowerBound: Int
        let upperBound: Int
    }

    static let maxLineLength = 1000
    private static let maxMiddleTokens = 256
    private static let minSimilarity = 0.25

    /// Compute intraline changed character ranges keyed by `DiffRow.id`.
    /// Works for both unified and side-by-side layouts because both use the same `DiffRow` IDs.
    static func highlights(for rows: [DiffRow]) -> [Int: [Span]] {
        var result: [Int: [Span]] = [:]
        var removed: [DiffRow] = []
        var added: [DiffRow] = []

        func flush() {
            let pairCount = min(removed.count, added.count)
            for index in 0..<pairCount {
                let oldRow = removed[index]
                let newRow = added[index]
                let (oldSpans, newSpans) = diffLines(old: oldRow.text, new: newRow.text)
                if !oldSpans.isEmpty { result[oldRow.id] = oldSpans }
                if !newSpans.isEmpty { result[newRow.id] = newSpans }
            }
            removed.removeAll(keepingCapacity: true)
            added.removeAll(keepingCapacity: true)
        }

        for row in rows {
            switch row.kind {
            case .removed:
                if !added.isEmpty { flush() }
                removed.append(row)
            case .added:
                added.append(row)
            case .note:
                // Git's "\ No newline at end of file" note can sit between removed and added lines.
                continue
            default:
                flush()
            }
        }
        flush()
        return result
    }

    /// Diff two individual lines and return character-offset spans of changed regions in each.
    static func diffLines(old: String, new: String) -> (old: [Span], new: [Span]) {
        guard old != new else { return ([], []) }
        let oldCount = old.count
        let newCount = new.count
        guard oldCount > 0, newCount > 0,
              oldCount <= maxLineLength, newCount <= maxLineLength else {
            return ([], [])
        }

        let oldTokens = tokenize(old)
        let newTokens = tokenize(new)

        var prefix = 0
        let minTokens = min(oldTokens.count, newTokens.count)
        while prefix < minTokens && oldTokens[prefix].text == newTokens[prefix].text {
            prefix += 1
        }
        var suffix = 0
        while suffix < (minTokens - prefix)
            && oldTokens[oldTokens.count - 1 - suffix].text == newTokens[newTokens.count - 1 - suffix].text {
            suffix += 1
        }

        let oldMid = Array(oldTokens[prefix..<(oldTokens.count - suffix)])
        let newMid = Array(newTokens[prefix..<(newTokens.count - suffix)])

        var matchedChars = 0
        for i in 0..<prefix { matchedChars += oldTokens[i].length }
        for i in 0..<suffix { matchedChars += oldTokens[oldTokens.count - 1 - i].length }

        var oldChanged: [Span] = []
        var newChanged: [Span] = []

        if !oldMid.isEmpty && !newMid.isEmpty
            && oldMid.count <= maxMiddleTokens && newMid.count <= maxMiddleTokens {
            let (oldMatched, newMatched, midMatchedChars) = lcsMatches(oldMid, newMid)
            matchedChars += midMatchedChars
            for (idx, token) in oldMid.enumerated() where !oldMatched[idx] {
                oldChanged.append(Span(lowerBound: token.offset, upperBound: token.offset + token.length))
            }
            for (idx, token) in newMid.enumerated() where !newMatched[idx] {
                newChanged.append(Span(lowerBound: token.offset, upperBound: token.offset + token.length))
            }
        } else {
            if let first = oldMid.first, let last = oldMid.last {
                oldChanged.append(Span(lowerBound: first.offset, upperBound: last.offset + last.length))
            }
            if let first = newMid.first, let last = newMid.last {
                newChanged.append(Span(lowerBound: first.offset, upperBound: last.offset + last.length))
            }
        }

        let maxLen = max(oldCount, newCount)
        if maxLen > 6 && Double(matchedChars) / Double(maxLen) < minSimilarity {
            return ([], [])
        }

        return (merge(oldChanged), merge(newChanged))
    }

    private struct Token {
        let text: Substring
        let offset: Int
        let length: Int
    }

    private static func tokenize(_ line: String) -> [Token] {
        var tokens: [Token] = []
        var index = line.startIndex
        var offset = 0

        while index < line.endIndex {
            let ch = line[index]
            let start = index
            let startOffset = offset

            if isWordCharacter(ch) {
                while index < line.endIndex && isWordCharacter(line[index]) {
                    index = line.index(after: index)
                    offset += 1
                }
            } else if ch.isWhitespace {
                while index < line.endIndex && line[index].isWhitespace {
                    index = line.index(after: index)
                    offset += 1
                }
            } else {
                index = line.index(after: index)
                offset += 1
            }

            tokens.append(Token(text: line[start..<index], offset: startOffset, length: offset - startOffset))
        }
        return tokens
    }

    private static func isWordCharacter(_ ch: Character) -> Bool {
        ch.isLetter || ch.isNumber || ch == "_"
    }

    private static func lcsMatches(_ a: [Token], _ b: [Token]) -> ([Bool], [Bool], Int) {
        let m = a.count
        let n = b.count
        var dp = Array(repeating: Array(repeating: 0, count: n + 1), count: m + 1)

        for i in stride(from: m - 1, through: 0, by: -1) {
            for j in stride(from: n - 1, through: 0, by: -1) {
                if a[i].text == b[j].text {
                    dp[i][j] = dp[i + 1][j + 1] + 1
                } else {
                    dp[i][j] = max(dp[i + 1][j], dp[i][j + 1])
                }
            }
        }

        var matchedA = Array(repeating: false, count: m)
        var matchedB = Array(repeating: false, count: n)
        var matchedChars = 0
        var i = 0
        var j = 0
        while i < m && j < n {
            if a[i].text == b[j].text {
                matchedA[i] = true
                matchedB[j] = true
                matchedChars += a[i].length
                i += 1
                j += 1
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                i += 1
            } else {
                j += 1
            }
        }
        return (matchedA, matchedB, matchedChars)
    }

    private static func merge(_ spans: [Span]) -> [Span] {
        guard !spans.isEmpty else { return [] }
        var merged: [Span] = [spans[0]]
        for span in spans.dropFirst() {
            let lastIndex = merged.count - 1
            if span.lowerBound <= merged[lastIndex].upperBound {
                merged[lastIndex] = Span(
                    lowerBound: merged[lastIndex].lowerBound,
                    upperBound: max(merged[lastIndex].upperBound, span.upperBound)
                )
            } else {
                merged.append(span)
            }
        }
        return merged
    }
}
