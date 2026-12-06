# Using asides

The first time asides opens, setup shows how it works, then asks where new sessions open
(Terminal, Ghostty, iTerm, WezTerm, kitty or Diri, and the agent), how much each pin says, what macOS must allow, the
voice model, the shortcuts, and whether asides opens at login. Skip it for the defaults: asides
asks for each permission and the model when it first needs them, and doesn't open at login. General → **Set Up Again** goes through it again. **Help**, at the
bottom of the asides window's sidebar, shows how to use asides, each part played out with the pill and its pieces.

## Freeze, pin, talk, send

| | |
|---|---|
| `⌃⌥Space` | Freeze every screen. The pill at the top shows the keys (?), the microphone, where the aside goes, start over (↻), send (✓) and close (×). |
| Click | Pin the element under the pointer. Drag to pin an area. |
| Drag a pin's number | Move what it's on: a copy goes where you drop it, with an arrow, and the pin says where to. |
| Talk | Each pin's number lands after the word you said as you placed it (`this [1] a different color`). |
| `⌃⌥Space`, `⏎` or ✓ | Send. A moment later it's in your agent's chat: what you said, with a screenshot around what you marked (none if you marked nothing). |
| ↻ or `⌘⌫` | Start over without sending: what you pinned and said goes, and the session goes on (listening, if it was). |
| `Esc` or × | Close without sending (press twice if there's something to lose). |
| `⌃⌥P` | Back to the live screen: only the pill stays, your app gets every key and click. Press again to freeze again. One aside holds all its freezes. With asides closed, it opens live. |
| `R` | Follow up on the last aside: its pins show again where they were, hollow, with their areas, drawings and moves (an arrow to where each was moved). Click one's number to pin what's there now, starting as that pin was, its move too (inside its area, a click is a new pin); the new pin says which one it follows up on (**Follow-up to:**), so the agent can compare. `R` again hides the pins you didn't follow up on; again, they're back. |
| `K` or the pill's camera | Record a clip of what happens next, live (frozen, `K` goes live first). The pill's square stops it, and so do freezing, sending and closing (a minute at most). The aside gets the moments the app in front changed (on the desktop, the whole screen, without the pill), numbered and timed, as large as you'd read them (more pictures for more): each screen it settled on, a frame of each movement between them, and anything that flashed for an instant. |
| A pin's camera, or `⌘K` in its card | Record a clip of that pin's part of the screen alone, live: its area as dragged, or its element or drawing with a little room around it, at the screen's full sharpness. A thin red line around it shows what's recorded (it's never in the clip), and beside it a tooltip, laid out like the pin's card on one line, starts with how long: type what happens there (a click on its field takes the keyboard, `⏎` or `Esc` gives it back to your app) or talk with its microphone, and it goes in the pin. After the microphone, the square ends the clip and stays live; the snowflake ends it and freezes the screen again (as `⌃⌥P` does); the trash throws the clip away and puts you back on the frozen screen it was asked from, as it was. Its pictures go right after the pin. |

While frozen, the Dock, the menu bar, `⌘Tab` and Mission Control are held back (Force Quit still
works). Drag the pill anywhere; it stays there. Point at its `?` (or press `?`) for every key. Point
at a button for its name, by the pill (on a card or a clip's tooltip, under it), from one button to
the next without a gap; what asides tells you (a session chosen, a clip kept, an
error) shows there too, frozen or live. The pill, its cards and menus are light or dark as macOS is,
like the asides window.

## Talking

The microphone starts as asides opens (a setting). Click it (or press `⇧⌘M`) to mute; while muted,
hold `Space` to talk, and each new pin opens its card, to type in.

To talk about one pin, click its number (or press it, `1`–`9`) to open its card and hold `Space`
there (or press its microphone): that goes into the pin. `Tab` goes on to the next pin's card,
`⇧Tab` back. Its field edits as the system's fields do: `⇧⏎` starts a new line, the arrows go
through its lines (`⌥` a word at a time, `⌘` to the ends; Ctrl and Home and End on Windows and
Linux), with `⇧` they select, a double click selects a word and three the line, `⌥⌫` deletes a word
and `⌘⌫` everything before the caret. The clip's tooltip edits the same way. The card also takes typed feedback and a kind (fix, change,
question, approve: `⌘1`–`⌘4`; with no card open, they set the last pin's), shown in the pin's
color. Its pencil and ruler pick Draw and Measure (their keys type there), and its camera records the
pin's area (`⌘K`, above). `⏎` or `Esc` closes it.

## Where it goes

The pill names the agent session you typed into last. Press `Tab` for the next one (held, it goes
through them slowly enough to read), or point at the name for the list (click it to keep it open;
`W` opens it for the arrow keys: `⏎` picks, `←` `→` change the agent of a new session):

- **Sessions**: every agent running in a terminal, by the title its agent gave it. Those in apps
  asides can't type into (Warp, VS Code…, unless the agent runs in tmux, Zellij or screen there)
  are dimmed.
- **New session in…**: an agent and a directory (a recent project, or **Choose Directory…**). Sending
  starts the agent there, in Terminal, Ghostty, iTerm, WezTerm, kitty or Diri (Settings), with the
  aside as its first message.

## Agents and terminals

| | |
|---|---|
| Agents | Claude Code, Codex, OpenCode, Gemini CLI, Antigravity CLI, Copilot CLI, Qwen Code, Cursor CLI, Droid, Amp, Kiro CLI, goose, Crush, Cline, Kilo Code, Auggie, Pi, Continue CLI, iFlow CLI, Mistral Vibe, Kimi Code, Letta Code and Aider. New sessions start with any of them but Amp, Crush, Cline, Kimi Code, Letta Code and Aider, which can't start with a message: start those yourself. [Which have been tried](tested.md#agents). |
| On a Mac | Terminal, iTerm and Ghostty (the first time, asides asks to control each: Automation), WezTerm and Diri (nothing to allow), kitty with its remote control on (`allow_remote_control yes` and `listen_on unix:/tmp/kitty` in kitty.conf). |
| Anywhere | A pane of tmux, Zellij (0.44 or later) or GNU screen, and Neovim's terminal (0.10 or later), take text themselves: in Warp, VS Code, Zed, JetBrains' IDEs, Alacritty or any other app, run the agent in one of them. |
- **History only**: keep it, send it later.

## Tools

| Key | Tool |
|---|---|
| `A` | **Annotate** (the default): click pins an element, drag pins an area. To quote a typo, select the text before freezing, then click it. |
| `M` | **Measure**, like PixelSnap (below). |
| `D` | **Draw**: drag to circle or underline, `⇧`-drag for an arrow. |
| `S`, `⌘S` | **Shot**: drag over part of the screen. It's copied and added to the aside. |

A tool's key again, or a click on its name on the pill, puts it down: back to Annotate (from Shot,
to the tool before it).

Measure:

| | |
|---|---|
| Move | The distances to the nearest edges. Click to hold them (`H` or `V`: only one). |
| Drag | The size of what's inside, snapped to it. Right-drag keeps it as drawn, `⌥`-drag measures each object, `⇧` makes it square. |
| `⇧H`, `⇧V` | A guide at the cursor. Arrow keys nudge it. |
| `⇧` held | A crosshair across the screen. |
| `-`, `=`, `T` | Lower or raise how sharp a change counts as an edge. `T` looks through borders and shadows. |
| `U` | Points or pixels. |
| `⌘C`, `C`, `⌘⇧C` | Copy the size, the screenshot, or everything as Markdown. |
| `R` | Bring back the last session's guides and held measurements. |

Anywhere: right-click for a menu (the arrow keys and `⏎` work in it), `⌫` removes what's under the pointer (or the last thing), `⇧⌘Z` puts back what it removed, step by step, `X`
clears everything, `⇧Tab` hides it all, `⌥⏎` sends with the whole screen (even with nothing
marked).

## What the agent gets

```markdown
**In:** Safari ("Settings — Shop", http://localhost:3000/settings)

![Screenshot 1](…/images/1.png)

The gap under the title is bigger than the one above the fields, and this [1] should go there [2].

### 1. button "Save"
**Location:** form.settings > div.actions > button#save.btn.btn-primary
**Said:** And make it the same width as the fields.

### 2. Area 320 × 48 at (380, 200)
**Move to:** (380, 120), 80 pt up, over form "Settings"
**Intent:** change
```

Each screenshot goes where its freeze began, around what was marked on it; a pin's details follow
the paragraph it was said in.

How much each pin says (setup asks; Settings → Pins changes it): **Compact** (a line each),
**Standard**, **Detailed** (position, size, the text around it) or **Forensic** (colors, padding,
accessibility role).

## The asides window

Open it from the menu bar (**History…**, `⌘1`; **Settings…**, `⌘,`) or with `asides`. While it's open it's in the Dock and `⌘Tab`; `⌘W`
closes it, `⌘Q` quits asides. It all works from the keyboard: `Tab` and `⇧Tab` go through what can
be clicked (`Space` or `⏎` presses it), the arrow keys move in the sidebar, lists, menus and
choices, `⌘1`–`⌘6` open History, Sessions, General, Keys, Voice and Pins (the keyboard goes to its
row in the sidebar), `⌘F` or `⌘K` searches History, and `⌘⌫` in History deletes the aside shown.
Drag the line beside the sidebar or History's list to widen it (double-click it for its first
width); the window opens again where you left it, as big.

- **History**: every aside, and whether it was sent (to which session) or only saved. What was
  said with its pins' numbers, the screenshots and each pin. Send it again, copy it (with its
  screenshots where they were taken, for one paste in a mail, a note or a chat; a terminal gets the
  Markdown with their paths), show it in Finder, delete it, or **Edit** its Markdown (`⌘S` saves it once nothing in it is wrong: each
  problem is listed by line). asides are kept in `~/.asides/history` for 30 days by default.
  **Search** (`⌘F` or `⌘K`) lists those that say every word you type, in any order, ignoring case and
  accents (`sterge` finds `Șterge`; `"in quotes"` together), in what was said, the pins, the app
  and page, and where it was sent. `↓` goes to the list, `Esc` clears it.
