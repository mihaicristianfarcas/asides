#!/bin/bash
# End-to-end test: the installed asides.app (built with dev hooks) driven through the `asides` CLI.
# WAV fixtures stand in for the microphone (`asides simulate`), a scripted session on a drawn
# screenshot for the screen (`asides simulate-measure`, played by the overlay's process without
# windows), a database of our own for Wispr Flow's history, and a stand-in agent (e2e-agent.c, run
# as `claude` in Diri or Terminal, then in tmux, screen, Zellij and Neovim where they're installed;
# ZELLIJ names a zellij elsewhere; E2E_APPS a folder with WezTerm.app or kitty.app, on screen) for an
# agent session asides types into; E2E_AGENTS, real Claude Code and Codex too (see below). The
# history goes to a folder of the test's own (`ASIDES_HOME`), and nothing is sent to the user's own
# sessions.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
FIX="$ROOT/tests/fixtures"
CLI="${ASIDES_CLI:-$HOME/.local/bin/asides}"
SUPPORT="$HOME/Library/Application Support/asides"
CONFIG="$SUPPORT/config.toml"
STATE="$SUPPORT/state.json"
# Dev-hooks builds read this instead of Wispr Flow's own history.
WISPR_DB="$SUPPORT/test-wispr-flow.sqlite"
WORK=$(mktemp -d)
export ASIDES_HOME="$WORK/asides-home"
mkdir -p "$SUPPORT" "$ASIDES_HOME"
# The user's settings and the app's state are put back afterwards.
cp "$CONFIG" "$WORK/config.toml.saved" 2>/dev/null || true
cp "$STATE" "$WORK/state.json.saved" 2>/dev/null || true
AGENT_TTY=""
DIRI_SESSION=""
# E2E_AGENTS: real Claude Code and Codex, where installed, with settings of their own here (the user's
# are never read) and nothing leaving the machine: their API at a closed port, and in tmux and screen
# a sandbox that refuses them any connection. The app gets the same, for the sessions it starts.
E2E_AGENTS=${E2E_AGENTS:-}
AGENT_ENV=()
if [ -n "$E2E_AGENTS" ]; then
    AGENT_KEY="sk-ant-api03-e2e-$(openssl rand -hex 24)"
    AGENT_ENV=(CLAUDE_CONFIG_DIR="$WORK/claude" CODEX_HOME="$WORK/codex" ANTHROPIC_API_KEY="$AGENT_KEY"
        ANTHROPIC_BASE_URL=http://127.0.0.1:9 CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 DISABLE_AUTOUPDATER=1
        DISABLE_TELEMETRY=1 DISABLE_ERROR_REPORTING=1 DISABLE_BUG_COMMAND=1)
fi
# What the terminal apps tried write in the home, which wasn't there before.
NEW_IN_HOME=()
cleanup() {
    [ -f "${AGENT_LOG:-}" ] && { echo "--- agent log"; cat "$AGENT_LOG"; }
    "$CLI" quit >/dev/null 2>&1 || true
    launchctl unsetenv ASIDES_HOME 2>/dev/null || true
    pkill -f "$WORK/bin/claude" 2>/dev/null || true
    # What ran the stand-in agent without a window, if a check stopped the run first.
    command -v tmux >/dev/null && tmux -S "$WORK/tmux" kill-server >/dev/null 2>&1 || true
    # Codex's daemon, which outlives it (and ignores SIGTERM).
    pkill -9 -f "$WORK/codex/packages" 2>/dev/null || true
    /usr/bin/screen -S "asides-e2e-$$" -X quit >/dev/null 2>&1 || true
    [ -n "${ZELLIJ_BIN:-}" ] && ZELLIJ_CONFIG_DIR="$WORK/zellij" "$ZELLIJ_BIN" kill-session "asides-e2e-$$" >/dev/null 2>&1 || true
    if [ -n "${ZELLIJ_CACHE:-}" ]; then
        for _ in $(seq 1 50); do pgrep -qf "$ZELLIJ_BIN --server" || break; sleep 0.1; done
        rm -rf "$ZELLIJ_CACHE"
    fi
    if [ -n "${E2E_APPS:-}" ]; then
        pkill -f "$E2E_APPS/WezTerm.app/Contents/MacOS/wezterm-gui" 2>/dev/null || true
        pkill -f "$E2E_APPS/kitty.app/Contents/MacOS/kitty" 2>/dev/null || true
        for made in ${NEW_IN_HOME[@]+"${NEW_IN_HOME[@]}"}; do rm -rf "$made"; done
    fi
    [ -S "$WORK/nvim" ] && nvim --server "$WORK/nvim" --remote-expr 'execute("qa!")' >/dev/null 2>&1 || true
    # A run that stops early leaves its Diri session behind, exited, unless it's removed here.
    if [ -n "$DIRI_SESSION" ]; then "$DIRIJOR" session release "$DIRI_SESSION" --remove >/dev/null 2>&1 || true; fi
    if [ -n "$AGENT_TTY" ] && [ "$AGENT_TTY" != diri ]; then
        osascript -e "tell application \"Terminal\" to close (every window whose tabs's tty contains \"$AGENT_TTY\")" >/dev/null 2>&1 || true
    fi
    if [ -f "$WORK/clipboard.saved" ]; then pbcopy < "$WORK/clipboard.saved"; fi
    if [ -f "$WORK/config.toml.saved" ]; then cp "$WORK/config.toml.saved" "$CONFIG"; else rm -f "$CONFIG"; fi
    if [ -f "$WORK/state.json.saved" ]; then cp "$WORK/state.json.saved" "$STATE"; fi
    rm -f "$WISPR_DB" "$WISPR_DB-wal" "$WISPR_DB-shm"
    rm -rf "$WORK"
}
trap cleanup EXIT
# Sets a top-level setting, replacing the line (or array) the user's config.toml may already have.
set_config() {
    /usr/bin/python3 -I -c 'import re, sys; path, key, value = sys.argv[1:]
try: text = open(path).read()
except FileNotFoundError: text = ""
text = re.sub(rf"(?m)^{key} = (\[[^\]]*\]|.*)\n", "", text)
open(path, "w").write(f"{key} = {value}\n" + text)' "$CONFIG" "$1" "$2"
}
# Multilingual (the fixtures are English and Romanian), standard detail, nothing heard at once.
set_config model '"large-v3-turbo"'
set_config languages '["en", "ro"]'
set_config annotation_detail '"standard"'
set_config mic_on_open 'false'
set_config wispr_flow 'false'
# Measuring is checked in points and at the default tolerance, whatever the user's [measure] units
# and tolerance (the drawn card is 12/255 from white: at 5% its edge isn't one).
/usr/bin/python3 -I -c 'import re, sys
text = open(sys.argv[1]).read()
text = re.sub(r"(?m)^units = .*$", "units = \"pt\"", text)
open(sys.argv[1], "w").write(re.sub(r"(?m)^tolerance = .*\n", "", text))' "$CONFIG"

