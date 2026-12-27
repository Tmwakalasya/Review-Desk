const LOCKFILE_NAMES = new Set([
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
]);
const GENERATED_FILE_PATTERN = /^.+(?:\.min\.js|\.min\.css|\.pb\.go|\.g\.dart|\.generated\..+)$/i;
/** Return true for lockfiles and generated artifacts collapsed by default. */
export function isGeneratedOrLockfile(path) {
    const base = path.split(/[\\/]/).at(-1) ?? "";
    if (!base)
        return false;
    return LOCKFILE_NAMES.has(base.toLowerCase()) || GENERATED_FILE_PATTERN.test(base);
}
export function camelize(value) {
    if (Array.isArray(value))
        return value.map(camelize);
    if (value && typeof value === "object") {
        return Object.fromEntries(Object.entries(value).map(([key, item]) => [
            key.replace(/_([a-z])/g, (_, letter) => letter.toUpperCase()),
            camelize(item),
        ]));
    }
    return value;
}
export function parsePatch(patch) {
    let oldLine = 0;
    let newLine = 0;
    let inHunk = false;
    const rows = [];
    const lines = patch.split(/\r?\n/);
    for (const [index, raw] of lines.entries()) {
        if (index === lines.length - 1 && raw === "" && patch.endsWith("\n"))
            continue;
        if (raw.startsWith("@@ ")) {
            const match = raw.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
            if (match) {
                oldLine = Number(match[1]);
                newLine = Number(match[2]);
            }
            inHunk = true;
            rows.push({ kind: "hunk", text: raw });
            continue;
        }
        if (!inHunk ||
            raw.startsWith("diff --git ") ||
            raw.startsWith("--- ") ||
            raw.startsWith("+++ ") ||
            raw === "\\ No newline at end of file")
            continue;
        const marker = raw[0] ?? " ";
        if (marker === "+")
            rows.push({ kind: "added", newLine: newLine++, text: raw.slice(1) });
        else if (marker === "-")
            rows.push({ kind: "removed", oldLine: oldLine++, text: raw.slice(1) });
        else if (marker === " ")
            rows.push({ kind: "context", oldLine: oldLine++, newLine: newLine++, text: raw.slice(1) });
    }
    return rows;
}
/** Count added and removed lines in a unified diff patch. */
export function countPatchLines(patch) {
    if (!patch)
        return { added: 0, removed: 0 };
    let added = 0;
    let removed = 0;
    for (const row of parsePatch(patch)) {
        if (row.kind === "added")
            added += 1;
        else if (row.kind === "removed")
            removed += 1;
    }
    return { added, removed };
}
/** Align a unified patch into old (left) and new (right) rows. */
export function toSideBySide(rows) {
    const result = [];
    for (let index = 0; index < rows.length;) {
        const row = rows[index];
        if (row.kind === "hunk") {
            result.push({ kind: "hunk", left: row, right: row });
            index += 1;
            continue;
        }
        if (row.kind === "context") {
            result.push({ kind: "pair", left: row, right: row });
            index += 1;
            continue;
        }
        const removed = [];
        const added = [];
        while (index < rows.length && rows[index].kind === "removed")
            removed.push(rows[index++]);
        while (index < rows.length && rows[index].kind === "added")
            added.push(rows[index++]);
        const count = Math.max(removed.length, added.length);
        for (let pair = 0; pair < count; pair++) {
            const aligned = { kind: "pair" };
            if (removed[pair])
                aligned.left = removed[pair];
            if (added[pair])
                aligned.right = added[pair];
            result.push(aligned);
        }
    }
    return result;
}
export function isCommentableDiffRow(row) {
    return row !== undefined && row.kind !== "hunk";
}
/** Resolve the line number and side targeted by a unified diff row. */
export function unifiedRowTarget(row) {
    return row.kind === "removed"
        ? { line: row.oldLine, side: "old" }
        : { line: row.newLine, side: "new" };
}
/** Resolve the line number and side targeted by a side-by-side cell. */
export function sideCellTarget(row, column) {
    return column === "left"
        ? { line: row.oldLine, side: "old" }
        : { line: row.newLine, side: "new" };
}
/** Tooltip text for a unified diff row. */
export function unifiedRowTooltip(row) {
    return row.kind === "removed"
        ? `Base line ${row.oldLine}`
        : `Current line ${row.newLine}`;
}
/** Tooltip text for a side-by-side diff cell. */
export function sideCellTooltip(row, column) {
    return column === "left"
        ? `Base line ${row.oldLine}`
        : `Current line ${row.newLine}`;
}
function commentAnchorLine(comment) {
    if (comment.line == null)
        return undefined;
    return comment.endLine ?? comment.line;
}
/** Match a comment to a unified diff row without cross-side leaks. */
export function matchesUnifiedComment(row, comment) {
    const anchor = commentAnchorLine(comment);
    if (!isCommentableDiffRow(row) || anchor === undefined)
        return false;
    if (row.kind === "removed") {
        return comment.side === "old" && anchor === row.oldLine;
    }
    return comment.side !== "old" && anchor === row.newLine;
}
/** Match a comment strictly to the appropriate side-by-side column. */
export function matchesSideComment(row, column, comment) {
    const anchor = commentAnchorLine(comment);
    if (!isCommentableDiffRow(row) || !row || anchor === undefined)
        return false;
    if (column === "left") {
        return comment.side === "old" && anchor === row.oldLine;
    }
    return comment.side !== "old" && anchor === row.newLine;
}
/** Format a comment anchor as path:line or path:start-end with side label. */
export function formatCommentRange(path, line, endLine, side) {
    if (!path)
        return "General";
    if (line == null)
        return path;
    const sideLabel = side === "old" ? "base" : "current";
    if (endLine != null && endLine !== line) {
        const start = Math.min(line, endLine);
        const end = Math.max(line, endLine);
        return `${path}:${start}-${end} (${sideLabel})`;
    }
    return `${path}:${line} (${sideLabel})`;
}
/** Extend an active draft anchor across lines on the same file and side. */
export function extendDraftRange(current, next) {
    if (current.path !== undefined &&
        current.path === next.path &&
        current.line !== undefined &&
        next.line !== undefined &&
        (current.side ?? "new") === (next.side ?? "new")) {
        const start = Math.min(current.line, next.line);
        const end = Math.max(current.line, next.line);
        return {
            path: current.path,
            line: start,
            endLine: end === start ? undefined : end,
            side: current.side ?? next.side,
        };
    }
    return {
        path: next.path,
        line: next.line,
        endLine: undefined,
        side: next.side,
    };
}
/** Split a line into word/whitespace/punctuation tokens for intraline diffing. */
function diffTokens(text) {
    return text.match(/[A-Za-z0-9_$]+|\s+|[^\sA-Za-z0-9_$]/g) ?? [];
}
function coalesceSegments(segments) {
    const out = [];
    for (const seg of segments) {
        if (!seg.text)
            continue;
        const prev = out.at(-1);
        if (prev && prev.changed === seg.changed) {
            prev.text += seg.text;
        }
        else {
            out.push({ text: seg.text, changed: seg.changed });
        }
    }
    return out;
}
/**
 * Compute word/token-level intraline diff segments for a paired removed/added
 * line. Returns plain unchanged segments when lines are completely dissimilar
 * (>78% changed) or too long for interactive LCS.
 */
