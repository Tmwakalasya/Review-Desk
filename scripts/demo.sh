#!/bin/sh
# Create a sample repository and database with four reviews in different states,
# using the real review-desk CLI. Prints the database path.
#
#   scripts/demo.sh [new-directory]
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${REVIEW_DESK_BIN:-"$root/target/release/review-desk"}
demo=${1:-$(mktemp -d "${TMPDIR:-/tmp}/review-desk-demo.XXXXXX")}
if [ -e "$demo/sideband" ]; then
    echo "demo.sh: $demo/sideband already exists; choose a new directory" >&2
    exit 1
fi
repo="$demo/sideband"
db="$demo/reviews.db"
mkdir -p "$repo"

g() { git -C "$repo" -c user.name=Demo -c user.email=demo@example.invalid \
    -c commit.gpgsign=false -c core.hooksPath=/dev/null "$@"; }
rd() { REVIEW_DESK_DB="$db" "$bin" "$@" >/dev/null; }
put() { mkdir -p "$(dirname "$repo/$1")"; cat > "$repo/$1"; }
fresh() { g checkout -q -- . && g clean -fdq; }

g init -q -b main
put package.json <<'EOF'
{
  "name": "sideband",
  "private": true,
  "scripts": { "test": "vitest run" },
  "devDependencies": { "typescript": "^5.9.0", "vitest": "^3.2.0" }
}
EOF
put README.md <<'EOF'
# sideband

A small chat client for friends.
EOF
put src/composer.ts <<'EOF'
/** The message box at the bottom of a room. */
export class Composer {
  private text = "";

  get value(): string {
    return this.text;
  }

  type(text: string): void {
    this.text = text;
  }

  clear(): void {
    this.text = "";
  }

  send(): string {
    const message = this.text.trim();
    this.clear();
    return message;
  }
}
EOF
put src/rooms.ts <<'EOF'
import { Composer } from "./composer";

export interface Room {
  id: string;
  name: string;
  unread: number;
}

export class RoomList {
  private current: Room;

  constructor(
    private rooms: Room[],
    private composer: Composer,
  ) {
    this.current = rooms[0];
  }

  get active(): Room {
    return this.current;
  }

  switchTo(id: string): void {
    const next = this.rooms.find((room) => room.id === id);
    if (!next || next.id === this.current.id) return;
    this.composer.clear();
    this.current = next;
    next.unread = 0;
  }

  send(): string {
    return this.composer.send();
  }
}
EOF
put src/badge.ts <<'EOF'
/** Text for a room's unread badge in the sidebar. */
export function unreadLabel(count: number): string {
  return String(count);
}
EOF
put src/presence.ts <<'EOF'
/** Who is in a room right now. */
export class Presence {
  private online = new Set<string>();

  join(name: string): void {
    this.online.add(name);
  }

  leave(name: string): void {
    this.online.delete(name);
  }

  get names(): string[] {
    return [...this.online].sort();
  }
}
EOF
put tests/rooms.test.ts <<'EOF'
import { describe, expect, it } from "vitest";
import { Composer } from "../src/composer";
import { RoomList } from "../src/rooms";

const rooms = () => [
  { id: "general", name: "general", unread: 0 },
  { id: "design", name: "design", unread: 3 },
];

describe("RoomList", () => {
  it("clears unread when you open a room", () => {
    const list = new RoomList(rooms(), new Composer());
    list.switchTo("design");
    expect(list.active.unread).toBe(0);
  });
});
EOF
g add -A && g commit -qm "sideband: rooms, composer, presence"

# 1 · Approved a day ago.
python3 - "$repo/src/rooms.ts" <<'EOF'
import sys
p = sys.argv[1]; s = open(p).read()
s = s.replace('''  switchTo(id: string)''', '''  /** Rooms with unread messages first, then by name. */
  get sorted(): Room[] {
    return [...this.rooms].sort((a, b) => b.unread - a.unread || a.name.localeCompare(b.name));
  }

  switchTo(id: string)''')
open(p, "w").write(s)
EOF
rd submit --repo "$repo" --agent codex --title "Sort rooms with unread messages first" \
    --request "Rooms with new messages should float to the top of the sidebar." \
    --look-for "Unread rooms come first" --look-for "Ties are sorted by name" \
    --summary "Added RoomList.sorted: unread count descending, then name."
