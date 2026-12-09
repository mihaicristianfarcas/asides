# What's been tested

Where asides has been seen working, how that was checked, and what nobody has tried yet. Checked on
6 December 2026, on the code released as 2.2.0. Tried it somewhere this page doesn't list? A
[tester report](https://github.com/mihaicristianfarcas/asides/issues/new?template=tester-report.yml)
takes two minutes. Each check, how it ran and what it showed: [How 2.2.0 was tested](tested-2.2.0.md).

A version before 2.2.0 is named with the pull request that recorded the check: 2.2.0 itself wasn't
run there.

## Systems

| System | How it was checked | Result |
|---|---|---|
| macOS 27.2.1, Apple silicon (an M4 Pro MacBook Pro) | The maintainer's daily use, and `make e2e` with `E2E_AGENTS=1` (transcribing, measuring, pins, sending to Claude Code, Codex and Antigravity CLI, copying, the MCP server) | Works |
| macOS 26.6, Apple silicon (a VM) | `scripts/e2e.sh`: 65 checks through the installed app, sending into Terminal and screen; setup's permissions allowed and asides reopened; a freeze, a pin and a note; 2.1.0 updating itself to 2.1.1; Homebrew's install | Works |
| Windows 11 26H2 (26300), x64 (a PC, Ryzen 7 5700X, RTX 3070 Ti) | The x64 installer over a running 2.1.1 copy and uninstaller while running; asides window with DWM acrylic (dark and light); freezing, taking keyboard without a click, Edge UI Automation (name, selector, URL), Looking Again, screen and pin-area clips, transcribing `medium.en`, measuring, follow-ups, `asides://copy`, the MCP server; real Claude Code in Windows Terminal, Console, and New Session in both | Works |
| Windows 11 24H2, Arm64 (a VM) | The installer over a running copy; a freeze, a pin and a note sent into a stand-in agent in Windows Terminal; a recording transcribed and sent; 2.1.0 updating itself to 2.1.1. Before: Claude Code and Codex (1.1, [#22](https://github.com/mihaicristianfarcas/asides/pull/22)), clips (2.0, [#51](https://github.com/mihaicristianfarcas/asides/pull/51)) | Works |
| Windows 11 26H2 with WSL 2.7.8 (Ubuntu 26.04) | Real Claude Code in a Windows Terminal tab, a Console window and `tmux` (transcripts and screenshots), plus a stand-in agent in GNU `screen` | Works |
| Ubuntu 24.04.5, GNOME on X11, x86_64 (a PC, Ryzen 7 5700X, RTX 3070 Ti, NVIDIA 620.73) | The window in dark and light mode (Vulkan 1.4); StatusNotifierItem on GNOME AppIndicator; freezing, taking keyboard without a click, Firefox AT-SPI (button name and URL), Looking Again, screen and pin-area clips, transcribing `medium.en`, measuring, follow-ups, `asides://copy`, `asides://new-session`, the MCP server; `tmux`, GNU `screen` 4.9, `xterm` and GNOME Terminal via `asides-keys` (`cap_sys_ptrace`); x86_64 `.tar.gz` (`install.sh` / `--uninstall`) and `.deb` smoke tests | Works |
| Ubuntu 24.04, Arm64 (a VM) | `scripts/e2e-linux.sh` on an X11 display (Xvfb): 34 checks, sending into tmux, and into xterm through the helper. The same 34 passed on headless GNOME Shell (Wayland) in 1.1 ([#23](https://github.com/mihaicristianfarcas/asides/pull/23)) | Works |
| Ubuntu 24.04.5, GNOME 46 on Wayland, x86_64 (a laptop) | A `.deb` of 2.2.0's Wayland changes, before the rest of 2.2.0 joined them ([#66](https://github.com/mihaicristianfarcas/asides/pull/66)): real keyboard and mouse, the window, clips through screen sharing | Worked |
| Debian 13, Arm64 (a VM) | The `.deb` installed with `apt`: asides started, froze the screen (X11) and quit | Works |
| Fedora 44, Arm64 (a VM) | The `.rpm` installed with `dnf`: the same | Works |
| openSUSE Leap 16.1, Arm64 (a VM) | The `.rpm` installed with `zypper`: the same | Works, with the step [below](#known-problems) |
| Ubuntu 24.04, Arm64 (a VM) | The `.tar.gz`'s `install.sh`, as a user with nothing else installed: the same, then `install.sh --uninstall` | Works |
| Arch Linux ARM (a container) | `makepkg -si` beside the PKGBUILD: the same | Works, with [#71](https://github.com/mihaicristianfarcas/asides/pull/71)'s font |
| KDE Plasma 6.8 on Wayland (a VM) | The `.rpm` under a headless KWin: asides started, its window drew, and it froze the screen through KWin's screenshot interface. Pins weren't checked: 1.1 ([#23](https://github.com/mihaicristianfarcas/asides/pull/23)) checked a freeze over Konsole and pins | Works; pins unchecked |
| Linux Mint and KDE on real hardware | Not run | Untested |

Releases need macOS 26 or later on Apple silicon, or Windows 11: they don't install on older systems,
and copies there aren't offered new releases. (2.1.1 didn't start on macOS 14 at all: in a VM with
14.8.7, dyld refused a Metal class that macOS 15 added.)

## Agents

asides types each aside into the agent's terminal, as you would, so an agent needs nothing
installed. What differs between agents is how asides recognizes one, names its session and starts a
new one.

**Tried end to end**: an aside sent, and what arrived checked.

| Agent | Where | How it was checked |
|---|---|---|
| Claude Code | tmux and screen on a Mac (`make e2e`); Diri and Ghostty (daily use); Windows Terminal, Console, New Session and WSL (WT, Console, tmux) on Windows 11 x64 | Its transcript: the text, with the screenshot attached as a picture |
| Codex | tmux on a Mac (`make e2e`); Windows Terminal (1.1) and WSL (2.0) | Its rollout: the text, with the screenshot's path |
| Antigravity CLI | tmux and screen on a Mac (`make e2e`, `agy` 1.5.21); Ghostty and Diri (daily use); Windows Terminal and WSL (2.1.1, [#64](https://github.com/mihaicristianfarcas/asides/pull/64)) | Its history: the text, with the screenshot attached as a picture |
| OpenCode | Diri (daily use) | The maintainer's own asides, in their history |
| Gemini CLI, Qwen Code, Kilo Code, Crush, goose, Continue CLI, Mistral Vibe, iFlow CLI, Cline, Aider | tmux on a Mac | Its screen: the aside arrived as one message, the text with the screenshot's path, and was sent |
| Pi | tmux on a Mac ([#71](https://github.com/mihaicristianfarcas/asides/pull/71)) | The same |

The last row's agents were each installed in a folder of their own and run with a home of their own,
made-up API keys and no network (`sandbox-exec`). asides found each session and sent it one aside;
each agent showed it as the user's message, then failed to reach its API, as it had to.

**Recognized, not tried end to end:**

- **Copilot CLI**: typed into and sent, but without a GitHub login it takes no message ("You must be
  logged in to send messages"), so what arrived couldn't be seen.
- **Auggie**: asks for a login before it takes anything.
- **Cursor CLI, Droid, Amp, Kiro CLI, Kimi Code, Letta Code**: each needs an account, or its server to
  start. How each one's process looks was checked against its own build when asides added it (2.0,
  [#54](https://github.com/mihaicristianfarcas/asides/pull/54)).

## Terminals

| Where | 2.2.0 | Before 2.2.0 |
|---|---|---|
| Mac | Diri, tmux, GNU screen 4.0 and Neovim's terminal (`make e2e`); Terminal (`scripts/e2e.sh` on macOS 26); Ghostty (daily use) | iTerm 3.7.7, WezTerm, kitty and Zellij 0.46 (2.0, [#54](https://github.com/mihaicristianfarcas/asides/pull/54)) |
| Windows | Windows Terminal, Console (`conhost.exe`), New Session in both, and WSL 2.7.8 (Windows Terminal tab, Console window, tmux and GNU screen) | Windows Terminal (1.1 and 2.1.1); WSL (2.0) |
| Linux | tmux, GNU screen 4.9, xterm and GNOME Terminal through the helper (`asides-keys`), and New Session in GNOME Terminal | GNU screen 4.9 and 5.0 (2.0) |

No recorded check: Warp, VS Code, Zed, JetBrains' IDEs and Alacritty, where asides
types into tmux, Zellij or screen running in them; Konsole and other Linux terminals;
VS Code's terminal on Windows.

## Opening

`⌃⌥Space` to the frozen screen: a median of **104 ms** over 10 openings (94 to 115 ms), and 140 ms
for the first after asides starts. On an M4 Pro MacBook Pro with its built-in display, macOS 27.2.1.
A program pressed `⌃⌥Space`, waited until asides' full-screen window was in the system's list of
windows on screen, and pressed `Esc`, as when it was first measured
([#8](https://github.com/mihaicristianfarcas/asides/pull/8), 109 ms).

## Also checked

- **Signatures**: 2.1.1's app passes macOS's check as notarized, and every file of the 2.1.1 release
  has a minisign signature beside it (the x64 installer's checked with `minisign -V`). On Windows,
  `Get-AuthenticodeSignature` calls 2.1.0's Arm64 installer Valid, signed with Certum's certificate
  for "Open Source Developer Farcaș Mihai-Cristian".
- **The MCP server**: the website's lines for Claude Code, Gemini CLI, Codex (`0.168.0`) and
  Antigravity CLI (`1.5.21`) added it, and all four connected (`initialize` and `tools/list`).
  Copilot CLI's added it (connection unchecked); OpenCode's wrote its settings. Also checked directly
  over stdio on Windows x64 (`asides.exe mcp`).
- **Transcribing**: English and Romanian recordings on a Mac and on Linux (`make e2e`,
  `scripts/e2e-linux.sh`), and an English recording on Windows, with the default model. Speaking
  into a microphone: the maintainer's, on a Mac (daily use), on Windows and on Linux.
- **Wispr Flow**: `make e2e` joins dictations from a database laid out as Wispr Flow's history.
  Wispr Flow itself has no recorded test.
- **Updates**: 2.1.0 updated itself to 2.1.1 as it quit, on macOS 26 (a copy dragged into
  Applications in Finder) and on Windows 11 (the installer's copy), and started as 2.1.1.
  `updates_a_real_release` downloads 0.7.3 and 0.7.4 and swaps the newer over the older on 2.2.0's
  code. **Restart to update** installed an update and reopened asides on a Mac and on Windows (the
  maintainer, by hand).

## Not tested yet

- Linux Mint; KDE's pins, typing, shortcut and clips; KDE on real hardware.
- The agents and terminals listed above as not tried.

## Known problems

- **openSUSE**: `zypper` stops at "Package header is not signed!" and aborts unless told
  `--allow-unsigned-rpm`: the `.rpm` is signed with minisign, not with an RPM key.
- **A copy opened from the disk image** (or copied into Applications other than by Finder) runs
  from a read-only place and can't update itself: drag asides from the disk image into Applications
  in Finder. 2.2.0's message says so.

Fixed for 2.2.0 ([#71](https://github.com/mihaicristianfarcas/asides/pull/71)): on a Mac, asides
couldn't type into Pi (it listed its session "in an unknown terminal"); on a system with no font
at all (a minimal openSUSE or Arch), asides' windows closed as they opened, and the `.rpm` and the
PKGBUILD now bring one; on Windows, a script reading the output of a command that started asides
waited until asides quit.

## Running the checks yourself

- `make e2e`, on a Mac: installs a test build and drives it through the `asides` command, with
  recordings for the microphone and a stand-in agent. `E2E_AGENTS=1` adds real Claude Code, Codex and
  Antigravity CLI, with no network.
- `scripts/e2e-linux.sh`, on Linux, in a desktop session (Xvfb works), and
  `scripts/smoke-linux.sh` after installing a package.
- [CONTRIBUTING.md](../CONTRIBUTING.md) has the rest.