pass() { printf '  \033[32m✓\033[0m %s\n' "$1"; }
fail() { printf '  \033[31m✗\033[0m %s\n' "$1"; exit 1; }
check() { # description, command...
    local what=$1; shift
    if "$@" >/dev/null 2>&1; then pass "$what"; else fail "$what"; fi
}
contains() { grep -qF -- "$2" "$1"; }
asides_count() { "$CLI" history --json | /usr/bin/python3 -I -c 'import json, sys; print(len(json.load(sys.stdin)))'; }
# The id of the aside whose title has TEXT.
aside_id() { "$CLI" history -n 100 --json | /usr/bin/python3 -I -c 'import json, sys
print(next(a["id"] for a in json.load(sys.stdin) if sys.argv[1] in a["title"]))' "$1"; }
# Waits for the history to hold N asides, and writes the newest one's message to FILE.
wait_aside() { # n, file
    for _ in $(seq 1 240); do
        [ "$(asides_count)" -ge "$1" ] && "$CLI" show last > "$2" && return 0
        sleep 0.5
    done
    "$CLI" history; fail "timed out waiting for aside $1"
}

# Wispr Flow's History table, as far as asides reads it.
rm -f "$WISPR_DB" "$WISPR_DB-wal" "$WISPR_DB-shm"
/usr/bin/sqlite3 "$WISPR_DB" "PRAGMA journal_mode=WAL; CREATE TABLE History (transcriptEntityId TEXT PRIMARY KEY,
  timestamp DATETIME, app TEXT, status TEXT, formattedText TEXT, asrText TEXT, isArchived TINYINT(1) DEFAULT 0);" >/dev/null

# Use the build under test: another copy with the same bundle ID (say a release in /Applications)
# could otherwise be the one Launch Services opens for the CLI's links.
export ASIDES_APP="${ASIDES_APP:-$HOME/Applications/asides.app}"
"$CLI" quit >/dev/null 2>&1 || true
pkill -x asides-app 2>/dev/null || true
sleep 1
# The app, started by Launch Services, keeps its history where the test says.
launchctl setenv ASIDES_HOME "$ASIDES_HOME"
env ${AGENT_ENV[@]+"${AGENT_ENV[@]}"} open -g -a "$ASIDES_APP"
for _ in $(seq 1 40); do "$CLI" status 2>/dev/null | grep -q "is running" && break; sleep 0.5; done

REPO="$WORK/shop"
mkdir -p "$REPO/src"
git -C "$REPO" init -q -b feat/checkout
echo "app" > "$REPO/src/app.js"

echo "Started"
check "the app runs" grep -q "is running" <<<"$("$CLI" status)"
check "no asides yet" grep -q "No asides yet" <<<"$("$CLI" history)"

echo "An English recording with a screenshot: kept in the history"
"$CLI" simulate "$FIX/en_bug.wav" --image "$FIX/screenshot.png" --at 6.5 >/dev/null
wait_aside 1 "$WORK/1.md"
check "English transcript" contains "$WORK/1.md" "padding on the summary card"
check "the screenshot where it was taken" grep -q '^!\[Screenshot\](/.*/history/[0-9-]*/images/1.png)$' "$WORK/1.md"
SHOT1=$(sed -n 's/^!\[Screenshot\](\(.*\))$/\1/p' "$WORK/1.md" | head -1)
check "the screenshot saved unchanged" cmp "$FIX/screenshot.png" "$SHOT1"
check "in ~/.asides (here, the test's folder)" grep -q "^$ASIDES_HOME/history/" <<<"$SHOT1"
check "kept, not sent (no session named)" grep -q "· kept" <<<"$("$CLI" history)"

echo "A Romanian recording"
"$CLI" simulate "$FIX/ro_bug.wav" >/dev/null
wait_aside 2 "$WORK/2.md"
check "Romanian transcript with diacritics" contains "$WORK/2.md" "Butonul de salvare nu face nimic după ce schimb parola."
check "the history lists it first" grep -q "Butonul de salvare" <<<"$("$CLI" history -n 1)"
check "the history finds it by words, without accents" grep -q "Butonul de salvare" <<<"$("$CLI" history dupa PAROLA)"
check "and finds nothing for words it doesn't say" grep -q "No aside says" <<<"$("$CLI" history parola zebra)"

echo "asides on the screen (a scripted session on a drawn screen)"
# A 400 × 240 pt screen at 2×: a light card with a title, a line of text and a blue button.
SHOT="$WORK/screen.png"
/usr/bin/python3 -I -c 'import struct, sys, zlib
w, h = 800, 480
rows = [[(255, 255, 255)] * w for _ in range(h)]
def fill(x, y, cw, ch, c):
    for j in range(y, y + ch):
        rows[j][x:x + cw] = [c] * cw