export function computeIntralineDiff(oldText, newText) {
    if (oldText === newText) {
        return {
            oldSegments: oldText ? [{ text: oldText, changed: false }] : [],
            newSegments: newText ? [{ text: newText, changed: false }] : [],
        };
    }
    const a = diffTokens(oldText);
    const b = diffTokens(newText);
    const MAX_TOKENS = 280;
    if (a.length === 0 || b.length === 0 || a.length > MAX_TOKENS || b.length > MAX_TOKENS) {
        return {
            oldSegments: oldText ? [{ text: oldText, changed: false }] : [],
            newSegments: newText ? [{ text: newText, changed: false }] : [],
        };
    }
    // Trim common prefix and suffix to keep the DP matrix tiny.
    let prefix = 0;
    while (prefix < a.length && prefix < b.length && a[prefix] === b[prefix])
        prefix += 1;
    let suffix = 0;
    while (suffix < a.length - prefix &&
        suffix < b.length - prefix &&
        a[a.length - 1 - suffix] === b[b.length - 1 - suffix]) {
        suffix += 1;
    }
    const midA = a.slice(prefix, a.length - suffix);
    const midB = b.slice(prefix, b.length - suffix);
    const m = midA.length;
    const n = midB.length;
    const dp = new Uint16Array((m + 1) * (n + 1));
    const width = n + 1;
    for (let i = m - 1; i >= 0; i -= 1) {
        for (let j = n - 1; j >= 0; j -= 1) {
            if (midA[i] === midB[j]) {
                dp[i * width + j] = dp[(i + 1) * width + (j + 1)] + 1;
            }
            else {
                const down = dp[(i + 1) * width + j];
                const right = dp[i * width + (j + 1)];
                dp[i * width + j] = down >= right ? down : right;
            }
        }
    }
    const oldMid = [];
    const newMid = [];
    let i = 0;
    let j = 0;
    let matchedChars = 0;
    for (let k = 0; k < prefix; k += 1)
        matchedChars += a[k].length;
    for (let k = 0; k < suffix; k += 1)
        matchedChars += a[a.length - 1 - k].length;
    while (i < m && j < n) {
        if (midA[i] === midB[j]) {
            oldMid.push({ text: midA[i], changed: false });
            newMid.push({ text: midB[j], changed: false });
            matchedChars += midA[i].length;
            i += 1;
            j += 1;
        }
        else if (dp[(i + 1) * width + j] >= dp[i * width + (j + 1)]) {
            oldMid.push({ text: midA[i], changed: true });
            i += 1;
        }
        else {
            newMid.push({ text: midB[j], changed: true });
            j += 1;
        }
    }
    while (i < m)
        oldMid.push({ text: midA[i++], changed: true });
    while (j < n)
        newMid.push({ text: midB[j++], changed: true });
    const totalChars = Math.max(oldText.length, newText.length, 1);
    if (matchedChars / totalChars < 0.22) {
        return {
            oldSegments: oldText ? [{ text: oldText, changed: false }] : [],
            newSegments: newText ? [{ text: newText, changed: false }] : [],
        };
    }
    const prefixText = a.slice(0, prefix).join("");
    const suffixText = suffix > 0 ? a.slice(a.length - suffix).join("") : "";
    const oldSegments = coalesceSegments([
        ...(prefixText ? [{ text: prefixText, changed: false }] : []),
        ...oldMid,
        ...(suffixText ? [{ text: suffixText, changed: false }] : []),
    ]);
    const newSegments = coalesceSegments([
        ...(prefixText ? [{ text: prefixText, changed: false }] : []),
        ...newMid,
        ...(suffixText ? [{ text: suffixText, changed: false }] : []),
    ]);
    return { oldSegments, newSegments };
}
/** Attach intraline diff segments to paired removed/added runs in a unified diff. */
export function annotateUnifiedIntraline(rows) {
    const result = rows.map(row => ({ row }));
    for (let i = 0; i < rows.length;) {
        if (rows[i].kind !== "removed") {
            i += 1;
            continue;
        }
        const remStart = i;
        while (i < rows.length && rows[i].kind === "removed")
            i += 1;
        const addStart = i;
        while (i < rows.length && rows[i].kind === "added")
            i += 1;
        const remCount = addStart - remStart;
        const addCount = i - addStart;
        if (addCount > 0) {
            const pairs = Math.min(remCount, addCount);
            for (let p = 0; p < pairs; p += 1) {
                const diff = computeIntralineDiff(rows[remStart + p].text, rows[addStart + p].text);
                result[remStart + p].segments = diff.oldSegments;
                result[addStart + p].segments = diff.newSegments;
            }
        }
    }
    return result;
}
/** Map a file path to a normalized language family for syntax highlighting. */
export function detectLanguage(path) {
    const base = (path.split(/[\\/]/).at(-1) ?? "").toLowerCase();
    if (base === "dockerfile")
        return "shell";
    if (base === "makefile")
        return "shell";
    const ext = base.includes(".") ? (base.split(".").at(-1) ?? "") : "";
    switch (ext) {
        case "ts":
        case "tsx":
        case "mts":
        case "cts":
        case "js":
        case "jsx":
        case "mjs":
        case "cjs":
            return "js";
        case "rs":
            return "rust";
        case "py":
        case "pyi":
            return "python";
        case "go":
            return "go";
        case "swift":
            return "swift";
        case "json":
        case "jsonc":
            return "json";
        case "yml":
        case "yaml":
            return "yaml";
        case "toml":
            return "toml";
        case "html":
        case "htm":
        case "xml":
        case "svg":
            return "html";
        case "css":
        case "scss":
        case "less":
            return "css";
        case "sh":
        case "bash":
        case "zsh":
            return "shell";
        case "sql":
            return "sql";
        case "md":
        case "markdown":
            return "markdown";
        default:
            return "generic";
    }
}
const LANGUAGE_KEYWORDS = {
    js: new Set([
        "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger",
        "default", "delete", "do", "else", "enum", "export", "extends", "false", "finally",
        "for", "from", "function", "get", "if", "implements", "import", "in", "instanceof",
        "interface", "let", "new", "null", "of", "private", "protected", "public", "readonly",
        "return", "set", "static", "super", "switch", "this", "throw", "true", "try", "type",
        "typeof", "undefined", "var", "void", "while", "with", "yield", "as", "is", "keyof",
    ]),
    rust: new Set([
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
        "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
        "trait", "true", "type", "unsafe", "use", "where", "while",
    ]),
    python: new Set([
        "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
        "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import",
        "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return",
        "True", "try", "while", "with", "yield", "match", "case",
    ]),
    go: new Set([
        "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough",
        "false", "for", "func", "go", "goto", "if", "import", "interface", "iota", "map", "nil",
        "package", "range", "return", "select", "struct", "switch", "true", "type", "var",
    ]),
    swift: new Set([
        "actor", "as", "async", "await", "break", "case", "catch", "class", "continue", "default",
        "defer", "do", "else", "enum", "extension", "false", "for", "func", "guard", "if", "import",
        "in", "init", "inout", "internal", "is", "let", "nil", "open", "override", "private",
        "protocol", "public", "repeat", "return", "self", "Self", "static", "struct", "super",
        "switch", "throw", "throws", "true", "try", "typealias", "var", "where", "while",
    ]),
    shell: new Set([
        "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if",
        "in", "local", "readonly", "return", "set", "then", "unset", "until", "while", "true", "false",
    ]),
    sql: new Set([
        "SELECT", "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE",
        "CREATE", "TABLE", "INDEX", "ALTER", "DROP", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER",
        "ON", "AS", "AND", "OR", "NOT", "NULL", "IS", "IN", "ORDER", "BY", "GROUP", "HAVING",
        "LIMIT", "OFFSET", "PRIMARY", "KEY", "FOREIGN", "REFERENCES", "UNIQUE", "DEFAULT", "BEGIN",
        "COMMIT", "ROLLBACK", "DISTINCT", "UNION", "ALL", "CASE", "WHEN", "THEN", "ELSE", "END",
    ]),
    json: new Set(["true", "false", "null"]),
    yaml: new Set(["true", "false", "null", "yes", "no"]),
    toml: new Set(["true", "false"]),
    css: new Set(["important", "from", "to", "and", "not", "only", "or"]),
    html: new Set(["DOCTYPE", "html", "head", "body", "div", "span", "section", "header", "main", "aside", "button", "input", "script", "link", "meta"]),
    generic: new Set([
        "if", "else", "for", "while", "return", "const", "let", "var", "function", "class",
        "struct", "enum", "fn", "pub", "impl", "use", "import", "from", "async", "await",
        "true", "false", "null", "nil", "None", "Some", "match", "def", "in", "as", "export",
    ]),
};
const BUILTIN_TYPES = new Set([
    "string", "number", "boolean", "bigint", "symbol", "never", "unknown", "any", "object",
    "Promise", "Record", "Array", "Map", "Set", "Error", "Date", "RegExp",
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize",
    "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64",
    "String", "Vec", "Option", "Result", "Box", "Arc", "Rc", "Path", "PathBuf", "HashMap", "HashSet",
    "int", "float", "bytes", "list", "dict", "tuple", "set", "Optional", "Union", "Any",
    "error", "byte", "rune", "int64", "uint64", "float64", "Int", "Double", "Bool", "UUID",
]);
/**
 * Tokenize a single line of source code into safe syntax spans.
 * Concatenating all returned `token.text` values always reproduces `line` verbatim.
 */