rd approve 1 "Looks good."
fresh

# 2 · Changes requested, waiting on the agent.
put src/typing.ts <<'EOF'
import { Presence } from "./presence";

const QUIET_AFTER_MS = 50;

/** Tracks who is typing and stops showing them after a pause. */
export class TypingIndicator {
  private timers = new Map<string, ReturnType<typeof setTimeout>>();

  constructor(
    private presence: Presence,
    private onChange: (names: string[]) => void,
  ) {}

  typing(name: string): void {
    clearTimeout(this.timers.get(name));
    this.timers.set(name, setTimeout(() => this.stop(name), QUIET_AFTER_MS));
    this.onChange(this.active);
  }

  stop(name: string): void {
    this.timers.delete(name);
    this.onChange(this.active);
  }

  get active(): string[] {
    return this.presence.names.filter((name) => this.timers.has(name));
  }
}
EOF
rd submit --repo "$repo" --agent claude-code --title "Show who is typing" \
    --request "Show 'Maya is typing…' under the message list while someone types." \
    --look-for "The name appears while they type" --look-for "It goes away shortly after they stop" \
    --summary "Added TypingIndicator, which shows a name while that person types and hides it after a pause."
rd comment 2 --file src/typing.ts --line 3 "50 ms will make the indicator flicker between keystrokes. Around 3 seconds matches what people expect."
rd request-changes 2 "Please add a test for the timeout using fake timers."
fresh

# 3 · Waiting for review.
put src/badge.ts <<'EOF'
/** Text for a room's unread badge in the sidebar. */
export function unreadLabel(count: number): string {
  if (count <= 0) return "";
  return count > 99 ? "99+" : String(count);
}
EOF
put tests/badge.test.ts <<'EOF'
import { describe, expect, it } from "vitest";
import { unreadLabel } from "../src/badge";

describe("unreadLabel", () => {
  it("hides the badge with nothing unread", () => {
    expect(unreadLabel(0)).toBe("");
  });

  it("shows small counts as they are", () => {
    expect(unreadLabel(7)).toBe("7");
  });

  it("caps large counts", () => {
    expect(unreadLabel(250)).toBe("99+");
  });
});
EOF
rd submit --repo "$repo" --agent codex --title "Cap the unread badge at 99+" \
    --request "Unread counts over 99 push the room name out of the sidebar." \
    --look-for "Counts above 99 show 99+" --look-for "A room with nothing unread shows no badge" \
    --summary "unreadLabel returns 99+ above 99 and an empty string at zero. Added three tests."
fresh

# 4 · Round 2 after requested changes.
put src/drafts.ts <<'EOF'
/** Unsent text, kept per room. */
export class DraftStore {
  private drafts = new Map<string, string>();

  save(roomId: string, text: string): void {
    if (text.trim() === "") {
      this.drafts.delete(roomId);
    } else {
      this.drafts.set(roomId, text);
    }
  }

  take(roomId: string): string | undefined {
    const text = this.drafts.get(roomId);
    this.drafts.delete(roomId);
    return text;
  }
}
EOF
put src/rooms.ts <<'EOF'
import { Composer } from "./composer";
import { DraftStore } from "./drafts";

export interface Room {
  id: string;
  name: string;
  unread: number;
}

export class RoomList {
  private current: Room;

  constructor(
    private rooms: Room[],
    private composer: Composer,
    private drafts = new DraftStore(),
  ) {
    this.current = rooms[0];
  }

  get active(): Room {
    return this.current;
  }

  switchTo(id: string): void {
    const next = this.rooms.find((room) => room.id === id);
    if (!next || next.id === this.current.id) return;
    this.drafts.save(this.current.id, this.composer.value);
    this.current = next;
    this.composer.type(this.drafts.take(next.id) as string);
    next.unread = 0;
  }

  send(): string {
    return this.composer.send();
  }
}
EOF
put tests/drafts.test.ts <<'EOF'
import { describe, expect, it } from "vitest";
import { Composer } from "../src/composer";
import { RoomList } from "../src/rooms";

const rooms = () => [
  { id: "general", name: "general", unread: 0 },
  { id: "design", name: "design", unread: 0 },
];

