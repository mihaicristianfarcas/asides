# Contributing

Fixes, docs and features are welcome. For anything bigger than a fix, open an issue first. Read
[ARCHITECTURE.md](ARCHITECTURE.md) before changing the app.

## Set up

macOS 26+, recent stable Rust, the Xcode Command Line Tools and CMake (`brew install cmake`).

```bash
git clone https://github.com/mihaicristianfarcas/asides && cd asides
make cert        # once, only without an Apple Development or Developer ID certificate
make install     # build, sign and install asides.app and the asides command
make fixtures    # once: test audio from the macOS voices
```

- `make install` signs with the best identity it finds (`scripts/signing-identity.sh`). A stable
  identity keeps the microphone permission across rebuilds; ad hoc, macOS asks every time.
  `make cert` creates a self-signed one in your login keychain (it asks for your password).
- `make fixtures` needs the voice "Ioana" (System Settings → Accessibility → Spoken Content →
  Manage Voices…). The files are gitignored: macOS voices may not be redistributed.
- `make test-speech` and `make e2e` need large-v3-turbo: `asides download large-v3-turbo`.

### Windows

Windows 11 (a VM works: UTM runs Windows 11 for Arm on a Mac), stable Rust's MSVC
toolchain, Visual Studio 2022's Build Tools (C++, the Windows SDK; on Arm64 also its Clang), CMake,
LLVM (`winget install LLVM.LLVM`, for whisper.cpp's bindings) and, on Arm64, Ninja. ggml refuses
MSVC on Arm64, so there whisper.cpp is built with clang-cl:

```powershell
$env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin'; $env:Path += ";$env:LIBCLANG_PATH"
# Arm64 only:
$env:CMAKE_GENERATOR_aarch64_pc_windows_msvc = 'Ninja'
$env:CC_aarch64_pc_windows_msvc = 'clang-cl'; $env:CXX_aarch64_pc_windows_msvc = 'clang-cl'
$env:CXXFLAGS_aarch64_pc_windows_msvc = '/EHsc'
cargo build -p asides-app -p asides-overlay -p asides-cli --features asides-app/dev-hooks
target\debug\asides-app.exe
```

`scripts\package-windows.ps1` builds the zip and the installer (Inno Setup 6) in `dist\`. Over SSH
there's no desktop: run the app, and anything that types into a console, in the signed-in user's
session (a scheduled task does), and read output as code points (SSH's PowerShell prints in the OEM
code page).

### Linux

Stable Rust, a C++ compiler, CMake, clang, and the headers (Debian and Ubuntu; a VM works, Lima runs
them on a Mac):

```bash
sudo apt install build-essential clang cmake pkg-config libclang-dev libasound2-dev libfontconfig-dev \
  libfreetype-dev libssl-dev libwayland-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
cargo build -p asides-app -p asides-overlay -p asides-cli -p asides-keys --features asides-app/dev-hooks
sudo setcap cap_sys_ptrace+ep target/debug/asides-keys  # if /proc/sys/kernel/yama/ptrace_scope isn't 0
target/debug/asides-app
```

Debug builds compile shaders slowly under Mesa's software driver: in a VM use `--release`.

`scripts/package-linux.sh` builds the archive, the `.deb` and the `.rpm` in `dist/` (Ubuntu 22.04 for
the oldest glibc; `dpkg-deb` and `rpmbuild` if present). `scripts/e2e-linux.sh` is `make e2e` on Linux,
on a headless GNOME Shell. To drive a desktop in a VM: `gnome-shell --headless --virtual-monitor
1280x800` with Mutter's RemoteDesktop D-Bus API for real input (and hot corners off:
their barriers eat motion; the Shell deadlocks starting Xwayland unless an `LD_PRELOAD` stub of
libpulse's `pa_client_conf_load` passes on `false` for X11; if it hangs anyway, every X client waits,
and tests fail as if asides had; two `--virtual-monitor`s and DisplayConfig's `ApplyMonitorsConfig`
change monitors under a running asides), or `kwin_wayland --virtual --xwayland` with its fake-input
protocol (allowed by a desktop entry naming it in `X-KDE-Wayland-Interfaces`, or
`KWIN_WAYLAND_NO_PERMISSION_CHECKS=1`; KWin 5's Xwayland needs `-shm`, and KWin 6.8 without OpenGL
crashes taking a screenshot: `sudo modprobe vgem` gives it OpenGL, with `NODEVICE_SELECT=1` for
asides), or Xvfb, a window manager and xdotool. `scripts/smoke-linux.sh` checks an installed package.

## Before a pull request

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --features asides-app/dev-hooks -- -D warnings
make test
make e2e          # if CLI or app behavior changed
```

CI runs formatting, clippy, the unit tests and the bundle, and on Windows and Linux clippy, the unit
tests and the package. `main` only takes pull requests that pass it.

## Development loop

| You changed | Check it with |
|---|---|
| `asides-core` | `cargo test -p asides-core` |
| the CLI | `cargo run -p asides-cli -- status` (and the rest) |
| `asides mcp` | JSON-RPC lines into `cargo run -p asides-cli -- mcp` (below), then in an agent |
| finding sessions | `asides sessions`, or `cargo test -p asides-core discovers -- --ignored --nocapture` |
| sending | a dev-hooks build (`make install FEATURES=dev-hooks`), an agent of your own in a scratch repo, `asides simulate <wav> --image <png> --to <pid>`; read the agent's transcript |
| the asides window | `ASIDES_WINDOW_CAPTURE=<dir> target/debug/asides-overlay --window` captures every page, dark and light, at its first size and widths (not `window.json`'s), long ones screen by screen (a few seconds on screen; `ASIDES_WINDOW_PAGE` alone, `ASIDES_WINDOW_RECORD=<seconds>` as `.mov`s on a Mac, to watch Help's demonstrations play; `ASIDES_HELP_AT=<ms>` holds them at that moment; `ASIDES_WINDOW_QUIET` leaves the keyboard where it is and captures the window by its number, its glass gray); `HOME` (settings of your own), `ASIDES_HOME` (a history of your own), `ASIDES_WINDOW_PAGE`, `ASIDES_WINDOW_ASIDE`, `ASIDES_WINDOW_APPEARANCE`, `ASIDES_WINDOW_OPEN` (a select's id, opened), `ASIDES_WINDOW_SETUP` (setup's step, with page `setup`), `ASIDES_WINDOW_FOCUS` (a key recording, a field focused, or `edit`: the aside in Edit, for posted keys), `ASIDES_WINDOW_REPLAY=<steps.json>` (a replay's key, mouse and scroll steps in the window, captures beside it, by the window's number with `ASIDES_WINDOW_QUIET`; it quits after, and sends the app nothing) |
| the overlay | a replay (below) |
| the app | `make install`, then use it (it quits and replaces the running asides); dev-hooks builds open setup only with `ASIDES_SETUP=1` |

```bash
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"me","version":"1"}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_aside","arguments":{}}}' \
  | cargo run -q -p asides-cli -- mcp
```

- **The app's output** goes to `~/Library/Logs/asides/asides.log` (`asides log`), the overlay's
  and the window's too, with panics, slow or stuck main threads and the clock spinning. Run from a
  terminal, a process prints there instead. `{"stall": 3000}` in a replay holds the overlay's main
  thread, for the watchdog.
- **Real agents** cost a model call: start yours in a scratch repo with a first message that keeps
  it small ("reply in one line, don't run tools"). Claude Code asks to trust a new folder first.
  Start terminals from the Dock: one launched from inside an agent's session hands its markers
  (`CLAUDE_CODE_CHILD_SESSION`…) to every shell, and Claude Code then stops saving transcripts.
- **A release installed too** has the same bundle ID. The CLI talks to the app it ships in (or
  `ASIDES_APP`); opened from Spotlight, either may start. Quit the one you're not testing.
- **Updates** are off in builds that aren't notarized (`make install`'s). To try one on a copy of a
  release: `ASIDES_UPDATE_FEED=file:///…/appcast.json` points it at a feed of your own, and
  `ASIDES_UPDATE_UNNOTARIZED=1` lets a build of yours update (to a notarized release only).