fill(80, 60, 640, 380, (0xf3, 0xf4, 0xf6)); fill(120, 100, 300, 28, (0x11, 0x18, 0x27))
fill(120, 160, 480, 16, (0x6b, 0x72, 0x80)); fill(120, 340, 200, 48, (0x25, 0x63, 0xeb))
fill(160, 356, 120, 16, (255, 255, 255))
raw = b"".join(b"\0" + bytes(v for px in row for v in px) for row in rows)
chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
open(sys.argv[1], "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))' "$SHOT"
cat > "$WORK/session.json" <<'JSON'
{"scale": 2, "actions": [
  {"tool": "measure"},
  {"click": {"at": [100, 140]}},
  {"drag": {"from": [50, 160], "to": [175, 205]}},
  {"guide": {"axis": "x", "at": [59, 50]}},
  {"annotate": {"at": [110, 182], "comment": "Align it with the text above", "intent": "fix",
    "severity": "important", "element": {"app": "Safari", "window": "Settings", "name": "button \"Save\"",
    "selector": "form > button#save.btn", "url": "http://localhost:3000/settings",
    "frame": {"x": 60, "y": 170, "width": 100, "height": 24}}}},
  {"annotate": {"area": {"x": 250, "y": 40, "width": 110, "height": 50}}},
  {"draw": {"points": [[110, 182], [200, 150], [300, 110]], "arrow": true, "comment": "Move it up here",
    "element": {"app": "Safari", "name": "button \"Save\""}, "target": {"app": "Safari", "name": "heading \"Profile\""}}},
  {"shot": {"from": [30, 150], "to": [190, 215]}}
]}
JSON
"$CLI" simulate-measure "$SHOT" "$WORK/session.json" >/dev/null
wait_aside 3 "$WORK/3.md"
MEASURED=$("$CLI" history -n 1 --json | /usr/bin/python3 -I -c 'import json, sys; print(json.load(sys.stdin)[0]["id"])')
check "measurements, in points, with the screen" contains "$WORK/3.md" "**Measured** in pt (screen: Simulated screen, 400 × 240 pt, @2x)"
check "a held distance between edges" contains "$WORK/3.md" "- Distance from (100, 140): 320 across (x 40 to x 360), 82 down (y 88 to y 170)"
check "an area snapped to the button" contains "$WORK/3.md" "- Area 100 × 24 (25:6) at (60, 170), snapped to the object inside"
check "a guide snapped to the text's edge" contains "$WORK/3.md" "**Guides:** x 60"
check "an annotation on an element, with its location" contains "$WORK/3.md" "**Location:** form > button#save.btn"
check "its intent" contains "$WORK/3.md" "**Intent:** fix"
check "its severity" contains "$WORK/3.md" "**Severity:** important"
check "an area annotation" contains "$WORK/3.md" "### 2. Area 110 × 50 at (250, 40)"
check "an arrow, from one element to another" contains "$WORK/3.md" "### 3. Arrow from button \"Save\" to heading \"Profile\""
check "the screenshot and the Shot tool's, in order" test "$(grep -c '^!\[Screenshot\]' "$WORK/3.md")" = 2
check "asides measure finds the button in the screenshot" grep -q "200 px wide × 48 px high" <<<"$("$CLI" measure "$SHOT" 100,320,240,100)"

echo "Talking in asides, frozen twice, with a Wispr Flow dictation"
set_config wispr_flow 'true'
sleep 3
dictate() { # id, text
    /usr/bin/sqlite3 "$WISPR_DB" "INSERT INTO History VALUES ('$1', '$(date -u '+%Y-%m-%d %H:%M:%S.000 +00:00')',
      'com.apple.Safari', 'formatted', '$2', '', 0);"
}
dictate e2e-0 "Dictated while nothing was open."
# The button measured and annotated (a click inside it) at once; something said about the
# annotation from its card at 1 s; back to the live screen; talking at 2 s (8 s of it); frozen
# again, and a distance measured at 14 s.
cat > "$WORK/talk.json" <<'JSON'
{"scale": 2, "actions": [
  {"tool": "measure"},
  {"drag": {"from": [50, 160], "to": [175, 205]}},
  {"tool": "annotate"}, {"click": {"at": [140, 185]}},
  "live",
  {"wait": 14},
  "freeze",
  {"hold": {"axis": "x", "at": [100, 140]}},
  {"wait": 2}
]}
JSON
"$CLI" simulate-measure "$SHOT" "$WORK/talk.json" >/dev/null
sleep 1
"$CLI" simulate "$FIX/en_bug.wav" --annotation 1 >/dev/null
sleep 1
"$CLI" simulate "$FIX/ro_bug.wav" >/dev/null
wait_aside 4 "$WORK/4.md"
line() { grep -nF -- "$1" "$WORK/4.md" | head -1 | cut -d: -f1; }
check "a click in a measured section annotates the section" contains "$WORK/4.md" "### 1. Area 100 × 24 at (60, 170)"
check "what was said about the annotation is in it" grep -q '^\*\*Said:\*\* .*padding on the summary card' "$WORK/4.md"
check "the pin's number where it was made, before what was said" grep -q '^\[1\] Butonul de salvare' "$WORK/4.md"
check "in the order it happened: talked, measured and annotated (after it), measured again" test \
    "$(line 'Butonul de salvare')" -lt "$(line '- Area 100 × 24')" -a "$(line '- Area 100 × 24')" -lt "$(line '### 1. Area')" \
    -a "$(line '### 1. Area')" -lt "$(line '- Distance from (100, 140)')"
check "a screenshot for each freeze" test "$(grep -c '^!\[Screenshot\]' "$WORK/4.md")" = 2
check "a dictation made before asides opened isn't in it" test -z "$(grep -rl 'Dictated while nothing' "$ASIDES_HOME/history")"
cat > "$WORK/wait.json" <<'JSON'
{"scale": 2, "actions": [{"annotate": {"area": {"x": 250, "y": 40, "width": 110, "height": 50}}}, {"wait": 5}]}
JSON
"$CLI" simulate-measure "$SHOT" "$WORK/wait.json" >/dev/null
sleep 2
dictate e2e-1 "The total is off by a cent."
wait_aside 5 "$WORK/5.md"
check "a dictation made while frozen joins the aside" contains "$WORK/5.md" "The total is off by a cent."
set_config wispr_flow 'false'