- **Sessions**: the agent sessions asides can send to, and where new ones open.
- **General**, **Keys** (the shortcuts, and the frozen screen's keys), **Voice**, **Pins**: every
  [setting](settings.md). Click a shortcut or a key, then press the new one.
- **Help** (`⌘?`): how to use asides, step by step, each part played out with the pill and its pieces.

The menu bar menu opens asides (frozen or live), copies the last aside, turns listening, sounds,
naming pins and copying each aside (once it's sent or saved) on or off, opens History or
Settings, and reports a problem.

## Updates

asides looks for a new version every 6 hours, downloads it, and installs it when it quits (General
→ **Update automatically**). To install it now, click **Restart to update** at the bottom of the
asides window's sidebar (or **Update to …** in the menu bar menu): asides reopens on the new
version, then the sidebar offers **What's new**. **Check for Updates…** is in the asides menu.
Copies built from source don't update themselves. Windows does the same; Linux says a new version
is out and links the download ([On Windows](#on-windows), [On Linux](#on-linux)).

Every file of a release has a signature beside it, made with
[asides' release key](../packaging/release-signing.pub): `minisign -Vm <file> -p
release-signing.pub`.

## The command

| Command | |
|---|---|
| `asides` | Open the asides window. |
| `asides open` | Open asides on the screen, like `⌃⌥Space`. |
| `asides sessions` | The sessions asides can send to (`--json`). |
| `asides history [WORDS]` | Past asides, newest first (`-n 50`, `--json`); with words, those that say them, as History's search (`"save button"` together). |
| `asides show [ID]` | An aside as Markdown (the newest by default). |
| `asides send [ID] [--to SESSION]` | Send an aside again, to a session from `asides sessions` or `--to history`. |
| `asides download [MODEL]` | Download a voice model. |
| `asides measure IMAGE X,Y` | Measure a PNG from a point, or `X,Y,W,H` for the object in an area. |
| `asides look PIN [ID]` | What a pin of an aside (by default the newest with pins) was on, as it is now: a picture of only the window it was in, for your agent to check its change. For 15 minutes after the aside (General → **Let agents look again for**), never while asides is open; on Windows and Linux, only with nothing over that part of the window. The menu bar shows an eye each time. |
| `asides status` | What asides is doing, and where asides go. |
| `asides log` | What went wrong lately: problems, crash reports, the log's last lines. |
| `asides mcp` | The MCP server (below). |
| `asides quit` | Quit the app. |

## When something goes wrong

asides keeps a log in `~/Library/Logs/asides` (Console shows it under Log Reports; on Windows
`%LOCALAPPDATA%\asides\Logs`, on Linux `~/.local/state/asides`). `asides status`
says when something went wrong in the last day, and `asides log` shows what: errors, crashes, and
moments asides was stuck. If the frozen screen stops responding for 10 seconds, asides closes it
and gives your screens back; what you said is kept in History.

asides sends nothing about how it's doing anywhere: a report is how a problem gets fixed. **Report a
Problem…** in the menu bar menu (or **Report on GitHub…** at the bottom of Help) opens GitHub's
form with asides' version and your system filled in. Say what happened, and paste what `asides log`
prints (edit out what you like).

## For your agents (optional)

asides needs nothing from your agents. If you want them to read past asides or measure
screenshots, add its MCP server (`get_aside`, `list_asides` with an optional `query`,
`measure_image`, and `look_again`, as `asides look`; all read-only):

```bash
claude mcp add --scope user asides -- asides mcp
codex mcp add asides -- asides mcp
```

## Wispr Flow

Turn on Settings → **Wispr Flow dictations**: what you dictate with Wispr Flow while the screen is
frozen joins the aside, where you said it.

## On Windows

asides works the same on Windows 11, x64 or Arm64 (Windows 10 from 2004 installs it, but is
[untested](tested.md#systems)), with these differences:

| | |
|---|---|
| Keys | `⌃` and `⌘` are `Ctrl`, `⌥` is `Alt`: `Ctrl+Alt+Space` opens and sends, `Ctrl+Alt+P` goes live. The pill's `?` and Keys show Windows' names. |
| Words | A directory is a folder, as Windows says: **Choose Folder…** in the pill's list. |
| Where it lives | `[a]` in the notification area (Windows may tuck it under `^`). The asides window is in the taskbar while it's open. |
| Sessions | Agents in Windows Terminal, VS Code's terminal or any console: asides types into their console, as you would ([tested](tested.md#terminals) in Windows Terminal). In WSL too (in a Windows Terminal tab, a console window, or tmux, Zellij or screen there), with screenshots as `/mnt/c/…` paths. New sessions open in Windows Terminal, or a console window of their own. |
| Frozen | The Windows key, `Alt+Tab`, `Alt+Esc` and `Ctrl+Esc` are held back; `Ctrl+Alt+Del` still works. |
| Permissions | Only the microphone: Settings → Privacy & security → Microphone → **Let desktop apps access your microphone**. |
| Voice | whisper.cpp on the CPU. `keep_audio` keeps a `.wav`. |
| Files | History in `%USERPROFILE%\.asides\history`; settings, voice models and the log in `%LOCALAPPDATA%\asides`. |
| Copying | An aside copied is HTML with its screenshots in it, and the Markdown: no screenshot is a file of its own. |
| Updates | As on a Mac, for a copy from the installer: the new installer runs silently as asides quits, then asides reopens. It must carry asides' signatures. A copy from the zip doesn't update itself. |

## On Linux

asides works the same on X11 and on GNOME's and KDE's Wayland, x86_64 or Arm64, with these
differences ([what's been tested](tested.md#systems)):

| | |
|---|---|
| Keys | `⌃` and `⌘` are `Ctrl`, `⌥` is `Alt`: `Ctrl+Alt+Space` opens and sends, `Ctrl+Alt+P` goes live. They're in your desktop's keyboard settings on GNOME (Custom Shortcuts) and KDE (Shortcuts). On another Wayland desktop, bind keys to `asides open` and `asides live` yourself if it doesn't offer them. |
| Where it lives | `[a]` in the panel, where it shows status icons: KDE, Ubuntu, Cinnamon, GNOME with the AppIndicator extension. Without one, the shortcuts, the `asides` command and the launcher's window do everything. |
| Sessions | Agents in any terminal ([tested](tested.md#terminals): tmux, screen and xterm). tmux, Zellij, screen, Neovim's terminal, Konsole and WezTerm take text themselves; kitty too with remote control on. Others go through a small helper, which where the system restricts it (Ubuntu, Arch) you allow once in setup. New sessions open in your desktop's terminal, or `[agents] terminal` in Settings. |
| Frozen | Panels and keys aren't held back as on a Mac: `Alt+Tab` and the desktop's own shortcuts may still work. |
| Permissions | GNOME on Wayland asks once before the first screenshot, with asides' window in front: **Allow…** by Screenshots in setup (a freeze not yet allowed opens it there). Pins name elements through AT-SPI: GTK apps always, Qt and browsers when the desktop's accessibility is on; KDE's and GNOME's Wayland tell asides nothing about windows, so otherwise a pin is a point. |
| Clips | On Wayland they go through the desktop's screen sharing: the first clip asks which screen to share (keep **Remember this selection** checked, or each clip asks), the panel shows the screen is shared while one records, and a clip of the whole screen is the whole monitor, not just the app in front. Neither X11 nor Wayland can leave the pill out: a clip of the desktop shows it as it was when the clip started. |
| Scaled screens | On Wayland the overlay runs under Xwayland, which may draw it slightly soft at fractional scales. Screenshots keep the screen's full resolution. |
| Voice | whisper.cpp on the CPU. `keep_audio` keeps a `.wav`. |
| Files | History in `~/.asides/history`; settings in `~/.config/asides`; voice models in `~/.local/share/asides`; the log in `~/.local/state/asides`. |
| Copying | As on Windows: HTML with the screenshots in it, and the Markdown. |
| Updates | asides says when a new version is out (**asides … is out: download it**, in the window's sidebar and the menu), and opens the download page. Install it over the old one, as you installed that. |