describe("drafts", () => {
  it("restores a draft when you come back to a room", () => {
    const composer = new Composer();
    const list = new RoomList(rooms(), composer);
    composer.type("I can take the Rust backend tonight.");
    list.switchTo("design");
    list.switchTo("general");
    expect(composer.value).toBe("I can take the Rust backend tonight.");
  });

  it("keeps each room's draft separate", () => {
    const composer = new Composer();
    const list = new RoomList(rooms(), composer);
    composer.type("for general");
    list.switchTo("design");
    expect(composer.value).toBe("");
  });
});
EOF
rd submit --repo "$repo" --agent claude-code --title "Keep drafts when switching rooms" \
    --request "When I switch rooms, don't lose the message I was writing." \
    --look-for "Your draft comes back when you return to a room" \
    --look-for "Each room keeps its own draft" \
    --look-for "A sent message never comes back as a draft" \
    --summary "Added DraftStore, which keeps unsent text per room. RoomList saves the composer text before switching and restores the next room's draft. Added tests for coming back to a room and for keeping drafts separate."
rd comment 4 --file src/rooms.ts --line 30 "take() returns undefined when the room has no draft, and the cast hides it: the composer ends up holding undefined. Fall back to an empty string instead."
rd request-changes 4 "After sending, the sent text must not come back as a draft. Clear the room's draft in send() and add a test for it."

python3 - "$repo/src/drafts.ts" "$repo/src/rooms.ts" "$repo/tests/drafts.test.ts" <<'EOF'
import sys
drafts, rooms, tests = sys.argv[1:]
s = open(drafts).read()
s = s.replace('''  take(roomId: string): string | undefined {
    const text = this.drafts.get(roomId);
    this.drafts.delete(roomId);
    return text;
  }''', '''  take(roomId: string): string {
    const text = this.drafts.get(roomId) ?? "";
    this.drafts.delete(roomId);
    return text;
  }

  discard(roomId: string): void {
    this.drafts.delete(roomId);
  }''')
open(drafts, "w").write(s)
s = open(rooms).read()
s = s.replace("this.drafts.take(next.id) as string", "this.drafts.take(next.id)")
s = s.replace('''  send(): string {
    return this.composer.send();''', '''  send(): string {
    this.drafts.discard(this.current.id);
    return this.composer.send();''')
open(rooms, "w").write(s)
s = open(tests).read()
s = s.rstrip()[:-3] + '''
  it("does not bring back a message after it is sent", () => {
    const composer = new Composer();
    const list = new RoomList(rooms(), composer);
    composer.type("see you at 8");
    list.switchTo("design");
    list.switchTo("general");
    list.send();
    list.switchTo("design");
    list.switchTo("general");
    expect(composer.value).toBe("");
  });
});
'''
open(tests, "w").write(s)
EOF
rd submit --review 4 --summary "take() now returns an empty string when a room has no draft, so the cast is gone. send() discards the active room's draft. Added a test that a sent message does not come back."

# Spread the timestamps out so the inbox reads like a real day.
now=$(date +%s)
sqlite3 "$db" <<SQL
UPDATE reviews SET created_at = $now - 93600, updated_at = $now - 90000 WHERE id = 1;
UPDATE rounds SET submitted_at = $now - 93600, verdict_at = $now - 90000 WHERE review_id = 1;
UPDATE reviews SET created_at = $now - 10800, updated_at = $now - 7300 WHERE id = 2;
UPDATE rounds SET submitted_at = $now - 10800, verdict_at = $now - 7300 WHERE review_id = 2;
UPDATE reviews SET created_at = $now - 2460, updated_at = $now - 2460 WHERE id = 3;
UPDATE rounds SET submitted_at = $now - 2460 WHERE review_id = 3;
UPDATE reviews SET created_at = $now - 4500, updated_at = $now - 380 WHERE id = 4;
UPDATE rounds SET submitted_at = $now - 4500, verdict_at = $now - 3480 WHERE review_id = 4 AND number = 1;
UPDATE rounds SET submitted_at = $now - 380 WHERE review_id = 4 AND number = 2;
UPDATE comments SET created_at = $now - 7400 WHERE round_id IN (SELECT id FROM rounds WHERE review_id = 2);
UPDATE comments SET created_at = $now - 90100 WHERE round_id IN (SELECT id FROM rounds WHERE review_id = 1);
UPDATE comments SET created_at = $now - 3560 WHERE round_id IN (SELECT id FROM rounds WHERE review_id = 4);
SQL
echo "$db"