echo "R: the last aside's pins again, moves too, step by step; Undo and Redo"
# A pin on the button, dragged by its number up under the title.
cat > "$WORK/moved.json" <<'JSON'
{"scale": 2, "actions": [{"tool": "annotate"}, {"click": {"at": [110, 182]}}, {"drag": {"from": [110, 182], "to": [110, 100]}}]}
JSON
"$CLI" simulate-measure "$SHOT" "$WORK/moved.json" >/dev/null
wait_aside 6 "$WORK/6.md"
check "a pin dragged by its number says where to" contains "$WORK/6.md" "**Move to:**"
# R, and a click on that pin's number: a follow-up, moved as the pin was.
cat > "$WORK/again.json" <<'JSON'
{"scale": 2, "actions": ["restore", {"again": {"number": 1, "comment": "Still too low"}}]}
JSON
"$CLI" simulate-measure "$SHOT" "$WORK/again.json" >/dev/null
wait_aside 7 "$WORK/7.md"
check "R's follow-up says which pin it follows up on" contains "$WORK/7.md" "**Follow-up to:** pin 1 of"
check "and is moved as that pin was" contains "$WORK/7.md" "**Move to:**"
# R again hides the last aside's pins: a click where one was is no follow-up. Again, they're back.
cat > "$WORK/hidden.json" <<'JSON'
{"scale": 2, "actions": [{"annotate": {"area": {"x": 250, "y": 40, "width": 110, "height": 50}}},
  "restore", "restore", {"again": {"number": 1}}]}
JSON
"$CLI" simulate-measure "$SHOT" "$WORK/hidden.json" >/dev/null
wait_aside 8 "$WORK/8.md"
check "R twice: the last aside's pins are hidden" test -z "$(grep -F '**Follow-up to:**' "$WORK/8.md")"
cat > "$WORK/shown.json" <<'JSON'
{"scale": 2, "actions": ["restore", "restore", "restore", {"again": {"number": 1}}]}
JSON
"$CLI" simulate-measure "$SHOT" "$WORK/shown.json" >/dev/null
wait_aside 9 "$WORK/9.md"
check "R three times: they're back" contains "$WORK/9.md" "**Follow-up to:** pin 1 of"
# A guide and two pins; Undo twice takes the pins back, Redo the first again.
cat > "$WORK/redo.json" <<'JSON'
{"scale": 2, "actions": [{"guide": {"axis": "x", "at": [59, 50]}},
  {"annotate": {"area": {"x": 250, "y": 40, "width": 110, "height": 50}}},
  {"annotate": {"area": {"x": 60, "y": 170, "width": 100, "height": 24}}}, "undo", "undo", "redo"]}
JSON
"$CLI" simulate-measure "$SHOT" "$WORK/redo.json" >/dev/null
wait_aside 10 "$WORK/10.md"
check "Redo puts back what Undo took back" contains "$WORK/10.md" "### 1. Area 110 × 50 at (250, 40)"
check "one step at a time" test -z "$(grep -F '### 2.' "$WORK/10.md")"

echo "Sending to an agent session (a stand-in agent)"
# What the user has on the clipboard comes back at the end; the test checks asides puts back its own.
pbpaste > "$WORK/clipboard.saved" 2>/dev/null || true
CLIPBOARD="asides e2e clipboard $$"
printf '%s' "$CLIPBOARD" | pbcopy
mkdir -p "$WORK/bin"
clang -O0 -o "$WORK/bin/claude" "$ROOT/scripts/e2e-agent.c"
AGENT_LOG="$WORK/agent.log"
: > "$AGENT_LOG"
# In Diri when it's running (asides drives it with its command, no permission needed), else in
# Terminal (the first time, macOS asks whether asides may control Terminal: answer it).
DIRIJOR="/Applications/Diri.app/Contents/Resources/bin/dirijor"
if [ -x "$DIRIJOR" ] && pgrep -xq Diri; then
    HOST=Diri
    DIRI_SESSION=$("$DIRIJOR" session run --cwd "$REPO" --title "asides e2e agent" --json -- /usr/bin/env \
        ASIDES_E2E_LOG="$AGENT_LOG" "$WORK/bin/claude" | grep -o 's_[0-9a-f]\{8,\}' | head -1)
    AGENT_TTY="diri"
else
    HOST=Terminal
    AGENT_TTY=$(osascript -e "tell application \"Terminal\" to tty of (do script \"cd '$REPO' && ASIDES_E2E_LOG='$AGENT_LOG' exec '$WORK/bin/claude'\")" 2>/dev/null || true)
fi
if [ -z "$AGENT_TTY" ]; then
    echo "  (skipped: no Diri, and Terminal can't be controlled from here)"
