# Architecture

How asides fits together, for anyone changing it, and why it works this way.

## Overview

```
                      asides.app (menu bar, one process)
 terminal            ┌──────────────────────────────────────────────────────────────┐
┌──────────┐ open -g │ main thread: tao event loop                                  │
│  asides  │ ──────▶ │   App: recording, status item and menu, shortcuts, sessions, │
│  (CLI)   │ asides: │        sending; worker thread: Whisper → ~/.asides/history   │
│          │ ◀────── │                                                              │
└──────────┘ state.  └──────────────────────────────────────────────────────────────┘
      │       json      │ JSON lines (stdin/stdout)      │ ps, lsof            │ dirijor, osascript,
      ▼                 ▼                                ▼                     ▼ tmux, zellij…
 ~/.asides/history   asides-overlay (GPUI): the     agent sessions: claude, codex, cursor-agent…
 (asides mcp reads)  frozen screens and the pill;   in Terminal, iTerm, Ghostty, WezTerm, Diri or
                     --window: the asides window    a multiplexer, each typed in as the user's message
```

- **The app** is one long-lived, menu-bar-only process. The main thread owns the UI and recording;
  one worker thread transcribes and keeps asides in the history; each send runs on its own thread.
- **Sending**: the app finds agents running in terminals in the process table (`sessions.rs`) and
  types each aside into one, as the user would (`deliver.rs`). Nothing listens, nothing is installed
  in the agents.
- **The history** (`~/.asides/history`) keeps every aside, sent or not, pruned after
  `history_days`. Nothing is written into the user's repositories.
- **The overlay** is a second process (`asides-overlay`, GPUI), because GPUI and tao each own their
  `NSApplication`. The app captures the screens and hands it the pixels; it draws the frozen screens
  and the pill. The next one is started ahead of time (`--standby`). The session's logic
  (`overlay.rs`, `measure.rs`, `inspect.rs`) lives in `asides-core`. `--window` is the asides window.
- **The CLI and the window** are remote controls: `asides://` links in, `state.json` and the history
  out. `asides mcp` only reads the history and measures images.

### On Windows

The same processes and protocol; what touches the system is Win32. Each platform's modules have
the same names and functions, picked at compile time (`#[cfg_attr(windows, path = "windows/…")]`
in `asides-app`, `win/` in `asides-overlay`).

- **One app per user**: Windows starts `asides-app.exe <link>` for each `asides://` link (the CLI
  does too). The first copy owns a named pipe (`windows/instance.rs`); a later one hands it its
  links and ends.
- **Sessions** come from a Toolhelp snapshot and each agent's process memory (its command line,
  folder and environment: `sessions_windows.rs`); the console's host app from `WT_SESSION` or
  `TERM_PROGRAM`. With a `wsl.exe` running, a script lists each running WSL distribution's
  processes (`sessions_wsl.rs`, about 0.1 s each; none is started to look), and each agent there
  gets the console of its `wsl.exe`: by Windows Terminal's tab (`WT_SESSION` reaches WSL), else by
  when each started. Its id is its distribution's and its pid (`Ubuntu:4242`).
- **Typing in**: `asides type-into <pid>` attaches to the agent's console and writes its input
  (`WriteConsoleInputW`): any terminal, nothing to allow; in WSL, the console of its `wsl.exe`, or
  tmux's (Zellij's…) own command through `wsl.exe`. New sessions open in Windows Terminal
  (`wt.exe … asides launch <file>`), which starts the agent without a shell and ends.
- **Freezing**: GDI captures each monitor; UI Automation names what's under a pin; the overlay's
  windows are topmost tool windows, the pill above the screens and left out of captures, and a
  keyboard hook holds back the Windows key and Alt+Tab while frozen (`win/native.rs`). Frames stay
  in AppKit's coordinates (points, y up), converted per monitor (`display.rs`).
- **The asides window** is laid out as helio's: the system's acrylic, its own caption buttons over
  each page's strip along the top (32 pt, which moves the window), the sidebar's first row as near
  the top as its foot is to the bottom, Segoe UI Variable and Cascadia Mono (`controls::init_fonts`).

### On Linux

The same processes and protocol, on X11 and on Wayland desktops. Modules are named as on the other
systems (`linux/` in `asides-app`, `lin/` in `asides-overlay`). GPUI is vendored, patched
(`third_party/gpui`, `PATCHES.md` lists why).

