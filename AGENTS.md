# AGENTS.md

Instructions for coding agents working in this repository. Read [ARCHITECTURE.md](ARCHITECTURE.md)
before changing the app; [CONTRIBUTING.md](CONTRIBUTING.md) has the workflow, and
[guide/using.md](guide/using.md) what users see.

## The project

asides is a macOS menu-bar app plus a CLI, and runs on Windows and Linux too (ARCHITECTURE.md's "On
Windows" and "On Linux"). `⌃⌥Space` freezes every screen under a pill; the user
pins elements, measures, draws and talks; `⌃⌥Space` again types it all, transcribed locally and
verbatim by whisper.cpp, into a coding agent's session (23 agents: `agents.rs`) in Terminal, iTerm,
Ghostty, WezTerm or Diri, or tmux, Zellij or screen in any app, as the user's
own message with screenshots. `⌃⌥P` goes live and freezes again (one aside, many freezes). Every
aside is kept in `~/.asides/history`. It works on anything on screen: web-only and CleanShot-only
features are out of scope. Why it works this way: ARCHITECTURE.md's design decisions.

A Rust workspace:
- `crates/asides-core`: platform-independent logic.
- `crates/asides-cli`: the `asides` binary.
- `crates/asides-app`: the menu-bar app (binary `asides-app`, bundled as `asides.app`).
- `crates/asides-overlay`: the overlay, the pill, the frozen screens and the asides window (binary
  `asides-overlay`, GPUI), bundled beside the app's binary. Any new UI is GPUI.
- `crates/asides-keys`: Linux's helper that types into a pty (binary `asides-keys`), alone so it alone
  can hold a capability.
- `third_party/gpui`: GPUI, patched for Linux (`PATCHES.md`).

## Commands

| Task | Command |
|---|---|
| Format | `cargo fmt --all` |
| Lint (must be clean) | `cargo clippy --workspace --all-targets --features asides-app/dev-hooks -- -D warnings` |
| Unit tests | `make test` (= `cargo test --workspace`) |
| End-to-end | `make e2e` (needs fixtures and the model; see below) |
| Overlay image | `ASIDES_OVERLAY_DUMP=<dir> cargo test -p asides-overlay renders_annotations` (writes `session.png`) |
| Overlay windows | `target/debug/asides-overlay <session dir>` with `windowed` and `replay` (see CONTRIBUTING.md) |
| Speech tests | `make test-speech` (needs the model; also downloads 190 MB) |
| Install | `make install` |
| Test fixtures | `make fixtures` (needs the macOS voice "Ioana") |
| Share image, README picture | `python3 scripts/make-og.py` (renders `docs/og.png`, the website's hero as its opening ends; needs Firefox) |
| App icon | `swift scripts/make-icon.swift` (writes `packaging/asides.icns` and `asides.ico`) |
| Windows package | `scripts\package-windows.ps1`, on Windows (zip and installer in `dist\`) |
| Linux package | `scripts/package-linux.sh`, on Linux (archive, `.deb` and `.rpm` in `dist/`) |
| End-to-end on Linux | `scripts/e2e-linux.sh` (headless GNOME Shell; see CONTRIBUTING.md) |
| Sounds | `uv run scripts/make-sounds.py` (writes `crates/asides-app/sounds/`) |
| Release | merging a new version into `main` (only when the maintainer asks; see Rules, and CONTRIBUTING.md) |
| Deploy the website | pushes to `main` deploy it; `make publish-site` by hand (only when the maintainer asks) |

Run format, lint and unit tests after every change. Run `make e2e` when CLI or app behavior
changes.

## Rules

- **Never poll.** Wait on events (input, AppKit and NSWorkspace notifications, FSEvents through
  `asides_core::watch`, kqueue, a child ending, a channel) or sleep until the exact deadline. A
  timer only where nothing says, with a comment saying why.
- **Follow the invariants in ARCHITECTURE.md.** The ones most often at risk:
  - `asides-core` has no macOS dependencies
  - AppKit, tray and menu code runs on the main thread only
  - only the worker thread creates asides in the history
  - an aside is typed in as the user would: nothing installed in the agents, nothing listening
  - never into a session the user didn't choose (tests send `--to` a session of their own)
  - transcripts are verbatim: no prompts, no post-processing
- **Never commit** `.asides/` (old notes and voice recordings), `tests/fixtures/`
  (generated with macOS voices, which may not be redistributed), `target/` or `dist/`. They're
  gitignored; keep them that way.
- **Never edit the user's history** in `~/.asides` (or old notes in a repo's `.asides/`). Tests use
  a history of their own (`ASIDES_HOME`; the app gets it with `launchctl setenv`, unset after).
- **Never send to the user's own agent sessions** while testing: start sessions of your own in a
  scratch repo and send `--to` them.
- **Release only when the maintainer asks.** Merging a new version into `main` publishes it,
  signed, to every installed copy (`.github/workflows/release.yml`). Don't set a new version, or run
  that workflow on `main` (it uses the signing secrets), unless asked.
- **Don't run `make cert`** unless asked. It changes the login keychain and prompts for a password.
- **Keep the stable signing.** `make bundle` picks the identity with `scripts/signing-identity.sh`
  and signs with the hardened runtime. Don't fall back to ad hoc (the microphone permission would
  reset every build), and add an entitlement for any new capability.
- **Check `asides status` before `make install` or `make e2e`.** If it says open, recording,
  transcribing or sending, the user is in the middle of something: don't reinstall.
- **Tell the user what `make install` and `make e2e` did.** Both quit the running asides and
  replace the installed app, and `make e2e` installs a test build with dev hooks. Afterwards run
  `make install` to restore a normal build, and tell the user to run `asides` again.
- **Know what `make e2e` uses.** It sets the model to large-v3-turbo (the fixtures are English and
  Romanian), which must be in `~/Library/Application Support/asides/models/` (`asides download
  large-v3-turbo`). It keeps its asides in a temporary history, sends only to a stand-in agent of
  its own (in Diri, or Terminal without Diri; then in tmux, screen, Zellij and Neovim where
  installed, without windows; with `E2E_APPS`, in WezTerm and kitty on screen), and puts back the
  user's settings and clipboard. `E2E_AGENTS=1` adds real Claude Code and Codex, with settings of
  their own in the test's folder and no network, checked by what their transcripts recorded.
- **Keep binary names unique ignoring case** (case-insensitive APFS): the CLI is `asides`, the
  app's `asides-app`. `pkill -x asides` would also stop the agents' `asides mcp` servers.
- **Don't add permissions** without the maintainer's agreement. Freezing the screen uses Screen
  Recording (asked on first use) and Accessibility (with `identify_elements`, on by default; pins
  work without it); talking over the live screen must keep working without either. Sending uses
  Automation for Terminal, Ghostty and iTerm (asked the first time asides types into or opens a session
  there); Diri needs none. Input Monitoring is not used.
- **Keep the docs in sync, and short.** User-facing behavior goes in `guide/` (the README is only a
  pitch, install and links), structure and invariants in ARCHITECTURE.md, workflow in
  CONTRIBUTING.md. The website (`docs/index.html`) repeats the main shortcut, requirements and install
  steps. When the overlay's look changes, change the website's figures (HTML, in `faces.rs`'s
  shapes and colors); Help draws the overlay's own pieces, so it follows by itself.
  What asides protects, the updater's checks included, goes in SECURITY.md.
- **Claim only what's been seen.** guide/tested.md says where asides was checked and how: add a row
  when you test on a new system, agent or terminal, and name how. The README and the website name a
  system, an agent or a number only if that page backs it, and say "untested" where it doesn't.

## What you can and can't verify

**You can:**
- run all the automated tests
- drive the installed app through the CLI with `asides simulate <wav> [--image FILE --at SECONDS] [--to SESSION]` (dev-hooks builds only; `make e2e` sets this up)
- run frozen sessions on an image with `asides simulate-measure <png> <script.json> [--to SESSION]`
  (`"live"` and `"freeze"` steps for several freezes, `"restore"` (each press) and `{"again": …}`
  for follow-ups, `"undo"` and `"redo"`, `{"clip": true}` for a clip of the real screen, `{"clip_of": 1}` of pin 1's area) (dev-hooks builds), and look at the image it
  adds with `ASIDES_OVERLAY_DUMP`
- list the sessions (`asides sessions`), start agents of your own in a scratch repo (Diri's
  `dirijor session spawn`, or Terminal and Ghostty through AppleScript from your terminal) and send
  them asides (`--to`), reading what each agent recorded (Claude Code's transcript in
  `~/.claude/projects`, Codex's rollout in `~/.codex/sessions`, OpenCode's database, read-only)
- run the real overlay windows on a screenshot in a small window, play mouse and key steps in them
  (`replay`: AppKit events into GPUI's view), and capture them to PNGs to look at
  (`screencapture -l`, when your terminal has Screen Recording). Keep the window small and the run
  short: it's on the user's screen
- open the asides window on a history of your own and capture each part (CONTRIBUTING.md), or
  record a page to watch Help's demonstrations play (`ASIDES_WINDOW_RECORD`), or hold them at a
  moment (`ASIDES_HELP_AT=<ms>`); `ASIDES_WINDOW_QUIET` captures without taking the keyboard
- measure screenshots with `asides measure <png> X,Y` (or `X,Y,W,H`)
- render the menu-bar icons to inspect them: `ASIDES_ICON_DUMP=<dir> cargo test -p asides-app icons` writes RGBA dumps you can convert to PNG
- read `~/Library/Application Support/asides/state.json`
- read what went wrong: `asides log` (problems, crash reports, the log's last lines), or
  `~/Library/Logs/asides/asides.log` itself; `asides status` says when there are any
- drive `asides mcp` with JSON-RPC on stdin (see CONTRIBUTING.md)
- render the website with headless Firefox (`--screenshot`) to check layouts at phone width
- play the website in the real WebKit: a `WKWebView` in a borderless window off every screen, with
  `_setWindowOcclusionDetectionEnabled:` off, read with `evaluateJavaScript` and captured with
  `CGWindowListCreateImage` (through `dlsym`). One window at a time: they overlap off screen

**You can't:**
- press global shortcuts
- click the status item or menus
- use the overlay with a real mouse and keyboard, or check that it takes the keyboard without a click
- check that the live pill leaves the keyboard and the clicks around it to the user's app, or
  drag it (it follows the real mouse)
- speak into the microphone
- grant permissions (Microphone, Screen Recording, Accessibility, Automation): an Automation prompt
  holds an AppleScript for up to 2 minutes, then it fails

When a change touches those, finish by listing the exact manual checks for the user to run. The
manual QA checklist in CONTRIBUTING.md has the full list.

## Working from asides

The user's asides arrive in your chat as their messages. To read one again (with its screenshots'
paths), run `asides show` (the newest) or `asides history` (`asides history <words>` finds one), or
use `asides mcp`'s `get_aside`.

- What was said is raw Whisper output, in English or Romanian. Expect misheard words, especially
  project names (for example "Local Tatus" for "local-tts").
- Each screenshot is where the user took it (`[Image #1]`, or a path into `~/.asides/history`).
  Look at them.
- `### N.` blocks are pins: the element (role and label), the app and window, the page and a
  CSS-like location, its size, what the user typed or said about it.
- Also report defects the aside itself reveals, such as a misplaced screenshot or a wrong element.

## Pitfalls already hit

### Tools and build

- `target/release/asides` and `Asides` are the same file on case-insensitive APFS (the bundle once
  shipped the CLI as the app).
- `afconvert`: AAC above 32 kbps fails for 16 kHz mono (`-b 32000`). `say -o x.aiff
  --data-format=LEI16@16000` fails: use `--file-format=WAVE`.
- `git rev-parse --abbrev-ref HEAD` fails before the first commit: `git branch --show-current`.
- `ditto -c -k` garbles diacritics in zip names: export uses the `zip` crate.
- The updater refuses a release zip holding symlinks (`check_zip`): a framework in the bundle
  (`Versions/Current`) would need that changed first.
- macOS has no `timeout` (wait with a loop and `kill`), and its `grep` has no `\|` (`grep -E`).
- Under `pipefail`, `cmd | grep -q` fails when `cmd` writes after the match (SIGPIPE, 141): grep a
  here-string of its output. `codesign -dv` lists no `Authority=` lines: `-dvv` does.
- `pgrep -f "<text>"` also matches the shell whose wait loop contains the text.
- `launchctl setenv` reaches every app launched afterwards: `launchctl unsetenv` when done.
- The asides window run by hand, outside the app's bundle, hands its links (`asides://`) to
  `open -b`, which starts the /Applications copy: two copies then take the shortcuts. Replayed,
  captured or quiet (`ASIDES_WINDOW_QUIET`), it sends none.
- `dirijor new` ignores `--help` and creates a session: read its source (or `dirijor session run
  --help`) before trying commands.
- The agent CLIs write into your home on first run (Copilot unpacks 170 MB): install them with
  `npm install --prefix` and run them with a scratch `HOME`.
- Safari rewinding Web Animations (`currentTime = 0`) left the opening's caption at opacity 0 from the
  second loop on, which Firefox never showed: each loop makes them anew. `steps()` in an animation's
  options holds its first keyframe throughout: put it on each keyframe.
- Moved by `left`/`top` and painted into the page, the website's pointer left trails of its
  shadow in Safari: it has a layer of its own (`will-change: transform`).
- Chromium runs on the main thread, where the opening's pill stalled, an animation with an end delay
  or changing what another on its element changes: the opening has neither (`settle`). A dash
  pattern only as long as its path drew the next dash's round cap at its end (a dot): gap longer.
- Firefox's headless `--screenshot` ignores `layout.css.devPixelsPerPx`: `make-og.py` uses CSS `zoom`,
  and `transform: scale` to double it. Zooming twice as far tightened the small text: the system font's
  letters and tracking change with their size.
- Headless Firefox screenshots mid-transition: turn transitions off. On the website, a `padding`
  shorthand on `.wrap` in a media query reset the sections' top padding: set `padding-inline`.

### Rust, AppKit, menus

- `if let` keeps its scrutinee's temporaries (a `MutexGuard`) alive for the whole block: bind the
  value first, or locking again deadlocks.
- `define_class!` turns a protocol method's `-> bool` into `Bool`, so an early `return false`
  doesn't compile: move the body into a plain function.
- `CGBitmapContextCreate` isn't in objc2-core-graphics: read a `CGImage` from its data provider
  (`capture::to_frame`).
- `NSString::drawAtPoint_withAttributes` changes the stroke color: set it again after.
- SpeechAnalyzer and FoundationModels are Swift-only. `NSRunningApplication.hide()` from a CLI
  returns false.
- muda drops a single `&` from menu titles: escape dynamic text with `menu_text`.
- tray-icon caps icons at 22 pt (`icons.rs` draws on 22 pt at 2×), and without a `TrayIconEvent`
  handler it queues an event per mouse move, forever.
- tao activates the app at launch unless `set_activate_ignoring_other_apps(false)`.
- A file URL anywhere on the pasteboard makes WebKit hide the text from a page's paste (it could
  name files), and WebKit's own paste reads only the first item: an aside copied is text, HTML and
  RTFD in one item, then each screenshot as a PNG item, no URL (`clipboard::put_aside`).
- Changing the status item or a menu item's text doesn't close an open menu; if it closes, look at
  focus, activation or system prompts. Standard items always close it; view-based switch rows
  don't, but didn't line up (reverted).
- Launch Services gives the app a bare `PATH`: agents are found and run through `$SHELL -ilc`.
- A release in `/Applications` has the same bundle ID as `make install`'s build. The CLI opens its
  own app (`own_app`) or `ASIDES_APP`; from Spotlight either may start: quit the one not under test.
- Agents mark their processes (`CLAUDECODE`, `CLAUDE_CODE_SESSION_ID`, `CLAUDE_CODE_CHILD_SESSION`,
  `CLAUDE_EFFORT`, `OPENCODE`, `AGENT`…) and `open` passes them to the app it starts, which then
  passed them to every terminal (Claude Code: "Transcript saving is off"). The app drops them
  (`agents::session_markers`). `ps eww` shows a process's starting environment: check a child's.

### GPUI

- The overlay's clock runs again at once when `tick` reports a change. A change true on every tick
  spun it: Space down in a card ran it 10,000 times a second, libdispatch never let the run loop
  take the key-up, and a tap talked. Report a change once; the log says when the clock spins.
- GPUI owns `NSApplication` and the event loop, like tao: hence a second process. It makes its app
  regular (a Dock icon): `native::accessory` undoes it, and `native::stay_accessory_at_launch` stops
  its launch-time call (else a second Dock tile stayed until quit). The asides window's process
  stays regular (Dock, ⌘Tab): it quits with its window.
- GPUI drops what AppKit tells it during an update: a window resized, shown or made key inside
  `handle.update` never told GPUI. Change windows outside updates, by their views (`native::show`,
  `set_frame`).
- GPUI can't show, hide or move a window from inside that window's event: the overlay does it from
  the clock (`windows::sync`), which runs as things happen (`ui::wake_clock`), or right after
  (`ui::follow_soon`).
- An input event sent while its window updates is dropped: replays send between updates; focus the
  card's field with the `window` in hand.
- `cx.open_window` with `show: true` shows before the first frame: open hidden. When nothing else
  holds the overlay's entity, the clock does.
- A new window: macOS says it's visible about 40 ms after it shows, and only then does GPUI start its
  display link, which first ticks up to 50 ms later. An animation started as it opens holds its
  first frame meanwhile: the asides window's page faded in stayed a tenth of a second at 20%. What a
  window opens on doesn't fade in (`entrance`).
- A hidden window isn't drawn and shows its last frame when shown: `native::draw_now` draws first.
  Pop-ups fade showing old content: the overlay turns the animation off.
- `RenderImage`s stay in the atlas until `Window::drop_image`: drop a freeze's once the next is drawn.
- No `start_window_move` on macOS: the pill's window follows each mouse-drag event it gets
  (`ui::dragged`; polled every 8 ms, it stuttered), which replays can't drive.
  `Window::dispatch_event` returns a private type.
- GPUI adds destination alpha (its pipelines' factor is one): anything half drawn over the window's
  glass (a menu fading in) hid the blur first, a dark square. The window process makes them blend
  "over" (`native::blend_alpha_over`).
- In one Core Animation transaction (`native::transaction`), each window's drawing holds one of its
  layer's three drawables until the commit, and the commit displays every layer marked in it again
  (`setNeedsDisplay`, or a resize), even one displayed since. The key window then presents again
  (GPUI does, every frame for a second after input) and waits a second for a drawable only the
  commit frees: fast Tabs froze the pill so. Settle what's shown first, resize without drawing, and
  draw each window once, calling `displayLayer:` without marking (`native::draw_now`); the
  overlay's layers aren't marked by resizes (`drawn_when_asked`). A windowed replay shows it only
  with a screen presenting every frame (`window.request_animation_frame()` in its render).
- Changing a window's style mask (`native::make_overlay`) resets the first responder: keys arrive
  but typed text doesn't. Make GPUI's view first responder again (replays didn't show it).
- Synthetic events: `mouseEventWithType…` has no button number (every click is left; send a
  right-click as control-click); keys need US key codes (`native::synthetic`), and shifted symbols
  arrive as the symbol (`?`).
- Posted `CGEvent`s inherit Fn from an earlier function key (Fn+A focuses the Dock): use a private
  `CGEventSource` and set the flags. `asides-overlay-debug` in the temporary directory makes the
  overlay log keys and focus to `asides-overlay-debug.log` (`native::debug`).

### Overlay windows, focus, kiosk

- Panels are non-activating, so the user's app keeps its look. Borderless panels need
  `canBecomeKeyWindow`; mouse moves need an `ActiveAlways` tracking area.
- The pill is one panel, frozen (above the screens) and live: `becomesKeyOnlyIfNeeded` (clicks
  don't take the keyboard), `hidesOnDeactivate` off, laid out at its own size (a flex parent). Freezes leave out the overlay's
  windows (`capture::capture` `without`).
- There's no global Esc: live, every key belongs to the user's app; only the global shortcuts reach
  asides.
- Frozen, the kiosk options hide the Dock and menu bar and stop app switching (Mission Control,
  spaces, gestures, hot corners), hiding and the Apple menu, but not Force Quit. Hiding the menu bar
  or disabling switching needs the Dock hidden, or it throws. They apply only while the app is
  active (`native::kiosk`). Notification Center, Spotlight and screenshot keys can't be held back.
- macOS 26 takes kiosk options from an accessory app but still switches apps on ⌘Tab: the overlay
  is regular while frozen, an accessory live.
- `NSApp.activate()` is declined while the user's app is in front: use `activateIgnoringOtherApps`.
  The overlay hands the keyboard back itself (`native::give_focus`), only when it has it.
- Handing the keyboard back is asynchronous: the frozen screens stay up until the app is in front
  and redrawn, with the Dock and menu bar back (`windows::handed_back`, about 0.5 s). Redraw while
  still active; later redraws never showed. Take the kiosk options once the windows are on screen
  (`windows::take_over`), or the menu bar hides a frame early.
- An opaque window occludes the apps under it, and they stop drawing: frozen screens are
  non-opaque (`WindowBackgroundAppearance::Transparent`).
- One-frame flashes show in `screencapture -v` with per-frame diffs (ffmpeg, PIL).
- An accessibility hit test on the system-wide element finds the overlay: hit-test the app owning
  the window under the point (from the window list taken before opening). On a page's background,
  a browser's hit is the `AXWebArea` itself, with nothing between it and the page: slicing
  `nodes[1..page]` panicked and quit the app (2.0.1, Safari and Helium).
- Errors in the menu bar are hidden under the overlay: `App::fail` also sends a `notice`.
- The notch is in the menu bar (safe area 38 pt, menu bar 39): keep drawing below it.
- The pill's place is kept by its top middle: kept by its corner, recentered as its width eased, it
  crept right each time a long session name gave way to a short one.
- The pill's window is kept, in whole points, by the corner the pill is drawn in (`toolbar_frame`):
  kept by its top as its list grew upward 277.5 points, its bottom went half a point down, macOS
  rounded it to a whole one, and the pill dropped a point. Its glass's mask moves with that corner as
  it resizes (`glass_in`): masked where the pill was last drawn, the pill showed sharp for a frame.
  GPUI's layer stretches a picture of the old size over a resized window: the keys sheet's first
  frame live, drawn slowly and still on the GPU as the window grew, sometimes showed after the
  resize's frame, the pill smeared over the sheet. GPUI waits for it now (`PATCHES.md`), and the
  layer keeps any picture at the pill's corner (`native::keep_corner`). To see such a frame every
  time, resize without drawing: it's one frame, and a recording catches it about half the time.
- A shortcut's ⌃⌥ reached Measure as ⌥: with ⌃ down, Measure takes no modifiers.
- `NSOpenPanel` runs in its own service: posted keys don't reach it, press its buttons through
  accessibility. `native::choose_folder` puts it above the frozen screens.
- GPUI updates hover only on pointer moves inside a window: leaving the pill's window, `on_hover`
  never hears it. What hovering opens there closes as the pointer moves away: while it matters, the
  overlay hears every pointer move (`native::watch_pointer`, `Overlay::pointer_on_pill`).
- GPUI can't blur behind an element. The pill's window (and the asides window) is `Blurred`: GPUI
  puts an `NSVisualEffectView` beside its view in the window's content view, blurring the whole
  window; its `maskImage` keeps it to the pill's shapes (`native::set_glass`, again when the window
  resizes). No GPUI shadows on glass: they fill under the element too, and turned it near black.
  On a frozen screen, surfaces draw a blurred copy of the freeze (`glass.rs`). `screencapture -l`
  of a blurred window shows gray behind it: capture its rect (`-R`). GPUI's material, `selection`,
  doesn't blur once linked with the macOS 26 SDK (releases had 15.5): what's behind showed sharp in
  local builds. `native::blur` sets `underWindowBackground`, as helio does.
- GPUI lays out every element of a window each frame, scrolled out of view or not, and a scroll
  draws the whole window again: 218 History rows took 10 ms of each frame (120 Hz leaves 8.3), and
  either pane stuttered. The list draws only the rows near what shows, the rest kept as room of
  their height (`history`). Time a frame on many asides with a window replay's `scroll` steps.
- GPUI's line height is 1.618 times the text's size, unrounded, and each edge is rounded to the
  screen's pixels where it lands: rows of text 56.83 points high came out 113 or 114 pixels (at 2×)
  by where they were scrolled to. History's rows have whole-point lines and are a whole number of
  pixels high (`pixels`), so each is as high as the next, and the room for those not drawn exact.
- A struct the shaders read (`ContentMask` in every primitive) is laid out three times: Metal's
  from the Rust types (cbindgen), WGSL's and HLSL's by hand, which must change with it (or Linux
  and Windows read the wrong fields).
- `truncate()` showed no ellipsis: GPUI kept a text layout measured without a width (patched,
  `PATCHES.md`). A toolbar's actions shrink only if their row lets them: `min_w_0`, and
  `Select::shrinks_to`.

### Capture and measuring

- `captureImageWithFilter` drops window shadows; macOS 26's `captureScreenshotWithFilter` keeps
  them, in the display's color space (`capture::srgb`).
- Freezes are sRGB, the display P3: saturated colors clip, and one screen level is 3 to 6 sRGB
  levels, which made phantom edges until edges had to be visible (OKLab). `screencapture` keeps the
  display's colors: test on a freeze (`dumps_a_freeze`) or `sips --matchTo '/System/Library/ColorSync/Profiles/sRGB Profile.icc'`.
  A bare desktop picture is `screencapture -l` of the Dock's `Wallpaper-` window.
- Grain makes single-pixel changes as visible as a faint card's border (OKLab 0.01 to 0.03): faint
  changes must go on along a contour, compared along the change's own channel. Faint rounded corners
  and hairline ends count where they touch an edge the other way. In heavy grain, a faint change
  that doesn't stand out from it must go on 15 rows. Grain stands out on a row now and then by
  chance: a faint change must stand out on every row of its contour (on its own row was enough for
  gray grain of ±4 levels to make phantom edges). Gray grain of ±5 or more still lines up 15 rows by
  chance. Test on many images at once (wallpapers, photos, light and dark UI).
- Snapping must find the edges measuring from a point does
  (`snapping_finds_the_edges_measuring_does`); `measure::Contours` does it in two passes per block.
- Edges must not depend on the part of the frame worked on (0.7.2 lost them on each thread band's
  first row). A frozen screen's edges are found once; each area leaves out those reaching past it
  (`for_area`).
- A light gray card on white (#F3F4F6) differs by 12/255: the default tolerance (2%) must stay
  below that.

### Opening speed (262 ms → 109 ms)

- `CGPreflightScreenCaptureAccess` costs 11 ms: don't ask again until a capture fails.
- `getShareableContent` costs 30 to 50 ms: with nothing to leave out, use macOS 26's
  `captureImageInRect` (CoreGraphics coordinates, y down).
- Converting to sRGB is 25 ms on one thread: convert in strips, one per thread.
- A new overlay process took 150 ms: one stands by with its windows open (`windows::Spare`), and a
  spare draws text first. Warming Metal with a throwaway window doesn't last.
- To time it: timestamps from the overlay, `--standby` with a `windowed` session, then send
  `{"type":"open","dir":…}`. `sample` slows every library load.
- On screen (ask first): post `⌃⌥Space` as a whole chord through a private `CGEventSource`, find the
  windows by `proc_name` of `kCGWindowOwnerPID`, close with Esc. Never post it while asides is open:
  it sends. Post one Esc, and only while the frozen screen is up: with nothing done, the first
  closes asides, and a second reaches the app in front (in your agent's terminal, it interrupts you).

### Speech

- Whisper writes in the language it detects; short accented English came out Romanian: unsure
  detections keep the last sure language (`stt::choose_language`).
- Segment times run through silence between takes: keep each take's segments in it
  (`fit_segments`).

### Agents, terminals, MCP

- How each agent takes text, Return and images in each app is measured and documented in
  `deliver.rs`. In short: Terminal's `do script` sends text and CR as one paste (wrap it in
  bracketed-paste markers); Ghostty drops AppleScript Ctrl keys under the kitty keyboard protocol
  (send image paths); Diri keeps pasted paths as text for Claude Code and OpenCode (send Ctrl+V);
  Claude Code attaches a pasted path a moment later; Return while Codex works steers (send Tab).
- Diri's `session send --no-submit` types the text bare, not as a paste. It reaches the agent in reads
  of the pty's input queue (1,022 bytes on macOS), and Claude Code kept only the last: a long aside
  lost all but its end. asides wraps it in bracketed-paste markers itself.
- Diri's `session send` refuses whitespace-only text, and `session spawn --prompt` typed into
  OpenCode before it was ready: wait for "Ask anything" in `session read`.
- The terminal device's access time (`/dev/ttys003`) moves when the agent reads input: the session
  typed into last.
- Claude Code asks to trust a folder it hasn't seen: a new session in a scratch folder waits there.
- Claude Code's `--add-dir` takes several folders and took a new session's first message for one
  more (it started empty, with no error): the prompt goes after `--` (Codex's too). 2.1.3xx asks to
  trust each `--add-dir` folder as it starts, "No, exit" chosen: new sessions allow reading the
  screenshots with a rule instead (`--allowedTools 'Read(//…/**)'`).
- A terminal app started from inside an agent's session hands its markers to every shell: start
  test terminals from the Dock (or strip them), and quit them after.
- The Automation prompt holds an AppleScript until answered, failing after 2 minutes: run it off
  the main thread. `AEDeterminePermissionToAutomateTarget` answers only for an app that runs
  (`procNotFound` otherwise): setup starts it hidden first, and keeps the last answer once it quits. It needs the `automation.apple-events` entitlement and
  `NSAppleEventsUsageDescription`. Permissions follow the signing identity.
- Terminal's AppleScript can't make a tab (only ⌘T through System Events). Ghostty 1.3 has `new
  window … with configuration`; `osacompile` checks a script against its dictionary without sending.
  Ghostty asks before running a script opened with `open -a`.
- With Accessibility, the real status menu can be driven: a synthetic click on the app's
  `AXExtrasMenuBar` child opens it (`AXPress` doesn't), then press items through accessibility.
  Shortcuts need the whole chord posted; modifier flags alone don't fire a hot key.
- Codex asks before every MCP tool not marked `readOnlyHint`. Claude Code probes
  `server/discover` before `initialize`: answer "method not found".
- On a Mac `ps -o comm` is the program as it was started (`tmux`, found on a terminal's `PATH`; Cursor's
  `node`, which its script starts as `agent` or `cursor-agent`): `proc_pidpath` says where it is. The
  app's `PATH` has no Homebrew: a multiplexer's program is the one its own process runs.
- An agent that titles its process writes over its arguments on a Mac. Pi (Node's `process.title`)
  zeroes the rest of them, and `ps -E` read the first extra NUL as the environment's end: it said Pi
  had none, and Pi's terminal was unknown. asides reads `KERN_PROCARGS2` itself and skips them
  (`sessions::parse_procargs_env`). Kimi Code (setproctitle) may write over its environment too: its
  shell's, on the same terminal, stands in.
- A multiplexer's programs get the variables of the terminal it started in, and Neovim's those of the
  multiplexer it runs in: which one runs an agent is the nearest above it in the process tree
  (`sessions::innermost`). tmux's and Zellij's panes are their servers' children; macOS's screen 4.0
  runs each window under `login -pflq`, its sockets in `$TMPDIR/.screen`.
- Zellij's `action paste` brackets the text but keeps its new lines as line feeds (they're turned into
  Returns first), and needs `--` before text starting with `-`; `--pane-id` needs 0.44. 0.46 names
  its sockets by a hash, which session is which kept in a cache in the home
  (`~/Library/Caches/org.Zellij-Contributors.Zellij`): a server started with another `HOME` isn't
  found. A pane `run` before a new session has its first is dropped, without an error.
- GNU screen's `-X` command travels in a message of about a kilobyte: a long `stuff` was cut, so it
  goes in pieces of 512 bytes. macOS's screen 4.0 types `^`, `\` and `$` as they are; 4.9 and 5.0
  read escapes in them whatever the quotes (`^C` is Ctrl+C, `$HOME` the folder, `${X}` nothing, a
  last `\` drops the piece): they're escaped with `\`, never split from what they escape.
- Neovim's `--remote-expr` exits 2 when its Lua errors: it's how a terminal not found is said.
  `vim.base64` needs 0.10.
- Unix sockets' paths must be under 104 bytes: tmux in the scratchpad said "File name too long".
- Most agents won't show their prompt before a login, so typing into them can't be measured without
  an account: they get the common plan (a bracketed paste, then Return). The deprecated `kimi-cli`
  package ran its successor's installer (`curl … | bash`) as it started: start agents only with a
  scratch `HOME`, and kill what they leave behind (Codex's and Cline's daemons, screen's `login`).
- Real Claude Code and Codex can be typed into without an account or the network: settings of their
  own (`CLAUDE_CONFIG_DIR` and `CODEX_HOME`, which leave the user's untouched), the API at a closed
  port, and `sandbox-exec` denying connections (`unshare -rn` in WSL). Codex's daemon isn't allowed
  there: `--no-daemon`. Their transcripts say what arrived (`E2E_AGENTS`).
- npm's Claude Code runs `bin/claude.exe` on Linux and macOS too: names are matched without `.exe`
  (WSL's listing missed it). Detached, macOS's screen 4.0 shows nothing (`hardcopy` is empty) and
  Claude Code took no input: run screen in a pane of tmux.
- `open -a NAME` looks only in the Applications folders; `open -b ID` finds any copy Launch Services
  knows. An app's Apple Events to itself need no Automation: `osascript` from a shell in iTerm drives
  iTerm (how asides' iTerm plan was checked). `CFFIXED_USER_HOME` moves iTerm's files but not its
  preferences; a path with an `Applications` folder in it skips its "Move to Applications?", and its
  "session ended very soon" sheet holds its AppleScript.
- Wispr Flow's `flow.sqlite` schema changes between versions: discover columns, open it read-only
  (it writes in WAL mode).

### Windows

- ggml refuses MSVC on Arm64: whisper.cpp builds with clang-cl and Ninja
  (`CMAKE_GENERATOR_aarch64_pc_windows_msvc`, `CC_`/`CXX_…=clang-cl`, `CXXFLAGS_…=/EHsc`); ring
  needs LLVM's clang on the PATH. The package carries the C runtime (`crt-static`, and
  `CMAKE_MSVC_RUNTIME_LIBRARY` with policy CMP0091, which whisper-rs-sys passes to CMake).
- Over SSH there's no desktop: an SSH session can't attach to the user's consoles (Access denied)
  or show windows. Run the app and `type-into` in the user's session (a scheduled task, Limited,
  Interactive); Task Scheduler finds `wt.exe` only by its full path (an app alias). SSH's
  PowerShell prints in the OEM code page: `×` showed as `x`. Check text by its code points.
  Windows PowerShell reads a `.ps1` without a BOM as ANSI: what a script types comes out garbled
  (`é` as `Ã©`); save it with one.
- Extracting with `tar` keeps the archive's mtimes: cargo saw old files as built (`tar -m`). macOS's
  `tar` adds a `._` file beside each one with extended attributes (`COPYFILE_DISABLE=1`).
- WSL: a distribution stops a few seconds after its last `wsl.exe` ends, and its `/tmp` is cleared:
  keep test files under `/mnt/c/…`, or keep a terminal open. Windows Terminal starts `wsl.exe`,
  which starts a second on the same console; both carry `WT_SESSION`, which `WSLENV` hands into
  WSL. PowerShell's `|` and `>` re-encode bytes (UTF-16): give `wsl.exe` input with `cmd /c`'s `<`.
  `wsl.exe --list` prints UTF-16.
- Starting a program waits while Defender scans it, the first time after a build or an update:
  1.2 s for the overlay, 10 s for the x64 build under emulation, on the main thread until the
  standby overlay was started from a thread of its own (`App::stand_by`). Started again, 7 ms.
- UI Automation's first answer (COM, then the first calls into an app) took longer than a pin waits
  for one: the first pin was only a point. It starts with the app (`elements::warm_up`).
- GPUI keeps a resizable frame's thickness inside borderless windows (about 8 px): the overlay's
  windows answer `WM_NCCALCSIZE` themselves (`win/native.rs`). DWM's blur covers a whole window, not
  a region over GPUI's DirectComposition: the pill's window is transparent, its tint nearly solid
  (`pill_tint`: at the Mac's 60%, a page read through the session list).
- Windows raises the window it activates, over its other topmost windows: a click on the pill made its
  window the active one (`WS_EX_NOACTIVATE` or not), and the next click on a frozen screen put the
  screen over the pill. In `WM_WINDOWPOSCHANGING`, `hwndInsertAfter` is already a window, never
  `HWND_TOPMOST`: the screens go just below the pill there (`native::below_pill`). `Stop-Process` over
  SSH can't end what runs in the desktop's session: `taskkill` from a scheduled task there.
- GPUI 0.2.2 has no Mica: the asides window asks for no accent and sets the system's acrylic
  (`DWMSBT_TRANSIENTWINDOW`, `native::dress`), as helio does. A VM without a GPU draws its flat
  fallback color.
- Windows Terminal keeps a tab while any process uses its console: `asides launch` starts the agent
  and ends, so asides.exe isn't held open (an install or update could replace it).
- A new process gets every inheritable handle of its parent's, not only the standard handles it's
  given: the app the CLI started held the CLI's output pipe, and a script reading `asides download`
  waited until asides quit. The CLI makes its own uninheritable first (`windows::send`).
- Claude Code 2.1's npm shim runs `bin\claude.exe` (Bun), not a Node script (`launch.rs`).
- Replays on Windows: GPUI reads modifiers from the thread's keyboard state (`synthetic::holding`)
  and punctuation is a key and Shift (`?` is Shift and `/`, `VkKeyScanW`); the pill is left out of
  captures until a replay lets it in; windowed screens are ordinary windows (close what's over
  them); a debug build in a VM needs slower steps.
- Real agents without an account, nothing leaving the machine: Claude Code with a made-up
  `ANTHROPIC_API_KEY` (its last 20 characters approved in `~/.claude.json`) and
  `ANTHROPIC_BASE_URL` at a closed port; Codex with a `model_provider` whose `base_url` is a closed
  port (`wire_api = "responses"`: `"chat"` makes it exit). Their transcripts and rollouts still record
  exactly what was typed. Codex leaves a daemon running: a stale one, its folder deleted, makes the
  next Codex exit at once (kill every `codex` between runs).

### Linux

- GPUI has `#![deny(missing_docs)]`, and the vendored copy is excluded from the workspace: patches
  need docs, and clippy doesn't see it. `libc` is pinned in `Cargo.lock` (0.2.189): a newer one broke
  a dependency's build.
- `gsettings` values are GVariant: a command in a custom shortcut needs its quotes escaped.
- X11 sends a key's release with the modifiers still down: a grabbed key must match a release to its
  press by keycode, or letting go of Ctrl first leaves it stuck and the next shortcut ignored.
- An X connection closed right after a flush lost requests already flushed (the pill stayed
  off-screen after a freeze taken live): make a round trip before closing.
- A keyboard grab's keys reach only the connection that grabbed: the overlay forwards them to GPUI's
  own (`native::forward_grabbed_keys`). KWin gives keys only to its active window, so an
  override-redirect window needs a managed stand-in activated first; on Mutter `XSetInputFocus` is
  enough, and what was focused may be Mutter's own no-focus window, which can't take it back.
- kglobalaccel's key sequences must be four ints: one int aborts kglobalaccel and KWin with it. A Rust
  `[&str; 4]` serializes as a D-Bus struct, not `as`: use a `Vec`.
- Plasma 5.27's portal is allowed only the old screenshot interface and answers 1; KWin's own
  `ScreenShot2` allows an app whose desktop entry has `X-KDE-DBUS-Restricted-Interfaces` and whose
  `Exec` is the running binary.
- Mutter's hot corners have barriers: a test's relative pointer motion toward a corner stops there
  and opens the overview. `enable-hot-corners false`.
- llvmpipe is slow, and debug builds compile shaders slowly enough to look hung: test in VMs with
  release builds. Xwayland under KWin in a VM segfaults with GL: run it with `-shm` (a wrapper in
  `PATH`).
- Mesa 26.0's lavapipe on Arm64 with LLVM 22 segfaults compiling GPUI's shaders (unoptimized,
  `GALLIVM_PERF=nopt`, it compiles forever): Fedora 44 before its updates, in a VM without a GPU.
  Mesa 26.2 compiles them in seconds: update the VM.
- Mesa's Venus (UTM's virtual GPU) aborts in `vkCreateShaderModule`: the overlay and the window die
  as they start. The app then draws with lavapipe (`linux/gpu.rs`).
- inotify also says when a file is opened: a watcher that took every event for a change saw its
  own reads, and the app and the window read the settings in a loop (`watch::is_change`).
- KWin 6.8 without OpenGL (its virtual output in a VM with no display device) segfaults taking a
  screenshot (`RenderDevice::eglContext`), or even saying its `compositingType`: a test session there
  can't take pictures. A VM with a display device gets OpenGL from Mesa's software renderer, and so
  does a headless one with `vgem` loaded (`sudo modprobe vgem`: a render node). Mesa's `device_select`
  Vulkan layer then crashes every Vulkan app looking for a PCI device behind it: `NODEVICE_SELECT=1`.
- Mutter's Xwayland socket has a backlog of 1 and only Mutter's main loop starts the server: a blocking
  X connection from inside Mutter's process deadlocks (its audio library's, with `DISPLAY` set), and
  from elsewhere it blocks while the server starts: on the app's main thread, `display::connect_x11`.
  Ubuntu's libpulsecommon calls `pa_client_conf_from_x11` directly (`-Bsymbolic-functions`): a test's
  stub goes on `pa_client_conf_load`.
- Mutter keeps override-redirect windows in `global.top_window_group`, stacked as they were mapped:
  X11's stacking (`xwininfo`) and `global.get_window_actors()` can say the pill is on top while a
  frozen screen mapped again, or opened for a new monitor, covers it (`native::pill_after`). A normal
  window opening or closing reorders them, which hides the bug. Check pixels, and read that group
  through `org.gnome.Shell.Eval`.
- A minimal VM has no `desktop-file-utils`, so no `mimeinfo.cache`: `gio open asides://…` says
  "Operation not supported" there, as it wouldn't on a desktop.
- X11's input method (XIM: `ibus-x11` on Ubuntu, `XMODIFIERS=@im=ibus`) gets a window's keys first and
  sends back what it doesn't take: with it restarted or silent, they were lost and nothing said so.
  Only a focused text input's go there (`wants_input_method`). A test needs IBus installed and
  `XMODIFIERS` set; GNOME restarts `ibus-daemon` with `--xim` as Xwayland starts.
- Override-redirect windows take no focus from a click: the overlay gives its window the keyboard
  (`native::click_takes_keyboard`), or what's typed into a card on another screen is lost.
- `pkill -f` in a command matches the shell running it; run test scripts from a file. Test processes
  left behind hold a tool's output pipe open: end every script by killing what it started.
- The VM mounts the repository read-only: `Cargo.lock` changes must be made on the host.
- Mutter takes an X11 focus change only if it's newer than its own last one, by serials of its own
  connection, which move only as it makes requests: idle (a Wayland app in front, often after
  Alt+Tab), it ignored the overlay's `XSetInputFocus` while X11 said the overlay had it, and no key
  reached asides. `xprop -root _NET_ACTIVE_WINDOW` says what Mutter thinks (`native::Mutter`).
- GNOME starts the apps that open at login before its AppIndicator extension: the status item
  waits for a StatusNotifierWatcher (ksni's `assume_sni_available`), or there was none until restart.
- Mutter's RemoteDesktop sends no `axis_stop` for `NotifyPointerAxis`'s finish flag (GNOME 46, seen
  with `wev`): a test can scroll as two fingers do but not lift them, so a fling can't start there.
- A ScreenCast portal restore token works once: each `Start` answers with the next one, kept
  (`screencast.rs`). A test session needs `dbus-update-activation-environment` for the portals, and
  headless GNOME's monitor is `Meta-0` for Mutter's RemoteDesktop.

## Commits

Imperative subjects ("Add …", "Fix …"), a body that explains why, and each commit building and
passing tests on its own. Commit only when the user asks.