## Tests

| Layer | Command | Covers |
|---|---|---|
| Unit | `make test` | history, sessions, delivery plans, messages, links, config, measuring, the overlay session, its rendering, the MCP server, updates (the feed, `Flow`, the swap script) |
| Speech | `make test-speech` | transcribing the fixtures, a real model download |
| End-to-end | `make e2e` | a dev-hooks build driven through the CLI with a history of its own: recordings, scripted sessions, Wispr Flow, sending to a stand-in agent (Diri, else Terminal, then tmux, screen, Zellij and Neovim where installed, without windows; `ZELLIJ=<path>` for one elsewhere; `E2E_APPS=<folder>` (not a temporary one) adds WezTerm and kitty from it, on screen; `E2E_AGENTS=1`, real Claude Code and Codex in tmux and screen, and new sessions in those apps, with settings of their own and no network, checked by their transcripts), copying, `asides mcp`. Restores your config and clipboard. |
| Overlay | replays (below) | the real windows, driven by AppKit events, captured to PNGs |
| Manual | checklist (below) | what a script can't do |

**Voice models.** Recordings (`<name>.wav`, 16 kHz mono) beside what was said (`<name>.txt`):

```bash
ASIDES_BENCH=~/bench ASIDES_BENCH_MODELS="small.en=$M/ggml-small.en-q5_1.bin,large-v3-turbo=$M/ggml-large-v3-turbo-q5_0.bin" \
  cargo test --release -p asides-app compares_models -- --ignored --nocapture
```