export function tokenizeSyntax(line, path) {
    if (!line)
        return [];
    const lang = detectLanguage(path);
    const keywords = LANGUAGE_KEYWORDS[lang] ?? LANGUAGE_KEYWORDS.generic;
    if (lang === "markdown") {
        if (/^\s*#{1,6}\s/.test(line))
            return [{ kind: "keyword", text: line }];
        if (/^\s*```/.test(line))
            return [{ kind: "comment", text: line }];
    }
    const hashComments = lang === "python" || lang === "shell" || lang === "yaml" || lang === "toml";
    const sqlComments = lang === "sql";
    const pattern = hashComments
        ? /(#.*$|@[A-Za-z_][\w.]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\b0[xXbBoO][\da-fA-F_]+\b|\b\d[\d_]*(?:\.[\d_]+)?\b|\b[A-Za-z_][\w]*\b)/g
        : sqlComments
            ? /(--.*$|\/\*[\s\S]*?\*\/|'(?:''|[^'])*'|"(?:\\.|[^"\\])*"|\b\d+(?:\.\d+)?\b|\b[A-Za-z_][\w]*\b)/g
            : /(\/\/.*$|\/\*[\s\S]*?\*\/|<!--[\s\S]*?-->|#!?\[[^\]]*\]|@[A-Za-z_][\w.-]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\b0[xXbBoO][\da-fA-F_]+\b|\b\d[\d_]*(?:\.[\d_]+)?\b|\b[A-Za-z_$][\w$]*\b)/g;
    const tokens = [];
    let cursor = 0;
    for (const match of line.matchAll(pattern)) {
        const start = match.index ?? 0;
        if (start > cursor) {
            tokens.push({ kind: "plain", text: line.slice(cursor, start) });
        }
        const item = match[0];
        const afterIndex = start + item.length;
        const nextChar = line[afterIndex] ?? "";
        let kind = "plain";
        if (item.startsWith("//") ||
            item.startsWith("/*") ||
            item.startsWith("<!--") ||
            (hashComments && item.startsWith("#")) ||
            (sqlComments && item.startsWith("--"))) {
            kind = "comment";
        }
        else if (item.startsWith("#[") || item.startsWith("#![") || item.startsWith("@")) {
            kind = "decorator";
        }
        else if (item.startsWith("\"") || item.startsWith("'") || item.startsWith("`")) {
            if (lang === "json" && /^\s*:/.test(line.slice(afterIndex))) {
                kind = "property";
            }
            else {
                kind = "string";
            }
        }
        else if (/^\d/.test(item)) {
            kind = "number";
        }
        else if (lang === "yaml" && /^\s*:(\s|$)/.test(line.slice(afterIndex)) && cursor === 0) {
            kind = "property";
        }
        else if (lang === "toml" && /^\s*=/.test(line.slice(afterIndex))) {
            kind = "property";
        }
        else if (lang === "sql" && keywords.has(item.toUpperCase())) {
            kind = "keyword";
        }
        else if (keywords.has(item)) {
            kind = "keyword";
        }
        else if (BUILTIN_TYPES.has(item)) {
            kind = "type";
        }
        else if (nextChar === "(") {
            kind = "function";
        }
        else if (/^[A-Z][A-Za-z0-9_]*$/.test(item) && item.length > 1 && /[a-z]/.test(item)) {
            kind = "type";
        }
        tokens.push({ kind, text: item });
        cursor = afterIndex;
    }
    if (cursor < line.length) {
        tokens.push({ kind: "plain", text: line.slice(cursor) });
    }
    return tokens;
}
/**
 * Intersect syntax tokens with intraline diff segments so changed tokens keep
 * their syntax colors inside subtle intraline highlight chips.
 */
export function mergeSyntaxAndIntraline(syntaxTokens, segments) {
    if (!segments || segments.length === 0) {
        return syntaxTokens.map(tok => ({ text: tok.text, kind: tok.kind, changed: false }));
    }
    const out = [];
    let sIdx = 0;
    let sOff = 0;
    let dIdx = 0;
    let dOff = 0;
    while (sIdx < syntaxTokens.length && dIdx < segments.length) {
        const sTok = syntaxTokens[sIdx];
        const dSeg = segments[dIdx];
        const sRem = sTok.text.length - sOff;
        const dRem = dSeg.text.length - dOff;
        const take = Math.min(sRem, dRem);
        if (take > 0) {
            out.push({
                text: sTok.text.slice(sOff, sOff + take),
                kind: sTok.kind,
                changed: dSeg.changed,
            });
        }
        sOff += take;
        dOff += take;
        if (sOff >= sTok.text.length) {
            sIdx += 1;
            sOff = 0;
        }
        if (dOff >= dSeg.text.length) {
            dIdx += 1;
            dOff = 0;
        }
    }
    while (sIdx < syntaxTokens.length) {
        const sTok = syntaxTokens[sIdx++];
        out.push({ text: sTok.text.slice(sOff), kind: sTok.kind, changed: false });
        sOff = 0;
    }
    return out;
}
/**
 * Build a collapsible, sorted directory tree from flat file entries.
 * Single-child directory chains (e.g. `src/components/diff`) are compacted into
 * one node for clean navigation.
 */
export function buildFileTree(entries) {
    const root = { name: "", fullPath: "", dirs: new Map(), files: [] };
    for (const entry of entries) {
        const parts = entry.path.split("/").filter(Boolean);
        if (parts.length === 0)
            continue;
        let current = root;
        for (let i = 0; i < parts.length - 1; i += 1) {
            const part = parts[i];
            const nextPath = current.fullPath ? `${current.fullPath}/${part}` : part;
            let child = current.dirs.get(part);
            if (!child) {
                child = { name: part, fullPath: nextPath, dirs: new Map(), files: [] };
                current.dirs.set(part, child);
            }
            current = child;
        }
        current.files.push({
            kind: "file",
            name: parts[parts.length - 1],
            fullPath: entry.path,
            entry,
        });
    }
    function finalize(dir) {
        const dirs = Array.from(dir.dirs.values())
            .sort((a, b) => a.name.localeCompare(b.name))
            .map(sub => {
            let compact = sub;
            let label = sub.name;
            while (compact.dirs.size === 1 && compact.files.length === 0) {
                const only = compact.dirs.values().next().value;
                label = `${label}/${only.name}`;
                compact = only;
            }
            return {
                kind: "dir",
                name: label,
                fullPath: compact.fullPath,
                children: finalize(compact),
            };
        });
        const files = [...dir.files].sort((a, b) => a.name.localeCompare(b.name));
        return [...dirs, ...files];
    }
    return finalize(root);
}
/**
 * Build unified diff rows with intraline segments and expandable context gaps
 * computed from the captured `after` (or `before`) file content.
 */
export function buildExpandedDiff(patch, before, after, expandedGaps) {
    const rawRows = parsePatch(patch);
    const annotated = annotateUnifiedIntraline(rawRows);
    const afterLines = after != null ? after.replace(/\r\n/g, "\n").split("\n") : null;
    if (afterLines && after?.endsWith("\n"))
        afterLines.pop();
    const beforeLines = before != null ? before.replace(/\r\n/g, "\n").split("\n") : null;
    if (beforeLines && before?.endsWith("\n"))
        beforeLines.pop();
    if (!afterLines && !beforeLines) {
        return annotated.map(item => ({ kind: "row", row: item.row, segments: item.segments }));
    }
    const getContextLine = (oldNo, newNo) => {
        if (afterLines && newNo >= 1 && newNo <= afterLines.length)
            return afterLines[newNo - 1];
        if (beforeLines && oldNo >= 1 && oldNo <= beforeLines.length)
            return beforeLines[oldNo - 1];
        return undefined;
    };
    const out = [];
    let prevOldEnd = 0;
    let prevNewEnd = 0;
    let hunkIndex = 0;
    for (let i = 0; i < annotated.length; i += 1) {
        const item = annotated[i];
        if (item.row.kind === "hunk") {
            const match = item.row.text.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
            if (match) {
                const nextOld = Number(match[1]);
                const nextNew = Number(match[2]);
                if (hunkIndex === 0) {
                    const topCount = Math.min(nextOld - 1, nextNew - 1);
                    if (topCount > 0 && afterLines) {
                        const gapId = `top:${nextOld}:${nextNew}`;
                        const revealed = Math.min(expandedGaps?.get(gapId) ?? 0, topCount);
                        const remaining = topCount - revealed;
                        if (remaining > 0) {
                            out.push({
                                kind: "gap",
                                gap: {
                                    id: gapId,
                                    startOld: 1,
                                    startNew: 1,
                                    count: remaining,
                                    position: "top",
                                },
                            });
                        }
                        for (let k = remaining; k < topCount; k += 1) {
                            const oldLine = 1 + k;
                            const newLine = 1 + k;
                            const text = getContextLine(oldLine, newLine);
                            if (text !== undefined) {
                                out.push({ kind: "row", row: { kind: "context", oldLine, newLine, text } });
                            }
                        }
                    }
                }
                else if (prevNewEnd > 0 && nextNew > prevNewEnd + 1) {
                    const gapCount = nextNew - prevNewEnd - 1;
                    const startOld = prevOldEnd + 1;
                    const startNew = prevNewEnd + 1;
                    const gapId = `mid:${startOld}:${startNew}`;
                    const revealed = Math.min(expandedGaps?.get(gapId) ?? 0, gapCount);
                    for (let k = 0; k < revealed; k += 1) {
                        const oldLine = startOld + k;
                        const newLine = startNew + k;
                        const text = getContextLine(oldLine, newLine);
                        if (text !== undefined) {
                            out.push({ kind: "row", row: { kind: "context", oldLine, newLine, text } });
                        }
                    }
                    const remaining = gapCount - revealed;
                    if (remaining > 0) {
                        out.push({
                            kind: "gap",
                            gap: {
                                id: gapId,
                                startOld: startOld + revealed,
                                startNew: startNew + revealed,
                                count: remaining,
                                position: "middle",
                            },
                        });
                    }
                }
            }
            hunkIndex += 1;
            out.push({ kind: "row", row: item.row });
            continue;
        }
        if (item.row.oldLine != null)
            prevOldEnd = Math.max(prevOldEnd, item.row.oldLine);
        if (item.row.newLine != null)
            prevNewEnd = Math.max(prevNewEnd, item.row.newLine);
        out.push({ kind: "row", row: item.row, segments: item.segments });
    }
    if (afterLines && prevNewEnd > 0 && prevNewEnd < afterLines.length) {
        const startOld = prevOldEnd + 1;
        const startNew = prevNewEnd + 1;
        const totalRemaining = afterLines.length - prevNewEnd;
        const gapId = `bottom:${startOld}:${startNew}`;
        const revealed = Math.min(expandedGaps?.get(gapId) ?? 0, totalRemaining);
        for (let k = 0; k < revealed; k += 1) {
            const oldLine = startOld + k;
            const newLine = startNew + k;
            const text = getContextLine(oldLine, newLine);
            if (text !== undefined) {
                out.push({ kind: "row", row: { kind: "context", oldLine, newLine, text } });
            }
        }
        const remaining = totalRemaining - revealed;
        if (remaining > 0) {
            out.push({
                kind: "gap",
                gap: {
                    id: gapId,
                    startOld: startOld + revealed,
                    startNew: startNew + revealed,
                    count: remaining,
                    position: "bottom",
                },
            });
        }
    }
    return out;
}
/** Parse ```suggestion blocks inside a comment body for rich mini-diff rendering. */
export function parseCommentBody(body) {
    const parts = [];
    const regex = /```suggestion[ \t]*\r?\n([\s\S]*?)```/g;
    let lastIndex = 0;
    for (const match of body.matchAll(regex)) {
        const index = match.index ?? 0;
        if (index > lastIndex) {
            const prose = body.slice(lastIndex, index).trimEnd();
            if (prose)
                parts.push({ kind: "text", text: prose });
        }
        const code = match[1].replace(/\r?\n$/, "");
        parts.push({ kind: "suggestion", code });
        lastIndex = index + match[0].length;
    }
    if (lastIndex < body.length) {
        const tail = body.slice(lastIndex).trim();
        if (tail)
            parts.push({ kind: "text", text: tail });
    }
    return parts.length ? parts : [{ kind: "text", text: body }];
}
/** Extract source lines from `file` for prefilling a ```suggestion block. */
export function extractSourceLines(file, line, endLine, side) {
    if (!file || line == null)
        return "";
    const source = side === "old" ? file.before : file.after;
    if (source == null)
        return "";
    const lines = source.replace(/\r\n/g, "\n").split("\n");
    if (source.endsWith("\n"))
        lines.pop();
    const start = Math.max(1, Math.min(line, endLine ?? line));
    const end = Math.min(lines.length, Math.max(line, endLine ?? line));
    if (start > lines.length)
        return "";
    return lines.slice(start - 1, end).join("\n");
}
/**
 * Parse a positive initial review ID from URL hash (`#review=12`) or query
 * (`?review=12`). Returns `undefined` when absent or invalid.
 */
export function parseReviewIdFromLocation(location) {
    if (!location)
        return undefined;
    const parsePositive = (raw) => {
        if (!raw || !/^\d+$/.test(raw))
            return undefined;
        const id = Number(raw);
        return Number.isSafeInteger(id) && id > 0 ? id : undefined;
    };
    const hash = (location.hash ?? "").replace(/^#/, "");
    if (hash) {
        const hashParams = new URLSearchParams(hash);
        const fromHash = parsePositive(hashParams.get("review"));
        if (fromHash !== undefined)
            return fromHash;
    }
    const search = (location.search ?? "").replace(/^\?/, "");
    if (search) {
        const searchParams = new URLSearchParams(search);
        const fromSearch = parsePositive(searchParams.get("review"));
        if (fromSearch !== undefined)
            return fromSearch;
    }
    return undefined;
}
/**
 * Format review feedback as crisp, agent-ready Markdown so a reviewer can
 * 1-click copy and paste into Claude Code, Cursor, Codex, ChatGPT, or Windsurf.
 */
export function formatFeedbackPrompt(input) {
    const fileOrder = new Map();
    input.files.forEach((f, idx) => fileOrder.set(f.path, idx + 1));
    const ordered = [...input.comments].sort((a, b) => {
        const posA = a.path ? (fileOrder.get(a.path) ?? input.files.length + 1) : 0;
        const posB = b.path ? (fileOrder.get(b.path) ?? input.files.length + 1) : 0;
        if (posA !== posB)
            return posA - posB;
        const lineA = a.line ?? 0;
        const lineB = b.line ?? 0;
        if (lineA !== lineB)
            return lineA - lineB;
        const endA = a.endLine ?? 0;
        const endB = b.endLine ?? 0;
        if (endA !== endB)
            return endA - endB;
        return (a.id ?? 0) - (b.id ?? 0);
    });
    const out = [];
    out.push(`# Review Feedback · #${input.reviewId} ${input.reviewTitle}`);
    const meta = [
        `Repository: ${input.repoRoot}`,
        ...(input.branch ? [`Branch: ${input.branch}`] : []),
        `Round: ${input.roundNumber}`,
        ...(input.base ? [`Base: ${input.base.slice(0, 7)}`] : []),
    ];
    out.push(meta.join(" · "));
    if (input.request) {
        out.push(`Original request: ${input.request.replace(/\s+/g, " ").trim()}`);
    }
    out.push("");
    if (ordered.length === 0) {
        out.push("No inline or general comments yet.");
        return out.join("\n") + "\n";
    }
    out.push(`Please address ${ordered.length === 1 ? "the item" : `all ${ordered.length} items`} below:`);
    for (let i = 0; i < ordered.length; i += 1) {
        const comment = ordered[i];
        let heading = "General";
        if (comment.path) {
            if (comment.line == null) {
                heading = `${comment.path} (whole file)`;
            }
            else {
                const start = Math.min(comment.line, comment.endLine ?? comment.line);
                const end = Math.max(comment.line, comment.endLine ?? comment.line);
                const sideSuffix = comment.side === "old" ? " (base)" : "";
                heading = end > start
                    ? `${comment.path}:${start}-${end}${sideSuffix}`
                    : `${comment.path}:${start}${sideSuffix}`;
            }
        }
        out.push("");
        out.push(`## ${i + 1}. ${heading}`);
        if (comment.path && comment.line != null) {
            const file = input.files.find(f => f.path === comment.path);
            const source = comment.side === "old" ? file?.before : file?.after;
            if (source != null) {
                const lines = source.length === 0 ? [] : source.replace(/\r\n/g, "\n").split("\n");
                if (lines.length > 0 && source.endsWith("\n"))
                    lines.pop();
                const startLine = Math.min(comment.line, comment.endLine ?? comment.line);
                const endLine = Math.max(comment.line, comment.endLine ?? comment.line);
                const ctxStart = Math.max(1, startLine - 2);
                const ctxEnd = Math.min(lines.length, endLine + 2);
                if (ctxStart <= ctxEnd && lines.length > 0) {
                    const width = String(ctxEnd).length;
                    const excerptLines = [];
                    for (let ln = ctxStart; ln <= ctxEnd; ln += 1) {
                        const marker = ln >= startLine && ln <= endLine ? ">" : " ";
                        excerptLines.push(`${marker} ${String(ln).padStart(width, " ")} | ${lines[ln - 1]}`);
                    }
                    const body = excerptLines.join("\n");
                    let longest = 0;
                    for (const run of body.match(/~+/g) ?? []) {
                        if (run.length > longest)
                            longest = run.length;
                    }
                    const fence = "~".repeat(Math.max(longest, 2) + 1);
                    out.push("");
                    out.push(fence);
                    out.push(...excerptLines);
                    out.push(fence);
                }
            }
        }
        out.push("");
        out.push(comment.body.trim());
    }
    if (ordered.some(comment => parseCommentBody(comment.body).some(part => part.kind === "suggestion"))) {
        out.push("");
        out.push("Note: fenced `suggestion` blocks contain concrete replacement code for the referenced lines.");
    }
    out.push("");
    out.push("---");
    out.push("Please address each item above carefully and keep unrelated code unchanged.");
    return out.join("\n") + "\n";
}
