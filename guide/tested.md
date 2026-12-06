# What's been tested

Where asides has been seen working, how that was checked, and what nobody has tried yet. Checked on
6 December 2026, on the code released as 2.2.0. Tried it somewhere this page doesn't list? A
[tester report](https://github.com/mihaicristianfarcas/asides/issues/new?template=tester-report.yml)
takes two minutes.

A version before 2.2.0 is named with the pull request that recorded the check: 2.2.0 itself wasn't
run there.

## Systems

| System | How it was checked | Result |
|---|---|---|
| macOS 27.2, Apple silicon (an M4 Pro MacBook Pro) | The maintainer's daily use, and `make e2e`: 82 checks through the installed app (transcribing, measuring, pins, sending to agents, copying, the MCP server) | Works |
| macOS 26, Apple silicon | 0.7 ([#8](https://github.com/mihaicristianfarcas/asides/pull/8)) and later, on the maintainer's Mac before macOS 27 | Worked; 2.2.0 not run |
| macOS 14 and 15 | Not run. Releases install on macOS 14 or later; CI runs the unit tests on macOS 15, without opening a window | Untested |
| Windows 11 25H2, x64 (a PC) | 1.1 ([#22](https://github.com/mihaicristianfarcas/asides/pull/22)): a recording transcribed, pins named through UI Automation | Worked; 2.2.0 not run |
| Windows 11 24H2, Arm64 (a VM) | 1.1 ([#22](https://github.com/mihaicristianfarcas/asides/pull/22)): both installers install, upgrade and uninstall, asides typed into Claude Code and Codex; 2.0 ([#51](https://github.com/mihaicristianfarcas/asides/pull/51)): clips | Worked; 2.2.0 not run |
| Windows 11 with WSL 2.7 (Ubuntu 26.04) | 2.0 ([#54](https://github.com/mihaicristianfarcas/asides/pull/54)) and 2.1.1 ([#64](https://github.com/mihaicristianfarcas/asides/pull/64)): agents in WSL | Worked; 2.2.0 not run |
| Windows 10 | Not run. The installer allows Windows 10 from version 2004 | Untested |
| Ubuntu 24.04, Arm64 (a VM) | `scripts/e2e-linux.sh` on an X11 display (Xvfb): 34 checks, sending into tmux, and into xterm through the helper. The same 34 passed on headless GNOME Shell (Wayland) in 1.1 ([#23](https://github.com/mihaicristianfarcas/asides/pull/23)) | Works |
| Ubuntu 24.04.5, GNOME 46 on Wayland, x86_64 (a laptop) | A `.deb` of 2.2.0's Wayland changes, before the rest of 2.2.0 joined them ([#66](https://github.com/mihaicristianfarcas/asides/pull/66)): real keyboard and mouse, the window, clips through screen sharing | Worked |
| Debian 13, Arm64 (a VM) | The `.deb` installed with `apt`: asides started, froze the screen (X11) and quit | Works |
| Fedora 44, Arm64 (a VM) | The `.rpm` installed with `dnf`: the same | Works |
| openSUSE Leap 16.1, Arm64 (a VM) | The `.rpm` installed with `zypper`: the same | Works, with the two steps [below](#known-problems) |
| Ubuntu 24.04, Arm64 (a VM) | The `.tar.gz`'s `install.sh`, as a user with nothing else installed: the same, then `install.sh --uninstall` | Works |
| KDE Plasma on Wayland (a VM) | 1.1 ([#23](https://github.com/mihaicristianfarcas/asides/pull/23)): a freeze over Konsole, pins | Worked; 2.2.0 not run |
| Linux Mint, Arch Linux, KDE and X11 desktops on real hardware | Not run | Untested |

Releases for a Mac are built for Apple silicon only: Intel Macs aren't supported.

## Agents

asides types each aside into the agent's terminal, as you would, so an agent needs nothing
installed. What differs between agents is how asides recognizes one, names its session and starts a
new one.

**Tried end to end**: an aside sent, and what arrived checked.

| Agent | Where | How it was checked |
|---|---|---|
| Claude Code | tmux and screen on a Mac (`make e2e`); Diri and Ghostty (daily use); Windows Terminal (1.1) and WSL (2.0) | Its transcript: the text, with the screenshot attached as a picture |
| Codex | tmux on a Mac (`make e2e`); Windows Terminal (1.1) and WSL (2.0) | Its rollout: the text, with the screenshot's path |
| Antigravity CLI | Ghostty and Diri (daily use); tmux, screen, Diri, Windows Terminal and WSL (2.1.1, [#64](https://github.com/mihaicristianfarcas/asides/pull/64)) | Its history |
| OpenCode | Diri (daily use) | The maintainer's own asides, in their history |
| Gemini CLI, Qwen Code, Kilo Code, Crush, goose, Continue CLI, Mistral Vibe, iFlow CLI, Cline, Aider | tmux on a Mac | Its screen: the aside arrived as one message, the text with the screenshot's path, and was sent |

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
- **Pi**: recognized, but on macOS 27 asides can't type into it ([below](#known-problems)).

## Terminals

| Where | 2.2.0 | Before 2.2.0 |
|---|---|---|
| Mac | Diri, tmux, GNU screen 4.0 and Neovim's terminal (`make e2e`); Ghostty (daily use) | iTerm 3.7.7, WezTerm, kitty and Zellij 0.46 (2.0, [#54](https://github.com/mihaicristianfarcas/asides/pull/54)) |
| Windows | – | Windows Terminal (1.1 and 2.1.1); WSL in a Windows Terminal tab, a console window and tmux (2.0) |
| Linux | tmux, and xterm through the helper | GNU screen 4.9 and 5.0 (2.0) |

No recorded check: macOS's Terminal; Warp, VS Code, Zed, JetBrains' IDEs and Alacritty, where asides
types into tmux, Zellij or screen running in them; Konsole, GNOME Terminal and other Linux terminals;
VS Code's terminal and a console window on Windows.

## Opening

`⌃⌥Space` to the frozen screen: a median of **104 ms** over 10 openings (94 to 115 ms), and 140 ms
for the first after asides starts. On an M4 Pro MacBook Pro with its built-in display, macOS 27.2.
A program pressed `⌃⌥Space`, waited until asides' full-screen window was in the system's list of
windows on screen, and pressed `Esc`, as when it was first measured
([#8](https://github.com/mihaicristianfarcas/asides/pull/8), 109 ms).

## Also checked

- **Signatures**: 2.1.1's app passes macOS's check as notarized, and every file of the 2.1.1 release
  has a minisign signature beside it (the x64 installer's checked with `minisign -V`). That
  installer carries an Authenticode signature by Certum's certificate for "Open Source Developer
  Farcaș Mihai-Cristian", read on a Mac: Windows itself wasn't asked.
- **The MCP server**: the website's lines for Claude Code and Gemini CLI added it, and both
  connected. Codex's and Copilot CLI's added it, but whether they connect wasn't checked;
  OpenCode's wrote its settings. Antigravity CLI has connected to it on the maintainer's Mac (it
  keeps asides' tools), but its line wasn't run: `agy` 1.5.21 hangs as it starts there, even for
  `agy --version`.
- **Transcribing**: English and Romanian recordings on a Mac and on Linux (`make e2e`,
  `scripts/e2e-linux.sh`), and a recording on Windows (1.1).
- **Wispr Flow**: `make e2e` joins dictations from a database laid out as Wispr Flow's history.
  Wispr Flow itself has no recorded test.
- **Updates on a Mac**: `updates_a_real_release` downloads two real releases (0.7.3 and 0.7.4),
  checks the newer one's size, checksum, signature and notarization, and swaps it over the older:
  passed on 2.2.0's code. Restarting into the new copy isn't part of it.

## Not tested yet

- macOS 14 and 15, and Windows 10.
- 2.2.0 on Windows, and Windows updating itself from one release to the next.
- Speaking into a microphone on Windows or Linux: recordings stood in for it. On the Windows PC the
  headset sent silence (1.1).
- Linux Mint and Arch Linux (the `PKGBUILD`), KDE and X11 desktops on real hardware, and clips on
  KDE.
- The agents and terminals listed above as not tried.

## Known problems

- **Pi on macOS 27**: Pi rewrites its process's title, and with it what asides reads of its
  environment, so asides can't tell which terminal it runs in: the session is listed "in an unknown
  terminal", and nothing is typed into it.
- **openSUSE**: `zypper` stops at "Package header is not signed!" and aborts unless told
  `--allow-unsigned-rpm`: the `.rpm` is signed with minisign, not with an RPM key. And on a system
  with no font at all (a minimal install), asides' window and frozen screen close as they open:
  install one (`sudo zypper install dejavu-fonts`).

## Running the checks yourself

- `make e2e`, on a Mac: installs a test build and drives it through the `asides` command, with
  recordings for the microphone and a stand-in agent. `E2E_AGENTS=1` adds real Claude Code, Codex and
  Antigravity CLI, with no network.
- `scripts/e2e-linux.sh`, on Linux, in a desktop session (Xvfb works).
- [CONTRIBUTING.md](../CONTRIBUTING.md) has the rest.