**Images.** Each writes files to look at:

| Command | Writes |
|---|---|
| `ASIDES_OVERLAY_DUMP=/tmp/o cargo test -p asides-overlay renders_annotations` | `session.png`, the image an aside gets |
| `ASIDES_CAPTURE_DUMP=/tmp/f cargo test -p asides-app dumps_a_freeze -- --ignored` | a freeze's pixels in sRGB (RGBA; needs Screen Recording) |
| `ASIDES_ICON_DUMP=/tmp/i cargo test -p asides-app icons` | the menu-bar icons (RGBA) |
| `asides simulate-measure shot.png script.json` | a scripted session on a screenshot (dev-hooks build; actions in `overlay::Action`) |

**Replays.** `target/debug/asides-overlay <dir>` runs the real overlay on a session directory:
`session.json` (`helper::Spec`) with a screen whose `pixels` file is raw RGBA, `windowed` for a
small window, and `replay` with mouse and key steps and `capture`s (see `replay.rs`;
`"toolbar": true` for the pill's window; `ASIDES_WINDOW_APPEARANCE=light` or `dark` for one look, as
for the window). Replays send events straight to GPUI's view; to check
the real input path, run the overlay through the app (`launchctl setenv ASIDES_OVERLAY <binary>`)
and create `asides-overlay-debug` in `getconf DARWIN_USER_TEMP_DIR`: keys and focus changes are
logged to `asides-overlay-debug.log` there.

## Manual QA checklist

Run what your change touches, and say in the pull request what you tried.

- [ ] **First launch** (`onboarded` false in `state.json`; after `tccutil reset Microphone
  io.github.mihaicristianfarcas.asides`): setup opens; each **Allow…** shows macOS's prompt naming
  asides, then **Allowed**; the download shows its progress; the Pins step's choice shows in
  Settings → Pins; **Skip** leaves the defaults and nothing downloads; reopened mid-way, it goes on
  at the step it was at.
- [ ] **Open at login**: General's switch and setup's (Shortcuts step) add asides to System Settings
  → General → Login Items (macOS notifies) and take it out; changed there, the switch follows when
  you come back; turned off there, the row offers **Open System Settings…**; after logging out and
  in, asides is in the menu bar.
