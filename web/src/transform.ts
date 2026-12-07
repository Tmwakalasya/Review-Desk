export interface DiffRow {
  kind: "hunk" | "context" | "added" | "removed";
  oldLine?: number;
  newLine?: number;
  text: string;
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