else
    SESSION=""
    for _ in $(seq 1 40); do
        SESSION=$("$CLI" sessions --json | /usr/bin/python3 -I -c 'import json, sys
repo = sys.argv[1]
print(next((str(s["pid"]) for s in json.load(sys.stdin) if s["dir"] == repo), ""))' "$(cd "$REPO" && pwd -P)")
        [ -n "$SESSION" ] && break
        sleep 0.5
    done
    check "asides finds it, as Claude Code in $HOST" test -n "$SESSION"
    check "listed with where it works" grep -q "Claude Code (shop) .* in $HOST" <<<"$("$CLI" sessions)"
    "$CLI" send "$(aside_id Butonul)" --to "$SESSION" > "$WORK/sent.txt"
    check "send says it got there" grep -q "Sent to Claude Code (shop)" "$WORK/sent.txt"
    check "the text typed in" grep -q 'Butonul de salvare' "$AGENT_LOG"
    # Typed bare, a long aside reached Claude Code in reads of a kilobyte, and it kept only the last.
    check "as a bracketed paste" grep -q '<ESC>\[200~' "$AGENT_LOG"
    check "then Return, on its own, which sends it" grep -Eq '^<CR>$|<ESC>\[201~<CR>' "$AGENT_LOG"
    check "the history says where it went" grep -q "→ Claude Code (shop)" <<<"$("$CLI" history)"
    : > "$AGENT_LOG"
    "$CLI" send "$(aside_id padding)" --to "$SESSION" >/dev/null
    if [ "$HOST" = Diri ]; then
        check "a screenshot goes in with Ctrl+V" grep -q '<16>' "$AGENT_LOG"
    else
        check "a screenshot goes in first, as its path, pasted on its own" \
            grep -q "^<ESC>\[200~$ASIDES_HOME/history/.*/images/1.png<ESC>\[201~<CR>$" "$AGENT_LOG"
    fi
    check "then the text" grep -q "padding on the summary card" "$AGENT_LOG"
    check "the user's clipboard is put back" test "$(pbpaste)" = "$CLIPBOARD"
    : > "$AGENT_LOG"
    "$CLI" simulate-measure "$SHOT" "$WORK/session.json" --to "$SESSION" >/dev/null
    for _ in $(seq 1 60); do grep -q "Area 110" "$AGENT_LOG" && break; sleep 0.5; done
    check "an aside from the screen goes straight to the session" grep -q "### 2. Area 110 × 50 at (250, 40)" "$AGENT_LOG"
    # Its Return comes last: until then the session must stay (the cleanup removes it).
    for _ in $(seq 1 60); do grep -Eq '^<CR>$|<ESC>\[201~<CR>' "$AGENT_LOG" && break; sleep 0.5; done
    check "and Return sends it" grep -Eq '^<CR>$|<ESC>\[201~<CR>' "$AGENT_LOG"
    if [ "$HOST" = Diri ]; then
        "$DIRIJOR" session release "$DIRI_SESSION" --remove >/dev/null 2>&1 || true
        DIRI_SESSION=""
        AGENT_TTY=""
    fi
fi

echo "Sending through what takes text itself (tmux, screen, Zellij, Neovim)"
# The stand-in agent in a pane of each that's installed, run without a window: asides finds which
# runs it, and types in with that one's own command, which needs no permission.
in_session() { # host, then the command that starts the stand-in agent there
    local host=$1; shift
    : > "$AGENT_LOG"
    "$@" >/dev/null
    local session=""
    # The one there (the stand-in in Diri may not have ended yet).
    for _ in $(seq 1 40); do
        session=$("$CLI" sessions --json | /usr/bin/python3 -I -c 'import json, sys
repo, app = sys.argv[1:]
print(next((str(s["pid"]) for s in json.load(sys.stdin) if s["dir"] == repo and s["host"]["app"] == app), ""))' \
            "$(cd "$REPO" && pwd -P)" "$(tr '[:upper:]' '[:lower:]' <<<"$host")")
        [ -n "$session" ] && break
        sleep 0.5
    done
    check "$host: asides finds the session there" grep -q " $session .*Claude Code (shop.* in $host" <<<"$("$CLI" sessions)"
    "$CLI" send "$(aside_id padding)" --to "$session" > "$WORK/sent.txt" 2>&1 || cat "$WORK/sent.txt"
    # What it read, in one line (a paste may come in several reads).
    local typed; typed=$(tr -d '\n' < "$AGENT_LOG")
    check "$host: the screenshot's path, pasted on its own" \
        grep -q "<ESC>\[200~$ASIDES_HOME/history/[^<]*/images/1.png<ESC>\[201~" <<<"$typed"
    check "$host: the text, as a bracketed paste" grep -q "<ESC>\[200~[^<]*padding on the summary card" <<<"$typed"
    check "$host: then Return, which sends it" grep -q "<ESC>\[201~<CR>$" <<<"$typed"
}
STANDIN=(/usr/bin/env ASIDES_E2E_LOG="$AGENT_LOG" "$WORK/bin/claude")
TMUX_BIN=$(command -v tmux || true)
if [ -n "$TMUX_BIN" ]; then
    in_session tmux "$TMUX_BIN" -S "$WORK/tmux" new-session -d -s e2e -c "$REPO" "${STANDIN[@]}"
    "$TMUX_BIN" -S "$WORK/tmux" kill-server 2>/dev/null || true
fi
if [ -x /usr/bin/screen ]; then
    (cd "$REPO" && /usr/bin/screen -dmS asides-e2e-$$ "${STANDIN[@]}")
    in_session screen true
    /usr/bin/screen -S asides-e2e-$$ -X quit 2>/dev/null || true
fi
ZELLIJ_BIN=${ZELLIJ:-$(command -v zellij || true)}
if [ -n "$ZELLIJ_BIN" ]; then
    # Its settings in a folder of its own. It keeps which socket is which session in a cache in the
    # home, where asides' client looks: taken back after if it wasn't there.
    ZELLIJ_CACHE="$HOME/Library/Caches/org.Zellij-Contributors.Zellij"
    [ -e "$ZELLIJ_CACHE" ] && ZELLIJ_CACHE=""
    zellij() { ZELLIJ_CONFIG_DIR="$WORK/zellij" "$ZELLIJ_BIN" "$@"; }
    mkdir -p "$WORK/zellij"
    zellij attach --create-background asides-e2e-$$ options --show-startup-tips false --show-release-notes false \
        >/dev/null 2>&1
    # A pane run before the session has its first is dropped, and nothing says when it has one.
    for _ in $(seq 1 25); do
        grep -q terminal_ <<<"$(zellij --session asides-e2e-$$ action list-panes 2>/dev/null)" && break
        sleep 0.2
    done
    in_session Zellij zellij --session asides-e2e-$$ run --cwd "$REPO" -- "${STANDIN[@]}"
    zellij kill-session asides-e2e-$$ >/dev/null 2>&1 || true
    # Its server writes the cache as it ends.
    for _ in $(seq 1 50); do pgrep -qf "$ZELLIJ_BIN --server" || break; sleep 0.1; done
    zellij delete-session asides-e2e-$$ >/dev/null 2>&1 || true
    if [ -n "$ZELLIJ_CACHE" ]; then rm -rf "$ZELLIJ_CACHE"; fi
fi
NVIM_BIN=$(command -v nvim || true)
if [ -n "$NVIM_BIN" ]; then
    (cd "$REPO" && ASIDES_E2E_LOG="$AGENT_LOG" "$NVIM_BIN" --clean --headless --listen "$WORK/nvim" \
        -c "terminal $WORK/bin/claude" </dev/null >/dev/null 2>&1 &)
    in_session Neovim true
    "$NVIM_BIN" --server "$WORK/nvim" --remote-expr 'execute("qa!")' >/dev/null 2>&1 || true
fi

# On screen, where E2E_APPS names a folder holding WezTerm.app or kitty.app: a small window of each
# runs the stand-in (kitty with its remote control on, from its command line), quit after. Neither
# needs a permission. What they write in the home is taken back if it wasn't there. The app opens
# them for new sessions by their bundle IDs, which Launch Services gives only for apps outside
# temporary folders.
E2E_APPS=${E2E_APPS:-}
if [ -n "$E2E_APPS" ]; then
    echo "Sending in other terminal apps, on screen ($E2E_APPS)"
    for app in "$E2E_APPS/WezTerm.app" "$E2E_APPS/kitty.app"; do
        [ -d "$app" ] && /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app"
    done
    for made in "$HOME/.local/share/wezterm" "$HOME/.config/kitty" "$HOME/Library/Caches/kitty"; do
        [ -e "$made" ] || NEW_IN_HOME+=("$made")
    done
fi
if [ -d "$E2E_APPS/WezTerm.app" ]; then
    in_session WezTerm open -na "$E2E_APPS/WezTerm.app" --args --config initial_cols=60 --config initial_rows=8 \
        start --cwd "$REPO" -- "${STANDIN[@]}"
    pkill -f "$E2E_APPS/WezTerm.app/Contents/MacOS/wezterm-gui" || true
fi
if [ -d "$E2E_APPS/kitty.app" ]; then
    in_session kitty open -na "$E2E_APPS/kitty.app" --args -o allow_remote_control=yes --listen-on "unix:$WORK/kitty" \
        -o remember_window_size=no -o initial_window_width=480 -o initial_window_height=140 --directory "$REPO" \
        "${STANDIN[@]}"
    pkill -f "$E2E_APPS/kitty.app/Contents/MacOS/kitty" || true
fi

CLAUDE_BIN=$(command -v claude || true)
CODEX_BIN=$(command -v codex || true)
AGY_BIN=$(command -v agy || true)
if [ -n "$E2E_AGENTS" ]; then
    echo "Real agents: what Claude Code, Codex and Antigravity CLI recorded (E2E_AGENTS)"
    LOCAL_REPO=$(cd "$REPO" && pwd -P)
    mkdir -p "$WORK/claude" "$WORK/codex" "$WORK/agy/.gemini/antigravity-cli"
    /usr/bin/python3 -I -c 'import json, sys
json.dump({"modelProvider": "gemini", "colorScheme": "terminal", "trustedWorkspaces": list(dict.fromkeys(sys.argv[2:]))},
          open(sys.argv[1] + "/.gemini/antigravity-cli/settings.json", "w"))' "$WORK/agy" "$REPO" "$LOCAL_REPO"
    # Set up, its key approved and the repo trusted: no question waits at its start.
    /usr/bin/python3 -I -c 'import json, sys
config, repo, key = sys.argv[1:]
json.dump({"hasCompletedOnboarding": True, "theme": "dark", "numStartups": 3,
           "customApiKeyResponses": {"approved": [key[-20:]], "rejected": []},
           "projects": {repo: {"hasTrustDialogAccepted": True, "hasCompletedProjectOnboarding": True}}},
          open(config + "/.claude.json", "w"))
# Its other traffic off from its settings too: the app drops CLAUDE_CODE_* when it was started from
# Claude Code.
json.dump({"env": {"CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "DISABLE_TELEMETRY": "1"}},
          open(config + "/settings.json", "w"))' "$WORK/claude" "$LOCAL_REPO" "$AGENT_KEY"
    printf 'model = "gpt-5"\nmodel_provider = "e2e"\n[model_providers.e2e]\nname = "e2e"\nbase_url = "http://127.0.0.1:9/v1"\nwire_api = "responses"\n[projects."%s"]\ntrust_level = "trusted"\n' \
        "$LOCAL_REPO" > "$WORK/codex/config.toml"
fi
# No connection but local sockets.
NO_NETWORK='(version 1)(allow default)(deny network-outbound (remote ip "*:*"))'
# What the user said, as each agent recorded it: a line per message, [image/png] for a picture.
claude_said() { /usr/bin/python3 -I -c 'import glob, json, sys
for path in glob.glob(sys.argv[1] + "/projects/*/*.jsonl"):
    for line in open(path):
        entry = json.loads(line)
        content = entry.get("message", {}).get("content") if entry.get("type") == "user" else None
        if isinstance(content, list):
            content = " ".join(p.get("text", "") if p.get("type") == "text" else "[%s]" % p.get("source", {}).get("media_type") for p in content)
        if content: print(content.replace("\n", " "))' "$WORK/claude"; }
codex_said() { /usr/bin/python3 -I -c 'import glob, json, sys
for path in glob.glob(sys.argv[1] + "/sessions/**/*.jsonl", recursive=True):
    for line in open(path):
        p = json.loads(line).get("payload", {})
        if p.get("type") == "message" and p.get("role") == "user":
            print(" ".join(c.get("text", "[image]") for c in p["content"]).replace("\n", " "))' "$WORK/codex"; }
# Waits until COMMAND's output matches PATTERN.
says() { # pattern, command...
    local pattern=$1; shift
    for _ in $(seq 1 60); do grep -qE -- "$pattern" <<<"$("$@")" && return 0; sleep 0.5; done
    return 1
}
# The session of AGENT (as the CLI's JSON names it) in the repo, in APP.
session_of() { # agent, app
    "$CLI" sessions --json | /usr/bin/python3 -I -c 'import json, sys
repo, agent, app = sys.argv[1:]
print(next((str(s["pid"]) for s in json.load(sys.stdin) if s["dir"] == repo and s["agent"] == agent and s["host"]["app"] == app), ""))' \
        "$LOCAL_REPO" "$1" "$2"
}
shown() { "$TMUX_BIN" -S "$WORK/tmux" capture-pane -p -t e2e; }
# Starts the agent (its program, then what it shows once it takes input) in tmux, or in screen in a
# pane of tmux (detached, macOS's screen 4.0 showed nothing, and Claude Code took no input), and
# sends it the aside with a screenshot.
real_agent() { # host, agent, ready text, then its command
    local host=$1 agent=$2 ready=$3; shift 3
    # Without the markers of the agent running this test (one reaches its socket).
    local unset=() name
    for name in $(compgen -e | grep -E '^(CLAUDE|AI_AGENT$|AGENT$|OPENCODE|CODEX|ANTIGRAVITY|AGY_)'); do unset+=(-u "$name"); done
    local run=(/usr/bin/env ${unset[@]+"${unset[@]}"} "${AGENT_ENV[@]}" /usr/bin/sandbox-exec -p "$NO_NETWORK" "$@")
    [ "$host" = screen ] && run=(/usr/bin/screen -S asides-e2e-$$ "${run[@]}")
    "$TMUX_BIN" -S "$WORK/tmux" new-session -d -s e2e -x 120 -y 30 -c "$REPO" "${run[@]}"
    says "$ready" shown || { shown; fail "$agent didn't start in $host"; }
    local session=""
    for _ in $(seq 1 40); do session=$(session_of "$agent" "$host"); [ -n "$session" ] && break; sleep 0.5; done
    check "$agent in $host: asides finds it" test -n "$session"
    "$CLI" send "$(aside_id padding)" --to "$session" > "$WORK/sent.txt" 2>&1 || cat "$WORK/sent.txt"
}
if [ -n "$E2E_AGENTS" ] && [ -n "$CLAUDE_BIN" ] && [ -n "$TMUX_BIN" ]; then
    for host in tmux screen; do
        [ "$host" = screen ] && [ ! -x /usr/bin/screen ] && continue
        rm -rf "$WORK/claude/projects"
        real_agent "$host" claude "for shortcuts|shift\+tab to cycle" "$CLAUDE_BIN"
        check "Claude Code in $host: the text, in its transcript" says "padding on the summary card" claude_said
        # Pasted on its own, the path becomes a picture in the message, beside the text.
        check "Claude Code in $host: the screenshot attached to it, as a picture" \
            grep -q '\[image/png\].*padding on the summary card\|padding on the summary card.*\[image/png\]' <<<"$(claude_said)"
        /usr/bin/screen -S asides-e2e-$$ -X quit 2>/dev/null || true
        "$TMUX_BIN" -S "$WORK/tmux" kill-server 2>/dev/null || true
    done
fi
if [ -n "$E2E_AGENTS" ] && [ -n "$CODEX_BIN" ] && [ -n "$TMUX_BIN" ]; then
    # Its background server isn't allowed in the sandbox.
    real_agent tmux codex "for shortcuts" "$CODEX_BIN" --no-daemon
    check "Codex in tmux: the text, in its rollout" says "padding on the summary card" codex_said
    # In the same message, where it was taken (mid-sentence here).
    check "Codex in tmux: with the screenshot's path, to read" \
        grep -q "$ASIDES_HOME/history/[^ ]*/images/1.png" <<<"$(codex_said | grep "padding on the summary card")"
    "$TMUX_BIN" -S "$WORK/tmux" kill-server 2>/dev/null || true
    pkill -9 -f "$WORK/codex/packages" 2>/dev/null || true
fi
if [ -n "$E2E_AGENTS" ] && [ -n "$AGY_BIN" ] && [ -n "$TMUX_BIN" ]; then
    agy_said() { /usr/bin/python3 -I -c 'import json, os, sys
path = sys.argv[1] + "/.gemini/antigravity-cli/history.jsonl"
if os.path.exists(path):
    for line in open(path):
        d = json.loads(line).get("display", "")
        if d: print(d.replace("\n", " "))' "$WORK/agy"; }
    for host in tmux screen; do
        [ "$host" = screen ] && [ ! -x /usr/bin/screen ] && continue
        rm -f "$WORK/agy/.gemini/antigravity-cli/history.jsonl"
        unset_agy=()
        for name in $(compgen -e | grep -E '^(CLAUDE|AI_AGENT$|AGENT$|OPENCODE|CODEX|ANTIGRAVITY|AGY_)'); do unset_agy+=(-u "$name"); done
        agy_run=(/usr/bin/env ${unset_agy[@]+"${unset_agy[@]}"} HOME="$WORK/agy" GEMINI_API_KEY=e2e-test-key
            GOOGLE_GEMINI_BASE_URL=http://127.0.0.1:9 /usr/bin/sandbox-exec -p "$NO_NETWORK" "$AGY_BIN")
        [ "$host" = screen ] && agy_run=(/usr/bin/screen -S asides-e2e-$$ "${agy_run[@]}")
        "$TMUX_BIN" -S "$WORK/tmux" new-session -d -s e2e -x 120 -y 35 -c "$REPO" "${agy_run[@]}"
        # First launch in a scratch HOME walks through the two-step onboarding screen.
        for _ in $(seq 1 60); do
            pane=$(shown)
            grep -q '? for shortcuts' <<<"$pane" && break
            if grep -qE 'Choose your color scheme|Do you trust' <<<"$pane"; then
                "$TMUX_BIN" -S "$WORK/tmux" send-keys -t e2e Enter
            elif grep -q 'Terms of Service' <<<"$pane"; then
                "$TMUX_BIN" -S "$WORK/tmux" send-keys -t e2e Down Right Enter
            fi
            sleep 0.5
        done
        says '\? for shortcuts' shown || { shown; fail "agy didn't start in $host"; }
        session=""
        for _ in $(seq 1 40); do session=$(session_of antigravity "$host"); [ -n "$session" ] && break; sleep 0.5; done
        check "Antigravity CLI in $host: asides finds it" test -n "$session"
        "$CLI" send "$(aside_id padding)" --to "$session" > "$WORK/sent.txt" 2>&1 || cat "$WORK/sent.txt"
        check "Antigravity CLI in $host: the text, in its history" says "padding on the summary card" agy_said
        check "Antigravity CLI in $host: the screenshot attached to it, as a picture" says "1 image\(s\)" shown
        /usr/bin/screen -S asides-e2e-$$ -X quit 2>/dev/null || true
        "$TMUX_BIN" -S "$WORK/tmux" kill-server 2>/dev/null || true
    done
fi
# New sessions, started by the app in WezTerm and kitty (E2E_APPS): Claude Code, from the app's
# environment, which the test gave it (its own settings, the API at a closed port, no other traffic).
if [ -n "$E2E_AGENTS" ] && [ -n "$CLAUDE_BIN" ] && [ -n "$E2E_APPS" ]; then
    check "the app has the agents' settings, not the user's" \
        grep -Eq "CLAUDE_CONFIG_DIR=$WORK/claude( |$)" <<<"$(ps eww -p "$(pgrep -x asides-app | head -1)")"
fi
# Sets a setting in the [agents] table.
set_agents() { # key, value
    /usr/bin/python3 -I -c 'import re, sys; path, key, value = sys.argv[1:]
text = open(path).read()
head = re.search(r"(?m)^\[agents\]\n", text)
if not head:
    text += "\n[agents]\n"
    head = re.search(r"(?m)^\[agents\]\n", text)
end = re.search(r"(?m)^\[", text[head.end():])
end = head.end() + end.start() if end else len(text)
table = re.sub(rf"(?m)^{key} = .*\n", "", text[head.end():end])
open(path, "w").write(text[:head.end()] + f"{key} = {value}\n" + table + text[end:])' "$CONFIG" "$1" "$2"
}
new_session() { # terminal, its program (stopped after)
    set_agents terminal "\"$1\""
    sleep 3
    rm -rf "$WORK/claude/projects"
    local id dir
    id=$(aside_id padding)
    dir=$(/usr/bin/python3 -I -c 'import sys, urllib.parse; print(urllib.parse.quote(sys.argv[1]))' "$REPO")
    open -g -a "$ASIDES_APP" "asides://new-session?id=$id&agent=claude&dir=$dir"
    check "$1: a new session of Claude Code, the aside its first message" says "padding on the summary card" claude_said
    # (kitty's listed, but takes no text without its remote control on in the user's kitty.conf.)
    check "$1: asides finds the session it started" grep -q "Claude Code (shop.* in $1" <<<"$("$CLI" sessions)"
    pkill -f "$2" || true
}
if [ -n "$E2E_AGENTS" ] && [ -n "$CLAUDE_BIN" ] && [ -d "$E2E_APPS/WezTerm.app" ]; then
    new_session WezTerm "$E2E_APPS/WezTerm.app/Contents/MacOS/wezterm-gui"
fi
if [ -n "$E2E_AGENTS" ] && [ -n "$CLAUDE_BIN" ] && [ -d "$E2E_APPS/kitty.app" ]; then
    new_session kitty "$E2E_APPS/kitty.app/Contents/MacOS/kitty"
fi

echo "Copying an aside"
# Each item on the clipboard, by its types.
pasteboard() { osascript -l JavaScript -e 'ObjC.import("AppKit"); const items = $.NSPasteboard.generalPasteboard.pasteboardItems
const out = []; for (let i = 0; i < items.count; i++) out.push(ObjC.deepUnwrap(items.objectAtIndex(i).types).join(" ")); out.join("\n")'; }
# History's Copy asks the app with this link.
open -g -a "$ASIDES_APP" "asides://copy?id=$MEASURED"
for _ in $(seq 1 40); do grep -q "Align it with the text above" <<<"$(pbpaste)" && break; sleep 0.25; done
check "its Markdown, for a terminal" grep -q "Align it with the text above" <<<"$(pbpaste)"
check "with its screenshots' paths" test "$(grep -c "^!\[Screenshot\]($ASIDES_HOME/history/" <<<"$(pbpaste)")" = 2
check "HTML and RTFD with the screenshots in them, then each screenshot as an image" \
    test "$(pasteboard)" = "$(printf 'public.utf8-plain-text public.html com.apple.flat-rtfd\npublic.png\npublic.png')"
set_config copy_asides 'true'
sleep 3
BEFORE=$(asides_count)
"$CLI" simulate "$FIX/en_bug.wav" --image "$FIX/screenshot.png" --at 6.5 >/dev/null
wait_aside $((BEFORE + 1)) "$WORK/copied.md"
for _ in $(seq 1 40); do grep -q "padding on the summary card" <<<"$(pbpaste)" && break; sleep 0.25; done
check "Copy each aside: an aside kept is on the clipboard" grep -q "padding on the summary card" <<<"$(pbpaste)"
check "with its screenshot" test "$(pasteboard)" = "$(printf 'public.utf8-plain-text public.html com.apple.flat-rtfd\npublic.png')"
set_config copy_asides 'false'

echo "The MCP server (asides mcp)"
MCP=$(printf '%s\n' \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"e2e"}}}' \
    '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
    '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_asides","arguments":{"count":20}}}' \
    '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_aside","arguments":{"id":"last"}}}' \
    '{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"list_asides","arguments":{"query":"după parola"}}}' \
    "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{\"name\":\"measure_image\",\"arguments\":{\"path\":\"$SHOT\",\"area\":{\"x\":100,\"y\":320,\"width\":240,\"height\":100}}}}" \
    | "$CLI" mcp)
check "it introduces itself" grep -q '"serverInfo":{"name":"asides"' <<<"$MCP"
check "four read-only tools" test "$(grep -o '"readOnlyHint":true' <<<"$MCP" | wc -l | tr -d ' ')" = 4
check "list_asides lists the history" grep -q 'Butonul de salvare' <<<"$MCP"
check "list_asides finds an aside by its words" grep -q 'Butonul de salvare' <<<"$(grep '"id":6' <<<"$MCP")"
check "get_aside sends the screenshots inline" grep -q '"type":"image"' <<<"$MCP"
check "measure_image measures" grep -q '200 px wide × 48 px high' <<<"$MCP"

echo "Status"
check "status says where asides go" grep -q "asides go to\|stay in the history" <<<"$("$CLI" status)"

echo "Quit"
"$CLI" quit >/dev/null
sleep 1
check "app quit" grep -q "not running" <<<"$("$CLI" status)"

echo
echo "Aside 4:"
sed 's/^/    /' "$WORK/4.md"
echo "All end-to-end checks passed."