- [ ] **Menu bar**: the mark alone (dot recording, dots busy, `[n]` sent, `!` error); the menu has
  the status, Open asides, Open Live, Copy the Last Aside, four switches, History…, Settings…,
  Report a Problem… (GitHub's bug form in the browser, the version and system filled in), Quit.
- [ ] **Opening**: `⌃⌥Space` freezes every screen at once, the pill below the menu bar and notch,
  naming the session; the mic red with a model, crossed out (click downloads) without.
- [ ] **Pins**: click pins, drag pins an area, a pin's number opens its card, `⏎` closes it then
  sends; in a card Space types, held it talks. In its field (and a clip's tooltip's), `⇧⏎` starts a
  line (the card grows, then scrolls), `↑` `↓` go through its rows, `⌥←` `⌥→` a word (Ctrl on
  Windows and Linux), Home and End (`⌘←` `⌘→`) the row's ends, with `⇧` they select; a double click
  selects a word, three the line; on Linux with IBus (`XMODIFIERS=@im=ibus`), `⇧⏎` still breaks the
  line.
- [ ] **Pill**: `Tab` switches the session, the toast under the pill without a jump; pointing at the
  name opens its list (it closes as the pointer leaves), showing sessions (unreachable dimmed), New
  session in… (Choose Folder… above everything, frozen and live) and History only; dragging moves
  it and it stays; `M`, `D`, `S` switch tools. Low on the screen, its list and keys open above it:
  frame by frame, the pill doesn't move, its glass stays blurred, and nothing smears (the keys'
  first opening live).
- [ ] **Notes by the pill**: frozen and live, pointing at a button shows its name under the pill
  (above it in the lower half of the screen), on the pill's glass; a toast and an error (a clip that
  can't start) show there too. Live, clicks just under the pill reach the app there, the notes
  follow the pill once it's dragged, and never cover it, its list or its keys.
- [ ] **Mic**: click mutes and unmutes; muted, Space held talks, and each new pin opens its card;
  the setting off opens muted. The card's pencil and ruler pick Draw and Measure.
- [ ] **Live**: `⌃⌥P` leaves the pill only, unmoved, and the app takes keys and clicks; again
  freezes (no pill in the screenshot); `⌃⌥Space` sends from live; closed, `⌃⌥P` opens live.
- [ ] **Glass**: every surface shows what's behind it blurred, over light and dark; setup reads
  clearly over a page of text.
- [ ] **Sending**, each of Claude Code, Codex, OpenCode in each of Terminal, Ghostty, iTerm,
  WezTerm, kitty (remote control on), Diri, and tmux in Warp or VS Code: the Automation prompt the
  first time (Terminal, Ghostty, iTerm); the message with screenshots attached where taken (none with
  nothing marked); queued while the agent works; the clipboard restored; a gone session reported,
  the aside in History. The pill names each session as its agent titled it.
- [ ] **New session in…** in Terminal, Ghostty, iTerm, WezTerm, kitty and Diri, in bash, zsh and
  fish; Cursor CLI, Gemini CLI and Kiro CLI start with the aside too.
- [ ] **Copying**: History's Copy, Copy the Last Aside, and Copy Each Aside (sent, saved, a send
  that failed) put the aside on the clipboard once it's typed in: Notes, Mail and TextEdit paste
  what was said with each screenshot where it was taken; Slack, Discord and WhatsApp (in a draft)
  take the screenshots and the text; Terminal pastes the Markdown with their paths.
- [ ] **Closing**: `Esc` (twice with something done) or × sends nothing; the previous app gets the
  keyboard back with no gray frame.
- [ ] **asides window**: History actions; search (`⌘F` and `⌘K`, `↓` to the list, `Esc` clears);
  `⌘1`–`⌘6` with a sidebar row focused take its ring to the page's row; Edit
  (lines, arrows, `⌘Z`, problems by line, `⌘S`, Discard); Sessions matches `asides sessions`;
  every setting writes `config.toml` and takes effect (a key already in use names its other
  action); Help's demonstrations play smoothly and loop, keys shown as set; light and dark.
- [ ] **Keyboard**: in the window, `Tab` and `⇧Tab` reach every control, the ring only after a key
  (a click hides it), the arrows in the sidebar, lists, selects and segments, `⌘1`–`⌘6`, `⌘⌫` in
  History; frozen, a pin's number opens its card and `Tab` the next, the right-click menu and `W`'s
  list take the arrows and `⏎`, `⇧⌘M` mutes, `⌘⌫` starts over.
