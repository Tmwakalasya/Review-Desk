export type DiffSide = "new" | "old";
export type SideColumn = "left" | "right";

export interface DiffRow {
  kind: "hunk" | "context" | "added" | "removed";
  oldLine?: number;
  newLine?: number;
  text: string;
}

export interface SideBySideRow {
  kind: "hunk" | "pair";
  left?: DiffRow;
  right?: DiffRow;
}

export interface DiffCommentAnchor {
  line?: number;
  side?: DiffSide;
}

export interface DiffRowTarget {
  line?: number;
  side: DiffSide;
}

export function camelize(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(camelize);
  if (value && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [
        key.replace(/_([a-z])/g, (_, letter: string) => letter.toUpperCase()),
        camelize(item),
      ]),
    );
  }
  return value;
}

export function parsePatch(patch: string): DiffRow[] {
  let oldLine = 0;
  let newLine = 0;
  let inHunk = false;
  const rows: DiffRow[] = [];
  const lines = patch.split(/\r?\n/);
  for (const [index, raw] of lines.entries()) {
    if (index === lines.length - 1 && raw === "" && patch.endsWith("\n")) continue;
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
    if (
      !inHunk ||
      raw.startsWith("diff --git ") ||
      raw.startsWith("--- ") ||
      raw.startsWith("+++ ") ||
      raw === "\\ No newline at end of file"
    ) continue;
    const marker = raw[0] ?? " ";
    if (marker === "+") rows.push({ kind: "added", newLine: newLine++, text: raw.slice(1) });
    else if (marker === "-") rows.push({ kind: "removed", oldLine: oldLine++, text: raw.slice(1) });
    else if (marker === " ") rows.push({ kind: "context", oldLine: oldLine++, newLine: newLine++, text: raw.slice(1) });
  }
  return rows;
}

/** Align a unified patch into old (left) and new (right) rows. */
export function toSideBySide(rows: DiffRow[]): SideBySideRow[] {
  const result: SideBySideRow[] = [];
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
    const removed: DiffRow[] = [];
    const added: DiffRow[] = [];
    while (index < rows.length && rows[index].kind === "removed") removed.push(rows[index++]);
    while (index < rows.length && rows[index].kind === "added") added.push(rows[index++]);
    const count = Math.max(removed.length, added.length);
    for (let pair = 0; pair < count; pair++) {
      const aligned: SideBySideRow = { kind: "pair" };
      if (removed[pair]) aligned.left = removed[pair];
      if (added[pair]) aligned.right = added[pair];
      result.push(aligned);
    }
  }
  return result;
}

export function isCommentableDiffRow(row: DiffRow | undefined): boolean {
  return row !== undefined && row.kind !== "hunk";
}

/** Resolve the line number and side targeted by a unified diff row. */
export function unifiedRowTarget(row: DiffRow): DiffRowTarget {
  return row.kind === "removed"
    ? { line: row.oldLine, side: "old" }
    : { line: row.newLine, side: "new" };
}

/** Resolve the line number and side targeted by a side-by-side cell. */
export function sideCellTarget(row: DiffRow, column: SideColumn): DiffRowTarget {
  return column === "left"
    ? { line: row.oldLine, side: "old" }
    : { line: row.newLine, side: "new" };
}

/** Tooltip text for a unified diff row. */
export function unifiedRowTooltip(row: DiffRow): string {
  return row.kind === "removed"
    ? `Base line ${row.oldLine}`
    : `Current line ${row.newLine}`;
}

/** Tooltip text for a side-by-side diff cell. */
export function sideCellTooltip(row: DiffRow, column: SideColumn): string {
  return column === "left"
    ? `Base line ${row.oldLine}`
    : `Current line ${row.newLine}`;
}

/** Match a comment to a unified diff row without cross-side leaks. */
export function matchesUnifiedComment(row: DiffRow, comment: DiffCommentAnchor): boolean {
  if (!isCommentableDiffRow(row) || comment.line === undefined) return false;
  if (row.kind === "removed") {
    return comment.side === "old" && comment.line === row.oldLine;
  }
  return comment.side !== "old" && comment.line === row.newLine;
}

/** Match a comment strictly to the appropriate side-by-side column. */
export function matchesSideComment(
  row: DiffRow | undefined,
  column: SideColumn,
  comment: DiffCommentAnchor,
): boolean {
  if (!isCommentableDiffRow(row) || !row || comment.line === undefined) return false;
  if (column === "left") {
    return comment.side === "old" && comment.line === row.oldLine;
  }
  return comment.side !== "old" && comment.line === row.newLine;
}