- **The overlay is always an X11 client** (Xwayland on Wayland desktops): Wayland has no way for an
  app to place its windows over everything or take the keyboard unasked. The app starts it without
  `WAYLAND_DISPLAY`. Its windows are override-redirect; a hidden one stays mapped off-screen (GPUI
  on X11 draws only what's mapped). The asides window is an ordinary window, native on the session's
  display server.
- **The keyboard**: on X11 and GNOME, `XSetInputFocus`. Mutter takes it only if it's newer than its
  own last focus change, by serials that move only as Mutter makes requests: idle, it kept the keys
  with the app behind. The overlay has it set a property first, and checks `_NET_ACTIVE_WINDOW`.
  KWin gives keys only to its active managed window, so there a 1×1 managed stand-in is activated
  and the overlay grabs the keyboard; a grab's keys reach only the grabbing connection, so a thread
  forwards them to GPUI's (`lin/native.rs`). Handing back, the window manager refocuses, or the
  window saved, if it's a real client.
- **Freezing** (`linux/capture.rs`): X11's `GetImage`; on Wayland, KWin's `ScreenShot2` (it allows
  apps whose desktop entry names the interface) or the Screenshot portal, which gives one picture
  of all monitors, cut up by RandR's layout. GNOME asks the user once, and shows its question only
  for the app in front: asides' window asks (setup's Screenshots row), and a freeze not yet allowed
  opens it there. The answer is read from the portal's permission store (`portal.rs`).
- **Clips**: on X11, `GetImage` of the window in front or the area, on a timer. On Wayland, the
  ScreenCast portal shares a monitor (its dialog once: the restore token is kept in
  `screen-sharing`) and PipeWire, opened with `dlopen` (no build dependency), hands over frames as
  the screen changes (`linux/screencast.rs`).