- [ ] **Wispr Flow**: a dictation while frozen joins the aside; elsewhere, nothing.
- [ ] **Kiosk**: while frozen, no Dock, menu bar, `⌘Tab`, Mission Control or spaces; Force Quit
  works.
- [ ] **Measuring**: distances, holds, guides, snapping, tolerance, units, copying, `R`.
- [ ] **Follow-ups**: after an aside with pins, `R` shows them hollow where they were; pointing at
  one names it, a click pins what's there now (**Follow-up to:** in the aside), `⌫` gives it back.
- [ ] **Looking again**: `asides look 1` soon after an aside answers with only the pin's window
  (on a Mac, even covered), the menu bar's eye; refused while asides is open, once the setting's
  minutes are over, and with Never.
- [ ] **Clips**: live, the pill's camera turns red; clicks that change the screen, an animation, a
  flash, then its square: the aside's pictures show each screen it settled on, the animation and
  the flash (said to be one), numbered and timed, with readable text; `K` frozen goes live and records; freezing,
  sending and closing end it; another app coming to the front starts it over on that one. Started
  on the desktop (nothing open in Finder), it's the whole screen under the pointer, never the pill,
  and stays so as apps come to the front; the desktop coming to the front leaves an app's clip be.
- [ ] **A pin's clip**: a pin's camera (or `⌘K` in its card) goes live with a thin red line just
  around its area (an element's or a drawing's with a little room); the aside's pictures show only
  that area, sharp, right after the pin, never the line or the tooltip; freezing ends it, and the
  line goes.
- [ ] **A pin's clip's tooltip**: under the line (above it near the bottom of the screen, inside a
  full-screen area), on one line: the time going on, then its field, microphone and buttons as tall
  as each other and touching, each button's name in a note under the tooltip (the pill's, the
  card's too) while the pointer is on it, changing without a gap from one button to the next and
  gone once the pointer leaves; clicks on Stop and the microphone leave the keyboard
  with your app (its window stays active); a click on the field takes it (your app stays in front,
  its menu bar too), `⏎` or `Esc` gives it back and you type in your app again; a click back in
  your app does too. **Stop** (the square) stays live, the toast says the clip is in the aside;
  **Stop and Freeze** (the snowflake) freezes again; **Discard** (the trash) is back on the same
  frozen screen, its pins as they were (what was typed in the tooltip in its pin), and nothing of
  the clip is in the aside. On a pin's card, the field and its buttons are as
  tall as each other too. What's typed (and said with its microphone) is in the pin's block, the
  clip right after; the pin's card's text shows in the field first. Sending, `⌃⌥P` and the minute
  running out end it too, with what was typed.
- [ ] **Several displays**: each freezes; the pill opens on the one with the pointer.
- [ ] **Frame by frame** (`screencapture -v`): no stale frame or flash opening, toggling, closing.
- [ ] **Updates** (a release installed, a newer one published): the sidebar offers it; **Restart
  to update** reopens asides on it, with its window if it was open, and **What's new**.
