import Foundation

/// Input metadata for one file in the collapsible directory tree.
struct FileTreeEntry: Equatable {
    let path: String
    let viewed: Bool
    let commentCount: Int
    let isOmitted: Bool
}

struct FileTreeFolder: Equatable {
    let path: String
    let name: String
    let depth: Int
    let fileCount: Int
    let viewedCount: Int
    let commentCount: Int
    let omittedCount: Int
    let isCollapsed: Bool
}

struct FileTreeFile: Equatable {
    let path: String
    let name: String
    let depth: Int
}

enum FileTreeRow: Identifiable, Equatable {
    case folder(FileTreeFolder)
    case file(FileTreeFile)

    var id: String {
        switch self {
        case .folder(let folder): return "dir:\(folder.path)"
        case .file(let file): return "file:\(file.path)"
        }
    }
}

/// Builds a compact, collapsible directory tree (merging single-child folder chains)
/// with optional case-insensitive path filtering.
enum FileTreeBuilder {
    private final class MutableDirectory {
        let segment: String
        let fullPath: String
        var directories: [String: MutableDirectory] = [:]
        var files: [FileTreeEntry] = []

        init(segment: String, fullPath: String) {
            self.segment = segment
            self.fullPath = fullPath
        }

        func aggregatedCounts() -> (files: Int, viewed: Int, comments: Int, omitted: Int) {
            var totalFiles = files.count
            var totalViewed = files.filter(\.viewed).count
            var totalComments = files.reduce(0) { $0 + $1.commentCount }
            var totalOmitted = files.filter(\.isOmitted).count
            for child in directories.values {
                let sub = child.aggregatedCounts()
                totalFiles += sub.files
                totalViewed += sub.viewed
                totalComments += sub.comments
                totalOmitted += sub.omitted
            }
            return (totalFiles, totalViewed, totalComments, totalOmitted)
        }
    }

    static func build(
        entries: [FileTreeEntry],
        filter: String = "",
        collapsedFolders: Set<String> = []
    ) -> [FileTreeRow] {
        let query = filter.trimmingCharacters(in: .whitespacesAndNewlines)
        let filtered = query.isEmpty
            ? entries
            : entries.filter { $0.path.localizedCaseInsensitiveContains(query) }
        guard !filtered.isEmpty else { return [] }

        let root = buildRoot(filtered)
        // Auto-expand every folder while filtering so matches are immediately visible.
        let effectiveCollapsed: Set<String> = query.isEmpty ? collapsedFolders : []
        var rows: [FileTreeRow] = []
        flatten(directory: root, depth: 0, collapsed: effectiveCollapsed, into: &rows)
        return rows
    }

    static func allFolderPaths(entries: [FileTreeEntry]) -> Set<String> {
        let rows = build(entries: entries)
        return Set(rows.compactMap { row in
            if case .folder(let folder) = row { return folder.path }
            return nil
        })
    }

    /// All ancestor folder paths for `filePath` (e.g. `"a/b/c.swift"` -> `["a", "a/b"]`).
    static func ancestorPaths(of filePath: String) -> [String] {
        let parts = filePath.split(separator: "/").map(String.init)
        guard parts.count > 1 else { return [] }
        var result: [String] = []
        var current = ""
        for part in parts.dropLast() {
            current = current.isEmpty ? part : "\(current)/\(part)"
            result.append(current)
        }
        return result
    }

    static func hasDirectories(_ entries: [FileTreeEntry]) -> Bool {
        entries.contains { $0.path.contains("/") }
    }

    private static func buildRoot(_ entries: [FileTreeEntry]) -> MutableDirectory {
        let root = MutableDirectory(segment: "", fullPath: "")
        for entry in entries {
            let parts = entry.path.split(separator: "/").map(String.init)
            if parts.count <= 1 {
                root.files.append(entry)
                continue
            }
            var node = root
            var currentPath = ""
            for folderPart in parts.dropLast() {
                currentPath = currentPath.isEmpty ? folderPart : "\(currentPath)/\(folderPart)"
                if let existing = node.directories[folderPart] {
                    node = existing
                } else {
                    let created = MutableDirectory(segment: folderPart, fullPath: currentPath)
                    node.directories[folderPart] = created
                    node = created
                }
            }
            node.files.append(entry)
        }
        return root
    }

    private static func compact(_ dir: MutableDirectory) -> (name: String, node: MutableDirectory) {
        var name = dir.segment
        var current = dir
        while current.files.isEmpty && current.directories.count == 1,
              let onlyChild = current.directories.values.first {
            name = name.isEmpty ? onlyChild.segment : "\(name)/\(onlyChild.segment)"
            current = onlyChild
        }
        return (name, current)
    }

    private static func flatten(
        directory: MutableDirectory,
        depth: Int,
        collapsed: Set<String>,
        into rows: inout [FileTreeRow]
    ) {
        let sortedDirs = directory.directories.values.sorted {
            $0.segment.localizedStandardCompare($1.segment) == .orderedAscending
        }
        for dir in sortedDirs {
            let (displayName, compacted) = compact(dir)
            let counts = compacted.aggregatedCounts()
            let isCollapsed = collapsed.contains(compacted.fullPath)
            rows.append(.folder(FileTreeFolder(
                path: compacted.fullPath,
                name: displayName,
                depth: depth,
                fileCount: counts.files,
                viewedCount: counts.viewed,
                commentCount: counts.comments,
                omittedCount: counts.omitted,
                isCollapsed: isCollapsed
            )))
            if !isCollapsed {
                flatten(directory: compacted, depth: depth + 1, collapsed: collapsed, into: &rows)
            }
        }

        let sortedFiles = directory.files.sorted {
            fileName(of: $0.path).localizedStandardCompare(fileName(of: $1.path)) == .orderedAscending
        }
        for entry in sortedFiles {
            let name = depth == 0 ? entry.path : fileName(of: entry.path)
            rows.append(.file(FileTreeFile(path: entry.path, name: name, depth: depth)))
        }
    }

    private static func fileName(of path: String) -> String {
        guard let slash = path.lastIndex(of: "/") else { return path }
        return String(path[path.index(after: slash)...])
    }
}