- **Drawing**: GPUI on Vulkan. A GPUI process that crashes as it draws on the GPU (a driver's crash)
  is started again with Mesa's software Vulkan, and so is every one after (`linux/gpu.rs`).
- **Shortcuts** (`linux/hotkeys.rs`): the first that applies of `XGrabKey`, GNOME's custom keyboard
  shortcuts (running `asides open`), KDE's `kglobalaccel`, and the GlobalShortcuts portal; otherwise
  the error says to bind the commands.
- **Sessions** come from `/proc` (`sessions_linux.rs`); the terminal from the environment.
- **Typing in** (`deliver.rs`): what a terminal takes itself (tmux, Zellij, screen, Neovim, Konsole's
  D-Bus, WezTerm, kitty) needs nothing allowed. Any other pty: `asides-keys` gets the terminal's pty master with
  `pidfd_getfd` and writes what the keyboard would. Where `ptrace_scope` is 1 or more (Ubuntu, Arch)
  that needs `cap_sys_ptrace` on the helper alone, granted by the user in setup (`pkexec setcap`),
  never by a package. It's small on purpose: it checks the terminal is the user's and drops the
  capability before reading anything.
- **What's under a pin** (`linux/elements.rs`): AT-SPI, and the X window list for the app and window.
- **No GTK**: `linux/event_loop.rs` and `linux/status_item.rs` (`ksni`) are the little of `tao` and
  `tray-icon` the app uses. No Metal or GPU acceleration for whisper.cpp: the CPU, as on Windows.
- **One app per user**: a Unix socket (`linux/instance.rs`). A later copy hands it its links and ends.

## Code map

```
crates/
  asides-core/     platform-independent, unit-tested
    agents.rs         the agents: processes, new-session command lines, submit key, session markers
    sessions.rs       running sessions from ps/lsof: host app, last input, labels, folders
    deliver.rs        per-app plans for typing an aside in; new-session launch scripts
    history.rs        ~/.asides/history: records, messages, images; listing, pruning, edits
    search.rs         searching the history: every word, any order, ignoring case and accents
    markdown.rs       what was said and made → the message, placed by time (pins by the word); checks
    rich.rs           an aside for the clipboard: its Markdown, styled paragraphs and screenshots, HTML
    link.rs           asides:// links (CLI and window → app)
    state.rs          state.json (app → CLI and window)
    measure.rs        PixelSnap-style measuring: edges, distances, snapping, guides, colors
    inspect.rs        a session's measurements, pins, drawings, elements, and their Markdown;
                      where each pin was (`Spot`), and what it follows up on (`Earlier`)
    overlay.rs        the session state machine (tools, holds, guides, pins, shots, undo and redo,
                      restore and its steps, follow-ups), scripts
    look.rs           what an agent may look at again (`asides look`): a pin's window, for a while
    motion.rs         clips: the frames a recording keeps as the screen changes, and their pictures
    picture.rs        frames cropped, scaled and encoded as PNGs (looks, clips)
    takes.rs          a session's recordings, joined into one, with their moments
    helper.rs         app ↔ overlay protocol: Spec, Event, Command, Outcome
    keys.rs           the overlay's key chords
    install.rs        linking the asides command for a hand-installed app
    wispr.rs          Wispr Flow's dictation history (read-only sqlite3)
    watch.rs          files and folders watched (FSEvents): what changes, as it changes
    log.rs            ~/Library/Logs/asides/asides.log: lines, problems, panics, standard error; crash reports
    watchdog.rs       main threads that stop or spin: slow, stuck, given up
    config.rs         config.toml schema and defaults
    models.rs         Whisper model catalog (sizes, SHA-256)
    resample.rs       resampling to 16 kHz
    update.rs         updating asides: the feed, versions, the status shown, release notes
    paths.rs          bundle ID, URL scheme, paths, the word users read for a directory (folder
                      only on Windows)
    sessions_windows.rs  Windows: sessions from processes' memory, their consoles, their last input
    sessions_linux.rs Linux: sessions from /proc, their terminals
    portal.rs         Linux: asking an XDG desktop portal, and waiting for its answer
    display.rs        monitors: AppKit's coordinates ↔ Windows' and Linux's pixels
    launch.rs         Windows: finding and starting an agent without a shell (npm's shims)
  asides-cli/      the asides binary (asides.app/Contents/Helpers/asides)
    main.rs           subcommands, links, waiting for the app
    mcp.rs            asides mcp: get_aside, list_asides (and searching), measure_image, look_again
    measure.rs        asides measure and measure_image
    windows.rs        Windows: links to the app, type-into (a console's input), launch
  asides-overlay/  GPUI overlay (asides.app/Contents/MacOS/asides-overlay)
    main.rs           session, standby, window and script modes
    ui.rs             Overlay, ScreenView, the pill and its list, cards, menus, keys sheet, a pin's
                      clip's tooltip
    faces.rs          how the pill, its list, the keys sheet, cards, a clip's tooltip, pins and labels look
                      (ui.rs and help.rs)
    window.rs         the asides window: History, Sessions, General, Keys, Voice, Pins, Help; setup
    help.rs           Help's demonstrations: the overlay's faces on a stage, scripted beats, drawn when due
    controls.rs       its look (after pingpong's): colors, type, and the controls its pages use
    windows.rs        opening, showing, hiding and moving the windows (the clock, as things happen)
    input.rs          the card's text field, and the area History edits Markdown in
    export.rs         images that leave it, drawn with AppKit
    finish.rs         result.json
    style.rs          shared colors and shapes
    glass.rs          glass on a frozen screen: a blurred copy of the freeze
    native.rs         AppKit glue: borderless panels, levels, kiosk, focus, drawing
    io.rs             stdin/stdout protocol, spec and pixels
    replay.rs         development: replays AppKit events and captures windows
    assets.rs         SVG icons
    win/              Windows' native.rs (Win32 windows, focus, kiosk hook) and export.rs (tiny-skia)
    lin/              Linux's native.rs (X11 windows, focus, grabs); export.rs is Windows'
  asides-app/      the menu-bar app (asides-app, renamed asides in the bundle)
    main.rs           App: event loop, recording, overlay sessions, sending
    tray.rs, icons.rs the status item, its menu and its icons
    hotkeys.rs        Carbon hot keys
    audio.rs          cpal capture
    worker.rs         transcription, keeping asides
    watch.rs          Wispr Flow (as its database changes), sessions (when asked, and as one ends)
    terminal.rs       running plans (dirijor, osascript, clipboard), starting sessions
    clipboard.rs      pasting screenshots, restoring the pasteboard; an aside copied (text, HTML,
                      RTFD, and each screenshot as an item of its own)
    capture.rs        ScreenCaptureKit screenshots in sRGB; one window alone (looks); an app's
                      frames, or a part of a screen's, as they change (clips); Screen Recording
    clip.rs           a clip being recorded: frames into motion.rs's recorder, put together off
                      the main thread
    overlay.rs        driving asides-overlay; the standby process
    elements.rs       what's under a pin: window list and accessibility tree
    stt.rs            model downloads, whisper-rs, language choice
    macos.rs          microphone permission, sounds, frontmost app, the command link, opening at login
    update.rs         the updater (check, download, verify), the swap script, Flow (its states)
    signature.rs      minisign signatures, checked against the release key (Windows' updates)
    sounds/           its sounds (embedded by macos.rs), made by scripts/make-sounds.py
    windows/          Windows' system.rs (macos.rs's), instance.rs (one copy, links), capture.rs
                      (GDI), elements.rs (UI Automation), clipboard.rs, terminal.rs (consoles),
                      authenticode.rs (who signed a file)
    linux/            Linux's system.rs, instance.rs, capture.rs (X11, portal, KWin), screencast.rs
                      (clips on Wayland: ScreenCast, PipeWire), elements.rs (AT-SPI), clipboard.rs,
                      terminal.rs, hotkeys.rs, event_loop.rs, status_item.rs
  asides-keys/     Linux: the helper that types into a pty (any terminal, where the system allows)
third_party/gpui/     GPUI, patched for Linux (PATCHES.md)
packaging/            Info.plist, icons, entitlements, Cloudflare Workers (download/, site/),
                      windows/asides.iss (the Windows installer), linux/ (desktop entry, install.sh,
                      PKGBUILD)
scripts/              e2e, fixtures, signing, release, dmg, Windows and Linux packages, website images,
                      icon, sounds
docs/                 the website
guide/                user documentation
Casks/asides.rb       the Homebrew cask (the repository is a tap)
```

## Threads

| Thread | Owns | Reports with |
|---|---|---|
| Main (tao) | `App`, status item, menu, shortcuts, the cpal stream | n/a |
| cpal callback | appends samples to a shared buffer | the buffer, read on stop; `UserEvent::Heard` (the pill's level) |
| Worker | the `Transcriber`; **creating asides** | `UserEvent::Work` |
| Model download | the `.part` file | `UserEvent::Model`, a `Condvar` for the worker |
| Sending (per aside) | a plan's steps, the pasteboard | `UserEvent::Delivered` |
| Sessions | `sessions::discover` when asked (asides opening, the window coming forward, an aside sent, the user leaving an app with terminals it can reach), as one starts (its agent's file, FSEvents) and as one ends (kqueue) | `UserEvent::Sessions` |
| Config watcher | `config.toml`, as it changes (FSEvents) | `UserEvent::ConfigFileChanged` |
| Wispr Flow watcher | `flow.sqlite`, when it changes | `UserEvent::Wispr` |
| Agent finder (launch) | the login shell's installed agents | `UserEvent::Agents` |
| ScreenCaptureKit | screenshots → frames | `UserEvent::Captured` |
| Overlay reader | the overlay's stdout | `UserEvent::Overlay` |
| Updater | the feed, downloads into `~/Library/Caches/asides/updates` | `UserEvent::Update` |
| Log (each process) | its standard error, into the log | the log |
| Watchdog (each GUI process) | the main thread's spell of work, from a run loop observer | the log; the overlay ends itself after 10 s stuck |

Background threads never touch AppKit (the pasteboard excepted); they send `UserEvent`s that
`App::handle` runs on the main thread. The app writes overlay commands from the main thread.

## Lifecycles

### Finding sessions

`sessions::discover` lists processes (`ps`), keeps interactive agents with a terminal (one per
terminal; `agents.rs` says what each agent's process looks like and which of its runs aren't
sessions), and reads their environment (`KERN_PROCARGS2`, what `ps -E` reads) and folder (`lsof -d
cwd`). What takes text
itself comes first: tmux, Zellij, screen or Neovim, the nearest above the agent in the process tree
when its variables name several (`sessions::innermost`), then WezTerm and kitty; else
`TERM_PROGRAM`, `DIRI_SESSION_ID` (`DIRI_SOCKET` for Diri 2) or `DIRIJOR_SESSION_ID` gives the host app. Their programs are found by those
processes (`Host::tool`, `proc_pidpath`): the app's `PATH` has no Homebrew. An agent that titles its
process zeroes the rest of its arguments (Pi), which `ps -E` took for the environment's end
(`sessions::parse_procargs_env` skips them), or may write over its environment too (Kimi Code): its
shell's stands in. The
terminal device's access time is the last input: the latest reachable session is the default target
(`sessions::latest`).

Looking takes tens of milliseconds, so it's done before asides opens: as a session starts (Claude
Code and Codex write a file, `sessions::start_folders`), when the user leaves an app with terminals
it can reach (`system::is_terminal`: the terminals, and Warp, the editors and the others a
multiplexer may run in), and as one ends. Opening only reads the terminals' access times again (microseconds), so
the pill names the session typed into last from its first frame.

### Opening, freezing, sending

1. **Open** (`App::open_asides`): refresh sessions; capture each display (`capture_screens`,
   ScreenCaptureKit, converted to sRGB in strips); write the pixels and `session.json`
   (`helper::Spec`) to a temporary directory; hand it to the standby overlay (`Command::Open`).
   With `mic_on_open`, start recording.
2. **The overlay** takes its prepared windows (`windows::Spare`), activates (kiosk options on while
   frozen, `native::kiosk`) and says `ready`. Views turn input into `overlay::Session` calls, each
   stamped with its time (`Session::clock`). A new pin asks the app `identify`
   (`elements::identify`).
3. **Live and back** (`⌃⌥P`): the overlay hands the keyboard back and shows only the pill, a
   non-activating panel (the same one frozen, above the screens). The notes by it (a toast, a
   button's name) are drawn on the frozen screens; live, in a window of their own just under the
   pill's that the clicks go through (`ui::NotesView`, `windows::sync_notes`), the same column
   (`notes_column`). A card's buttons are named the same way, under it. Freezing again captures again, leaving out the overlay's windows
   (`Session::refrozen`). `R` shows the last aside's pins again (`Spec::earlier`, from the places
   kept with it); a click on one is a new pin that follows up on it (`Session::follow_up`).
   Live, the pill's camera records a clip (`clip.rs`): on a Mac ScreenCaptureKit hands over each
   frame the app in front shows as it changes (`capture::watch`); `motion::Recorder` keeps a few.
   With no app's window in front (the desktop), it's the whole screen under the pointer, without
   asides' windows (`Watched::Screen`; on Windows and Linux the monitor, the pill as it is there).
   A pin's card's camera records only the pin's part of the screen (`ClipArea::of`; on a Mac
   `Watched::Area`, at the screen's pixels, elsewhere `capture::watch_area`), outlined just outside
   while it records (`windows::sync_outline`), a tooltip beside it (`ui::ClipTipView`,
   `windows::sync_clip_tip`: the time, the pin's field and microphone as on its card, then Stop,
   Stop and Freeze, and Discard (`Event::Back`: frozen again on that freeze, as it was), each
   button's name in a notes window of its own under it (`NotesBy::ClipTip`); its field takes
   the keyboard only once clicked, a non-activating panel on a Mac); its pictures go right after the
   pin. That freeze is kept once the clip ends, with what the tooltip says in the pin (`keep_last`).
   Freezing, sending or closing ends it, and its pictures (`motion::pictures`) join the aside.
4. **Recording**: cpal while open; each stretch is a take (`App::takes`). One started from a pin's
   card is transcribed at once and goes in that pin (`Annotation::said`).
5. **Send** (`finish`): the overlay renders each freeze's screenshot, around what's on it
   (`export.rs`; none with nothing on it, unless `⌥⏎` asks for the whole screen), and Markdown
   (`inspect`) into `result.json`. The app joins the takes (`takes::join`), places every item and
   Wispr Flow dictation at its moment, and queues one `Job::Aside`. `cancelled` sends nothing.
6. **Worker** (`keep`): resample, transcribe (no prompt; each word timed), compose
   (`markdown::compose_message`: a pin's number after the word said as it was placed, its details
   after that paragraph), keep (`history::create`, with the pins' colors), and return
   `Outcome::Kept` with the target.

### Delivering

`App::deliver` sends to:
- **A session**: `deliver::plan` for its app and agent (Diri 2's daemon terminal socket, Diri 1's `dirijor` and Terminal's `do script`
  with bracketed paste, Ghostty's `input text`, iTerm's `write text`, the commands of tmux, Zellij,
  screen, Neovim, WezTerm and kitty), screenshots by Ctrl+V or by path as each agent takes them,
  Return to send (Tab for Codex). `terminal::run_steps` runs it and restores the pasteboard.
- **A new session**: `terminal::start_session` writes a launch script (login shell's `PATH`, `cd`,
  the agent with the aside, for an agent that starts with one: `AgentKind::launches`) and opens it
  in Terminal, Ghostty, iTerm (typed into the user's shell), WezTerm or kitty (`open -nb` its bundle ID,
  running it), or Diri.
- **History only**: nothing more.

`UserEvent::Delivered` records where it went (`Aside::record_delivery`) and flashes `[n]` or the
error.

### Looking again

`asides look` (or `look_again`) sends `asides://look`. The app asks `look::plan` whether it may:
the aside is recent enough, the pin's window is found again (its id, else its app and title), and
asides isn't open. A Mac captures that window alone (`capture::capture_window`); Windows and Linux
capture its screen, only with nothing over it. The part around the pin is kept in the aside's
`looks/`, the menu bar flashes an eye, and the answer is the state's `looked`.

### Setting up

Until `onboarded`, the app opens the window on setup at launch (`--window`, page `setup`). It shows
how asides works first (the basics played, as Help does). Its steps change `config.toml` as the
settings do, and ask the app through links: `asides://permission`
(macOS's prompt; Automation with `AEDeterminePermissionToAutomateTarget`, the app started first),
`asides://setup` (the step reached, to go on after a restart; `done` ends it), `asides://login`
(opening at login, as General's switch does). While the window is open, the app looks at the
permissions and opening at login again, off the main thread, into `state.permissions` and
`state.open_at_login`, when an app comes to the front (back from System Settings, or a prompt
answered), when Accessibility changes for an app, and when tccd says any permission changed
(`com.apple.tcc.access.changed`, while the user is still in System Settings); a change heard
during a look means one more look after it. A running app keeps its first answers for Screen
Recording (`CGPreflightScreenCaptureAccess`) and Accessibility (`AXIsProcessTrusted`, until a
notification reaches its main thread, possibly after the look it started read), so the look asks a
new process, `asides-app --permissions`, which is asides' too. Screen Recording allowed since
asides started is used only by a new process: the row says so (`screen_needs_reopen`) and its
Reopen asides (`asides://reopen`) quits, while `asides-app --reopen-after PID` waits for that
exit (kqueue) and opens asides again with its window.

### Updating

The updater (`asides-app/src/update.rs`) reads `appcast.json` from the latest GitHub release
(written by `scripts/make-feed.py` in the release workflow), 20 s after launch and every 6 hours
with `auto_update`, or when asked (`asides://update`). A release holds a file for each system
(`Release::download`): the Mac's at the top level, where older copies read it, Windows' and Linux's
by architecture. `Flow` turns replies and clicks into `state.update`, which the window's sidebar and
the menu show. The new copy shows the notes it was handed (`Status::handed_over`) until they're seen
(`whats_new_seen`).

- **macOS:** a newer release is downloaded, checked (size and SHA-256, `codesign`, the same team and
  bundle ID, Gatekeeper, the version) and unpacked. When asides quits (or restarts for it),
  `update::install` starts a script in its own process group: it copies the update beside the app,
  waits for asides to exit, swaps them by renaming, and reopens asides.
- **Windows:** the installer is downloaded and checked (size and SHA-256, the release key's minisign
  signature naming that very file: `signature.rs`, Authenticode by the running copy's publisher:
  `windows/authenticode.rs`). When asides quits, a PowerShell script waits for it to exit, runs the
  installer silently and reopens asides. Only a signed copy the installer put in place updates.
- **Linux:** no download. Installing belongs to the package manager, so a copy installed from a
  release says a new one is out and opens the page (`Status::manual`).

## Invariants

Break these only on purpose, and update this list.

1. **`asides-core` is platform-independent**: no AppKit, objc2 or audio crates. On Windows it reads
   what only the system knows through Win32 (processes, monitors, the registry's PATH), behind
   `cfg(windows)`; on Linux through `/proc` and D-Bus (`portal.rs`).
2. **Nothing polls.** Everything waits on what happens (input, notifications, FSEvents through
   `watch.rs`, kqueue, a process ending, a channel) or sleeps until the exact time something is
   due. A timer only where nothing says, and the code says why (the update check, the watchdog's
   deadline: a stuck thread can't say so; a clip on Windows and X11, where nothing says when the
   screen changes).
3. **AppKit, tray and menu objects are touched on the main thread only** (the pasteboard excepted);
   on Windows, each window's messages on the thread that made it (UI Automation on a thread of its
   own).
4. **Only the worker creates asides**, in order. Records change after only to note delivery (a new
   file renamed over the old), an edit in History (only a message `markdown::check_message`
   passes), deletion, or pruning. What agents look at again goes beside it, in its `looks/`.
5. **An aside is typed in as the user would**: nothing installed in or changed for the agents.
6. **Never into a session the user didn't choose.** Dev hooks send to the history unless `--to`.
7. **Transcripts are verbatim**: no prompt, vocabulary or post-processing (a prompt silently dropped
   words in testing).
8. **The CLI ↔ app protocol is `link.rs` plus `state.rs`.** Change both sides together.
9. **Launch Services launches the app**, never a terminal (or the terminal gets the microphone
   permission, and the app dies with it). On Windows and Linux, one copy runs per user
   (`instance.rs`).
10. **Binary names differ by more than case** (case-insensitive APFS).
11. **Stable signing identity, hardened runtime**: permissions follow the identity; every capability
    needs an entitlement.
12. **No new permissions without discussion.** Today: Microphone, Screen Recording, Accessibility
    (optional), Automation for Terminal, Ghostty and iTerm. Not Input Monitoring. On Windows, only the
    microphone. On Linux, where the kernel requires it, `cap_sys_ptrace` on `asides-keys` alone,
    which the user grants; a Wayland desktop may ask once before a screenshot.
13. **`asides mcp` writes only JSON-RPC to stdout**, and its tools are read-only (and marked so):
    `look_again` only adds a picture to the aside's `looks/`, as far as `look::plan` allows.
14. **The overlay needs no permission**: the app captures and identifies. Its stdout carries only
    protocol lines.
15. **Measuring logic stays in `asides-core`**, shared by the overlay, `asides measure` and
    `measure_image`.
16. **On-screen UI is GPUI**, in `asides-overlay`. Exported images use AppKit (GPUI can't render
    offscreen), following `style.rs`; on Windows and Linux, tiny-skia (`win/export.rs`).
17. **Each aside goes to one place**: a session, a new session, or the history.
18. **Only an asides checked to be the same publisher's, of the version promised, replaces asides**
    (macOS: notarized, the same team; Windows: the release key and the same Authenticode publisher),
    and only once it has quit. Copies that aren't signed never update themselves, and on Linux none
    does.
19. **What goes wrong is in the log**: errors as problems (`log::problem`, `App::fail`), panics,
    standard error, how an overlay ended, slow and stuck main threads, the overlay's clock spinning.
    A frozen overlay stuck 10 s ends itself (`abort`: macOS keeps a report of where it was).
20. **Everything works from the keyboard.** In the asides window, Tab reaches whatever can be
    clicked (a group, like a segmented control or a list, is one stop its arrows go through), and a
    ring shows what has the keyboard only after a key moved it (`controls::focus_ring`; a click hides
    it, and a click on a button leaves the keyboard where it was). On the frozen screen, every button on the
    pill has a key, and the menus and lists take the arrows and Return.

## Persistent state

| Path | Written by | Notes |
|---|---|---|
| `~/.asides/history/<id>/` | worker; main thread for deliveries and looks | `aside.json` (with where each pin was), `message.md`, `images/`, `audio/`, `looks/` (what agents looked at again); `ASIDES_HOME` moves it |
| `~/Library/Application Support/asides/config.toml` | app, window, user | reloaded on change |
| `…/asides/state.json` | app | status, sessions, folders, the pill's place, the last aside, the update, What's New seen, permissions, opening at login, setup, what agents last looked at again |
| `…/asides/window.json` | window | how wide its sidebar and History's list were dragged, where it was and how big (its display, maximized or full screen) |
| `…/asides/models/` | download thread | `.part` until the SHA-256 checks |
| `/usr/local/bin/asides` | app | a link, for a copy installed by hand |
| `$TMPDIR/asides-sessions/*.sh` | app | new-session launch scripts (delete themselves) |
| `~/Library/Caches/asides/updates/<version>/` | updater | `staged/asides.app`, `install.sh`, `install.log` (Windows: in `%LOCALAPPDATA%\asides\updates`, the installer and its logs); removed once that version runs |
| `$TMPDIR/asides-overlay-<pid>-<n>/` | app, overlay | a session's pixels, spec, result; removed on exit |
| `~/Library/Logs/asides/asides.log` | app, overlay, window | a line each, `!` for a problem; `asides.log.1` past 4 MB |
| `~/Library/Application Support/Wispr Flow/flow.sqlite` | Wispr Flow | read-only, with `wispr_flow` on |

## Design decisions

- **Typed into the terminal, not pushed through MCP.** MCP can't post into a chat; Claude Code's
  channels need a launch flag; hooks add hidden context. Typing works for every agent, shows in the
  chat, and queues while the agent is busy. How each agent takes text, Return and images in each app
  was measured, and is documented in `deliver.rs`.
- **The session typed into last**: the terminal device's access time (what `w` uses), for any
  agent in any app, with nothing installed.
- **A history, not notes in the repo**: asides aren't tied to a repo, and nothing needs ignoring.
- **The pill, not a toolbar**: the default path must beat a screenshot. Annotate is the default,
  pins open no card (unless the microphone is off: then the user types), everything else is a key
  away.
- **Press, not hold**: holding `⌃⌥` while clicking makes right-clicks and changes measuring.
- **English model by default, downloaded on request**: smaller, never mistakes the language, and
  asides works without one. On 54 synthetic clips (`compares_models`), `small.en` had a 0.8% word
  error rate at 0.34 s a clip, against 0.4% at 1.30 s for `large-v3-turbo`. With a strong accent,
  `large-v3-turbo` with `languages = ["en"]` was the most accurate.
- **Measure a frozen frame**: what's measured is exactly what's in the screenshot, nothing moves.
  Captured with ScreenCaptureKit in sRGB, so colors match the CSS that drew them.
- **Edges are sharp, visible changes along a contour**, so measuring works over glass, gradients,
  soft shadows and grainy wallpapers. The rules are in `measure.rs`'s module docs and AGENTS.md's
  pitfalls. A frozen screen's edges are found once (`measure::Edges`), then every snap reads them.
- **A standby overlay**: GPUI, its windows and Metal shaders are ready before the shortcut. Opening
  went from 262 ms to 109 ms.
- **Talk in order**: every pin, measurement and shot carries its time, so it lands where the user
  was speaking.
- **Elements through accessibility**: browsers expose DOM ids, classes and the URL, and it covers
  native apps too. Without the permission, pins name the app and window.
- **Anything on screen, not just the web**: no DOM toolbar, no design-app hand-offs.
- **Session markers dropped**: agents mark their processes (`CLAUDECODE`, `CLAUDE_CODE_SESSION_ID`…)
  and `open` passes them on, so the app strips them (`agents::session_markers`) before starting
  terminals.
- **whisper.cpp via whisper-rs, with Metal**: every language, fast, built by cargo. One pass after
  stop; detection limited to `languages`. Apple's SpeechAnalyzer has no Romanian.
- **Links plus a state file, not a socket**: Launch Services gives a single instance and launches on
  demand.
- **The status item is the app's mark**: brackets around a state, drawn as template images on a
  22 pt canvas (tray-icon's limit).
- **Carbon hot keys**: no Accessibility needed.
- **`/usr/local/bin` for the command**: on every shell's `PATH`; Homebrew links into its own `bin`.
- **Updates trust Apple on a Mac, as Diri's do**: Developer ID and notarization, checked on the
  download, instead of Sparkle and a signing key of our own to keep. Windows has no notarization,
  so its updates need two signatures, as Helio's do: the release key says it's a release, Authenticode
  says who made it. The feed is a release asset, so publishing a release publishes the update.
- **Releases are built in CI, as Helio's are**: what builds runs third-party build scripts and holds
  no secrets; what signs builds nothing, and only `main` can read the secrets.
- **Opening at login is macOS's**, not a setting: `SMAppService`'s main app, which System Settings
  → General → Login Items changes too. The app asks macOS and publishes what it says; a copy in
  `config.toml` would drift from it. Turned off there, only there can it be turned on again.
- **Wispr Flow through its database**, read with `/usr/bin/sqlite3`, columns discovered at run
  time.