- [ ] **Windows**: the installer installs and opens asides, and `asides` works in a new terminal;
  `[a]` in the notification area, its menu; `Ctrl+Alt+Space` freezes every monitor at its own
  scale and takes the keyboard without a click; the Windows key and `Alt+Tab` held back while
  frozen; the pill out of a freeze taken live, and still there after a click on it and then on a
  screen; talking (Settings' microphone switch off asks there);
  sending to Claude Code and Codex in Windows Terminal, VS Code's terminal and a console, and in
  WSL (a Windows Terminal tab, a console window, tmux there; the screenshot attached), and a new
  session in each terminal setting; the asides window's acrylic, light and dark; uninstalling
  removes the PATH entry and the `asides://` links.
- [ ] **Linux** (a real computer with a GPU; GNOME on Wayland, KDE on Wayland, and X11): the package
  installs and the launcher opens asides; `[a]` where the panel shows status icons; `Ctrl+Alt+Space`
  freezes every monitor at its scale and takes the keyboard without a click (GNOME's first screenshot
  prompt once); `M` and `D` work at once, and typing in a card; typing returns to the app after; the
  pill out of a freeze taken live; talking, the pill's microphone rising and falling with the voice;
  Allow… in setup asks for the password where `ptrace_scope` needs it; sending to Claude Code and
  Codex in the desktop's terminal, tmux and Konsole, and a new session; opening at login.

## Common changes

- **A setting**: a field in `Config` (`config.rs`); read it in the app; add it
  to its page in the window (`window.rs`) and [guide/settings.md](guide/settings.md).
- **A menu item**: keep the menu short. A `MenuAction` in `tray.rs`, handled in `App::on_menu`;
  escape `&` in dynamic text with `menu_text`.
- **A CLI command**: a `Command` in `asides-cli/src/main.rs`; if it needs the app, a `Link` in
  `link.rs` (with a round-trip test) handled in `App::handle_link`; replies through `state.json`
  or the history.
- **An MCP tool**: `tools()` and `call_tool` in `mcp.rs`. Read-only (`readOnlyHint`), stdout for
  JSON-RPC only. Cover it in the e2e test.
- **An agent or terminal app**: an agent is a row in `agents.rs` (how its process looks, which of
  its runs aren't sessions, how a new one starts with a message), checked against its own build:
  install it in a scratch folder (`npm install --prefix`, `uv tool install` with `UV_TOOL_DIR`),
  run it in a pty with a scratch `HOME`, and read `ps` and its `--help`. An app is a `Host` in
  `sessions.rs` and a plan in `deliver.rs`. Measure what the agent records (multi-line, while busy,
  images by Ctrl+V and by path), or for a multiplexer what a program in it reads (a stand-in that
  turns bracketed paste on and logs each byte), before writing the plan, and note the results in
  `deliver.rs`'s module docs.
- **A voice model**: `MODELS` in `models.rs`, with the exact size and SHA-256 from Hugging Face.
- **The icon**: `swift scripts/make-icon.swift` writes `packaging/asides.icns` and Windows'
  `packaging/asides.ico`. The same mark is in
  `icons.rs`, `docs/favicon.svg` and `docs/index.html`: change them together, then
  `python3 scripts/make-og.py`.
- **The sounds**: `uv run scripts/make-sounds.py` writes `crates/asides-app/sounds/`, embedded in
  the app (`macos::Sound`). Keep each as loud as the one it replaces, starting at once, under a second.
- **The message format**: `markdown.rs` and `inspect.rs` with their tests, the e2e expectations and
  the example in [guide/using.md](guide/using.md).
- **A tool or key on the screen**: logic in `asides-core/src/overlay.rs` (with a test, and an
  `Action` for scripts); a default in `OverlayKeys`; routed in `asides-overlay/src/ui.rs`, drawn in
  `ScreenView::render` (and `export.rs` if it's in the image). Add it to the keys sheet, the Keys
  page (`KEY_GROUPS`) and [guide/using.md](guide/using.md). Check it with a replay.
- **A control in the window**: give it a focus handle (`controls::focus_handle`, or `focusable` in
  `window.rs`), its ring when `controls::ringed`, the arrows through `controls::arrow_step`, and
  keep a click on a button from taking the keyboard (as `controls::keep_focus` does). Check Tab reaches it with
  `ASIDES_WINDOW_REPLAY` (`{"press": "tab"}` steps).
- **Something the overlay asks the app**: a `helper::Event` (and a `Command` for the answer),
  handled in `App::on_overlay`. The overlay never needs a permission itself.

## Style

- `rustfmt` (120 columns) and clippy with warnings as errors.
- Logic that doesn't need macOS goes in `asides-core`, where it's unit-tested.
- Comments explain why. Match the surrounding code.
- Errors reach users: say what happened and what to do. No `unwrap()` on user data, files or the
  system.
- Add dependencies sparingly.

## Commits and pull requests

Focused pull requests; each commit builds and passes tests. Imperative subjects ("Add …", "Fix …")
under about 72 characters, and a body that explains why. Fill in the pull request template.

## Releasing (maintainers)

A release is made by [its workflow](.github/workflows/release.yml), from the commit that sets a new
version, as Helio's is:

1. Set the version in `Cargo.toml` (`[workspace.package]`; `cargo check` updates `Cargo.lock`), and
   write `packaging/notes/<version>.md` (Markdown, what changes for people: the app's What's New
   shows them).
2. Merge that into `main`. Each system builds on its own runner, with no secrets, and is signed on
   another that builds nothing. Then the website's downloads go up (`scripts/publish-downloads.sh`),
   then the release `v<version>` with the update feed (`scripts/make-feed.py`), from which installed
   copies update.
3. Merge the pull request the workflow opens: it brings the Homebrew cask and Arch's PKGBUILD to the
   new version.

To check everything but publishing, run it by hand on `main` (`gh workflow run release.yml`): with no
new version it builds and signs, and leaves the files as the run's artifacts. A pull request that
changes how a release is made builds everything too, with no secrets.

| Signs | With | Secrets |
|---|---|---|
| macOS: the app and the disk image | Developer ID, notarized and stapled (`scripts/notarize-macos.sh`) | `MACOS_CERTIFICATE_P12` (base64), `MACOS_CERTIFICATE_PASSWORD`, `APPLE_API_KEY`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER` |
| Windows: the programs, the installer and its uninstaller | Certum's open-source certificate, in its cloud, through [ssign](https://crates.io/crates/ssign) | `CERTUM_EMAIL`, `CERTUM_OTP` (the account's TOTP seed) |
| Every file, a `.minisig` beside it | The release key (minisign), whose public half is `packaging/release-signing.pub` | `MINISIGN_SECRET_KEY` (the key file), `MINISIGN_PASSWORD` |

These are the environment `release`'s, which only `main` can read. The website's downloads use the
repository's `CLOUDFLARE_API_TOKEN` (a Worker serves files of 25 MiB at most: the job fails above
that).

Windows copies install an update only if the release key signed it and its publisher is theirs. So
keep the key and its password outside GitHub too, and know that a new key, or a certificate with
another subject, stops copies already out there from updating themselves: they'd need the new version
installed by hand.

## The website

`docs/` is https://asides.mihaicristian.dev: one static `index.html`, no build step
(`python3 -m http.server -d docs` to preview). Pushes to `main` that change `docs/` deploy it;
`make publish-site` deploys by hand. Its opening is the page itself with asides open over it: the
script at its end plays each step at its word, and without motion or JavaScript shows the last frame.
Its figures (a frozen screen with a pill to try, pins and a card, a clip that plays, the message an
agent gets) are HTML in the overlay's shapes and colors (`faces.rs`), as Help's demonstrations are, on a painting
(`rose-cloud.webp`, Henri-Edmond Cross, public domain): when the overlay's look changes, change them
too. Text sizes come from the `--text-*` values on `:root`: don't add another. The share image, also
the README's picture, is the opening's last frame, the hero alone (`make-og.py`'s `STYLE`): after
changing the opening, run `python3 scripts/make-og.py` (needs Firefox). There's one `og.png`, the
latest.

The page repeats the main shortcut, requirements and install steps from the README: update both.

## Reporting bugs

[Open an issue](https://github.com/mihaicristianfarcas/asides/issues/new/choose) and choose a form:

- **Bug report**: what happened, on which system, with what `asides status` and `asides log` print.
  asides' **Report a Problem…** (in the menu bar menu, and at the bottom of Help) opens it with the
  version and system filled in.
  asides can hold private things: share only what's relevant.
- **Tester report**: you tried asides and want to say how it went. It takes under two minutes, and
  "it worked" is as useful as "it didn't".

Questions go to
[Discussions](https://github.com/mihaicristianfarcas/asides/discussions/categories/q-a).
Security problems go privately instead: see [SECURITY.md](SECURITY.md).

By contributing, you agree your contributions are dual licensed under MIT and Apache-2.0.
