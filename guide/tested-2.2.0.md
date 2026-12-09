# How 2.2.0 was tested

The record behind [What's been tested](tested.md): each check run on the code released as 2.2.0,
how it was run, and what it showed. Run on 6 December 2026, on the maintainer's Mac and in virtual
machines on it.

## The code

`main` at `cea3cb4` (pull requests #65, #66, #68 and #69), with
[#71](https://github.com/mihaicristianfarcas/asides/pull/71) (the fixes these checks led to) and
[#70](https://github.com/mihaicristianfarcas/asides/pull/70) (these pages, and the oldest systems
releases install on). Builds still said 2.1.1: the version changes when it's released. Fixes made
during the checks were checked where they apply: the Windows command's pipe on Windows, the
PKGBUILD's font on Arch. The message for a translocated Mac copy has only its unit test.

## Machines

| Name here | What | How it ran |
|---|---|---|
| The Mac | MacBook Pro 14-inch, M4 Pro, macOS 27.2.1 (26B131), its built-in display | – |
| macOS 26 VM | macOS 26.6.2 (25G83), 4 cores, 6 GB, no sound device | tart 2.42.0, Cirrus Labs' `macos-tahoe-vanilla` image |
| macOS 14 VM | macOS 14.8.7 | tart, `macos-sonoma-vanilla` |
| Windows PC | Windows 11 Pro 26H2 (26300), x64, Ryzen 7 5700X, RTX 3070 Ti, 2560×1440 @ 143 Hz, WSL 2.7.8 (Ubuntu 26.04) | Real hardware (interactive Session 1 via scheduled task, and SSH) |
| Windows VM | Windows 11 Pro 24H2 (26100), Arm64, 6 cores, 6 GB, no GPU, no sound device | UTM (QEMU on Hypervisor.framework), installed unattended |
| Linux PC | Ubuntu 24.04.5 LTS, x86_64, Ryzen 7 5700X, RTX 3070 Ti (NVIDIA 620.73, Vulkan 1.4), GNOME on X11, 2560×1440 | Real hardware (live `DISPLAY=:1` desktop and SSH) |
| Linux VMs | Ubuntu 24.04, Debian 13, Fedora 44 (with KDE Plasma 6.8.2), openSUSE Leap 16.1, all Arm64 | Lima (Virtualization.framework) |
| Arch container | Arch Linux ARM, Mesa 26.3.1 | Podman, in the Ubuntu VM |

## On the Mac

- **`make e2e`**, with `E2E_AGENTS=1`: passed with 0 failures (re-run 9 December 2026). Transcribing
  English and Romanian recordings, measuring, pins, follow-ups, sending to a stand-in agent in Diri,
  Terminal, tmux, GNU screen 4.0 and Neovim's terminal, and to real Claude Code (tmux and screen),
  Codex (tmux) and Antigravity CLI 1.5.21 (tmux and screen) with no network (their transcripts and
  history say what arrived), copying, and the MCP server.
- **The MCP server** (re-checked 9 December 2026): Codex 0.168.0 (`codex mcp add asides -- asides
  mcp`) and Antigravity CLI 1.5.21 (`agy mcp add asides asides mcp`) both spawned `asides mcp` and
  completed `initialize` and `tools/list`.
- **Opening**: a program pressed `⌃⌥Space` 10 times, each time waiting until asides' full-screen
  window was in the system's list of windows on screen, then pressed `Esc`. Median 104 ms (94 to
  115 ms); 140 ms for the first opening after asides started.
- **Agents**: Gemini CLI, Qwen Code, Kilo Code, Crush, goose, Continue CLI, Mistral Vibe, iFlow CLI,
  Cline, Aider and Pi, each installed in a folder of its own and run in tmux with a home of its own,
  made-up API keys and no network (`sandbox-exec`). asides listed each session (`asides sessions`)
  and sent it one aside; the pane showed the aside as one message, the text with the screenshot's
  path, sent, then the agent failing to reach its API. Copilot CLI took the aside but answers
  nothing without a GitHub login; Auggie asks for a login before anything.
- **Pi**: before #71, asides listed its session "in an unknown terminal" and couldn't type into it;
  with #71, "in tmux", and the aside arrived as with the others.
- **The MCP server**: the website's lines for Claude Code and Gemini CLI added it, and both
  connected. Codex's and Copilot CLI's added it; whether they connect wasn't checked. OpenCode's
  wrote its settings.
- **Updates**: `updates_a_real_release` downloads two real releases (0.7.3 and 0.7.4), checks the
  newer one's size, checksum, minisign signature and notarization, and swaps it over the older.
  Passed.
- **Signatures**: 2.1.1's app passes Gatekeeper as notarized (`spctl`), and every file of the
  2.1.1 release has a minisign signature beside it (the x64 Windows installer's checked with
  `minisign -V`).

## In the macOS 26 VM

The candidate was built with `make bundle` and signed with the Developer ID, not notarized; the
image ships with Gatekeeper off, so it was set to "App Store & Known Developers" in System Settings
first. The VM's screen was driven through tart's VNC server, and everything else over SSH.

- **First launch**: the welcome window, and the offer to link the `asides` command.
- **`scripts/e2e.sh`** (a dev-hooks build of the same code): 65 checks passed, 0 failed. The same
  as on the Mac without the real agents, sending into Terminal (there's no Diri there) and GNU
  screen 4.0; tmux, Zellij and Neovim weren't installed. The first two runs stalled at the
  Romanian recording: the VM's sound device hung CoreAudio, and asides plays its sounds on its main
  thread. Started without one (`tart run --no-audio`), it passed.
- **Permissions in setup** (#68), with System Settings in front the whole time:
  - Accessibility switched on: asides' row said **Allowed** within 2 seconds. Off: **Open System
    Settings…** again. On again: **Allowed**.
  - Screen Recording switched on: while macOS's own "Quit & Reopen / Later" prompt still showed,
    the row said **Allowed**, with **Reopen asides**. After **Later**, **Reopen asides** quit asides,
    and a new process opened its window on the same step of setup, with Screen Recording usable.
- **Freezing**: the first freeze asked "asides is requesting to bypass the system private window
  picker and directly access your screen and audio"; after **Allow**, the screen froze under the
  pill. A click pinned a row of the setup window, a note was typed into its card, and Return sent
  it: kept in History (no agent ran there), with its screenshot and pin 1 where it was clicked. A
  second freeze over System Settings named the sidebar row pinned by its role (`cell`).
- **Updating itself**: 2.1.0's disk image, downloaded and marked as downloaded by Safari, its
  `asides.app` dragged into Applications in Finder, and opened. 23 seconds later 2.1.1 was
  downloaded, checked and ready; on `asides quit`, 2.1.1 was in place within a second, still
  notarized ("source=Notarized Developer ID"), and started as 2.1.1.
- **A translocated copy**: opened from the disk image, or copied into Applications with `ditto`,
  macOS ran it from a read-only copy (App Translocation), and the update failed with "asides can't
  write to …/AppTranslocation/…/d (download it from the website instead)". #71 makes it say to drag
  asides from the disk image into Applications in Finder.
- **Homebrew** 7.0.19, from its signed package: `brew install --cask
  mihaicristianfarcas/asides/asides` installed 2.1.1 (not translocated) and linked `asides` into
  `/opt/homebrew/bin`.

## In the macOS 14 VM

The 2.1.1 release, and the candidate built for macOS 14, both closed as they started: dyld found no
`MTLResidencySetDescriptor`, a Metal class macOS 15 added. Releases now need macOS 26 (#70).

## On the Windows PC (9 December 2026)

- **Building and unit tests**: `cargo clippy --workspace --all-targets --features
  asides-app/dev-hooks -- -D warnings` (0 warnings on Rust 1.96), `cargo test --workspace` (all
  passed), plus hardware `--ignored` tests (`captures_every_screen`, `prints_the_place_in_front`,
  `records_an_area`). `scripts\package-windows.ps1` built `asides-2.1.1-windows-x64.zip` and
  `asides-2.1.1-windows-x64-setup.exe`; verified `ggml-cpu.vcxproj` compiles with `/O2`
  (`MaxSpeed`), `/MT` (`MultiThreaded`), `AVX2`, and `GGML_NATIVE=OFF`.
- **Installer and uninstaller** (17/17 passed): silent install over a running 2.1.1 copy (hashes
  verified), `HKCU\Environment\Path`, `asides://` registration, `Open at login` toggle
  (`HKCU\...\Run\asides`), and `unins000.exe /VERYSILENT` while running (stopped app, removed
  install dir, PATH, URL scheme and Run entry, preserved `%LOCALAPPDATA%\asides` and `~/.asides`).
- **Features and GPU UI** (36/36 passed): asides window rendered with DWM acrylic in dark and light
  mode on the RTX 3070 Ti; pipe fix (`asides open | Out-String`, 17 ms); freeze taking keyboard
  without click, pill animations and Esc closing with 0 overlay clock spins; `medium.en`
  transcribing English in 7.5–7.9 s; scripted Measure/Pins/Arrows/Shot/R/Undo/Redo and `asides
  measure`; real freeze + Edge UI Automation naming `button "Save Changes"` (`#save-btn.primary.cta`
  and page URL); `asides look 1` succeeding and refused while open; real screen clip (8 frames) and
  pin-area clip (8 frames) over animated Edge; `asides://copy` (Markdown + HTML); `asides.exe mcp`
  over stdio (4 read-only tools, inline image, `measure_image`).
- **Terminals and WSL 2.7.8 (Ubuntu 26.04)** (32/32 passed): real Claude Code (`2.1.287`) in Windows
  Terminal, Console (`conhost.exe`), and New Session in both (verified transcripts and screenshots);
  stand-in wire-bytes check in Console; real Claude Code (`2.1.285`) in WSL via Windows Terminal
  tab, Console window and `tmux` (verified transcripts and `/mnt/c` screenshots); stand-in in WSL
  GNU `screen` (verified `/mnt/c` path, bracketed paste and Return).

## In the Windows VM

Programs with windows ran in the desktop's session, started by a scheduled task (an SSH session
has no desktop), and everything else over SSH.

- **The signature**: 2.1.0's Arm64 installer, downloaded from the release: `Get-AuthenticodeSignature`
  says Valid, by Certum's certificate for "Open Source Developer Farcaș Mihai-Cristian".
- **Updating itself**: 2.1.0 installed (`/VERYSILENT`) and started. 22 seconds later it had
  downloaded 2.1.1's installer (9,567,448 bytes) and kept it after its checks (size, SHA-256,
  minisign, the Authenticode publisher). On `asides quit`, 2.1.1 was installed 3 seconds later
  (the installer's log: "Installation process succeeded."), and started as 2.1.1.
- **Building**: `scripts\package-windows.ps1` on the VM: 14 minutes, the installer and the zip.
- **Installing over a running asides**: from the desktop's session, the installer closed it and put
  the new build in place (its hash checked). From SSH it rolled back, because Windows' Restart
  Manager can't close an app in another session: no user installs that way.
- **Freezing, a pin, sending**: a stand-in agent (`scripts/e2e-agent.c`, built as `claude.exe`)
  ran in Windows Terminal in a scratch folder, listed as "Claude Code (shop) … in Windows
  Terminal". `asides open` froze the screen; a click (`SendInput`) pinned the welcome window's
  button, a note was typed, and `asides open` sent it. The stand-in got the screenshot's path as a
  bracketed paste, then the text as one, then Return; the screenshot had pin 1 on the button. The
  pin named the window, not the button: asides' own window gives UI Automation no elements.
- **Talking**: `asides download` (the default model, small.en, 190 MB), then `asides simulate` of an
  English recording to the stand-in (a dev-hooks build of the same code): sent 4 seconds after the
  app started, as a bracketed paste and Return, with one word misheard ("Aerotos").
- **Found**: when asides wasn't running, a command that starts it (`asides download`, `simulate`,
  `open`) handed it the command's own output pipe, and a script reading that output waited until
  asides quit: `asides download | Out-String` hung for 30 seconds, until asides was stopped. Fixed
  in #71: the same script returns in 1.5 seconds.

## On Linux

- **Ubuntu 24.04.5 LTS PC (x86_64, RTX 3070 Ti, GNOME on X11, 9 December 2026)**:
  - **Build, lint and unit tests**: `cargo clippy --workspace --all-targets --features
    asides-app/dev-hooks -- -D warnings` (0 warnings on Rust 1.100.1), `cargo test --workspace` (all
    passed), and all 4 hardware `#[ignore]` tests on `DISPLAY=:1` (`captures_every_screen`
    2560×1440, `records_a_clip`, `records_an_area`, `prints_the_place_in_front`).
    `scripts/package-linux.sh` built `asides_2.1.1_amd64.deb` (15 MB) and
    `asides-2.1.1-linux-x86_64.tar.gz` (20 MB), with CMake `-O3 -DNDEBUG`, `AVX2` and
    `GGML_NATIVE=OFF`.
  - **GPU UI, tray, freeze, AT-SPI, Looking Again and clips**: asides window rendered in dark and
    light mode on NVIDIA Vulkan 1.4.357 (no software fallback); StatusNotifierItem registered with
    GNOME's AppIndicator watcher (`ubuntu-appindicators`) with no errors; `asides open` froze the
    screen, took keyboard focus without a click, ran pill animations (`M`/`D`/`Tab`) and closed on
    `Esc` with 0 clock spins and 0 log problems; `medium.en` transcribed English in 6.8–7.7 s;
    scripted Measure/Pins/Arrows/Shot/R/Undo/Redo and `asides measure` passed; real freeze over
    Firefox (`http://127.0.0.1:18765/test-page.html`) identified `push button "Save Changes"` and
    the page URL via AT-SPI; `asides look 1` cropped only Firefox's window and was refused while
    asides was open; real screen clip (9 frames) and pin-area clip (9 frames) captured every
    animation state over 2.5 s; `asides://copy` put Markdown on the X11 clipboard; `asides mcp`
    passed all checks.
  - **Terminals and New Session**: stand-in agent discovered and delivered (screenshot path,
    bracketed paste, text, Return) in `tmux`, GNU `screen 4.9`, `xterm` via `asides-keys`
    (`cap_sys_ptrace=ep`, `ptrace_scope=1`), and GNOME Terminal via `asides-keys`; `asides://new-session`
    launched a new session in GNOME Terminal in the target repo with the aside as its first message.
  - **Packages**: x86_64 `.tar.gz` `install.sh` + `scripts/smoke-linux.sh` + `install.sh --uninstall`
    passed, and x86_64 `.deb` payload passed `scripts/smoke-linux.sh`.
- **Ubuntu 24.04 VM**: `scripts/e2e-linux.sh` on an Xvfb display: 34 checks passed, 0 failed,
  sending into tmux, and into xterm through the helper.
- **The packages**, each installed as its system installs it, then started under Xvfb with
  settings and history of their own: `asides status` says it runs, `asides open` puts a full-screen
  window of the overlay up, and `asides quit` ends it.

  | System | Package | Result |
  |---|---|---|
  | Debian 13 | `.deb`, `apt install` | Works |
  | Fedora 44 | `.rpm`, `dnf install` | Works |
  | openSUSE Leap 16.1 | `.rpm`, `zypper install --allow-unsigned-rpm` | Works. Without that flag zypper aborts ("Package header is not signed!"). With every font removed, both windows crashed; #71's `.rpm` brought Adwaita Sans along, and they didn't |
  | Ubuntu 24.04, a user with nothing else installed | `.tar.gz`, `install.sh` | Works; `install.sh --uninstall` removed it |
  | Arch Linux ARM | `makepkg -si` beside the PKGBUILD, the archive put beside it (not downloaded) | Installed and froze, but both windows crashed: nothing brought a font. #71's PKGBUILD brings DejaVu, and they didn't |

- **KDE Plasma on Wayland**: a headless KWin 6.8.2 (`kwin_wayland --virtual --xwayland`) in the
  Fedora VM, with OpenGL from Mesa's software renderer on `vgem`'s render node, and the session's
  variables as Plasma sets them (`XDG_CURRENT_DESKTOP=KDE`). The installed `.rpm` started, its
  window drew, and `asides open` froze the screen under the pill, the freeze taken through KWin's
  screenshot interface, which asides' desktop entry allows. Mesa's `device_select` Vulkan layer
  crashed looking for a PCI device behind `vgem` (a VM's, not a computer's): it was turned off
  (`NODEVICE_SELECT=1`). Not checked there: pins and typing (xdotool's clicks didn't reach asides),
  the shortcut (no kglobalaccel ran) and clips (no KDE portal ran).

## Problems found

| Problem | Where | Now |
|---|---|---|
| asides couldn't type into Pi | Mac | Fixed (#71) |
| With no font installed, both windows crashed | openSUSE (`.rpm`), Arch (PKGBUILD) | Fixed: both packages bring one (#71) |
| zypper aborts on the `.rpm`'s unsigned header | openSUSE | The install steps add `--allow-unsigned-rpm` |
| A script reading a command's output waited until asides quit | Windows | Fixed (#71) |
| A copy opened from the disk image can't update, and said to download it again | Mac | Its message says what to do (#71) |
| A hung sound device hangs asides: its sounds play on the main thread | macOS 26 VM (its sound device) | Open: not seen on a Mac |
| asides doesn't start on macOS 14 | macOS 14 | Releases need macOS 26 (#70) |
| `cmake-rs` dropped `/O2` on MSVC, leaving `whisper.cpp` unoptimized (>90 s for `medium.en`) and `GGML_NATIVE=ON` | Windows x64 | Fixed in `scripts/package-windows.ps1` (`medium.en` now 7.5 s) |
| UI Automation greedy descent stopped at Chromium's empty `Intermediate D3D Window` pane instead of the element under the pin | Windows (Edge/Chromium) | Fixed: bounded DFS in `windows/elements.rs`, plus skipping alpha-0 layered windows |
| New Console sessions started via `asides launch` weren't discovered after the launcher exited | Windows Console | Fixed in `sessions_windows.rs` (`console_of` and `in_front`) |
| Unthrottled `follow_now` redraw loop (and unfiltered WinEvent/1000 Hz mouse wakeups) tripped the 1000/s overlay clock spin guard | Windows | Fixed in `overlay/src/{ui,windows,win/native}.rs` |
| Settings "Let agents look again" copy said "menu bar" on Windows/Linux | Windows, Linux | Fixed in `overlay/src/window.rs` |
| Clean exit (status 0) of the standby overlay on logout was logged as a problem in `asides status` | Linux (and all) | Fixed in `asides-app/src/main.rs` (`log::write` on exit 0) |
| Ubuntu Snap apps set `WM_CLASS` to `<name>_<name>` (e.g. `firefox_firefox`) | Ubuntu (X11) | Fixed in `linux/elements.rs` (`app_class`) |
| Unused `zip` dependency in `asides-core` warned on Rust 1.100 | All | Removed from `crates/asides-core/Cargo.toml` |
| Toolbar tooltips flashed and opened chaotically (mid-fade reversal snap, 0 ms hover-open on `?`/target, overlapping fading sheets, X11 stale-swapchain `draw_now`) | Ubuntu (X11) and all | Fixed in `controls.rs`, `ui.rs`, `lin/native.rs`, and GPUI X11 `sync_size` |
| History GUI had a 32 px blank strip under GNOME's X11 title bar, with rounded top corners and squared bottom corners | Ubuntu (GNOME X11) | Fixed: Linux CSD with all 4 corners rounded in `window.rs` (`framed`), and `page_strip` omitted under desktop title bars |

## By the maintainer, by hand

- Speaking into a microphone on Windows and on Linux: transcribed.
- **Restart to update**, on a Mac and on Windows: the update installed, and asides reopened on it.

## Not run

- KDE on real hardware, and KDE's pins, typing, shortcut and clips.
- Linux Mint, Wispr Flow itself, and the agents and terminals [What's been tested](tested.md) lists
  as not tried.

## Doing it again

- **macOS VMs**: `tart clone ghcr.io/cirruslabs/macos-tahoe-vanilla:latest tahoe`, then `tart run
  tahoe --no-audio --vnc-experimental` (user and password `admin`); SSH to `tart ip tahoe`. Set
  Gatekeeper in System Settings before installing a build that isn't notarized.
- **Windows**: a Windows 11 Arm64 VM in UTM, OpenSSH, and CONTRIBUTING.md's build tools. Start
  programs with windows from a scheduled task in the desktop's session (AGENTS.md's Windows
  pitfalls).
- **Linux**: Lima VMs; `scripts/e2e-linux.sh`, and `scripts/smoke-linux.sh` after installing a
  package. For KDE, see CONTRIBUTING.md.
