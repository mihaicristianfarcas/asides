//! The asides window (`asides-overlay --window`): History (every aside: what was sent where, sent
//! again, copied, revealed, deleted), Sessions (the agent sessions asides go to, and where new ones
//! start), the settings (General, Keys, Voice, Pins), every one of them, and Help (how to use asides,
//! with demonstrations of it, `help.rs`); its foot says what asides is doing, or offers an update (one click
//! installs it), then What's New. The app starts it from its menu (and `asides`); a line `show` on
//! standard input brings it back. Its look is `controls.rs`'.
//!
//! It reads what the app publishes (`state.json`), the history (`~/.asides/history`) and the
//! settings (`config.toml`, which the app reloads when it changes); what only the app can do (send,
//! download a voice model) it asks for with `asides://` links.

use std::collections::HashMap;
use std::io::BufRead;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use asides_core::agents::AgentKind;
use asides_core::config::{Config, OverlayKeys, Shortcuts, join_args, parse_languages, pretty_shortcut, split_args};
use asides_core::deliver;
use asides_core::history::{self, Aside};
use asides_core::inspect::{Detail, Intent, Units};
use asides_core::keys::{self, Chord, Mods};
use asides_core::link::Link;
use asides_core::markdown::Part;
use asides_core::models::{MODELS, ModelSpec};
use asides_core::paths::{self, tilde};
use asides_core::search::{Query, Text as Searched};
use asides_core::sessions::{self, AgentSession};
use asides_core::state::{AppState, LoginItem, Permission};
use asides_core::update::{self, Block, Notes, Phase, Span, Step};
use chrono::{Local, TimeZone};
use futures::StreamExt;
use gpui::{
    AnyElement, App, AppContext, Application, Bounds, Context, CursorStyle, Div, Entity, FocusHandle, Focusable,
    FontWeight, Hsla, ImageSource, KeyBinding, KeyDownEvent, Menu, MenuItem, MouseButton, PathPromptOptions,
    PromptButton, PromptLevel, Render, ResizeEdge, ScrollHandle, SharedString, Stateful, TitlebarOptions, Window,
    WindowBounds, WindowControlArea, WindowOptions, actions, div, img, point, prelude::*, px, size,
};

actions!(
    asides_window,
    [
        ShowHistory,
        ShowSessions,
        ShowSettings,
        ShowGeneral,
        ShowKeys,
        ShowVoice,
        ShowPins,
        ShowHelp,
        FocusNext,
        FocusPrevious,
        CheckForUpdates,
        QuitAsides,
        HideAsides,
        Minimize,
        CloseWindow,
        SaveAside,
        FindAsides,
        SearchHistory
    ]
);

use crate::controls::{
    self, ButtonKind, Choice, Glide, Metrics, Radius, Theme, Type, button, chip, choice_setting, fade_in, floating,
    font, footnote, hex, icon, icon_button, key_recorder, label_stack, page_header, page_strip, rows, scrollbar,
    section, segmented, select, setting, stepper, swatches, switch, toolbar_row,
};
use crate::input::{Look, TextInput};
use crate::{assets, help, native, style};

/// How often the window looks at what changed (the history, the app's state, the settings).
const TOAST: Duration = Duration::from_millis(2500);
/// History's list of asides, at first; dragged, as wide as these allow and the aside shown leaves
/// it: the aside keeps room for its strip of actions (a new session's two selects at their
/// narrowest). In a narrow window the list gives way first, down to its narrowest.
const LIST: f32 = 300.0;
const LIST_MIN: f32 = 240.0;
const LIST_MAX: f32 = 560.0;
const ASIDE_MIN: f32 = 500.0;
/// The sidebar, dragged (`Metrics::SIDEBAR` at first).
const SIDEBAR_MIN: f32 = 180.0;
const SIDEBAR_MAX: f32 = 280.0;
/// How wide the strip a divider is dragged by is, over the line between two panels.
const DIVIDER_GRIP: f32 = 6.0;
/// What edited Markdown can't be, at most, listed under it.
const PROBLEMS_SHOWN: usize = 4;
/// Setup's column, and its How it works step's (the demonstration beside its steps).
const SETUP_WIDTH: f32 = 560.0;
const BASICS_WIDTH: f32 = 860.0;
/// Where to look when something doesn't work.
const TROUBLESHOOTING: &str = "https://github.com/mihaicristianfarcas/asides/blob/main/guide/troubleshooting.md";

/// The sidebar's rows, by their focus ids, in order.
const NAV: [(&str, Page); 7] = [
    ("nav-history", Page::History),
    ("nav-sessions", Page::Sessions),
    ("nav-general", Page::General),
    ("nav-keys", Page::Keys),
    ("nav-voice", Page::Voice),
    ("nav-pins", Page::Pins),
    ("nav-help", Page::Help),
];

#[derive(Clone, Copy, PartialEq)]
enum Page {
    History,
    Sessions,
    General,
    Keys,
    Voice,
    Pins,
    /// How to use asides, with demonstrations of it.
    Help,
    /// What's new in this asides and the update found (not in the sidebar: its foot leads here).
    WhatsNew,
    /// Setup, the whole window: the first time asides opens, or from General.
    Setup,
}

impl Page {
    fn named(name: &str) -> Option<Page> {
        Some(match name {
            "history" => Page::History,
            "sessions" => Page::Sessions,
            "general" => Page::General,
            "keys" => Page::Keys,
            "voice" => Page::Voice,
            "pins" => Page::Pins,
            "help" => Page::Help,
            "whats-new" => Page::WhatsNew,
            "setup" => Page::Setup,
            _ => return None,
        })
    }
}

/// Setup's steps, in order: what asides does, how it works, where sessions open, what each pin
/// says, what macOS must allow, the voice model, the shortcuts, and done.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SetupStep {
    Welcome,
    Basics,
    Sessions,
    Pins,
    Permissions,
    Voice,
    Shortcuts,
    Done,
}

impl SetupStep {
    const ALL: [SetupStep; 8] = [
        SetupStep::Welcome,
        SetupStep::Basics,
        SetupStep::Sessions,
        SetupStep::Pins,
        SetupStep::Permissions,
        SetupStep::Voice,
        SetupStep::Shortcuts,
        SetupStep::Done,
    ];

    /// Its name in `asides://setup` and `state.json`.
    fn name(self) -> &'static str {
        match self {
            SetupStep::Welcome => "welcome",
            SetupStep::Basics => "basics",
            SetupStep::Sessions => "sessions",
            SetupStep::Pins => "pins",
            SetupStep::Permissions => "permissions",
            SetupStep::Voice => "voice",
            SetupStep::Shortcuts => "shortcuts",
            SetupStep::Done => "done",
        }
    }

    fn named(name: &str) -> Option<SetupStep> {
        SetupStep::ALL.into_iter().find(|s| s.name() == name)
    }

    /// What the progress along the top calls it (the steps between the welcome and done).
    fn title(self) -> &'static str {
        match self {
            SetupStep::Basics => "How it works",
            SetupStep::Sessions => "Sessions",
            SetupStep::Pins => "Pins",
            SetupStep::Permissions => "Permissions",
            SetupStep::Voice => "Voice",
            SetupStep::Shortcuts => "Shortcuts",
            SetupStep::Welcome | SetupStep::Done => "",
        }
    }

    fn next(self) -> SetupStep {
        let i = SetupStep::ALL.iter().position(|s| *s == self).unwrap_or(0);
        SetupStep::ALL[(i + 1).min(SetupStep::ALL.len() - 1)]
    }

    fn back(self) -> SetupStep {
        let i = SetupStep::ALL.iter().position(|s| *s == self).unwrap_or(0);
        SetupStep::ALL[i.saturating_sub(1)]
    }
}

/// The permissions setup and General show: what macOS calls each (its Privacy & Security pane),
/// and why asides needs it.
#[derive(Clone, PartialEq)]
enum Need {
    Microphone,
    Screen,
    Accessibility,
    /// Typing into this terminal app.
    Automation(&'static str),
}

/// What a key press records, while one is being recorded.
#[derive(Clone, Copy, PartialEq)]
enum Recording {
    /// A global shortcut (its name in the settings).
    Shortcut(&'static str),
    /// One of the frozen screen's keys (its name in the settings).
    Key(&'static str),
}

impl Recording {
    /// Its setting's text in `config`.
    fn current(self, config: &Config) -> String {
        match self {
            Recording::Shortcut(name) => config.shortcuts.get(name),
            Recording::Key(name) => config.measure.keys.get(name),
        }
        .cloned()
        .unwrap_or_default()
    }

    fn setting(self, config: &mut Config) -> Option<&mut String> {
        match self {
            Recording::Shortcut(name) => config.shortcuts.get_mut(name),
            Recording::Key(name) => config.measure.keys.get_mut(name),
        }
    }

    /// The chords its setting's `text` holds.
    fn chords(self, text: &str) -> Vec<Chord> {
        match self {
            Recording::Shortcut(_) => keys::global(text).into_iter().collect(),
            Recording::Key(_) => keys::parse(text),
        }
    }
}

/// The shortcuts over any app, as the Keys page names them (by their names in the settings).
const SHORTCUTS: [(&str, &str, &str); 2] = [
    ("asides", "Open asides, and send", "Freezes the screen; pressed again, sends what you made."),
    (
        "freeze",
        "Frozen or live",
        "Switches between the frozen screen and the live one; with asides closed, opens it live.",
    ),
];

/// How much each pin says, as setup and Pins offer it: its name, what goes in it (setup's rows),
/// and that in a line short enough for the Pins page's row, beside its four choices, to stay one line
/// tall (`choice_setting` keeps the row as tall as the longest).
const DETAILS: [(Detail, &str, &str, &str); 4] = [
    (
        Detail::Compact,
        "Compact",
        "A line each: what it's on, and what you typed or said.",
        "A line each: what it's on, and what you typed or said.",
    ),
    (
        Detail::Standard,
        "Standard",
        "What it's on, its app and page, where it is (a CSS-like location in browsers), and what you typed or \
         said. The default.",
        "Compact, with its app and page, and where it is.",
    ),
    (
        Detail::Detailed,
        "Detailed",
        "Standard, with its position and size, and the text around it.",
        "Standard, with its position, size and the text around it.",
    ),
    (
        Detail::Forensic,
        "Forensic",
        "Detailed, with its colors, padding, and accessibility role and identifier.",
        "Detailed, with colors, padding, accessibility role and ID.",
    ),
];

/// `detail`'s name and what goes in it.
fn detail_text(detail: Detail) -> (&'static str, &'static str) {
    DETAILS.iter().find(|(d, ..)| *d == detail).map_or(("", ""), |&(_, name, what, _)| (name, what))
}

/// The frozen screen's keys, as the Keys page groups and names them (by their names in the
/// settings, `OverlayKeys::NAMES`).
const KEY_GROUPS: &[(&str, &[(&str, &str)])] = &[
    ("Tools", &[("annotate", "Annotate"), ("measure", "Measure"), ("draw", "Draw"), ("shot", "Screenshot")]),
    (
        "Measuring",
        &[
            ("hold_horizontal", "Hold the horizontal distance"),
            ("hold_vertical", "Hold the vertical distance"),
            ("guide_horizontal", "Horizontal guide"),
            ("guide_vertical", "Vertical guide"),
            ("tolerance_down", "Lower tolerance"),
            ("tolerance_up", "Higher tolerance"),
            ("tolerance_high", "High tolerance, on or off"),
            ("units", "Points or pixels"),
            ("restore", "The last pins, guides and measurements again (again: hide the pins, or show them)"),
        ],
    ),
    (
        "Copying",
        &[("copy_dimensions", "The dimensions"), ("copy_image", "The image"), ("copy_markdown", "As Markdown")],
    ),
    (
        "Editing",
        &[("undo", "Undo"), ("redo", "Redo"), ("clear", "Clear everything"), ("hide", "Hide everything, or show it")],
    ),
    (
        "The aside",
        &[
            ("talk", "Talk while muted (held)"),
            ("mic", "Mute or listen"),
            ("target", "The next session"),
            ("sessions", "Where it goes: the list, for the arrows"),
            ("done", "Send"),
            ("done_whole_screen", "Send, with the whole screen"),
            ("restart", "Start over"),
            ("live", "The live screen"),
            ("clip", "Record a clip of the whole screen"),
            ("help", "Show the keys"),
            ("close", "Close without sending"),
        ],
    ),
];

/// What the Keys page calls the action named `name`.
fn key_name(name: &str) -> &'static str {
    KEY_GROUPS.iter().flat_map(|(_, keys)| keys.iter()).find(|(n, _)| *n == name).map_or("another action", |(_, l)| l)
}

/// The colors the pins and measurements can be drawn in.
const COLORS: [u32; 7] = [0xff2d55, 0xff3b30, 0xff9500, 0xffcc00, 0x34c759, 0x007aff, 0xaf52de];

/// `#RRGGBB` as typed (with or without `#`), uppercase.
fn color_hex(text: &str) -> Option<String> {
    let digits = text.trim().trim_start_matches('#');
    (digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("#{}", digits.to_uppercase()))
}

/// The field for an agent's arguments.
fn args_field(kind: AgentKind) -> &'static str {
    static IDS: std::sync::LazyLock<Vec<String>> =
        std::sync::LazyLock::new(|| AgentKind::ALL.iter().map(|k| format!("args-{}", k.program())).collect());
    let at = AgentKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
    &IDS[at]
}

/// What picking a choice does.
type Pick = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// Where History sends an aside: a session running (its id), or a new one in a folder.
#[derive(Clone, Debug, PartialEq)]
enum Destination {
    Session(String),
    New(PathBuf),
}

/// The folders New session in… offers, at most.
const NEW_SESSION_FOLDERS: usize = 5;

/// The lines between the panels that can be dragged: the sidebar's edge, History's list's.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Divider {
    Sidebar,
    List,
}

/// A divider being dragged (GPUI's drag, which follows the pointer out of the window and ends as
/// it's let go anywhere).
struct Dragged;

/// How wide the panels were dragged, and where the window was, kept for the next time it opens
/// (`window.json`, beside `state.json`; only the window reads and writes it).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Layout {
    sidebar: f32,
    list: f32,
    window: Option<Placement>,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout { sidebar: Metrics::SIDEBAR, list: LIST, window: None }
    }
}

/// Where the window was and how big (GPUI's bounds on its display, as Zed keeps them, a frame drawn
/// by the window not counted), on which display, and whether it filled it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Placement {
    display: Option<String>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default)]
    shown: Shown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Shown {
    #[default]
    Windowed,
    Maximized,
    Fullscreen,
}

impl Placement {
    /// Whether a window there (on a Mac, from its display's top left) still shows its title bar
    /// on the display, which may be smaller since. Elsewhere GPUI (Windows) or the window manager
    /// (Linux) keeps it on screen.
    fn shows(at: gpui::Point<gpui::Pixels>, size: gpui::Size<gpui::Pixels>, screen: gpui::Size<gpui::Pixels>) -> bool {
        if !cfg!(target_os = "macos") {
            return true;
        }
        let (x, y, w) = (f32::from(at.x), f32::from(at.y), f32::from(size.width));
        let (sw, sh) = (f32::from(screen.width), f32::from(screen.height));
        y >= 0. && y <= sh - 44. && x + w >= 100. && x <= sw - 100.
    }

    fn of(window: &Window, cx: &App) -> Placement {
        let (bounds, shown) = match window.inner_window_bounds() {
            WindowBounds::Windowed(b) => (b, Shown::Windowed),
            WindowBounds::Maximized(b) => (b, Shown::Maximized),
            WindowBounds::Fullscreen(b) => (b, Shown::Fullscreen),
        };
        Placement {
            display: window.display(cx).and_then(|d| d.uuid().ok()).map(|u| u.to_string()),
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            shown,
        }
    }

    /// Where the window opens again: there, on that display, no smaller than `min` nor larger
    /// than the display; that display gone (or not known), as big, in the middle of the main one.
    fn restore(&self, min: gpui::Size<gpui::Pixels>, cx: &App) -> (WindowBounds, Option<gpui::DisplayId>) {
        let display = self
            .display
            .as_ref()
            .and_then(|saved| cx.displays().into_iter().find(|d| d.uuid().is_ok_and(|u| u.to_string() == *saved)));
        let room = display.clone().or_else(|| cx.primary_display()).map(|d| d.bounds());
        let fit = |wanted: f32, least: gpui::Pixels, most: Option<gpui::Pixels>| {
            let least = f32::from(least);
            px(wanted.min(most.map_or(wanted, f32::from)).max(least))
        };
        let size = size(
            fit(self.width, min.width, room.map(|r| r.size.width)),
            fit(self.height, min.height, room.map(|r| r.size.height)),
        );
        let bounds = match (&display, room) {
            (Some(_), Some(screen)) if !Placement::shows(point(px(self.x), px(self.y)), size, screen.size) => {
                // Whole points: a half point (as AppKit rounds it) made it a point taller.
                let middle = |room: gpui::Pixels, length: gpui::Pixels| px((f32::from(room - length) / 2.).round());
                Bounds::new(point(middle(screen.size.width, size.width), middle(screen.size.height, size.height)), size)
            }
            (Some(_), _) => Bounds::new(point(px(self.x), px(self.y)), size),
            (None, Some(screen)) => Bounds::centered_at(screen.center(), size),
            (None, None) => Bounds::centered(None, size, cx),
        };
        let bounds = match self.shown {
            Shown::Windowed => WindowBounds::Windowed(bounds),
            Shown::Maximized => WindowBounds::Maximized(bounds),
            Shown::Fullscreen => WindowBounds::Fullscreen(bounds),
        };
        (bounds, display.map(|d| d.id()))
    }
}

impl Layout {
    fn path() -> PathBuf {
        paths::support_dir().join("window.json")
    }

    /// As last kept; as designed while capturing the pages (their pictures are the docs').
    fn read() -> Layout {
        if std::env::var_os("ASIDES_WINDOW_CAPTURE").is_some() {
            return Layout::default();
        }
        std::fs::read_to_string(Layout::path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save(&self) -> std::io::Result<()> {
        if std::env::var_os("ASIDES_WINDOW_CAPTURE").is_some() {
            return Ok(());
        }
        let path = Layout::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string(self)?)
    }
}

pub struct AsidesWindow {
    page: Page,
    /// The page and the aside the window opened on come in with it; what's picked after fades in
    /// (`entrance`).
    entrances: [Entrance; 2],
    /// Whether the window has drawn: a page or an aside not shown then wasn't what it opened on.
    drawn: bool,
    asides: Vec<Aside>,
    selected: Option<String>,
    /// Where History sends to: the session typed into last until another is picked, or a new one.
    send_to: Option<Destination>,
    /// The agent a new session starts (the first installed until another is picked), and folders
    /// chosen for one here (Choose Folder…), before the recent ones.
    new_agent: Option<AgentKind>,
    chosen_dirs: Vec<PathBuf>,
    state: AppState,
    config: Config,
    /// When the settings file was last read.
    config_read: Option<SystemTime>,
    toast: Option<(SharedString, Instant)>,
    /// When the toast shown goes (it's taken away then).
    toast_due: Option<Instant>,
    /// When a time shown as "2 min ago" next reads otherwise (it's drawn again then).
    ago_due: Option<SystemTime>,
    theme: Theme,
    /// The window's width, last drawn: screenshots in History fit their column.
    width: f32,
    /// Where its keys go (⌘, and the pages' shortcuts).
    focus: FocusHandle,
    /// The rows drawn here that Tab reaches (the sidebar's, History's asides, choices), by id, and
    /// what has the keyboard as it's drawn (its ring shows, when the keyboard moved it there).
    focuses: HashMap<SharedString, FocusHandle>,
    focused: Option<FocusHandle>,
    /// A key was just recorded with Return or Space: its release isn't a press on the recorder.
    recorded_by_key: bool,
    /// The glass pills behind the page and the aside selected, sliding to the next.
    nav_glide: Glide,
    list_glide: Glide,
    /// The screen's pixels per point, as last drawn.
    scale: f32,
    /// Whether this window draws its own title bar and caption buttons (Windows, or Linux with
    /// client-side decorations): pages leave room for them only then, never under a desktop's own.
    own_title_bar: bool,
    /// How wide the sidebar and History's list are (each as dragged, kept within what the window
    /// leaves when drawn), and the divider pressed: where the pointer and the panel's edge were.
    /// Dragged, the widths are saved as it's let go.
    layout: Layout,
    pressed: Option<(Divider, f32, f32)>,
    resized: bool,
    /// The window moved or resized: where it is is kept a moment after (once it's still).
    placing: bool,
    /// Where History's list, the aside shown and a settings page are scrolled to (their bars).
    list_scroll: ScrollHandle,
    aside_scroll: ScrollHandle,
    page_scroll: ScrollHandle,
    /// Settings typed in (an agent's arguments, the languages, a color), by setting, and what each
    /// last showed of the settings: saved on Return or when the field loses the keyboard (`commit`).
    fields: HashMap<&'static str, (Entity<TextInput>, String)>,
    /// The shortcut or key being recorded: the next key pressed.
    recording: Option<Recording>,
    /// What's New was read, up to this version (told to the app once).
    told_seen: Option<String>,
    /// History's aside being edited (its id), and what's typed in each edited, kept while the window
    /// is open: going back to View, or to another aside, loses nothing.
    editing: Option<String>,
    drafts: HashMap<String, Entity<TextInput>>,
    /// History's search: its field (made when first shown), what it looks for, and each aside's
    /// text as searched, by id, with what it was made from (when it was edited, how often sent).
    search: Option<Entity<TextInput>>,
    query: Query,
    searched: HashMap<String, ((Option<u64>, usize), Searched)>,
    /// Development (`ASIDES_WINDOW_FOCUS=edit`): the aside shown opens in Edit.
    edit_at_first: bool,
    /// Setup's step shown, and the permissions asked for meanwhile (asked once, macOS shows them
    /// only in System Settings after).
    setup: SetupStep,
    asked: Vec<String>,
    /// When the demonstrations shown (Help's, setup's How it works) started playing, from their
    /// first beats; while drawing, whether one moves (drawn again next frame) or when one next
    /// changes (drawn again then), and when that is.
    demos_since: Instant,
    /// Demonstrations started over since (a step of the basics picked, to watch it).
    demos_from: HashMap<&'static str, Instant>,
    demos_moving: bool,
    demos_next: Option<Duration>,
    demos_due: Option<Instant>,
    /// Help's pill to try.
    try_pill: help::TryPill,
}

/// Where something fades in as it's picked (`AsidesWindow::entrance`).
#[derive(Clone, Copy)]
enum Place {
    Page,
    Aside,
}

/// Whether what shows in a `Place` is what the window opened on.
#[derive(Default)]
enum Entrance {
    /// The window hasn't drawn yet.
    #[default]
    Opening,
    /// What it opened on, showing since.
    Opened(gpui::ElementId),
    /// Something else was picked since.
    Picked,
}

/// Development (`ASIDES_WINDOW_QUIET`): the window opens without taking the keyboard, for captures
/// while the Mac is in use.
fn quiet() -> bool {
    std::env::var_os("ASIDES_WINDOW_QUIET").is_some()
}

/// Opens the window; it quits when it's closed.
pub fn run() {
    // Menus and pages fade over the window's glass.
    native::blend_alpha_over();
    // While it's open, the window is an app of its own (in the Dock and ⌘Tab): it quits when closed.
    let app = Application::new().with_assets(assets::Assets);
    // Its Dock icon clicked, minimized: back.
    app.on_reopen(|cx| {
        for handle in cx.windows() {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
        }
    });
    app.run(|cx: &mut App| {
        // Stuck, it's only a window: the log says so, and it can be quit.
        native::watch_main_thread(None);
        // A Mac app's keys and menus: ⌘, opens the settings, ⌘1 to ⌘6 the sidebar's pages; ⌘Q
        // quits asides (the menu bar's too), ⌘W closes the window; ⌘F, or ⌘K as in a command
        // palette, searches History. Tab and ⇧Tab go through what can be clicked.
        cx.bind_keys([
            KeyBinding::new("secondary-,", ShowSettings, None),
            KeyBinding::new("secondary-1", ShowHistory, None),
            KeyBinding::new("secondary-2", ShowSessions, None),
            KeyBinding::new("secondary-3", ShowGeneral, None),
            KeyBinding::new("secondary-4", ShowKeys, None),
            KeyBinding::new("secondary-5", ShowVoice, None),
            KeyBinding::new("secondary-6", ShowPins, None),
            KeyBinding::new("tab", FocusNext, None),
            KeyBinding::new("shift-tab", FocusPrevious, None),
            KeyBinding::new("secondary-?", ShowHelp, None),
            KeyBinding::new("secondary-q", QuitAsides, None),
            KeyBinding::new("secondary-h", HideAsides, None),
            KeyBinding::new("secondary-m", Minimize, None),
            KeyBinding::new("secondary-w", CloseWindow, None),
            KeyBinding::new("secondary-s", SaveAside, None),
            KeyBinding::new("secondary-f", FindAsides, None),
            KeyBinding::new("secondary-k", SearchHistory, None),
        ]);
        cx.on_action(|_: &QuitAsides, cx| {
            let _ = send_link(&Link::Quit);
            cx.quit();
        });
        cx.on_action(|_: &HideAsides, cx| cx.hide());
        cx.on_action(|_: &CheckForUpdates, _| {
            let _ = send_link(&Link::Update { step: Step::Check, request: None });
        });
        cx.set_menus(vec![
            Menu {
                name: "asides".into(),
                items: vec![
                    MenuItem::action("Settings…", ShowSettings),
                    MenuItem::action("Check for Updates…", CheckForUpdates),
                    MenuItem::separator(),
                    MenuItem::action("Hide asides", HideAsides),
                    MenuItem::separator(),
                    MenuItem::action("Quit asides", QuitAsides),
                ],
            },
            Menu {
                name: "Window".into(),
                items: vec![
                    MenuItem::action("Minimize", Minimize),
                    MenuItem::action("Close", CloseWindow),
                    MenuItem::separator(),
                    MenuItem::action("History", ShowHistory),
                    MenuItem::action("Sessions", ShowSessions),
                    MenuItem::action("General", ShowGeneral),
                    MenuItem::action("Keys", ShowKeys),
                    MenuItem::action("Voice", ShowVoice),
                    MenuItem::action("Pins", ShowPins),
                ],
            },
            Menu { name: "Help".into(), items: vec![MenuItem::action("How to Use asides", ShowHelp)] },
        ]);
        // The settings' fields edit as the card's does.
        crate::input::bind_keys(cx);
        controls::init_fonts(cx.text_system());
        // The app's commands (`show general`), as they come.
        let (tx, mut commands) = futures::channel::mpsc::unbounded::<String>();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if tx.unbounded_send(line.trim().to_string()).is_err() {
                    return;
                }
            }
        });
        // On a small screen, it fits in what the taskbar or the Dock and menu bar leave, a little
        // inset (helio's; GPUI 0.2.2 doesn't say what they leave: room for them).
        // Where it was last, as big, else in the middle of the main display.
        let (wanted, min) = (size(px(1240.), px(780.)), size(px(920.), px(600.)));
        let layout = Layout::read();
        let (bounds, display_id) = match &layout.window {
            Some(placement) => placement.restore(min, cx),
            None => {
                let bounds = match cx.primary_display().map(|d| d.bounds()) {
                    Some(screen) => Bounds::centered_at(
                        screen.center(),
                        size(
                            wanted.width.min(screen.size.width - px(24.)).max(min.width),
                            wanted.height.min(screen.size.height - px(96.)).max(min.height),
                        ),
                    ),
                    None => Bounds::centered(None, wanted, cx),
                };
                (WindowBounds::Windowed(bounds), None)
            }
        };
        let options = WindowOptions {
            window_bounds: Some(bounds),
            display_id,
            titlebar: Some(TitlebarOptions {
                title: Some("asides".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(16.), px(16.))),
            }),
            // Development (`ASIDES_WINDOW_QUIET`): it leaves the keyboard where it is.
            focus: !quiet(),
            show: true,
            window_min_size: Some(min),
            // Glass, as the overlay's surfaces: the window blurs what's behind it (`Theme`'s tints).
            window_background: native::window_glass(),
            // What the desktop finds the launcher (`.desktop`) and its icon by.
            app_id: cfg!(target_os = "linux").then(|| asides_core::paths::BUNDLE_ID.to_string()),
            // Linux: draw our own frame (rounded corners, shadow, caption buttons) wherever a
            // compositor supports it; uncomposited X11 falls back to server decorations.
            window_decorations: cfg!(target_os = "linux").then_some(gpui::WindowDecorations::Client),
            ..WindowOptions::default()
        };
        let opened = cx.open_window(options, move |window, cx| {
            let theme = Theme::of(window.appearance());
            native::dress(window);
            cx.new(|cx| {
                cx.observe_window_appearance(window, move |this: &mut AsidesWindow, window, cx| {
                    this.theme = Theme::of(window.appearance());
                    cx.notify();
                })
                .detach();
                let focus = cx.focus_handle();
                window.focus(&focus);
                // What had the keyboard went (a page left, a row gone): the window takes it, for its
                // keys to work.
                cx.on_focus_lost(window, |this: &mut AsidesWindow, window, _| window.focus(&this.focus)).detach();
                // Where it is, kept as it moves and resizes, and as it closes.
                cx.observe_window_bounds(window, |this: &mut AsidesWindow, window, cx| this.placed(window, cx))
                    .detach();
                let this = cx.weak_entity();
                window.on_window_should_close(cx, move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.keep_placement(window, cx));
                    true
                });
                let glides = (Glide::new(cx), Glide::new(cx));
                AsidesWindow::new(theme, focus, glides, layout)
            })
        });
        let Ok(handle) = opened else {
            eprintln!("asides-overlay: could not open the asides window");
            return cx.quit();
        };
        cx.on_window_closed(|cx| cx.quit()).detach();
        if !quiet() {
            native::activate();
        }
        if let Some(dir) = std::env::var_os("ASIDES_WINDOW_CAPTURE") {
            return capture_pages(handle, PathBuf::from(dir), cx);
        }
        // Development: steps played in the window (`replay::run_window`).
        if let Some(path) = std::env::var_os("ASIDES_WINDOW_REPLAY").map(PathBuf::from) {
            let steps = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok());
            let view = handle.update(cx, |_, window, _| native::view_pointer(window)).unwrap_or(0);
            let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
            match steps {
                Some(steps) => return crate::replay::run_window(view, handle.into(), steps, dir, cx),
                None => eprintln!("asides-overlay: no steps in {}", path.display()),
            }
        }
        cx.spawn(async move |cx| {
            while let Some(command) = commands.next().await {
                if handle.update(cx, |this, window, cx| this.command(&command, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // The history, the app's state and the settings, read again as they change.
        let (changed, mut changes) = futures::channel::mpsc::unbounded::<()>();
        let watch = |changed: futures::channel::mpsc::UnboundedSender<()>| {
            move || {
                let _ = changed.unbounded_send(());
            }
        };
        let history = watch(changed.clone());
        let _ = std::fs::create_dir_all(history::dir());
        let watches = [
            asides_core::watch::folder(&history::dir(), true, move |_| history()),
            asides_core::watch::file(&paths::state_path(), watch(changed.clone())),
            asides_core::watch::file(&paths::config_path(), watch(changed)),
        ];
        cx.spawn(async move |cx| {
            let _watches = watches;
            while changes.next().await.is_some() {
                while let Ok(()) = changes.try_recv() {}
                if handle.update(cx, |this, _, cx| this.reload_shown(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // Coming forward, it shows the sessions running now.
        let _ = handle.update(cx, |_, window, cx| {
            cx.observe_window_activation(window, |_, window, _| {
                if window.is_window_active() {
                    let _ = send_link(&Link::Sessions { request: None });
                }
            })
            .detach();
        });
    });
}

/// Development (`ASIDES_WINDOW_CAPTURE=<dir>`): each page in each appearance, captured to
/// `<dir>/<page>-<dark|light>.png` (setup's steps, `setup-<step>-…`; a long page screen by screen,
/// `<page>-2-…` and on), then it quits. With `ASIDES_WINDOW_PAGE`, only that page (`setup`: every
/// step; `setup-voice`: that one); with `ASIDES_WINDOW_RECORD=<seconds>`, on a Mac, each is
/// recorded that long (`.mov`), to watch its demonstrations play.
fn capture_pages(handle: gpui::WindowHandle<AsidesWindow>, dir: PathBuf, cx: &mut App) {
    let pages = [
        (Page::History, "history"),
        (Page::Sessions, "sessions"),
        (Page::General, "general"),
        (Page::Keys, "keys"),
        (Page::Voice, "voice"),
        (Page::Pins, "pins"),
        (Page::Help, "help"),
        (Page::WhatsNew, "whats-new"),
    ];
    let shots = pages
        .into_iter()
        .map(|(page, name)| (page, SetupStep::Welcome, name.to_string()))
        .chain(SetupStep::ALL.into_iter().map(|step| (Page::Setup, step, format!("setup-{}", step.name()))))
        .filter(|(_, _, name)| match std::env::var("ASIDES_WINDOW_PAGE") {
            Ok(only) => *name == only || name.starts_with(&format!("{only}-")),
            Err(_) => true,
        })
        .collect::<Vec<_>>();
    let record = std::env::var("ASIDES_WINDOW_RECORD").ok();
    cx.spawn(async move |cx| {
        for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
            for (page, step, name) in shots.clone() {
                let _ = handle.update(cx, |this, _, cx| {
                    (this.page, this.setup, this.theme) = (page, step, theme);
                    // A page that doesn't scroll leaves the last one's handle as it was.
                    this.page_scroll = ScrollHandle::new();
                    this.demos_since = Instant::now();
                    cx.notify();
                });
                for part in 1.. {
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    // Where the window is on screen, as it shows there: glass shows what's behind it.
                    let Ok(b) = handle.update(cx, |_, window, _| window.bounds()) else { break };
                    let p = |v: gpui::Pixels| f32::from(v);
                    let rect = format!("{},{},{},{}", p(b.origin.x), p(b.origin.y), p(b.size.width), p(b.size.height));
                    let shot = if part == 1 { format!("{name}-{look}") } else { format!("{name}-{part}-{look}") };
                    if cfg!(not(target_os = "macos")) {
                        // Read from the screen (`replay::capture_window`); no recordings.
                        let view = handle.update(cx, |_, window, _| native::view_pointer(window)).unwrap_or(0);
                        crate::replay::capture_window(view, &dir.join(shot + ".png"));
                    } else {
                        let mut capture = Command::new("screencapture");
                        // Quiet, it may be under other windows: its own, by its number (its glass
                        // shows gray).
                        #[cfg(target_os = "macos")]
                        let number = handle
                            .update(cx, |_, window, _| native::window_number(native::view_pointer(window)))
                            .ok()
                            .flatten()
                            .filter(|_| quiet());
                        #[cfg(not(target_os = "macos"))]
                        let number: Option<isize> = None;
                        match (&record, number) {
                            (Some(seconds), _) => {
                                capture.args(["-x", "-v", "-V", seconds, "-R", &rect]).arg(dir.join(shot + ".mov"))
                            }
                            (None, Some(number)) => {
                                capture.args(["-x", "-o", "-l", &number.to_string()]).arg(dir.join(shot + ".png"))
                            }
                            (None, None) => capture.args(["-x", "-o", "-R", &rect]).arg(dir.join(shot + ".png")),
                        };
                        // Off the main thread: the window goes on drawing meanwhile.
                        let _ = cx.background_executor().spawn(async move { capture.status() }).await;
                    }
                    // More below: the next screen of it.
                    let more = handle.update(cx, |this, _, cx| {
                        let scroll = &this.page_scroll;
                        let (down, most) = (-p(scroll.offset().y), p(scroll.max_offset().height));
                        let shown = p(scroll.bounds().size.height);
                        let more = down + 1. < most;
                        if more {
                            scroll.set_offset(point(px(0.), px(-(down + shown * 0.9).min(most))));
                            cx.notify();
                        }
                        more
                    });
                    if !more.unwrap_or(false) {
                        break;
                    }
                }
            }
        }
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

impl AsidesWindow {
    fn new(theme: Theme, focus: FocusHandle, glides: (Glide, Glide), layout: Layout) -> AsidesWindow {
        let mut this = AsidesWindow {
            page: Page::History,
            asides: Vec::new(),
            selected: None,
            send_to: None,
            new_agent: None,
            chosen_dirs: Vec::new(),
            state: AppState::default(),
            config: Config::default(),
            config_read: None,
            toast: None,
            toast_due: None,
            ago_due: None,
            theme,
            width: 1240.,
            focus,
            focuses: HashMap::new(),
            focused: None,
            recorded_by_key: false,
            nav_glide: glides.0,
            list_glide: glides.1,
            scale: 1.,
            own_title_bar: cfg!(windows),
            layout,
            pressed: None,
            resized: false,
            placing: false,
            list_scroll: ScrollHandle::new(),
            aside_scroll: ScrollHandle::new(),
            page_scroll: ScrollHandle::new(),
            fields: HashMap::new(),
            recording: None,
            told_seen: None,
            editing: None,
            drafts: HashMap::new(),
            search: None,
            query: Query::default(),
            searched: HashMap::new(),
            edit_at_first: std::env::var("ASIDES_WINDOW_FOCUS").is_ok_and(|f| f == "edit"),
            setup: SetupStep::Welcome,
            asked: Vec::new(),
            entrances: Default::default(),
            drawn: false,
            demos_since: Instant::now(),
            demos_from: HashMap::new(),
            demos_moving: false,
            demos_next: None,
            demos_due: None,
            try_pill: help::TryPill::default(),
        };
        this.reload();
        this.selected = this.asides.first().map(|a| a.id.clone());
        // Development: where it opens (to capture each page).
        // Where it opens: the menu's History… or Settings…, or a page to capture.
        this.page = std::env::var("ASIDES_WINDOW_PAGE").ok().and_then(|p| Page::named(&p)).unwrap_or(Page::History);
        // Setup goes on where it was left (asides may have restarted for Screen Recording), or at a
        // step to capture it.
        let step = std::env::var("ASIDES_WINDOW_SETUP").ok().or(this.state.setup_step.clone());
        this.setup = step.as_deref().and_then(SetupStep::named).unwrap_or(SetupStep::Welcome);
        // Development: a shortcut or key recording, or a field focused, when it opens (to try them
        // with posted keys).
        this.recording = match std::env::var("ASIDES_WINDOW_FOCUS").as_deref() {
            Ok(name) => (SHORTCUTS.iter().map(|(n, ..)| *n).find(|n| *n == name).map(Recording::Shortcut))
                .or_else(|| OverlayKeys::NAMES.into_iter().find(|n| *n == name).map(Recording::Key)),
            Err(_) => None,
        };
        if let Ok(id) = std::env::var("ASIDES_WINDOW_ASIDE") {
            this.selected = Some(id);
        }
        this
    }

    /// The history, the app's state and the settings, as they are now.
    fn reload(&mut self) {
        self.asides = history::list(&history::dir());
        if let Some(state) = AppState::read(&paths::state_path()) {
            self.state = state;
        }
        let modified = std::fs::metadata(paths::config_path()).and_then(|m| m.modified()).ok();
        if modified != self.config_read || modified.is_none() {
            self.config = Config::load(&paths::config_path()).unwrap_or_default();
            self.config_read = modified;
        }
        if self.selected.as_ref().is_some_and(|id| !self.asides.iter().any(|a| &a.id == id)) {
            self.selected = self.asides.first().map(|a| a.id.clone());
        }
        self.searched.retain(|id, _| self.asides.iter().any(|a| &a.id == id));
        self.fit_selection();
    }

    /// The asides History lists, by their place in `asides`: all of them, or those found.
    fn listed(&mut self) -> Vec<usize> {
        if self.query.is_empty() {
            return (0..self.asides.len()).collect();
        }
        let (searched, query) = (&mut self.searched, &self.query);
        self.asides
            .iter()
            .enumerate()
            .filter(|(_, aside)| {
                let made = (aside.record.edited_ms, aside.record.deliveries.len());
                let kept = searched.entry(aside.id.clone()).or_insert_with(|| (made, Searched::of(aside)));
                if kept.0 != made {
                    *kept = (made, Searched::of(aside));
                }
                query.matches(&kept.1)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// While searching, the aside shown is one found: the first, unless it already is (with none
    /// found, it stays, for when the search is cleared).
    fn fit_selection(&mut self) {
        let listed = self.listed();
        let shown = self.selected.as_ref().and_then(|id| self.asides.iter().position(|a| &a.id == id));
        if let Some(&first) = listed.first()
            && !shown.is_some_and(|i| listed.contains(&i))
        {
            self.selected = Some(self.asides[first].id.clone());
            self.aside_scroll.set_offset(point(px(0.), px(0.)));
        }
    }

    /// History's search field, made the first time it's needed; what's typed is looked for as
    /// it's typed.
    fn search_input(&mut self, cx: &mut Context<Self>) -> Entity<TextInput> {
        if let Some(input) = &self.search {
            return input.clone();
        }
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", "Search", cx);
            input.bare = true;
            input
        });
        // Tab reaches it.
        let _ = input.read(cx).focus_handle(cx).tab_stop(true);
        cx.observe(&input, |this, input, cx| {
            let query = Query::new(&input.read(cx).text());
            if query != this.query {
                this.query = query;
                this.list_scroll.set_offset(point(px(0.), px(0.)));
                this.fit_selection();
                cx.notify();
            }
        })
        .detach();
        self.search = Some(input.clone());
        input
    }

    /// ⌘F or ⌘K (`keys`): History, its search field taking the keyboard, what's in it selected
    /// (unless keys are being recorded: then it's the key).
    fn find(&mut self, keys: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(_), Some(c)) = (self.recording, keys::parse(keys).first()) {
            return self.record(&c.key, Mods { cmd: c.cmd, shift: c.shift, alt: c.alt, ctrl: c.ctrl }, cx);
        }
        self.go(Page::History, cx);
        let input = self.search_input(cx);
        input.update(cx, |input, cx| input.select_whole(cx));
        window.focus(&input.read(cx).focus_handle(cx));
        controls::keyboard_moved();
    }

    /// A command from the app: `show`, or `show general`, brings the window forward (at that page).
    fn command(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = command.strip_prefix("show") {
            if let Some(page) = Page::named(page.trim()) {
                self.go_with_keyboard(page, window, cx);
                // In an open window, only a permission asides needs brings setup up.
                if page == Page::Setup {
                    self.setup_go(SetupStep::Permissions, cx);
                }
            }
            native::activate();
            window.activate_window();
        }
    }

    /// Something it shows changed on disk: read again, and drawn.
    fn reload_shown(&mut self, cx: &mut Context<Self>) {
        self.reload();
        self.saw_whats_new();
        cx.notify();
    }

    /// What's New open: it's read (the app's told once per version).
    fn saw_whats_new(&mut self) {
        let newest = self.state.update.unseen(self.state.whats_new_seen.as_deref()).first().map(|n| n.version.clone());
        if self.page == Page::WhatsNew && newest.is_some() && newest != self.told_seen {
            let _ = send_link(&Link::Update { step: Step::Seen, request: None });
            self.told_seen = newest;
        }
    }

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if page != self.page {
            self.page_scroll.set_offset(point(px(0.), px(0.)));
            // Its demonstrations play from the start.
            self.demos_since = Instant::now();
            self.demos_from.clear();
        }
        self.page = page;
        self.saw_whats_new();
        cx.notify();
    }

    /// A message at the bottom, for `TOAST`.
    fn toast(&mut self, text: impl Into<SharedString>) {
        let until = Instant::now() + TOAST;
        self.toast = Some((text.into(), until));
    }

    /// The toast goes when its time's up.
    fn clear_toast_when_due(&mut self, cx: &mut Context<Self>) {
        let Some(until) = self.toast.as_ref().map(|(_, until)| *until) else { return };
        if self.toast_due == Some(until) {
            return;
        }
        self.toast_due = Some(until);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(until.saturating_duration_since(Instant::now())).await;
            let _ = this.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|(_, shown)| *shown == until) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Drawn again when a time shown as "2 min ago" next reads otherwise (`ago_due`).
    fn redraw_when_ago_changes(&mut self, cx: &mut Context<Self>) {
        let due = match self.page {
            Page::Sessions => self.state.sessions.iter().filter_map(|s| s.last_input).map(ago_changes).min(),
            Page::General => {
                self.state.update.checked_ms.map(|ms| ago_changes(SystemTime::UNIX_EPOCH + Duration::from_millis(ms)))
            }
            _ => None,
        };
        if due.is_none() || due == self.ago_due {
            return;
        }
        self.ago_due = due;
        let wait = due.and_then(|at| at.duration_since(SystemTime::now()).ok()).unwrap_or_default();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.ago_due = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// Changes the settings (read fresh, so nothing the app wrote meanwhile is lost).
    fn change(&mut self, edit: impl FnOnce(&mut Config)) {
        let mut config = Config::load(&paths::config_path()).unwrap_or_default();
        edit(&mut config);
        match config.save(&paths::config_path()) {
            Ok(()) => {
                self.config = config;
                self.config_read = std::fs::metadata(paths::config_path()).and_then(|m| m.modified()).ok();
            }
            Err(err) => self.toast(format!("Could not save the settings: {err}")),
        }
    }

    /// The sidebar's width, as drawn.
    fn sidebar_width(&self) -> f32 {
        self.layout.sidebar.clamp(SIDEBAR_MIN, SIDEBAR_MAX)
    }

    /// History's list's width, as drawn: as dragged, unless the window is too narrow for it and
    /// the aside shown.
    fn list_width(&self) -> f32 {
        self.layout.list.clamp(LIST_MIN, self.list_most())
    }

    fn list_most(&self) -> f32 {
        (self.width - self.sidebar_width() - ASIDE_MIN).clamp(LIST_MIN, LIST_MAX)
    }

    /// The divider on the right edge of a panel `width` wide (from the left of what it's in):
    /// dragged, the panel follows the pointer; double-clicked, it's as wide as at first.
    fn divider(&self, which: Divider, width: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = match which {
            Divider::Sidebar => "sidebar-divider",
            Divider::List => "list-divider",
        };
        div()
            .id(id)
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(width - DIVIDER_GRIP / 2.))
            .w(px(DIVIDER_GRIP))
            // Over the rows beside it: only the divider is under the pointer there.
            .occlude()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    // The last drag kept first, if the window wasn't drawn since it ended.
                    if std::mem::take(&mut this.resized) {
                        this.save_layout();
                    }
                    this.pressed = Some((which, f32::from(e.position.x), width));
                    if e.click_count == 2 {
                        let at_first = Layout::default();
                        match which {
                            Divider::Sidebar => this.layout.sidebar = at_first.sidebar,
                            Divider::List => this.layout.list = at_first.list,
                        }
                        this.save_layout();
                        cx.notify();
                    }
                }),
            )
            .on_drag(Dragged, |_, _, _, cx| cx.new(|_| gpui::Empty))
    }

    /// The divider pressed follows the pointer, within what the window allows.
    fn drag_divider(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some((which, from, width)) = self.pressed else { return };
        let wanted = width + x - from;
        match which {
            Divider::Sidebar => self.layout.sidebar = wanted.clamp(SIDEBAR_MIN, SIDEBAR_MAX),
            Divider::List => self.layout.list = wanted.clamp(LIST_MIN, self.list_most()),
        }
        self.resized = true;
        cx.notify();
    }

    /// The window moved or resized: where it is is kept once it's been still a moment (a drag or
    /// a resize says so on every step: it's written once, after).
    fn placed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.placing, true) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = this.update_in(cx, |this, window, cx| this.keep_placement(window, cx));
        })
        .detach();
    }

    fn keep_placement(&mut self, window: &Window, cx: &App) {
        self.placing = false;
        let placement = Placement::of(window, cx);
        if self.layout.window.as_ref() != Some(&placement) {
            self.layout.window = Some(placement);
            self.save_layout();
        }
    }

    fn save_layout(&mut self) {
        if let Err(err) = self.layout.save() {
            self.toast(format!("Could not keep the window's size and panels: {err}"));
        }
    }

    fn selected(&self) -> Option<&Aside> {
        self.selected.as_ref().and_then(|id| self.asides.iter().find(|a| &a.id == id))
    }

    /// Aside `id` shown as it is (View) or as its Markdown, to edit (Edit, the field taking the
    /// keyboard).
    fn set_editing(&mut self, id: &str, edit: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !edit {
            // Out of the editor, the window has the keyboard; already out, it stays where it is.
            if self.editing.take().is_some() {
                window.focus(&self.focus);
            }
            return cx.notify();
        }
        let Some(aside) = self.asides.iter().find(|a| a.id == id) else { return };
        let message = aside.message();
        let draft = self.drafts.entry(id.to_string()).or_insert_with(|| {
            let draft = cx.new(|cx| TextInput::area(&message, &controls::mono_font(), cx));
            draft.update(cx, |d, _| d.look = editor_look(self.theme));
            // Tab reaches it (and leaves it: it types no tabs).
            let _ = draft.read(cx).focus_handle(cx).tab_stop(true);
            draft
        });
        let focus = draft.read(cx).focus_handle(cx);
        window.focus(&focus);
        self.editing = Some(id.to_string());
        self.aside_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    /// Aside `id` shown, from its top.
    fn show_aside(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected.as_deref() != Some(id) {
            self.aside_scroll.set_offset(point(px(0.), px(0.)));
        }
        self.selected = Some(id.to_string());
        cx.notify();
    }

    /// Deletes `aside`, once asked: gone from History, it can't come back.
    fn ask_delete(&mut self, aside: Aside, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Warning,
            "Delete this aside?",
            Some("Its message and screenshots go from History. This can't be undone."),
            &[PromptButton::Ok("Delete".into()), PromptButton::Cancel("Cancel".into())],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                match history::delete(&aside) {
                    Ok(()) => this.toast("Deleted"),
                    Err(err) => this.toast(format!("Could not delete it: {err}")),
                }
                this.reload();
                // Its row had the keyboard (⌘⌫ from the list): the aside shown now's takes it, or
                // it stayed on a row no longer drawn and the arrows started over from the top.
                let row = this.focuses.get(format!("aside-{}", aside.id).as_str());
                if row.is_some_and(|h| h.is_focused(window))
                    && let Some(id) = this.selected.clone()
                {
                    let (handle, _) = this.focusable(format!("aside-{id}"), cx);
                    window.focus(&handle);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What's typed for aside `id`, when it differs from what's saved.
    fn unsaved(&self, aside: &Aside, cx: &App) -> Option<String> {
        let text = self.drafts.get(&aside.id)?.read(cx).text();
        (text.trim_end() != aside.message().trim_end()).then_some(text)
    }

    /// Saves what's typed for aside `id`, if it checks, and shows it.
    fn save_draft(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(mut aside) = history::find(&history::dir(), id) else { return };
        let Some(text) = self.unsaved(&aside, cx) else {
            self.editing = None;
            return cx.notify();
        };
        if let Some(problem) = aside.check(&text).first() {
            self.toast(format!("Not saved: line {}: {}", problem.line, problem.text));
            return cx.notify();
        }
        match aside.save_message(&text) {
            Ok(()) => {
                self.drafts.remove(id);
                self.editing = None;
                self.toast("Saved");
            }
            Err(err) => self.toast(format!("Could not save it: {err}")),
        }
        self.reload();
        cx.notify();
    }

    /// Puts back what's saved for aside `id`, and shows it.
    fn discard_draft(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.drafts.remove(id);
        self.set_editing(id, false, window, cx);
    }

    /// The sessions the app last found that asides can be typed into, typed into last first.
    fn reachable(&self) -> Vec<(AgentSession, String)> {
        let mut found: Vec<AgentSession> = self.state.sessions.clone();
        found.sort_by_key(|s| std::cmp::Reverse(s.last_input));
        let labels = sessions::labels(&found);
        found.into_iter().zip(labels).filter(|(s, _)| s.host.reachable()).collect()
    }

    /// The focus handle of a row drawn here (`id`), in the tab order, and whether it shows a ring.
    fn focusable(&mut self, id: impl Into<SharedString>, cx: &mut Context<Self>) -> (FocusHandle, bool) {
        let handle = self.focuses.entry(id.into()).or_insert_with(|| cx.focus_handle().tab_stop(true)).clone();
        let ring = controls::keyboard_focus() && self.focused.as_ref() == Some(&handle);
        (handle, ring)
    }

    /// A card of choices (`choice_row`s, each with its id, whether it's chosen, and what picking it
    /// does): one stop for Tab, the chosen one (or the first); the arrows pick the one before or
    /// after, and Return or Space picks the one with the keyboard.
    fn choice_rows(
        &mut self,
        choices: Vec<(SharedString, gpui::Stateful<gpui::Div>, bool, Pick)>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = self.theme;
        let stop = choices.iter().position(|(_, _, chosen, _)| *chosen).unwrap_or(0);
        let (mut handles, mut picks, mut shown) = (Vec::new(), Vec::new(), Vec::new());
        for (i, (id, row, _, pick)) in choices.into_iter().enumerate() {
            let (handle, ring) = self.focusable(id, cx);
            let click = pick.clone();
            shown.push(
                row.track_focus(&handle.clone().tab_stop(i == stop))
                    .relative()
                    .on_click(move |_, window, cx| click(window, cx))
                    .when(ring, |d| d.child(controls::focus_ring(t, Radius::ROW, -3.)))
                    .into_any_element(),
            );
            handles.push(handle);
            picks.push(pick);
        }
        rows(shown, t).on_key_down(move |e, window, cx| {
            let at = handles.iter().position(|h| h.is_focused(window));
            let Some(to) = controls::arrow_step(e, at, handles.len(), false) else { return };
            cx.stop_propagation();
            controls::keyboard_moved();
            window.focus(&handles[to]);
            picks[to](window, cx);
        })
    }

    /// Tab or ⇧Tab: the next (or the one before) of what can be clicked, unless keys are being
    /// recorded: then it's the key.
    fn tab(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            return self.record("tab", Mods { shift: back, ..Mods::default() }, cx);
        }
        if back {
            window.focus_prev();
        } else {
            window.focus_next();
        }
        controls::keyboard_moved();
        cx.notify();
    }

    /// ⌘1 to ⌘6, ⌘, and ⌘? go to a page, unless keys are being recorded: then they're the keys.
    /// The keyboard goes with it, to the page's row in the sidebar: left on another row (or on the
    /// page gone), its ring stayed there and the arrows went on from there.
    fn page_or_keys(&mut self, page: Page, keys: &str, window: &mut Window, cx: &mut Context<Self>) {
        match (self.recording, keys::parse(keys).first()) {
            (Some(_), Some(c)) => {
                self.record(&c.key, Mods { cmd: c.cmd, shift: c.shift, alt: c.alt, ctrl: c.ctrl }, cx)
            }
            _ => self.go_with_keyboard(page, window, cx),
        }
    }

    /// `page`, and the keyboard on its row in the sidebar (a page that has one): from a key, a
    /// button on another page or the app, as an arrow in the sidebar takes it.
    fn go_with_keyboard(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.go(page, cx);
        if let Some(&(id, _)) = NAV.iter().find(|&&(_, p)| p == page) {
            let (handle, _) = self.focusable(id, cx);
            window.focus(&handle);
        }
    }

    /// The keys pressed while recording, for what's recording.
    fn record(&mut self, key: &str, mods: Mods, cx: &mut Context<Self>) {
        let (Some(recording), Some(chord)) = (self.recording.take(), Chord::pressed(key, mods)) else { return };
        let text = match recording {
            Recording::Shortcut(_) => chord.to_global(),
            Recording::Key(_) => Some(chord.to_config()),
        };
        let Some(text) = text else {
            self.toast(match cfg!(target_os = "macos") {
                false => "A shortcut needs Ctrl.",
                true => "A shortcut needs ⌃ or ⌘: macOS doesn't take ⌥ alone.",
            });
            return cx.notify();
        };
        let other = self.also_does(&chord, recording);
        self.change(|c| {
            if let Some(setting) = recording.setting(c) {
                *setting = text;
            }
        });
        if let Some(other) = other {
            self.toast(format!("{} also does: {other}", chord.label()));
        }
        cx.notify();
    }

    /// What else `chord` does, besides what's recording: the other shortcut, or one of the frozen
    /// screen's keys (a shortcut takes it from the frozen screen too).
    fn also_does(&self, chord: &Chord, recording: Recording) -> Option<&'static str> {
        let c = &self.config;
        let shortcut = SHORTCUTS
            .iter()
            .copied()
            .filter(|(name, ..)| recording != Recording::Shortcut(name))
            .find(|(name, ..)| c.shortcuts.get(name).and_then(|s| keys::global(s)).as_ref() == Some(chord))
            .map(|(_, label, _)| label);
        shortcut.or_else(|| {
            OverlayKeys::NAMES
                .into_iter()
                .filter(|name| recording != Recording::Key(name))
                .find(|name| c.measure.keys.get(name).is_some_and(|k| keys::parse(k).contains(chord)))
                .map(key_name)
        })
    }

    /// Keycaps for `labels` that a click (or Return or Space) records anew, as `recording`.
    fn recorder(
        &mut self,
        id: &'static str,
        labels: Vec<String>,
        recording: Recording,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (focus, ring) = self.focusable(format!("record-{id}"), cx);
        key_recorder(id, labels, self.recording == Some(recording), self.theme)
            .track_focus(&focus)
            .relative()
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                // The release of the key just recorded.
                if e.is_keyboard() && std::mem::take(&mut this.recorded_by_key) {
                    return;
                }
                this.recording = Some(recording);
                // The keys come to the recorder (and the window), not a field.
                window.focus(&focus);
                cx.notify();
            }))
            .when(ring, |d| d.child(controls::focus_ring(self.theme, Radius::CONTROL, 2.)))
            .into_any_element()
    }

    /// The field for setting `id`, `width` wide, showing `value` (as typed, while it has the
    /// keyboard). Return or leaving it saves it (`commit`); Escape puts it back.
    fn field(
        &mut self,
        id: &'static str,
        value: String,
        placeholder: &str,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme;
        let look = Look {
            text: t.primary,
            placeholder: t.quaternary,
            border: t.control_stroke,
            background: t.control,
            caret: t.accent,
            selection: t.accent.opacity(0.35),
        };
        let input = match self.fields.get(id) {
            Some((input, _)) => input.clone(),
            None => {
                let input = cx.new(|cx| TextInput::new(&value, placeholder, cx));
                // Tab reaches it.
                let focus = input.read(cx).focus_handle(cx).tab_stop(true);
                cx.on_blur(&focus, window, move |this, _, cx| this.commit(id, cx)).detach();
                if std::env::var("ASIDES_WINDOW_FOCUS").is_ok_and(|f| f == id) {
                    window.defer(cx, move |window, _| window.focus(&focus));
                }
                self.fields.insert(id, (input.clone(), value.clone()));
                input
            }
        };
        input.update(cx, |input, _| {
            input.look = look;
            input.control = true;
        });
        // The setting changed elsewhere: shown, unless it's being edited.
        if let Some((_, shown)) = self.fields.get_mut(id)
            && *shown != value
            && input.read(cx).text() == *shown
        {
            input.update(cx, |input, cx| input.set_text(&value, cx));
            *shown = value.clone();
        }
        let (field, root) = (input.clone(), self.focus.clone());
        let ring = controls::keyboard_focus() && self.focused.as_ref() == Some(&input.read(cx).focus_handle(cx));
        div()
            .w(px(width))
            .relative()
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| match e.keystroke.key.as_str() {
                "enter" => {
                    this.commit(id, cx);
                    window.focus(&root);
                    cx.stop_propagation();
                }
                "escape" => {
                    field.update(cx, |field, cx| field.set_text(&value, cx));
                    window.focus(&root);
                    cx.stop_propagation();
                }
                _ => {}
            }))
            .child(input)
            .when(ring, |d| d.child(controls::focus_ring(t, Radius::CONTROL, 2.)))
            .into_any_element()
    }

    /// Saves what's typed in setting `id`'s field; what doesn't make sense, it says, and the
    /// field shows the setting again.
    fn commit(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let Some((input, _)) = self.fields.get(id).cloned() else { return };
        let text = input.read(cx).text();
        match id {
            "languages" => {
                let codes = parse_languages(&text);
                if codes != self.config.languages {
                    self.change(|c| c.languages = codes);
                }
            }
            "color" => match color_hex(&text) {
                Some(color) if color != self.config.measure.color => self.change(|c| c.measure.color = color),
                Some(_) => {}
                None => self.toast("A color is written #RRGGBB, like #FF2D55."),
            },
            _ => {
                if let Some(kind) = AgentKind::ALL.into_iter().find(|k| args_field(*k) == id) {
                    let args = split_args(&text);
                    if args != self.config.agents.args(kind) {
                        self.change(|c| c.agents.set_args(kind, args));
                    }
                }
            }
        }
        // The setting as saved, written as the field shows it.
        let saved = match id {
            "languages" => self.config.languages.join(", "),
            "color" => self.config.measure.color.clone(),
            _ => AgentKind::ALL
                .into_iter()
                .find(|k| args_field(*k) == id)
                .map(|kind| join_args(self.config.agents.args(kind)))
                .unwrap_or_default(),
        };
        input.update(cx, |input, cx| input.set_text(&saved, cx));
        if let Some((_, shown)) = self.fields.get_mut(id) {
            *shown = saved;
        }
        cx.notify();
    }

    /// A listener that changes the settings with `edit` and redraws.
    fn setter<T: 'static>(
        &self,
        cx: &mut Context<Self>,
        edit: impl Fn(&mut Config, T) + 'static,
    ) -> impl Fn(T, &mut Window, &mut App) + 'static {
        let this = cx.weak_entity();
        let edit = std::rc::Rc::new(edit);
        move |value, _, cx| {
            let edit = edit.clone();
            let _ = this.update(cx, |this, cx| {
                this.change(|c| edit(c, value));
                cx.notify();
            });
        }
    }
}

/// Hands a link to the app (the copy this window ships in), without bringing it forward.
fn send_link(link: &Link) -> std::io::Result<()> {
    // Development: a window replayed, captured or opened quietly, run outside the app (with a home
    // of its own), would start another asides (the one in /Applications), which takes the
    // shortcuts and opens setup.
    if ["ASIDES_WINDOW_REPLAY", "ASIDES_WINDOW_CAPTURE", "ASIDES_WINDOW_QUIET"]
        .iter()
        .any(|v| std::env::var_os(v).is_some())
    {
        return Ok(());
    }
    // Windows: the app beside this window takes it (a second copy hands it to the one running).
    #[cfg(windows)]
    {
        let app = std::env::current_exe()?.with_file_name("asides-app.exe");
        Command::new(app).arg(link.to_url()).spawn().map(drop)
    }
    // Linux: the same, as the command does it: over its socket, or by starting it.
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        if let Ok(mut socket) = std::os::unix::net::UnixStream::connect(paths::links_socket()) {
            return socket.write_all(format!("{}\n", link.to_url()).as_bytes());
        }
        let app = std::env::current_exe()?.with_file_name("asides-app");
        Command::new(app).arg(link.to_url().as_str()).spawn().map(drop)
    }
    #[cfg(target_os = "macos")]
    {
        let mut open = Command::new("open");
        open.arg("-g");
        let bundle = std::env::current_exe().ok().and_then(|exe| exe.ancestors().nth(3).map(Path::to_path_buf));
        match bundle.filter(|b| b.extension().is_some_and(|e| e == "app")) {
            Some(app) => open.arg("-a").arg(app),
            None => open.args(["-b", paths::BUNDLE_ID]),
        };
        open.arg(link.to_url()).status().map(drop)
    }
}

fn open_url(url: &str) {
    // Explorer opens a link with what the user opens links with.
    let opener = match () {
        _ if cfg!(windows) => "explorer",
        _ if cfg!(target_os = "linux") => "xdg-open",
        _ => "open",
    };
    let _ = Command::new(opener).arg(url).status();
}

/// Shows a file in Finder (Explorer on Windows; on Linux its folder, in what opens folders), selected
/// where it can be.
fn reveal(file: &Path) {
    #[cfg(windows)]
    let _ = Command::new("explorer").arg(format!("/select,{}", file.display())).status();
    #[cfg(target_os = "linux")]
    let _ = Command::new("xdg-open").arg(file.parent().unwrap_or(file)).status();
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg("-R").arg(file).status();
}

/// When what `ago(at)` says next changes.
fn ago_changes(at: SystemTime) -> SystemTime {
    let secs = SystemTime::now().duration_since(at).unwrap_or_default().as_secs();
    let unit = match secs {
        0..3600 => 60,
        3600..86400 => 3600,
        _ => 86400,
    };
    at + Duration::from_secs((secs / unit + 1) * unit)
}

fn ago(at: SystemTime) -> String {
    let secs = SystemTime::now().duration_since(at).unwrap_or_default().as_secs();
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86400 => format!("{} h ago", secs / 3600),
        _ => format!("{} days ago", secs / 86400),
    }
}

/// A release in What's New: its version and date (and a button), then its notes.
fn release_card(t: Theme, notes: &Notes, action: Option<AnyElement>) -> AnyElement {
    let date = notes
        .published
        .as_deref()
        .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .map(|d| SharedString::from(d.format("%-d %B %Y").to_string()));
    let head = div()
        .px(px(12.))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(16.))
        .child(label_stack(format!("asides {}", notes.version), date, t))
        .children(action);
    let mut body = div().px(px(14.)).py(px(12.)).flex().flex_col().gap(px(8.)).line_height(px(19.));
    for block in update::blocks(&notes.notes) {
        body = body.child(match block {
            Block::Heading(text) => div().pt(px(2.)).font_weight(FontWeight::SEMIBOLD).child(text),
            Block::Paragraph(spans) => div().child(styled(spans, t)),
            Block::Item(spans) => div()
                .flex()
                .gap(px(8.))
                .child(div().flex_none().text_color(t.tertiary).child("•"))
                .child(div().flex_1().min_w_0().child(styled(spans, t))),
        });
    }
    rows([head.into_any_element(), body.into_any_element()], t).into_any_element()
}

/// Release notes' runs: bold as bold, code on a quiet fill.
fn styled(spans: Vec<Span>, t: Theme) -> gpui::StyledText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for span in spans {
        let start = text.len();
        text.push_str(&span.text);
        if span.bold || span.code {
            let style = gpui::HighlightStyle {
                font_weight: span.bold.then_some(FontWeight::SEMIBOLD),
                background_color: span.code.then_some(t.control),
                ..Default::default()
            };
            highlights.push((start..text.len(), style));
        }
    }
    gpui::StyledText::new(text).with_highlights(highlights)
}

/// What asides is doing, as the sidebar's foot says it, and its color (an error stands out).
fn status(state: &AppState, t: Theme) -> (String, Hsla) {
    let detail = || state.detail.clone().unwrap_or_default();
    match state.status.as_str() {
        "" => ("asides isn't running".into(), t.quaternary),
        "idle" => (format!("asides {}", env!("CARGO_PKG_VERSION")), t.tertiary),
        "open" => ("On screen".into(), t.tertiary),
        "recording" => ("Listening".into(), t.tertiary),
        "transcribing" => ("Transcribing…".into(), t.tertiary),
        "sending" => ("Sending…".into(), t.tertiary),
        "downloading" => (state.detail.clone().unwrap_or_else(|| "Downloading…".into()), t.tertiary),
        "error" => (detail(), t.danger),
        _ => (detail(), t.tertiary),
    }
}

impl Render for AsidesWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        self.width = f32::from(window.viewport_size().width) - 2. * frame_shadow(window);
        self.focused = window.focused(cx);
        self.scale = window.scale_factor();
        self.own_title_bar = cfg!(windows) || native::draws_its_title_bar(window);
        controls::scroll_areas([self.page_scroll.clone(), self.list_scroll.clone(), self.aside_scroll.clone()]);
        self.clear_toast_when_due(cx);
        self.redraw_when_ago_changes(cx);
        // A divider let go (GPUI draws the window again as a drag ends): the widths are kept.
        if self.resized && !cx.has_active_drag() {
            self.resized = false;
            self.pressed = None;
            self.save_layout();
        }
        if std::mem::take(&mut self.edit_at_first)
            && let Some(id) = self.selected.clone()
        {
            self.set_editing(&id, true, window, cx);
        }
        let content = match self.page {
            Page::History => self.history(cx),
            Page::Sessions => self.sessions(window, cx),
            Page::General => self.general(cx),
            Page::Keys => self.keys(cx),
            Page::Voice => self.voice(window, cx),
            Page::Pins => self.pins(window, cx),
            Page::Help => self.help(window, cx),
            Page::WhatsNew => self.whats_new(),
            Page::Setup => self.setup_page(window, cx),
        };
        self.play_demos(window, cx);
        // Each page fades in as it's picked (and each of setup's steps), as the sidebar's selection
        // slides to it.
        let step = if self.page == Page::Setup { self.setup.name() } else { "" };
        let shown = gpui::ElementId::Name(format!("page-{}-{step}", self.page as usize).into());
        let content = self.entrance(Place::Page, shown, div().size_full().flex().flex_col().child(content));
        self.drawn = true;
        let sidebar = (self.page != Page::Setup).then(|| self.sidebar(cx));
        let sidebar_divider = sidebar.is_some().then(|| self.divider(Divider::Sidebar, self.sidebar_width(), cx));
        let surface = if self.page == Page::Setup { t.reading } else { t.background };
        let body = div()
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &ShowHistory, window, cx| this.page_or_keys(Page::History, "cmd+1", window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowSessions, window, cx| {
                    this.page_or_keys(Page::Sessions, "cmd+2", window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                this.page_or_keys(Page::General, "cmd+comma", window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ShowGeneral, window, cx| this.page_or_keys(Page::General, "cmd+3", window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowKeys, window, cx| this.page_or_keys(Page::Keys, "cmd+4", window, cx)))
            .on_action(
                cx.listener(|this, _: &ShowVoice, window, cx| this.page_or_keys(Page::Voice, "cmd+5", window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowPins, window, cx| this.page_or_keys(Page::Pins, "cmd+6", window, cx)))
            .on_action(
                cx.listener(|this, _: &ShowHelp, window, cx| this.page_or_keys(Page::Help, "cmd+shift+/", window, cx)),
            )
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.tab(false, window, cx)))
            .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| this.tab(true, window, cx)))
            .on_action(cx.listener(|this, _: &FindAsides, window, cx| this.find("cmd+f", window, cx)))
            .on_action(cx.listener(|this, _: &SearchHistory, window, cx| this.find("cmd+k", window, cx)))
            .on_action(cx.listener(|this, _: &SaveAside, _, cx| {
                if let Some(id) = this.editing.clone() {
                    this.save_draft(&id, cx);
                }
            }))
            .on_drag_move(cx.listener(|this, e: &gpui::DragMoveEvent<Dragged>, _, cx| {
                this.drag_divider(f32::from(e.event.position.x), cx)
            }))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                this.keep_placement(window, cx);
                window.remove_window()
            }))
            // Recording, the next key pressed is it. In setup, Return with nothing else to press
            // goes on. In History, ⌘⌫ deletes the aside shown (not while it's edited: it's text).
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let m = &e.keystroke.modifiers;
                if this.recording.is_some() {
                    let key = e.keystroke.key.as_str();
                    this.recorded_by_key = matches!(key, "enter" | "space");
                    this.record(key, Mods::of(m.platform, m.control, m.alt, m.shift), cx);
                    cx.stop_propagation();
                } else if this.page == Page::Setup
                    && e.keystroke.key == "enter"
                    && !m.modified()
                    && this.focus.is_focused(window)
                {
                    match this.setup {
                        SetupStep::Done => this.setup_finish(cx),
                        step => this.setup_go(step.next(), cx),
                    }
                    cx.stop_propagation();
                } else if this.page == Page::History
                    && e.keystroke.key == "backspace"
                    && m.secondary()
                    && !(m.shift
                        || m.alt
                        || (m.control && cfg!(target_os = "macos"))
                        || (m.platform && !cfg!(target_os = "macos")))
                    && this.editing.is_none()
                    && let Some(aside) = this.selected().cloned()
                {
                    this.ask_delete(aside, window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(|this, _: &gpui::KeyUpEvent, _, _| this.recorded_by_key = false))
            // A click makes asides the app in front, so its keys (⌘,) come here, not to another app;
            // and anywhere but on a recorder, it stops recording. It hides the keyboard's ring.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if !native::is_active() {
                        native::activate();
                    }
                    if this.recording.take().is_some() | controls::clicked() {
                        cx.notify();
                    }
                }),
            )
            .size_full()
            .relative()
            .flex()
            .font_family(font())
            .text_color(t.primary)
            .text_size(px(Type::BODY))
            .children(sidebar)
            // Each page has its strip along the top (`page_strip`); on Windows the caption buttons
            // are over it, and it moves the window.
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().bg(surface).child(content))
            .children(sidebar_divider)
            .children(caption_buttons(window, t))
            .children(self.toast.as_ref().map(|(text, _)| {
                div().absolute().bottom(px(18.)).left_0().right_0().flex().justify_center().child(fade_in(
                    floating(t)
                        .flex_row()
                        .px(px(12.))
                        .py(px(7.))
                        .rounded(px(Radius::ROW))
                        .text_size(px(12.))
                        .child(text.clone()),
                    "toast",
                    6.,
                ))
            }));
        framed(body, window, t)
    }
}

impl AsidesWindow {
    fn sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let current = self.page;
        // One stop for Tab, the page shown (What's new isn't there: History); the arrows go up and
        // down the pages, each shown as they come to it.
        let pages = NAV;
        let focus: HashMap<&str, (gpui::FocusHandle, bool)> =
            pages.iter().map(|&(id, _)| (id, self.focusable(id, cx))).collect();
        let handles: Vec<gpui::FocusHandle> = pages.iter().map(|(id, _)| focus[id].0.clone()).collect();
        let arrows = cx.listener(move |this, e: &KeyDownEvent, window, cx| {
            let at = handles.iter().position(|h| h.is_focused(window));
            let Some(to) = controls::arrow_step(e, at, handles.len(), false) else { return };
            cx.stop_propagation();
            controls::keyboard_moved();
            window.focus(&handles[to]);
            this.go(pages[to].1, cx);
        });
        let foot = self.foot(cx);
        let stop = pages.iter().find(|&&(_, p)| p == current).map_or(Page::History, |&(_, p)| p);
        let nav = |id: &'static str,
                   label: &'static str,
                   glyph: &'static str,
                   page: Page,
                   count: Option<usize>,
                   cx: &mut Context<Self>| {
            let on = current == page;
            let (handle, ring) = focus[id].clone();
            div()
                .id(id)
                .track_focus(&handle.tab_stop(page == stop))
                .h(px(Metrics::NAV_ROW))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(Radius::ROW))
                .border_1()
                .border_color(hex(0, 0.0))
                .text_color(if on { t.primary } else { t.primary.opacity(0.78) })
                .relative()
                .child(self.nav_glide.item(page as usize))
                // Hovered, it stays so once picked, as the selection slides to it.
                .hover(|s| s.bg(t.hover))
                .when(!on, |d| d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.go(page, cx))))
                .child(icon(glyph, 15., if on { t.primary } else { t.secondary }))
                .child(div().flex_1().child(label))
                .children(
                    count
                        .filter(|n| *n > 0)
                        .map(|n| div().text_size(px(Type::META)).text_color(t.tertiary).child(n.to_string())),
                )
                .when(ring, |d| d.child(controls::focus_ring(t, Radius::ROW, 0.)))
        };
        let header = |label: &'static str| {
            div()
                .pt(px(14.))
                .pb(px(4.))
                .px(px(9.))
                .text_size(px(Type::META))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.tertiary)
                .child(label)
        };
        // What's New isn't in the sidebar.
        let selected = (current != Page::WhatsNew).then_some(current as usize);
        div()
            .flex_none()
            .w(px(self.sidebar_width()))
            .h_full()
            .flex()
            .flex_col()
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.hairline)
            // The title bar's lane: on a Mac the traffic lights'. On Windows (their caption buttons
            // are over the page) the first row is as far from the top as the foot's line is from
            // the bottom, as helio's.
            .child(controls::drag_area().flex_none().h(px(if cfg!(target_os = "macos") {
                Metrics::TITLE_BAR
            } else {
                Metrics::SIDEBAR_EDGE - Metrics::NAV_TOP
            })))
            .child(
                div()
                    .flex_1()
                    .px(px(8.))
                    .pt(px(Metrics::NAV_TOP))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .relative()
                    .on_key_down(arrows)
                    .child(self.nav_glide.layer(selected, t.selected, t.selected_stroke, Radius::ROW))
                    .child(nav("nav-history", "History", "clock", Page::History, Some(self.asides.len()), cx))
                    .child(nav(
                        "nav-sessions",
                        "Sessions",
                        "terminal",
                        Page::Sessions,
                        Some(self.state.sessions.len()),
                        cx,
                    ))
                    .child(header("Settings"))
                    .child(nav("nav-general", "General", "sliders", Page::General, None, cx))
                    .child(nav("nav-keys", "Keys", "keyboard", Page::Keys, None, cx))
                    .child(nav("nav-voice", "Voice", "mic", Page::Voice, None, cx))
                    .child(nav("nav-pins", "Pins", "annotate", Page::Pins, None, cx))
                    .child(div().flex_1())
                    .child(nav("nav-help", "Help", "help", Page::Help, None, cx))
                    .child(div().h(px(6.))),
            )
            .child(foot)
            .into_any_element()
    }

    /// The sidebar's foot: what asides is doing; waiting, an update (one click installs it), then
    /// What's New once it's in, else asides' version.
    fn foot(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        // Tab reaches the update and What's New (and putting it away, which shows then).
        let (update_focus, update_ring) = self.focusable("foot-update", cx);
        let (news_focus, news_ring) = self.focusable("foot-whats-new", cx);
        let (seen_focus, seen_ring) = self.focusable("foot-whats-new-seen", cx);
        let update = &self.state.update;
        let row = |id: &'static str| {
            div()
                .id(id)
                .relative()
                .flex_none()
                .mx(px(8.))
                .mb(px(8.))
                .h(px(Metrics::NAV_ROW))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(Radius::ROW))
                .text_size(px(12.))
        };
        let idle = self.state.status == "idle";
        if idle && update.shows() {
            let step = update.click();
            let (glyph, tint) = match update.phase {
                Phase::Available => ("download", t.fresh),
                Phase::Ready => ("restart", t.fresh),
                Phase::Failed => ("warning", t.danger),
                Phase::UpToDate => ("check", t.tertiary),
                Phase::Installing => ("restart", t.tertiary),
                _ => ("download", t.tertiary),
            };
            return row("update")
                .child(icon(glyph, 14., tint))
                .child(div().flex_1().min_w_0().truncate().text_color(tint).child(update.summary()))
                .when_some(step, |d, step| {
                    d.track_focus(&update_focus)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover))
                        .on_click(move |_, _, _| {
                            let _ = send_link(&Link::Update { step, request: None });
                        })
                        .when(update_ring, |d| d.child(controls::focus_ring(t, Radius::ROW, 0.)))
                })
                .into_any_element();
        }
        if let (true, Some(newest)) = (idle, update.unseen(self.state.whats_new_seen.as_deref()).first()) {
            return row("whats-new")
                .group("whats-new")
                .track_focus(&news_focus)
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .on_click(cx.listener(|this, _, _, cx| this.go(Page::WhatsNew, cx)))
                .child(icon("sparkles", 14., t.accent))
                .child(div().flex_1().min_w_0().truncate().child(format!("What's new in {}", newest.version)))
                .child(
                    // Hovered, it can be put away unread.
                    div()
                        .id("whats-new-seen")
                        .track_focus(&seen_focus)
                        .relative()
                        .flex_none()
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(Radius::CHIP))
                        .opacity(if news_ring || seen_ring { 1. } else { 0. })
                        .group_hover("whats-new", |s| s.opacity(1.))
                        .hover(|s| s.bg(t.hover))
                        .child(icon("close", 11., t.tertiary))
                        .on_click(|_, _, cx| {
                            cx.stop_propagation();
                            let _ = send_link(&Link::Update { step: Step::Seen, request: None });
                        })
                        .when(seen_ring, |d| d.child(controls::focus_ring(t, Radius::CHIP, 0.))),
                )
                .when(news_ring, |d| d.child(controls::focus_ring(t, Radius::ROW, 0.)))
                .into_any_element();
        }
        // asides' version, or what it's doing when that's more than waiting.
        let (state, color) = status(&self.state, t);
        div()
            .flex_none()
            .flex()
            .px(px(17.))
            .pb(px(14.))
            .text_size(px(12.))
            .text_color(color)
            .child(div().flex_1().min_w_0().truncate().child(state))
            .into_any_element()
    }

    // --- History ---

    fn history(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        if self.asides.is_empty() {
            let shortcut = pretty_shortcut(&self.config.shortcuts.asides);
            let how = button("history-help", "How to Use asides", t)
                .icon("help")
                .on_click(cx.listener(|this, _, window, cx| this.go_with_keyboard(Page::Help, window, cx)));
            return empty_with_action(
                t,
                self.own_title_bar,
                tile(t, "clock").into_any_element(),
                "No asides yet",
                &format!("Press {shortcut} over any app, click what's wrong and say why, then press {shortcut} again."),
                how.into_any_element(),
            );
        }
        let field = self.search_field(cx);
        let searching = !self.query.is_empty();
        // While searching, those found, their words marked, each with the line it says the others
        // in.
        let listed = self.listed();
        let today = Local::now().date_naive();
        let mut list: Vec<AnyElement> = Vec::new();
        let mut day = None;
        // One stop for Tab, the aside shown (or the first); the arrows (Home, End) go through them,
        // each shown as they come to it. Up from the first goes to the search field.
        let ids: Vec<String> = listed.iter().map(|&i| self.asides[i].id.clone()).collect();
        let stop = ids.iter().position(|id| self.selected.as_ref() == Some(id)).unwrap_or(0);
        let focus: Vec<(gpui::FocusHandle, bool)> =
            ids.iter().map(|id| self.focusable(format!("aside-{id}"), cx)).collect();
        let handles: Vec<gpui::FocusHandle> = focus.iter().map(|(h, _)| h.clone()).collect();
        let search = self.search.clone();
        let arrows = cx.listener(move |this, e: &KeyDownEvent, window, cx| {
            let at = handles.iter().position(|h| h.is_focused(window));
            if at == Some(0)
                && e.keystroke.key == "up"
                && !e.keystroke.modifiers.modified()
                && let Some(search) = &search
            {
                cx.stop_propagation();
                controls::keyboard_moved();
                window.focus(&search.read(cx).focus_handle(cx));
                return cx.notify();
            }
            let Some(to) = controls::arrow_step(e, at, handles.len(), false) else { return };
            cx.stop_propagation();
            controls::keyboard_moved();
            window.focus(&handles[to]);
            this.show_aside(&ids[to], cx);
        });
        // Marked as the main action is (Send): its ink on its soft blue, in either appearance.
        let mark =
            gpui::HighlightStyle { color: Some(t.on_accent), background_color: Some(t.accent), ..Default::default() };
        let marked = |text: String, found: Vec<Range<usize>>| {
            gpui::StyledText::new(text).with_highlights(found.into_iter().map(|r| (r, mark)))
        };
        // The days' headings and the rows, in order. Only those near what shows are laid out (and
        // the one selected, focused or Tab's), the others kept as room their height: laid out
        // every frame, 218 asides took 10 ms of each, and scrolling either pane dropped frames.
        enum Entry {
            Day(String),
            Aside(usize, Option<asides_core::search::Excerpt>),
        }
        let mut entries = Vec::new();
        for (index, &at) in listed.iter().enumerate() {
            let aside = &self.asides[at];
            let created = aside.created();
            if day != Some(created.date_naive()) {
                day = Some(created.date_naive());
                entries.push(Entry::Day(match (today - created.date_naive()).num_days() {
                    0 => "Today".to_string(),
                    1 => "Yesterday".to_string(),
                    _ => created.format("%A %-d %B").to_string(),
                }));
            }
            let excerpt = self.searched.get(&aside.id).filter(|_| searching).and_then(|(_, text)| {
                let (_, where_, _) = delivered(aside);
                self.query.excerpt(text, &format!("{}\n{where_}", aside.record.title))
            });
            entries.push(Entry::Aside(index, excerpt));
        }
        // Each kind's height, in whole pixels of the screen, so that every row is as high as the
        // next wherever it lands (and the room of those not drawn is exact): the first heading, the
        // others, a row, a row with what it says found.
        let scale = self.scale;
        let pixels = |points: f32| (points * scale - 0.001).ceil() / scale;
        let row = 2. * (1. + 7.) + TITLE_LINE + 2. + META_LINE;
        let heights = [4., 14.].map(|top| pixels(top + META_LINE + 4.));
        let heights = [heights[0], heights[1], pixels(row), pixels(row + 2. + META_LINE)];
        let gap = pixels(LIST_GAP);
        let kind = |k: usize, entry: &Entry| match entry {
            Entry::Day(_) if k == 0 => 0,
            Entry::Day(_) => 1,
            Entry::Aside(_, None) => 2,
            Entry::Aside(_, Some(_)) => 3,
        };
        // What shows (before it's first drawn, plenty), and half of it again above and below.
        let (offset, view) = (-f32::from(self.list_scroll.offset().y), self.list_scroll.bounds().size.height);
        let shows = Some(f32::from(view)).filter(|h| *h > 0.).unwrap_or(1200.);
        let near = (offset - shows / 2.)..(offset + shows * 1.5);
        let room = |height: f32, entries: usize| {
            div().flex_none().h(px(height + gap * entries.saturating_sub(1) as f32)).into_any_element()
        };
        let (mut y, mut skipped) = (0., (0., 0));
        for (k, entry) in entries.into_iter().enumerate() {
            let h = heights[kind(k, &entry)];
            let shown = y + h >= near.start && y <= near.end;
            y += h + gap;
            let kept = match &entry {
                Entry::Aside(index, _) => {
                    *index == stop
                        || self.selected.as_ref() == Some(&self.asides[listed[*index]].id)
                        || self.focused.as_ref() == Some(&focus[*index].0)
                }
                Entry::Day(_) => false,
            };
            if !shown && !kept {
                skipped = (skipped.0 + h, skipped.1 + 1);
                continue;
            }
            if skipped.1 > 0 {
                list.push(room(skipped.0, skipped.1));
                skipped = (0., 0);
            }
            let element = match entry {
                Entry::Day(label) => div()
                    .flex_none()
                    .h(px(h))
                    .pt(px(if k == 0 { 4. } else { 14. }))
                    .px(px(10.))
                    .text_size(px(Type::META))
                    .line_height(px(META_LINE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.tertiary)
                    .child(label)
                    .into_any_element(),
                Entry::Aside(index, excerpt) => {
                    let at = listed[index];
                    let aside = &self.asides[at];
                    let created = aside.created();
                    let on = self.selected.as_ref() == Some(&aside.id);
                    let id = aside.id.clone();
                    let (glyph, where_, failed) = delivered(aside);
                    let (handle, ring) = focus[index].clone();
                    let title = aside.record.title.clone();
                    let (in_title, in_where) = match searching {
                        true => (
                            self.query.found(&Searched::new(title.as_str())),
                            self.query.found(&Searched::new(where_.as_str())),
                        ),
                        false => (Vec::new(), Vec::new()),
                    };
                    div()
                        .id(SharedString::from(format!("aside-{id}")))
                        .track_focus(&handle.tab_stop(index == stop))
                        .flex_none()
                        .h(px(h))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(Radius::ROW))
                        .border_1()
                        .border_color(hex(0, 0.0))
                        .relative()
                        .child(self.list_glide.item(at))
                        // Hovered, it stays so once picked, as the selection slides to it.
                        .hover(|s| s.bg(t.hover))
                        .when(!on, |d| d.cursor_pointer())
                        .on_click(cx.listener(move |this, _, _, cx| this.show_aside(&id, cx)))
                        .when(ring, |d| d.child(controls::focus_ring(t, Radius::ROW, 0.)))
                        .child(
                            div()
                                .truncate()
                                .line_height(px(TITLE_LINE))
                                .font_weight(FontWeight::MEDIUM)
                                .child(marked(title, in_title)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(Type::META))
                                .line_height(px(META_LINE))
                                .text_color(if failed { t.danger } else { t.tertiary })
                                .child(div().flex_none().child(created.format("%H:%M").to_string()))
                                .child(icon(glyph, 11., if failed { t.danger } else { t.tertiary }))
                                .child(div().truncate().child(marked(where_, in_where))),
                        )
                        .children(excerpt.map(|e| {
                            div()
                                .truncate()
                                .text_size(px(Type::META))
                                .line_height(px(META_LINE))
                                .text_color(t.secondary)
                                .child(marked(e.text, e.found))
                        }))
                        .into_any_element()
                }
            };
            list.push(element);
        }
        if skipped.1 > 0 {
            list.push(room(skipped.0, skipped.1));
        }
        // The aside shown, if it's listed; else, while searching, that none was found.
        let chosen = self
            .selected
            .as_ref()
            .and_then(|id| self.asides.iter().position(|a| &a.id == id))
            .filter(|i| listed.contains(i));
        let detail = match chosen.map(|i| self.asides[i].clone()) {
            Some(aside) => Some(self.aside_detail(&aside, cx)),
            None if searching => {
                let typed = self.search.as_ref().map(|s| s.read(cx).text()).unwrap_or_default();
                // A phrase is in quotes already.
                let none = match typed.contains('"') {
                    true => format!("No aside says {}.", typed.trim()),
                    false => format!("No aside says “{}”.", typed.trim()),
                };
                Some(empty_div(t, tile(t, "search").into_any_element(), "No results", &none).into_any_element())
            }
            None => None,
        };
        let list_width = self.list_width();
        let divider = self.divider(Divider::List, list_width, cx);
        let kept = match (searching, self.config.history_days) {
            (true, _) => format!("{} found", listed.len()),
            (false, 0) => "kept always".to_string(),
            (false, days) => format!("kept {days} days"),
        };
        div()
            .size_full()
            .relative()
            .flex()
            .child(
                div()
                    .flex_none()
                    .w(px(list_width))
                    .h_full()
                    .flex()
                    .flex_col()
                    .border_r_1()
                    .border_color(t.hairline)
                    // Windows / Linux CSD: its strip of actions under the caption buttons'.
                    .when(self.own_title_bar, |d| d.child(page_strip()))
                    .child(toolbar_row(
                        Some(
                            div()
                                .pl(px(2.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div().text_size(px(Type::TITLE)).font_weight(FontWeight::SEMIBOLD).child("History"),
                                )
                                .child(div().text_size(px(Type::META)).text_color(t.tertiary).child(kept))
                                .into_any_element(),
                        ),
                        Vec::new(),
                        self.own_title_bar,
                    ))
                    .child(div().flex_none().px(px(8.)).pb(px(8.)).child(field))
                    .child(scrolled(
                        div()
                            .id("history-list")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.list_scroll)
                            .px(px(8.))
                            .pb(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(gap))
                            .relative()
                            .on_key_down(arrows)
                            .child(self.list_glide.layer(chosen, t.selected, t.selected_stroke, Radius::ROW))
                            .children(list),
                        "history-bar".into(),
                        &self.list_scroll,
                        t,
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .when(self.own_title_bar, |d| d.child(page_strip()))
                    // What's left under the strip: at its full height the aside ran past the
                    // window's bottom by the strip's (into the frame's shadow on Linux).
                    .child(div().flex_1().min_h_0().children(detail)),
            )
            .child(divider)
            .into_any_element()
    }

    /// History's search field: a magnifier, what's typed, and a button clearing it (a Tab stop,
    /// after the field; pressed, it gives the keyboard back to the field). ⏎ or ↓ go on to the asides
    /// found; Escape clears it, then leaves it.
    fn search_field(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let input = self.search_input(cx);
        input.update(cx, |input, _| {
            input.look = Look {
                text: t.primary,
                placeholder: t.quaternary,
                border: hex(0, 0.0),
                background: hex(0, 0.0),
                caret: t.accent,
                selection: t.accent.opacity(0.35),
            }
        });
        let focus = input.read(cx).focus_handle(cx);
        let ring = controls::keyboard_focus() && self.focused.as_ref() == Some(&focus);
        let typed = !input.read(cx).content.is_empty();
        let (clear_focus, clear_ring) = self.focusable("search-clear", cx);
        let (field, root, field_focus) = (input.clone(), self.focus.clone(), focus.clone());
        let (cleared, back) = (input.clone(), focus.clone());
        let clear = div()
            .id("search-clear")
            .track_focus(&clear_focus)
            .relative()
            .flex_none()
            .size(px(18.))
            .rounded(px(Radius::CHIP))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(t.hover))
            .on_click(move |_, window, cx| {
                cleared.update(cx, |input, cx| input.set_text("", cx));
                // The button goes with the text: the keyboard goes back to the field.
                window.focus(&back);
            })
            .child(icon("close", 11., t.tertiary))
            .when(clear_ring, |d| d.child(controls::focus_ring(t, Radius::CHIP, 0.)));
        div()
            .id("search")
            .relative()
            .h(px(28.))
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(8.))
            .pr(px(4.))
            .rounded(px(Radius::CONTROL))
            .bg(t.control)
            .border_1()
            .border_color(t.control_stroke)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, move |_, window, _| window.focus(&focus))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.modifiers.modified() {
                    return;
                }
                match e.keystroke.key.as_str() {
                    // On the clear button, Return presses it.
                    "enter" if !field_focus.is_focused(window) => {}
                    "enter" | "down" => {
                        // On to the aside shown, among those found.
                        let listed = this.listed();
                        let Some(id) = this.selected.clone() else { return };
                        if !listed.iter().any(|&i| this.asides[i].id == id) {
                            return;
                        }
                        let (handle, _) = this.focusable(format!("aside-{id}"), cx);
                        controls::keyboard_moved();
                        window.focus(&handle);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "escape" => {
                        match field.read(cx).content.is_empty() {
                            true => window.focus(&root),
                            false => {
                                field.update(cx, |field, cx| field.set_text("", cx));
                                window.focus(&field_focus);
                            }
                        }
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(icon("search", 13., t.tertiary))
            .child(div().flex_1().min_w_0().child(input))
            .when(typed, |d| d.child(clear))
            .when(ring, |d| d.child(controls::focus_ring(t, Radius::CONTROL, 2.)))
            .into_any_element()
    }

    fn aside_detail(&mut self, aside: &Aside, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        if self.editing.as_deref() == Some(aside.id.as_str()) {
            return self.aside_editor(aside, cx);
        }
        // The sessions running, then a new one in a recent folder, or in one chosen.
        let reachable = self.reachable();
        let mut folders: Vec<PathBuf> = Vec::new();
        for dir in self.chosen_dirs.iter().chain(&self.state.recent_dirs) {
            if !folders.contains(dir) && folders.len() < NEW_SESSION_FOLDERS {
                folders.push(dir.clone());
            }
        }
        let mut destinations: Vec<Destination> = reachable.iter().map(|(s, _)| Destination::Session(s.id())).collect();
        let mut choices: Vec<Choice> = reachable
            .iter()
            .map(|(s, label)| Choice::new(label.clone()).detail(format!("{} (in {})", tilde(&s.dir), s.host.name())))
            .collect();
        for (i, dir) in folders.iter().enumerate() {
            let choice = Choice::new(format!("New session in {}", sessions::repo_name(dir))).detail(tilde(dir));
            choices.push(if i == 0 && !reachable.is_empty() { choice.separated() } else { choice });
            destinations.push(Destination::New(dir.clone()));
        }
        let choose_folder = destinations.len();
        let choice = Choice::new(format!("Choose {}…", paths::DIRECTORY_TITLE)).detail("A new session somewhere else");
        choices.push(if folders.is_empty() && !reachable.is_empty() { choice.separated() } else { choice });
        let chosen = self
            .send_to
            .as_ref()
            .and_then(|d| destinations.iter().position(|x| x == d))
            .or((!destinations.is_empty()).then_some(0));
        let target = chosen.map(|i| destinations[i].clone());
        // A new session's agent: the first installed, until another is picked.
        let agents = match self.state.agents.as_slice() {
            [] => vec![AgentKind::Claude, AgentKind::Codex, AgentKind::OpenCode],
            installed => installed.to_vec(),
        };
        let agent = self.new_agent.filter(|a| agents.contains(a)).unwrap_or(agents[0]);
        let mut actions: Vec<AnyElement> = Vec::new();
        if matches!(target, Some(Destination::New(_))) {
            let this = cx.weak_entity();
            let picked = agents.iter().position(|a| *a == agent);
            let names = agents.iter().map(|a| Choice::new(a.name())).collect();
            actions.push(
                select("new-agent", names, picked, t)
                    .width(130.)
                    .shrinks_to(84.)
                    .on_select(move |i, _, cx| {
                        let agent = agents[i];
                        let _ = this.update(cx, |this, cx| {
                            this.new_agent = Some(agent);
                            cx.notify();
                        });
                    })
                    .into_any_element(),
            );
        }
        let this = cx.weak_entity();
        actions.push(
            select("send-to", choices, chosen, t)
                .width(240.)
                .shrinks_to(110.)
                .on_select(move |i, _, cx| {
                    let this = this.clone();
                    if i != choose_folder {
                        let to = destinations[i].clone();
                        let _ = this.update(cx, |this, cx| {
                            this.send_to = Some(to);
                            cx.notify();
                        });
                        return;
                    }
                    let folder = cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some("Start Here".into()),
                    });
                    cx.spawn(async move |cx| {
                        let Ok(Ok(Some(paths))) = folder.await else { return };
                        let Some(dir) = paths.into_iter().next() else { return };
                        let _ = this.update(cx, |this, cx| {
                            this.chosen_dirs.retain(|d| *d != dir);
                            this.chosen_dirs.insert(0, dir.clone());
                            this.send_to = Some(Destination::New(dir));
                            cx.notify();
                        });
                    })
                    .detach();
                })
                .into_any_element(),
        );
        let id = aside.id.clone();
        actions.push(
            button("send", "Send", t)
                .accent()
                .disabled(target.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let (link, doing) = match target.clone() {
                        Some(Destination::Session(to)) => {
                            (Link::Send { id: id.clone(), to: Some(to), request: None }, "Sending…".to_string())
                        }
                        Some(Destination::New(dir)) => {
                            let doing = format!("Starting {} in {}…", agent.name(), sessions::repo_name(&dir));
                            (Link::NewSession { id: id.clone(), agent, dir, request: None }, doing)
                        }
                        None => return,
                    };
                    match send_link(&link) {
                        Ok(()) => this.toast(doing),
                        Err(err) => this.toast(format!("Could not reach asides: {err}")),
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
        actions.push(div().w(px(6.)).into_any_element());
        let copied = aside.id.clone();
        actions.push(
            icon_button("copy", "copy", "Copy, with its screenshots", t)
                .on_click(cx.listener(move |this, _, _, cx| {
                    // The app copies it, as its menu and `copy_asides` do.
                    match send_link(&Link::Copy { id: copied.clone(), request: None }) {
                        Ok(()) => this.toast("Copied, with its screenshots"),
                        Err(err) => this.toast(format!("Could not reach asides: {err}")),
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
        let dir = aside.dir.clone();
        actions.push(
            icon_button("reveal", "folder", SHOW_IN_FILES, t)
                .on_click(move |_, _, _| reveal(&dir.join(history::MESSAGE_FILE)))
                .into_any_element(),
        );
        let deleted = aside.clone();
        actions.push(
            icon_button(
                "delete",
                "trash",
                if cfg!(target_os = "macos") { "Delete (⌘⌫)" } else { "Delete (Ctrl+Backspace)" },
                t,
            )
            .on_click(cx.listener(move |this, _, window, cx| this.ask_delete(deleted.clone(), window, cx)))
            .into_any_element(),
        );
        // Where it went, each time, or that it's only in History.
        let status = |text: String, color: Hsla| div().text_color(color).child(text).into_any_element();
        let mut deliveries: Vec<AnyElement> = aside
            .record
            .deliveries
            .iter()
            .map(|d| {
                let when = history_time(d.at_ms);
                match &d.error {
                    None => status(format!("Sent to {} in {} at {when}", d.to, d.app), t.secondary),
                    Some(error) => status(format!("Not sent to {} at {when}: {error}", d.to), t.danger),
                }
            })
            .collect();
        if deliveries.is_empty() {
            deliveries.push(status("Only saved in History, not sent".into(), t.tertiary));
        }
        if let Some(ms) = aside.record.edited_ms {
            deliveries.push(status(format!("Edited at {}", history_time(ms)), t.tertiary));
        }
        // The reading column: the window less the sidebar, the list and the margins.
        let column = (self.width - self.sidebar_width() - self.list_width() - 58.).clamp(200., Metrics::FORM + 60.);
        let body = aside_body(t, aside, column);
        let unsaved = self.unsaved(aside, cx).is_some();
        let leading = self.mode_switch(aside, false, unsaved, cx);
        // What the aside says fades in as it's picked; the strip of actions above it stays.
        let shown = gpui::ElementId::Name(format!("aside-{}", aside.id).into());
        let reading = div().flex_1().min_h_0().flex().flex_col().child(scrolled(
            div().id("aside").size_full().overflow_y_scroll().track_scroll(&self.aside_scroll).child(
                div().w_full().flex().justify_center().px(px(28.)).pb(px(32.)).child(
                    div()
                        .w_full()
                        .min_w_0()
                        .max_w(px(Metrics::FORM + 60.))
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .text_size(px(Type::DISPLAY))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(aside.created().format("%A %-d %B, %H:%M").to_string()),
                                )
                                .children(deliveries),
                        )
                        .children(body),
                ),
            ),
            "aside-bar".into(),
            &self.aside_scroll,
            t,
        ));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar_row(Some(leading), actions, self.own_title_bar))
            .child(self.entrance(Place::Aside, shown, reading))
            .into_any_element()
    }

    /// `element`, shown as `id`, fading in as it's picked; at once if the window opened on it, the
    /// window coming in being its entrance. Faded in as the window opened, its first frame stayed on
    /// screen half drawn for a tenth of a second: macOS says a new window is visible 40 ms after it
    /// shows, and only then does GPUI start its display link, which first ticks 50 ms later.
    fn entrance<E: IntoElement + Styled + 'static>(
        &mut self,
        place: Place,
        id: gpui::ElementId,
        element: E,
    ) -> AnyElement {
        let entrance = &mut self.entrances[place as usize];
        let opened = match &*entrance {
            Entrance::Opening => !self.drawn,
            Entrance::Opened(was) => *was == id,
            Entrance::Picked => false,
        };
        if opened {
            *entrance = Entrance::Opened(id);
            element.into_any_element()
        } else {
            *entrance = Entrance::Picked;
            fade_in(element, id, 0.).into_any_element()
        }
    }

    /// View or Edit, for aside `aside`; with what's typed and not saved, a mark saying so.
    fn mode_switch(&self, aside: &Aside, editing: bool, unsaved: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let (this, id) = (cx.weak_entity(), aside.id.clone());
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(segmented("mode", ["View", "Edit"], Some(usize::from(editing)), t).on_select(
                move |i, window, cx| {
                    let _ = this.update(cx, |this, cx| this.set_editing(&id, i == 1, window, cx));
                },
            ))
            .when(unsaved && !editing, |d| d.child(chip("Not saved", t.attention)))
            .into_any_element()
    }

    /// An aside's Markdown, to edit: what's wrong with it as it's typed (it saves only once nothing
    /// is), and how it's written.
    fn aside_editor(&mut self, aside: &Aside, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let Some(draft) = self.drafts.get(&aside.id).cloned() else {
            self.editing = None;
            return div().into_any_element();
        };
        draft.update(cx, |d, _| d.look = editor_look(t));
        let text = draft.read(cx).text();
        let problems = aside.check(&text);
        let changed = self.unsaved(aside, cx).is_some();
        let (save, discard) = (aside.id.clone(), aside.id.clone());
        let actions = vec![
            button("discard", "Discard Changes", t)
                .disabled(!changed)
                .on_click(cx.listener(move |this, _, window, cx| this.discard_draft(&discard, window, cx)))
                .into_any_element(),
            button("save", "Save", t)
                .accent()
                .disabled(!changed || !problems.is_empty())
                .on_click(cx.listener(move |this, _, _, cx| this.save_draft(&save, cx)))
                .into_any_element(),
        ];
        let status: AnyElement = match (problems.is_empty(), changed) {
            (false, _) => {
                let more = problems.len().saturating_sub(PROBLEMS_SHOWN);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .children(problems.iter().take(PROBLEMS_SHOWN).map(|p| {
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(div().flex_none().w(px(52.)).text_color(t.danger).child(format!("Line {}", p.line)))
                            .child(div().flex_1().min_w_0().text_color(t.secondary).child(p.text.clone()))
                    }))
                    .when(more > 0, |d| {
                        d.child(div().pl(px(60.)).text_color(t.tertiary).child(format!("and {more} more")))
                    })
                    .into_any_element()
            }
            (true, true) => {
                footnote(format!("Ready to save: {}S.", keys::COMMAND), t).text_color(t.fresh).into_any_element()
            }
            (true, false) => footnote("As saved.", t).into_any_element(),
        };
        let leading = self.mode_switch(aside, true, changed, cx);
        // The editor fades in as the aside goes to Edit; the strip of actions above it stays.
        let shown = gpui::ElementId::Name(format!("aside-{}-edit", aside.id).into());
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar_row(Some(leading), actions, self.own_title_bar))
            .child(fade_in(
                div().flex_1().min_h_0().flex().justify_center().px(px(28.)).pb(px(24.)).child(
                    // The Markdown fills the column, down to what's said of it.
                    div()
                        .w_full()
                        .min_w_0()
                        .max_w(px(Metrics::FORM + 60.))
                        .h_full()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(footnote(
                            "What's sent, as Markdown. A screenshot is a line like ![Screenshot 1](images/1.png); a pin, \
                             after a blank line, is ### 1. what it's on, then lines like **Said:** …; [1] is where you \
                             placed it.",
                            t,
                        ))
                        .child(draft)
                        .child(status),
                ),
                shown,
                0.,
            ))
            .into_any_element()
    }

    // --- Help ---

    /// A key as the window names it: an overlay action's (the shortest of its keys, as set), or the
    /// shortcut (`open` and `send`, `live`); anything else as it is.
    fn key_label(&self, name: &str) -> String {
        key_label_of(&self.config, name)
    }

    /// Demonstration `name`, `width` wide, as it is now, and the step of the basics it shows. What it
    /// does next is noted for `play_demos`.
    fn demo(&mut self, name: &'static str, width: f32, window: &Window) -> (AnyElement, Option<usize>) {
        let Some(demo) = help::demo(name, width) else { return (div().into_any_element(), None) };
        let since = self.demos_from.get(name).copied().unwrap_or(self.demos_since);
        // Development (`ASIDES_HELP_AT=<ms>`): every demonstration at that moment, for captures.
        let at = std::env::var("ASIDES_HELP_AT").ok().and_then(|ms| ms.parse().ok()).map(Duration::from_millis);
        let shown = demo.at(at.unwrap_or_else(|| since.elapsed()));
        self.demos_moving |= shown.moving;
        self.demos_next = match (self.demos_next, shown.next) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let look = self.look();
        let view = help::view(&demo, &shown, width, &look, window);
        (view, shown.step)
    }

    /// What Help's demonstrations need: the theme, the measuring color, the keys as set.
    fn look(&self) -> help::Look {
        let accent = hex(crate::style::rgb_hex(crate::style::parse_color(&self.config.measure.color)), 1.0);
        let config = self.config.clone();
        help::Look {
            t: self.theme,
            accent,
            key: Box::new(move |name: &str| key_label_of(&config, name)),
            keys: crate::ui::Keys::new(&self.config.measure.keys),
            freeze: pretty_shortcut(&self.config.shortcuts.freeze),
            send: pretty_shortcut(&self.config.shortcuts.asides),
        }
    }

    /// The demonstrations just drawn: one moving, drawn again next frame; else again when one next changes.
    fn play_demos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (moving, next) = (std::mem::take(&mut self.demos_moving), self.demos_next.take());
        if moving {
            return window.request_animation_frame();
        }
        let Some(next) = next else { return };
        let due = Instant::now() + next;
        // Already asked for by then.
        if self.demos_due.is_some_and(|at| at > Instant::now() && at <= due) {
            return;
        }
        self.demos_due = Some(due);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(next).await;
            let _ = this.update(cx, |this, cx| {
                if this.demos_due == Some(due) {
                    this.demos_due = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The basics played from step `step` on, to watch it.
    fn watch_step(&mut self, step: usize, cx: &mut Context<Self>) {
        // Its timing is the same at any width.
        if let Some(at) = help::demo("basics", BASICS_WIDTH).and_then(|demo| demo.time_of_step(step)) {
            self.demos_from.insert("basics", Instant::now().checked_sub(at).unwrap_or_else(Instant::now));
            cx.notify();
        }
    }

    /// Help's pill to try, `width` wide, what's done to it heard by `try_pill`.
    fn try_pill_view(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let act = std::rc::Rc::new(move |done: help::Try, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.try_pill(done, cx));
        });
        help::try_pill(width, &self.try_pill, &self.look(), act)
    }

    /// `done` to Help's pill to try; a note it shows, or its being away, ends at its time.
    fn try_pill(&mut self, done: help::Try, cx: &mut Context<Self>) {
        let ends = self.try_pill.apply(done, Instant::now());
        cx.notify();
        let Some(at) = ends else { return };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(at.saturating_duration_since(Instant::now())).await;
            let _ = this.update(cx, |this, cx| {
                this.try_pill.expire(Instant::now());
                cx.notify();
            });
        })
        .detach();
    }

    /// The basics: played, and their four steps, the one it shows lit (a click on one plays it);
    /// `beside`, the steps in a column beside it (else two by two, under it). `width` for all of it.
    fn basics(&mut self, width: f32, beside: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let gap = if beside { 24. } else { 10. };
        let steps_width = if beside { (width * 0.36).clamp(240., 300.) } else { width };
        let demo_width = if beside { width - steps_width - gap } else { width };
        let (demo, now) = self.demo("basics", demo_width, window);
        let open = pretty_shortcut(&self.config.shortcuts.asides);
        let steps = [
            ("Freeze", format!("Press {open} over any app. Every screen freezes, the pill at the top.")),
            ("Click what's wrong", "Click to pin it, or drag over an area. Each pin gets a number.".to_string()),
            (
                "Say why",
                "Just talk: asides listens from the start, and each pin's number goes where you said it.".into(),
            ),
            ("Send", format!("Press {open} again: it's typed into your agent's chat, with the screenshot.")),
        ];
        let lit = if t.dark {
            (t.accent.opacity(0.14), t.accent.opacity(0.5))
        } else {
            (t.accent.opacity(0.3), hex(style::UI_DEEP, 1.0))
        };
        let step_width = if beside { steps_width } else { (width - 8.) / 2. };
        // Tab reaches each step; Return or Space plays it.
        let focus: Vec<(gpui::FocusHandle, bool)> =
            (0..steps.len()).map(|i| self.focusable(format!("step-{i}"), cx)).collect();
        let mut cards = steps.into_iter().zip(focus).enumerate().map(|(i, ((title, text), (handle, ring)))| {
            let on = now == Some(i);
            div()
                .id(SharedString::from(format!("step-{i}")))
                .track_focus(&handle)
                .relative()
                .w(px(step_width))
                .px(px(12.))
                .py(px(10.))
                .flex()
                .gap(px(10.))
                .rounded(px(Radius::CARD))
                .border_1()
                .border_color(if on { lit.1 } else { t.card_stroke })
                .bg(if on { lit.0 } else { t.card })
                .cursor_pointer()
                .when(!on, |d| d.hover(|s| s.bg(t.control_hover)))
                .on_click(cx.listener(move |this, _, _, cx| this.watch_step(i, cx)))
                .child(
                    div()
                        .flex_none()
                        .size(px(22.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if on { t.accent } else { t.control_hover })
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if on { t.on_accent } else { t.secondary })
                        .child((i + 1).to_string()),
                )
                .child(label_stack(title, Some(text.into()), t))
                .when(ring, |d| d.child(controls::focus_ring(t, Radius::CARD, 2.)))
                .into_any_element()
        });
        // Beside it, a column; under it, two rows of two.
        let steps = match beside {
            true => div().flex_none().w(px(steps_width)).flex().flex_col().gap(px(8.)).children(cards),
            false => {
                let rows: Vec<AnyElement> = (0..2)
                    .map(|_| div().flex().gap(px(8.)).children(cards.by_ref().take(2)).into_any_element())
                    .collect();
                div().flex().flex_col().gap(px(8.)).children(rows)
            }
        };
        match beside {
            true => div().flex().items_center().gap(px(gap)).child(steps).child(demo),
            false => div().flex().flex_col().gap(px(gap)).child(demo).child(steps),
        }
        .into_any_element()
    }

    /// How to use asides: the basics played, then the pill, where it goes, a pin's card, the
    /// tools, live and frozen, clips (of a pin's area too), every key, and what's left after: History,
    /// the guide, reporting a problem.
    fn help(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let width = (self.width - self.sidebar_width() - 56.).clamp(320., Metrics::FORM + 60.);
        let open = pretty_shortcut(&self.config.shortcuts.asides);
        let live = pretty_shortcut(&self.config.shortcuts.freeze);
        let k = |name: &str| self.key_label(name);
        let (measure, draw, shot, annotate) = (k("measure"), k("draw"), k("shot"), k("annotate"));
        let (next, keys, undo, redo, clear, talk, done, close) =
            (k("target"), k("help"), k("undo"), k("redo"), k("clear"), k("talk"), k("done"), k("close"));
        let (mic, sessions, restart, clip) = (k("mic"), k("sessions"), k("restart"), k("clip"));
        let kept = match self.config.history_days {
            0 => "Every aside is kept in History, sent or not".to_string(),
            days => format!("Every aside is kept in History for {days} days, sent or not"),
        };
        // A topic: its title, what to know, and what it looks like.
        let topic = |title: &str, text: String, media: Option<AnyElement>| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().text_size(px(Type::TITLE)).font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
                .child(div().text_color(t.secondary).line_height(px(19.)).child(text))
                .children(media.map(|m| div().pt(px(4.)).child(m)))
                .into_any_element()
        };
        let basics = self.basics(width, false, window, cx);
        let pill = self.try_pill_view(width, cx);
        let (target, _) = self.demo("target", width, window);
        let (card, _) = self.demo("card", width, window);
        let (tools, _) = self.demo("tools", width, window);
        let (clips, _) = self.demo("clip", width, window);
        let (area_clip, _) = self.demo("clip_area", width, window);
        let sheet = help::still(width, &self.look());
        let part = |glyph: &str, label: &str, text: String| {
            div()
                .min_h(px(44.))
                .px(px(12.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(tile(t, glyph))
                .child(label_stack(label.to_string(), Some(text.into()), t))
                .into_any_element()
        };
        let pill = div().flex().flex_col().gap(px(10.)).child(pill).child(rows(
            [
                part("help", "?", "Every key on the frozen screen.".into()),
                part(
                    "mic",
                    "The microphone",
                    format!("Listening from the start. Click it (or {mic}) to mute; muted, hold {talk} to talk."),
                ),
                part("terminal", "Where it goes", "The agent session the aside is typed into.".into()),
                part(
                    "restart",
                    "Start over",
                    format!("Without sending ({restart}): what's pinned and said goes, and the session goes on."),
                ),
                part("check", "Send", format!("Or press {open}, or {done}.")),
                part(
                    "close",
                    "Close",
                    format!("Without sending. Or press {close} (twice, once there's something to lose)."),
                ),
            ],
            t,
        ));
        let after = rows(
            [
                setting(
                    "History",
                    Some(&format!("{kept}: search it, send it again, to another session, copy it, or edit it.")),
                    button("help-history", "Open History", t)
                        .on_click(cx.listener(|this, _, window, cx| this.go_with_keyboard(Page::History, window, cx))),
                    t,
                ),
                setting(
                    "Something doesn't work",
                    Some("Troubleshooting, in asides' guide."),
                    button("help-troubleshooting", "Open the Guide", t).on_click(|_, _, _| open_url(TROUBLESHOOTING)),
                    t,
                ),
                // asides has no telemetry: a report is how a problem is heard of.
                setting(
                    "Report a problem",
                    Some(
                        "On GitHub, with asides' version and your system filled in. Say what happened, and \
                         paste what asides log prints (edit out what you like).",
                    ),
                    button("help-report", "Report on GitHub…", t).on_click(|_, _, _| {
                        let _ = send_link(&Link::Report { request: None });
                    }),
                    t,
                ),
            ],
            t,
        );
        page(
            "help",
            &self.page_scroll,
            t,
            self.own_title_bar,
            div()
                .flex()
                .flex_col()
                .gap(px(32.))
                .child(page_header(
                    "How to use asides",
                    Some("Click what's wrong, say why, and it's typed into your coding agent's chat.".into()),
                    t,
                ))
                .child(topic("The basics", format!("Over any app: {open}, click, talk, {open}."), Some(basics)))
                .child(topic(
                    "The pill",
                    "It's at the top of the frozen screen. Drag it anywhere: it stays there. Try it here: \
                     nothing is sent."
                        .into(),
                    Some(pill.into_any_element()),
                ))
                .child(topic(
                    "Where it goes",
                    format!(
                        "To the agent session you typed into last: Claude Code, Codex, Cursor CLI and {more} more, in \
                         {AGENT_TERMINALS}. {next} picks the next one. Point at its name for the list \
                         ({sessions} opens it for the arrows and ⏎): a new session in a {dir}, or History only, \
                         to send it later.",
                        more = AgentKind::ALL.len() - 3,
                        dir = paths::DIRECTORY,
                    ),
                    Some(target),
                ))
                .child(topic(
                    "Say more about one pin",
                    format!(
                        "Click a pin's number, or press it, to open its card (with the microphone off, each new \
                         pin opens it); Tab goes on to the next pin's. Type there, or hold {talk} to talk about that \
                         pin alone. {c}1 to {c}4 say what it is: a fix, a change, a question, an approval. Its \
                         pencil and ruler pick Draw and Measure; its camera records its part of the screen.",
                        c = keys::COMMAND,
                    ),
                    Some(card),
                ))
                .child(topic(
                    "Measure, draw, take a screenshot",
                    format!(
                        "{measure} measures: move for the distances to the nearest edges, drag for the size of \
                         what's inside. {draw} draws: circle or underline, {shift}drag for an arrow. {shot}, then \
                         a drag, adds a screenshot of part of the screen. {annotate} goes back to pins.",
                        shift = if cfg!(target_os = "macos") { "⇧-" } else { "Shift+" },
                    ),
                    Some(tools),
                ))
                .child(topic(
                    "Frozen or live",
                    format!(
                        "{live} brings the screen back to life: only the pill stays, and your app gets every click \
                         and key, to get to what's next. Press it again to freeze anew: every freeze goes in the \
                         same aside. With asides closed, {live} opens it live."
                    ),
                    None,
                ))
                .child(topic(
                    "Record what happens",
                    format!(
                        "{clip}, or the pill's camera, records what happens next, live: use your app, then click \
                         the pill's square (sending, closing or {live} stops it too; it lasts a minute at most). \
                         The aside gets each moment the app changed, numbered and timed: every screen it settled \
                         on, a frame of each movement, anything that flashed."
                    ),
                    Some(clips),
                ))
                .child(topic(
                    "Record one part of the screen",
                    format!(
                        "A pin's camera, or {c}K in its card, records only its part of the screen, outlined in \
                         red. Beside it, after how long, say what happens: type (a click there takes the keyboard, \
                         {ret} gives it back to your app) or talk, and it goes in that pin. After its microphone, the square stops \
                         and stays live, the snowflake stops and freezes again, and the trash throws the clip away, \
                         back on the frozen screen as it was. The clip follows its pin in the aside.",
                        c = keys::COMMAND,
                        ret = keys::RETURN,
                    ),
                    Some(area_clip),
                ))
                .child(topic(
                    "Every key",
                    format!(
                        "Point at the pill's ? (or press {keys}) for every key. {undo} takes back what's under the \
                         pointer (or the last thing), {redo} puts it back, {clear} clears everything, and a \
                         right-click has more (the arrows and {ret} pick there). Change any of them under Keys.",
                        ret = keys::RETURN,
                    ),
                    Some(sheet),
                ))
                .child(topic(
                    "This window, by keyboard",
                    format!(
                        "Tab and {s}Tab go through what can be clicked, Space or {r} presses it, and the arrows move \
                         in lists and choices. {c}1 to {c}6 open History, Sessions and each setting, {c}F or {c}K \
                         searches History, {c}? this page.{menu}",
                        s = keys::SHIFT,
                        r = keys::RETURN,
                        c = keys::COMMAND,
                        // Only a Mac's menus take shortcuts.
                        menu = if cfg!(target_os = "macos") {
                            " In the menu bar's menu, ⌘1 opens History and ⌘, Settings."
                        } else {
                            ""
                        },
                    ),
                    None,
                ))
                .child(topic("Afterwards", String::new(), Some(after.into_any_element()))),
        )
    }

    // --- Setup ---

    /// Goes to setup's `step`, telling the app how far it got (at Done, setup is over).
    fn setup_go(&mut self, step: SetupStep, cx: &mut Context<Self>) {
        self.setup = step;
        self.page_scroll.set_offset(point(px(0.), px(0.)));
        self.demos_since = Instant::now();
        self.demos_from.clear();
        let _ = send_link(&Link::Setup { step: step.name().into(), request: None });
        cx.notify();
    }

    /// Setup is over (done, or skipped with the defaults): History.
    fn setup_finish(&mut self, cx: &mut Context<Self>) {
        let _ = send_link(&Link::Setup { step: SetupStep::Done.name().into(), request: None });
        self.setup = SetupStep::Welcome;
        self.go(Page::History, cx);
    }

    /// Setup, the whole window: its steps along the top, the step, and Back, Skip and Continue at
    /// the bottom.
    fn setup_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let step = self.setup;
        if step == SetupStep::Welcome {
            return self.setup_welcome(cx);
        }
        let body = match step {
            SetupStep::Basics => self.setup_basics(window, cx),
            SetupStep::Sessions => self.setup_sessions(cx),
            SetupStep::Pins => self.setup_pins(cx),
            SetupStep::Permissions => self.setup_permissions(cx),
            SetupStep::Voice => self.setup_voice(window, cx),
            SetupStep::Shortcuts => self.setup_shortcuts(cx),
            SetupStep::Welcome | SetupStep::Done => self.setup_done(cx),
        };
        let index = |s: SetupStep| SetupStep::ALL.iter().position(|x| *x == s).unwrap_or(0);
        // The steps between the welcome and done: those behind checked, this one lit. A click on
        // another goes to it.
        let between = &SetupStep::ALL[1..SetupStep::ALL.len() - 1];
        let focus: Vec<(gpui::FocusHandle, bool)> =
            between.iter().map(|s| self.focusable(format!("setup-step-{}", s.name()), cx)).collect();
        let progress =
            div().flex().items_center().gap(px(20.)).children(between.iter().zip(focus).map(|(&s, (handle, ring))| {
                let (behind, on) = (index(s) < index(step), s == step);
                let mark = match behind {
                    true => icon("check", 12., t.fresh).into_any_element(),
                    false => div()
                        .size(px(7.))
                        .rounded_full()
                        .bg(if on { t.accent } else { t.quaternary })
                        .into_any_element(),
                };
                div()
                    .id(SharedString::from(format!("setup-step-{}", s.name())))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if on { t.primary } else { t.tertiary })
                    .when(!on, |d| {
                        d.track_focus(&handle)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| this.setup_go(s, cx)))
                    })
                    .relative()
                    .child(div().w(px(12.)).flex().justify_center().child(mark))
                    .child(s.title())
                    .when(ring && !on, |d| d.child(controls::focus_ring(t, Radius::CHIP, 4.)))
            }));
        let back = step.back();
        let footer = div()
            .flex_none()
            .h(px(60.))
            .px(px(24.))
            .flex()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(t.hairline)
            .child(button("setup-back", "Back", t).on_click(cx.listener(move |this, _, _, cx| this.setup_go(back, cx))))
            .child(match step {
                SetupStep::Done => div()
                    .child(
                        button("setup-finish", "Done", t)
                            .accent()
                            .on_click(cx.listener(|this, _, _, cx| this.setup_finish(cx))),
                    )
                    .into_any_element(),
                _ => {
                    let next = step.next();
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            button("setup-skip", "Skip Setup", t)
                                .kind(ButtonKind::Ghost)
                                .on_click(cx.listener(|this, _, _, cx| this.setup_finish(cx))),
                        )
                        .child(
                            button("setup-next", "Continue", t)
                                .accent()
                                .on_click(cx.listener(move |this, _, _, cx| this.setup_go(next, cx))),
                        )
                        .into_any_element()
                }
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                // The steps, between two halves that move the window.
                div()
                    .flex_none()
                    .h(px(Metrics::TITLE_BAR))
                    .flex()
                    .items_center()
                    .child(controls::drag_area().flex_1().h_full())
                    .child(progress)
                    .child(controls::drag_area().flex_1().h_full()),
            )
            .child(scrolled(
                div().id("setup").size_full().overflow_y_scroll().track_scroll(&self.page_scroll).child(
                    div()
                        .w_full()
                        .flex()
                        .justify_center()
                        .px(px(28.))
                        .pt(px(28.))
                        .pb(px(32.))
                        .child(div().w_full().min_w_0().max_w(px(self.setup_width())).child(body)),
                ),
                "setup-bar".into(),
                &self.page_scroll,
                t,
            ))
            .child(footer)
            .into_any_element()
    }

    /// What asides does, and the way in: set up, or the defaults.
    fn setup_welcome(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let open = pretty_shortcut(&self.config.shortcuts.asides);
        let line = |text: String| {
            div().text_size(px(14.)).line_height(px(21.)).text_color(t.secondary).text_center().child(text)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .px(px(40.))
            // The logo alone, as on the website.
            .child(icon("logo", 76., t.primary))
            .child(div().pt(px(10.)).text_size(px(28.)).font_weight(FontWeight::BOLD).child("Welcome to asides"))
            .child(div().max_w(px(470.)).flex().flex_col().gap(px(8.)).children([
                line(format!("Press {open} over any app: the screen freezes. Click what's wrong and say why.")),
                line(format!(
                    "Press {open} again: it's typed into your coding agent's session, with screenshots, as your own message."
                )),
            ]))
            .child(
                div()
                    .pt(px(16.))
                    .flex()
                    .gap(px(10.))
                    .child(
                        button("setup-start", "Set Up asides", t)
                            .accent()
                            .on_click(cx.listener(|this, _, _, cx| this.setup_go(SetupStep::Basics, cx))),
                    )
                    .child(
                        button("setup-defaults", "Skip, Use the Defaults", t)
                            .on_click(cx.listener(|this, _, _, cx| this.setup_finish(cx))),
                    ),
            )
            .child(
                div().pt(px(6.)).max_w(px(420.)).child(
                    footnote(
                        format!(
                            "A minute: how it works, where sessions open, what each pin says, what {SYSTEM} must allow, \
                             and the voice model. Skipped, asides asks for each when it first needs it; everything is \
                             in Settings and Help later."
                        ),
                        t,
                    )
                    .text_center(),
                ),
            )
            .into_any_element()
    }

    /// Setup's column, as wide as the window allows.
    fn setup_width(&self) -> f32 {
        let most = if self.setup == SetupStep::Basics { BASICS_WIDTH } else { SETUP_WIDTH };
        (self.width - 56.).clamp(320., most)
    }

    /// How it works: the basics, played, beside their steps (a click on one plays it).
    fn setup_basics(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let width = self.setup_width();
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(page_header("How it works", Some("Over any app, in four steps.".into()), t))
            .child(self.basics(width, true, window, cx))
            .child(footnote(
                "The rest, from choosing where it goes to measuring, is in Help, at the bottom of the sidebar.",
                t,
            ))
            .into_any_element()
    }

    /// Where asides goes: the terminal app new sessions open in, the agent they start, and the
    /// sessions running now.
    fn setup_sessions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let current = terminal_app(&self.config.agents.terminal);
        let terminals = deliver::installed_terminals()
            .into_iter()
            .map(|name| {
                let detail = match name {
                    _ if cfg!(target_os = "linux") => match deliver::automated_bundle(name) {
                        Some(_) => "asides types there through its helper.",
                        None => "Types without asking for any permission.",
                    },
                    "Diri" | "WezTerm" => "Types without asking for any permission.",
                    "kitty" => "Types there with its remote control on (kitty.conf).",
                    "Ghostty" | "iTerm" => "asides asks once to type there (Automation).",
                    "Windows Terminal" => "A tab of its own, in a new window.",
                    "Console" => "A console window of its own.",
                    _ => "macOS's own. asides asks once to type there (Automation).",
                };
                let pick = self.setter(cx, move |c, _: ()| {
                    c.agents.terminal = if name == deliver::TERMINALS[0] { String::new() } else { name.to_string() };
                });
                let id = SharedString::from(format!("setup-terminal-{name}"));
                let row = choice_row(id.clone(), t, "terminal", name, detail, name == current);
                let pick = std::rc::Rc::new(move |window: &mut Window, cx: &mut App| pick((), window, cx)) as Pick;
                (id, row, name == current, pick)
            })
            .collect();
        let terminals = self.choice_rows(terminals, cx);
        let agents = match self.state.agents.as_slice() {
            [] => vec![AgentKind::Claude, AgentKind::Codex, AgentKind::OpenCode],
            installed => installed.to_vec(),
        };
        let chosen_agent = agents.iter().position(|a| *a == self.config.agents.default_agent());
        let names: Vec<&str> = agents.iter().map(|a| a.name()).collect();
        let pick_agent = self.setter(cx, move |c, i: usize| c.agents.default = agents[i].program().into());
        let mut found = self.state.sessions.clone();
        found.sort_by_key(|s| std::cmp::Reverse(s.last_input));
        let running: Vec<String> = found
            .iter()
            .zip(sessions::labels(&found))
            .map(|(s, label)| format!("{label}, in {}", s.host.name()))
            .collect();
        let running = match running.as_slice() {
            [] => "None running now: start one in a terminal, or from the pill's New session.".to_string(),
            list => format!("Running now: {}.", list.join("; ")),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(page_header(
                "Where asides goes",
                Some(
                    format!(
                        "Each aside is typed into the agent session you typed into last: {AGENTS}, in \
                         {AGENT_TERMINALS}. Or it starts a new one.",
                        AGENTS = agents_named()
                    )
                    .into(),
                ),
                t,
            ))
            .child(section("New sessions open in", t).child(terminals))
            .child(
                section("And start", t)
                    .child(rows(
                        [setting(
                            "Agent",
                            Some("With the aside as its first message."),
                            segmented("setup-agent", names, chosen_agent, t).on_select(pick_agent),
                            t,
                        )],
                        t,
                    ))
                    .child(footnote(running, t)),
            )
            .into_any_element()
    }

    /// What each pin says in the aside: how much, each choice with what goes in it.
    fn setup_pins(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let chosen = self.config.annotation_detail;
        let choices = DETAILS
            .iter()
            .map(|&(detail, name, what, _)| {
                let pick = self.setter(cx, move |c, _: ()| c.annotation_detail = detail);
                let id = SharedString::from(format!("setup-detail-{name}"));
                let row = choice_row(id.clone(), t, "annotate", name, what, detail == chosen);
                let pick = std::rc::Rc::new(move |window: &mut Window, cx: &mut App| pick((), window, cx)) as Pick;
                (id, row, detail == chosen, pick)
            })
            .collect();
        let choices = self.choice_rows(choices, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(page_header(
                "What each pin says",
                Some("Each pin you place goes in the aside, after what you said as you placed it.".into()),
                t,
            ))
            .child(
                section("How much it tells your agent", t)
                    .child(choices)
                    .child(footnote("Settings → Pins changes it later.", t)),
            )
            .into_any_element()
    }

    /// What the system must allow: each with why, and a button that asks (or opens its settings).
    fn setup_permissions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let terminal = terminal_app(&self.config.agents.terminal);
        let typing = match deliver::automated_bundle(terminal) {
            Some(_) => self.permission_row(Need::Automation(terminal), cx),
            None => div()
                .min_h(px(Metrics::SETTINGS_ROW))
                .px(px(12.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(tile(t, "terminal"))
                .child(label_stack(format!("Typing into {terminal}"), Some("Needs no permission.".into()), t))
                .child(chip("Not needed", t.tertiary))
                .into_any_element(),
        };
        let open = pretty_shortcut(&self.config.shortcuts.asides);
        // Windows asks for none of the others: seeing the screen, naming what's pinned (UI
        // Automation) and typing into a console need no permission.
        let (needs, why) = match () {
            _ if cfg!(target_os = "linux") && screen_question() => (
                vec![self.permission_row(Need::Screen, cx), typing],
                "GNOME asks once, with this window in front. Linux asks for nothing else.",
            ),
            _ if cfg!(target_os = "linux") => (vec![typing], "Only this. Linux asks for nothing else."),
            _ if cfg!(windows) => (
                vec![self.permission_row(Need::Microphone, cx), typing],
                "Only the microphone, which is in Settings → Privacy & security → Microphone.",
            ),
            _ => (
                vec![
                    self.permission_row(Need::Microphone, cx),
                    self.permission_row(Need::Screen, cx),
                    typing,
                    self.permission_row(Need::Accessibility, cx),
                ],
                "Each is asked once; after that, it's in System Settings → Privacy & Security.",
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(page_header(format!("What {SYSTEM} must allow"), Some(why.into()), t))
            .child(rows(needs, t))
            .child(footnote(format!("Nothing is recorded or sent until you press {open}."), t))
            .into_any_element()
    }

    /// A permission: why asides needs it, and allowed, or a button that asks macOS (the first time)
    /// or opens its settings.
    fn permission_row(&mut self, need: Need, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let p = &self.state.permissions;
        let (glyph, name, why, pane, ask, status): (&str, String, String, &str, Permission, &str) = match need {
            Need::Microphone => (
                "mic",
                "Microphone".into(),
                format!("To hear what you say: it's transcribed on {THIS_COMPUTER}."),
                "Microphone",
                Permission::Microphone,
                self.state.microphone.as_str(),
            ),
            Need::Screen => (
                "display",
                SCREEN_PERMISSION.into(),
                match () {
                    _ if cfg!(target_os = "linux") => "To freeze the screen. GNOME asks once.".into(),
                    _ if p.screen && p.screen_needs_reopen => {
                        "To freeze the screen. Allowed since asides opened: macOS lets it use it once asides reopens."
                            .into()
                    }
                    _ => "To freeze the screen. macOS may ask to reopen asides after.".into(),
                },
                "ScreenCapture",
                Permission::Screen,
                if p.screen { "granted" } else { "undetermined" },
            ),
            Need::Accessibility => (
                "person",
                "Accessibility (optional)".into(),
                "To name what's under each pin, and the page in a browser. Pins work without it.".into(),
                "Accessibility",
                Permission::Accessibility,
                if p.accessibility { "granted" } else { "undetermined" },
            ),
            // Linux has one helper, for all of its terminals.
            Need::Automation(app) => (
                "terminal",
                match cfg!(target_os = "linux") {
                    true => "Typing into terminals".into(),
                    false => format!("Typing into {app}"),
                },
                match cfg!(target_os = "linux") {
                    true => "A small helper types each aside in. tmux, Konsole and WezTerm don't need it.".into(),
                    false => format!("To type each aside into its sessions in {app}."),
                },
                "Automation",
                Permission::Automation(app.into()),
                p.automation(app).unwrap_or("undetermined"),
            ),
        };
        // Not known yet (the app hasn't looked): nothing to press.
        let known = self.state.pid != 0 && (p.checked_ms > 0 || matches!(need, Need::Microphone));
        // Allowed, and this asides started without it (`Permissions::screen_needs_reopen`).
        let reopen = matches!(need, Need::Screen) && p.screen && p.screen_needs_reopen;
        // Linux's screenshots can be asked for again, a "no" included (`capture::request`).
        let asks_again = cfg!(target_os = "linux") && matches!(need, Need::Screen);
        let asked = !asks_again && self.asked.contains(&ask.as_str());
        let control: AnyElement = match (known, status) {
            (false, _) => chip("Looking…", t.tertiary).into_any_element(),
            (true, "granted") if reopen => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(chip("Allowed", t.fresh))
                .child(button("reopen-screen", "Reopen asides", t).accent().on_click(|_, _, _| {
                    let _ = send_link(&Link::Reopen { request: None });
                }))
                .into_any_element(),
            (true, "granted") => chip("Allowed", t.fresh).into_any_element(),
            (true, _) if asked || status == "denied" => {
                let url = match () {
                    _ if cfg!(windows) => "ms-settings:privacy-microphone".to_string(),
                    _ if cfg!(target_os = "linux") => {
                        "https://github.com/mihaicristianfarcas/asides/blob/main/guide/troubleshooting.md".to_string()
                    }
                    _ => format!("x-apple.systempreferences:com.apple.preference.security?Privacy_{pane}"),
                };
                button(SharedString::from(format!("settings-{}", ask.as_str())), format!("Open {SETTINGS_APP}…"), t)
                    .on_click(move |_, _, _| open_url(&url))
                    .into_any_element()
            }
            (true, _) => {
                let id = ask.as_str();
                button(SharedString::from(format!("allow-{id}")), "Allow…", t)
                    .accent()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = send_link(&Link::Permission { name: ask.clone(), request: None });
                        this.asked.push(ask.as_str());
                        cx.notify();
                    }))
                    .into_any_element()
            }
        };
        div()
            .min_h(px(Metrics::SETTINGS_ROW))
            .px(px(12.))
            .py(px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(tile(t, glyph))
            .child(label_stack(name, Some(why.into()), t))
            .child(div().flex_none().child(control))
            .into_any_element()
    }

    /// Opening at login, as macOS has it: a switch (the app tells macOS), or, turned off in System
    /// Settings, a button that opens them (only there can it be turned on again).
    fn login_row(&self, id: &'static str, why: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let open_at_login = self.state.open_at_login;
        let ask = |open: bool| send_link(&Link::Login { open, request: None });
        if open_at_login == LoginItem::NeedsApproval {
            let open = button(SharedString::from(format!("{id}-settings")), format!("Open {SETTINGS_APP}…"), t)
                .on_click(move |_, _, _| {
                    let _ = ask(true);
                });
            let why = match () {
                _ if cfg!(windows) => "Turned off in Settings → Apps → Startup.",
                _ if cfg!(target_os = "linux") => "Turned off in your desktop's settings.",
                _ => "Turned off in System Settings → General → Login Items.",
            };
            return setting("Open at login", Some(why), open, t);
        }
        let this = cx.weak_entity();
        let toggle = move |open: bool, _: &mut Window, cx: &mut App| {
            let _ = ask(open);
            // Shown at once; the app's state says how it went.
            let _ = this.update(cx, |this, cx| {
                this.state.open_at_login = if open { LoginItem::On } else { LoginItem::Off };
                cx.notify();
            });
        };
        setting("Open at login", Some(why), switch(id, open_at_login == LoginItem::On, t).on_toggle(toggle), t)
    }

    /// The voice model (one to choose, and download), the languages, and listening.
    fn setup_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let chosen = ModelSpec::find(&self.config.model);
        let models = MODELS
            .iter()
            .map(|m| {
                let id = m.id;
                let what = format!("{}, {}", m.name(), m.size_label());
                let detail = match (m.downloaded(), id == asides_core::models::DEFAULT) {
                    (true, _) => format!("{what}, downloaded"),
                    (false, true) => format!("{what}: the default"),
                    (false, false) => what,
                };
                let pick = self.setter(cx, move |c, _: ()| c.model = id.into());
                let key = SharedString::from(format!("setup-model-{id}"));
                let row = choice_row(key.clone(), t, "mic", model_name(m), detail, m.id == chosen.id);
                let pick = std::rc::Rc::new(move |window: &mut Window, cx: &mut App| pick((), window, cx)) as Pick;
                (key, row, m.id == chosen.id, pick)
            })
            .collect();
        let models = self.choice_rows(models, cx);
        let downloading = (self.state.status == "downloading").then(|| self.state.detail.clone()).flatten();
        let model_state: AnyElement = if chosen.downloaded() {
            chip("Ready", t.fresh).into_any_element()
        } else if let Some(progress) = downloading {
            div().text_size(px(12.)).text_color(t.tertiary).child(progress).into_any_element()
        } else {
            let id = chosen.id;
            button("setup-download", format!("Download {}", chosen.size_label()), t)
                .accent()
                .icon("download")
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = send_link(&Link::Download { model: id.into(), request: None });
                    this.toast("Downloading…");
                    cx.notify();
                }))
                .into_any_element()
        };
        let languages = (!chosen.english).then(|| {
            let codes = self.config.languages.join(", ");
            let field = self.field("languages", codes, "Any", 160., window, cx);
            setting(
                "Languages",
                Some("What you speak, as codes like en, ro: detection on short clips is surer."),
                field,
                t,
            )
        });
        let listen = self.setter(cx, |c, on| c.mic_on_open = on);
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(page_header(
                "Your voice",
                Some(format!("Transcribed on {THIS_COMPUTER} by Whisper, word for word: nothing leaves it.").into()),
                t,
            ))
            .child(section("Voice model", t).child(models))
            .child(
                section("", t)
                    .child(rows(
                        [setting(model_name(chosen), Some(model_note(chosen)), model_state, t)]
                            .into_iter()
                            .chain(languages)
                            .chain([setting(
                                "Listen as soon as asides opens",
                                Some("Else the pill's microphone, or holding Space, turns it on."),
                                switch("setup-listen", self.config.mic_on_open, t).on_toggle(listen),
                                t,
                            )]),
                        t,
                    ))
                    .when(!chosen.downloaded(), |d| {
                        d.child(footnote(
                            "Not downloaded now, it's downloaded the first time you click the pill's microphone.",
                            t,
                        ))
                    }),
            )
            .into_any_element()
    }

    /// The two shortcuts, to record anew.
    fn setup_shortcuts(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let shortcut = |s: &str| if s.trim().is_empty() { Vec::new() } else { vec![pretty_shortcut(s)] };
        let c = self.config.shortcuts.clone();
        let open = self.recorder("setup-record-asides", shortcut(&c.asides), Recording::Shortcut("asides"), cx);
        let freeze = self.recorder("setup-record-freeze", shortcut(&c.freeze), Recording::Shortcut("freeze"), cx);
        let login = self.login_row("setup-login", "So the shortcuts work as soon as you log in.", cx);
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(page_header("Shortcuts", Some("They work over any app, while asides runs.".into()), t))
            .child(
                section("", t)
                    .child(rows(
                        [
                            setting(
                                "Open asides, and send",
                                Some("Freezes the screen; pressed again, sends what you made."),
                                open,
                                t,
                            ),
                            setting(
                                "Frozen or live",
                                Some("Back to the live screen and your app, to freeze again: one aside, many freezes."),
                                freeze,
                                t,
                            ),
                        ],
                        t,
                    ))
                    .child(footnote("Click one, then press the new keys. On the frozen screen, ? shows every key.", t)),
            )
            .child(section("", t).child(rows([login], t)).child(footnote("Settings → General changes it later.", t)))
            .into_any_element()
    }

    /// What's ready, what's left (asked for when first needed), and how to try it. A click on one
    /// goes to its step.
    fn setup_done(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let model = ModelSpec::find(&self.config.model);
        let terminal = terminal_app(&self.config.agents.terminal);
        let downloading = (self.state.status == "downloading").then(|| self.state.detail.clone()).flatten();
        let steps = [SetupStep::Permissions, SetupStep::Voice, SetupStep::Sessions, SetupStep::Pins];
        let focus: HashMap<&str, (gpui::FocusHandle, bool)> =
            steps.iter().map(|s| (s.name(), self.focusable(format!("setup-done-{}", s.name()), cx))).collect();
        let p = &self.state.permissions;
        let item = |step: SetupStep, ready: bool, label: String, detail: String| {
            // Both permissions go to one step: Tab reaches the first.
            let (handle, ring) = focus[step.name()].clone();
            let first = !(step == SetupStep::Permissions && label == SCREEN_PERMISSION);
            div()
                .id(SharedString::from(format!("setup-done-{label}")))
                .when(first, |d| d.track_focus(&handle))
                .relative()
                .min_h(px(44.))
                .px(px(12.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(12.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.setup_go(step, cx)))
                .child(div().w(px(28.)).flex().justify_center().child(icon(
                    if ready { "check" } else { "clock" },
                    16.,
                    if ready { t.fresh } else { t.tertiary },
                )))
                .child(label_stack(label, Some(detail.into()), t))
                .when(first && ring, |d| d.child(controls::focus_ring(t, Radius::ROW, -3.)))
                .into_any_element()
        };
        let later = "asks when first needed".to_string();
        let mic = self.state.microphone == "granted";
        let typing = match deliver::automated_bundle(terminal) {
            Some(_) => p.automation(terminal) == Some("granted"),
            None => true,
        };
        let agent = self.config.agents.default_agent().name();
        let (pins, what) = detail_text(self.config.annotation_detail);
        let open = pretty_shortcut(&self.config.shortcuts.asides);
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(page_header(
                "You're set",
                Some(format!("Press {open} over any app: click what's wrong, say why, and press {open} again.").into()),
                t,
            ))
            .child(rows(
                [
                    item(
                        SetupStep::Permissions,
                        mic,
                        "Microphone".into(),
                        if mic { "Allowed".into() } else { later.clone() },
                    ),
                    item(
                        SetupStep::Permissions,
                        p.screen,
                        SCREEN_PERMISSION.into(),
                        if p.screen { "Allowed".into() } else { later.clone() },
                    ),
                    item(
                        SetupStep::Voice,
                        model.downloaded(),
                        format!("Voice model: {}", model_name(model)),
                        match (model.downloaded(), downloading) {
                            (true, _) => "Ready".into(),
                            (false, Some(progress)) => progress,
                            (false, None) => "Downloaded the first time you click the pill's microphone".into(),
                        },
                    ),
                    item(
                        SetupStep::Sessions,
                        typing,
                        format!("New sessions: {agent} in {terminal}"),
                        if typing { "Ready".into() } else { "macOS asks the first time asides types there".into() },
                    ),
                    item(SetupStep::Pins, true, format!("Each pin: {pins}"), what.into()),
                ],
                t,
            ))
            .child(footnote(
                "Everything here is in Settings; General → Set Up Again goes through it again. How to use asides \
                 is in Help, at the bottom of the sidebar.",
                t,
            ))
            .into_any_element()
    }

    // --- Sessions ---

    fn sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let mut found = self.state.sessions.clone();
        found.sort_by_key(|s| std::cmp::Reverse(s.last_input));
        let default = sessions::latest(&found).map(AgentSession::id);
        let labels = sessions::labels(&found);
        let mut running: Vec<AnyElement> = found
            .iter()
            .zip(labels)
            .map(|(s, label)| {
                let typed = s.last_input.map(|at| format!(", typed into {}", ago(at))).unwrap_or_default();
                let detail = format!("{} (in {}{typed})", tilde(&s.dir), s.host.name());
                let mark = match (s.host.reachable(), Some(s.id()) == default) {
                    (false, _) => Some(chip("Can't type there", t.attention)),
                    (true, true) => Some(chip("Gets asides", t.fresh)),
                    (true, false) => None,
                };
                div()
                    .min_h(px(Metrics::SETTINGS_ROW))
                    .px(px(12.))
                    .py(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(tile(t, "terminal"))
                    .child(label_stack(label, Some(detail.into()), t))
                    .children(mark)
                    .into_any_element()
            })
            .collect();
        if running.is_empty() {
            running.push(setting(
                "No agent sessions running",
                Some(&format!(
                    "Start {AGENTS} in {AGENT_TERMINALS}, or start one from the pill: New session in…",
                    AGENTS = agents_named()
                )),
                div(),
                t,
            ));
        }
        let terminals = deliver::installed_terminals();
        let current =
            if self.config.agents.terminal.is_empty() { "Terminal" } else { self.config.agents.terminal.as_str() };
        let chosen_terminal = terminals.iter().position(|n| n.eq_ignore_ascii_case(current));
        let terminal_choices = terminals.iter().map(|n| Choice::new(*n)).collect();
        let pick_terminal = self.setter(cx, move |c, i: usize| {
            let name = terminals[i];
            c.agents.terminal = if name == "Terminal" { String::new() } else { name.to_string() };
        });
        // The agents new sessions can start: those installed, or the three most used until asides
        // knows which are.
        let agents = match self.state.agents.as_slice() {
            [] => vec![AgentKind::Claude, AgentKind::Codex, AgentKind::OpenCode],
            installed => installed.to_vec(),
        };
        let chosen_agent = agents.iter().position(|a| *a == self.config.agents.default_agent());
        let agent_choices = agents.iter().map(|a| Choice::new(a.name())).collect();
        let picked = agents.clone();
        let pick_agent = self.setter(cx, move |c, i: usize| c.agents.default = picked[i].program().into());
        // Each agent's arguments, for the sessions asides starts (and any set for another).
        let shown: Vec<AgentKind> = AgentKind::ALL
            .into_iter()
            .filter(|kind| agents.contains(kind) || !self.config.agents.args(*kind).is_empty())
            .collect();
        let arguments: Vec<AnyElement> = shown
            .into_iter()
            .map(|kind| {
                let value = join_args(self.config.agents.args(kind));
                let field = self.field(args_field(kind), value, "None", 240., window, cx);
                setting(kind.name(), None, field, t)
            })
            .collect();
        page(
            "sessions",
            &self.page_scroll,
            self.theme,
            self.own_title_bar,
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .child(page_header(
                    "Sessions",
                    Some("asides types each aside into the session you typed into last. Tab, or the pill's list, picks another.".into()),
                    t,
                ))
                .child(section("Running", t).child(rows(running, t)))
                .child(
                    section("New sessions", t).child(rows(
                        [
                            setting(
                                "Open them in",
                                Some("Where the pill's New session in… starts one."),
                                select("terminal", terminal_choices, chosen_terminal, t)
                                    .width(150.)
                                    .on_select(pick_terminal),
                                t,
                            ),
                            setting(
                                "Agent",
                                Some("It starts with the aside as its first message."),
                                select("agent", agent_choices, chosen_agent, t).width(150.).on_select(pick_agent),
                                t,
                            ),
                        ],
                        t,
                    )),
                )
                .child(
                    section("Arguments", t)
                        .child(rows(arguments, t))
                        .child(footnote("Added to each new session's command, like --model opus.", t)),
                ),
        )
    }

    // --- Keys ---

    fn keys(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let (shortcuts, keys) = (Shortcuts::default(), OverlayKeys::default());
        let over_any_app: Vec<AnyElement> = SHORTCUTS
            .iter()
            .map(|&(name, label, detail)| {
                let default = shortcuts.get(name).cloned().unwrap_or_default();
                self.key_row(label, Some(detail), Recording::Shortcut(name), default, cx)
            })
            .collect();
        let mut sections = vec![
            section("Over any app", t)
                .child(rows(over_any_app, t))
                .child(footnote("The keys below work on the frozen screen.", t))
                .into_any_element(),
        ];
        for (group, names) in KEY_GROUPS {
            let rows_of: Vec<AnyElement> = names
                .iter()
                .map(|&(name, label)| {
                    let default = keys.get(name).cloned().unwrap_or_default();
                    self.key_row(label, None, Recording::Key(name), default, cx)
                })
                .collect();
            sections.push(section(group, t).child(rows(rows_of, t)).into_any_element());
        }
        let changed = self.config.shortcuts != shortcuts || self.config.measure.keys != keys;
        let reset_all = changed.then(|| {
            button("reset-keys", "All as they were", t)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.change(|c| (c.shortcuts, c.measure.keys) = (Shortcuts::default(), OverlayKeys::default()));
                    cx.notify();
                }))
                .into_any_element()
        });
        page(
            "keys",
            &self.page_scroll,
            self.theme,
            self.own_title_bar,
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                // Changed: all of them back, beside the title.
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                        .child(div().flex_1().min_w_0().child(page_header(
                            "Keys",
                            Some("Click one, then press the keys.".into()),
                            t,
                        )))
                        .children(reset_all),
                )
                .children(sections),
        )
    }

    /// One of the Keys page's rows: what `recording` records, its keys, and, changed, a way back to
    /// `default`.
    fn key_row(
        &mut self,
        label: &'static str,
        detail: Option<&str>,
        recording: Recording,
        default: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme;
        let current = recording.current(&self.config);
        let (id, labels) = match recording {
            Recording::Shortcut(name) if current.trim().is_empty() => (name, Vec::new()),
            Recording::Shortcut(name) => (name, vec![pretty_shortcut(&current)]),
            Recording::Key(name) => (name, keys::parse(&current).iter().map(Chord::label).collect()),
        };
        let recorder = self.recorder(id, labels, recording, cx);
        let reset = (recording.chords(&current) != recording.chords(&default)).then(|| {
            icon_button(SharedString::from(format!("reset-{id}")), "undo", "As it was", t).on_click(cx.listener(
                move |this, _, _, cx| {
                    let default = default.clone();
                    this.change(|c| {
                        if let Some(setting) = recording.setting(c) {
                            *setting = default;
                        }
                    });
                    cx.notify();
                },
            ))
        });
        setting(label, detail, div().flex().items_center().gap(px(4.)).children(reset).child(recorder), t)
    }

    // --- Settings ---

    fn general(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let keep = [7, 30, 90, 0];
        let keep_labels = ["7 days", "30 days", "90 days", "Always"];
        let pick_keep = self.setter(cx, move |c, i: usize| c.history_days = keep[i]);
        let audio = self.setter(cx, |c, on| c.keep_audio = on);
        let copy = self.setter(cx, |c, on| c.copy_asides = on);
        // For how long after an aside an agent may look again at what its pins were on.
        let look = [0, 5, 15, 60];
        let look_labels = ["Never", "5 minutes", "15 minutes", "1 hour"];
        let pick_look = self.setter(cx, move |c, i: usize| c.look_again_minutes = look[i]);
        let sounds = self.setter(cx, |c, on| c.sounds = on);
        let wispr = self.setter(cx, |c, on| c.wispr_flow = on);
        let auto_update = self.setter(cx, |c, on| c.auto_update = on);
        // Windows asks for none but the microphone; Linux not even that.
        let mut permissions = Vec::new();
        if !cfg!(target_os = "linux") {
            permissions.push(self.permission_row(Need::Microphone, cx));
        }
        if cfg!(target_os = "macos") {
            permissions.push(self.permission_row(Need::Screen, cx));
            permissions.push(self.permission_row(Need::Accessibility, cx));
        } else if screen_question() {
            permissions.push(self.permission_row(Need::Screen, cx));
        }
        let automated =
            deliver::installed_terminals().into_iter().filter(|app| deliver::automated_bundle(app).is_some());
        // Linux has one helper, for all of its terminals.
        for app in automated.take(if cfg!(target_os = "linux") { 1 } else { usize::MAX }) {
            permissions.push(self.permission_row(Need::Automation(app), cx));
        }
        let login = self.login_row(
            "open-at-login",
            &format!("asides starts in {STATUS_PLACE}, so its shortcuts always work."),
            cx,
        );
        let set_up = button("set-up-again", "Set Up Again…", t).on_click(cx.listener(|this, _, _, cx| {
            this.setup = SetupStep::Basics;
            this.demos_since = Instant::now();
            this.go(Page::Setup, cx);
        }));
        let c = &self.config;
        page(
            "general",
            &self.page_scroll,
            self.theme,
            self.own_title_bar,
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .child(page_header("General", Some("asides picks up changes at once.".into()), t))
                .child(section("Startup", t).child(rows([login], t)))
                .child(
                    section("History", t).child(rows(
                        [
                            setting(
                                "Keep asides for",
                                Some(if cfg!(windows) { "In ~\\.asides\\history." } else { "In ~/.asides/history." }),
                                select("keep", keep_labels.map(Choice::new).to_vec(), keep.iter().position(|d| *d == c.history_days), t)
                                    .width(120.)
                                    .on_select(pick_keep),
                                t,
                            ),
                            setting(
                                "Keep what was said as audio",
                                Some(if cfg!(target_os = "macos") { "An .m4a with each aside." } else { "A .wav with each aside." }),
                                switch("keep-audio", c.keep_audio, t).on_toggle(audio),
                                t,
                            ),
                            setting(
                                "Copy each aside",
                                Some("Once it's sent or saved, it's on the clipboard with its screenshots, to paste anywhere."),
                                switch("copy-asides", c.copy_asides, t).on_toggle(copy),
                                t,
                            ),
                        ],
                        t,
                    )),
                )
                .child(
                    section("Agents", t).child(rows(
                        [setting(
                            "Let agents look again for",
                            Some(match () {
                                _ if cfg!(windows) => {
                                    "After an aside, an agent can ask to see what a pin was on, to check its change: \
                                     only the window the pin was in. The notification area shows when one does."
                                }
                                _ if cfg!(target_os = "linux") => {
                                    "After an aside, an agent can ask to see what a pin was on, to check its change: \
                                     only the window the pin was in. The status icon shows when one does."
                                }
                                _ => {
                                    "After an aside, an agent can ask to see what a pin was on, to check its change: \
                                     only the window the pin was in. The menu bar shows when one does."
                                }
                            }),
                            select(
                                "look-again",
                                look_labels.map(Choice::new).to_vec(),
                                look.iter().position(|m| *m == c.look_again_minutes),
                                t,
                            )
                            .width(120.)
                            .on_select(pick_look),
                            t,
                        )],
                        t,
                    )),
                )
                .child(
                    // Wispr Flow has no Linux app.
                    section(if cfg!(target_os = "linux") { "Sounds" } else { "Sounds and dictation" }, t).child(rows(
                        [
                            Some(setting(
                                "Sounds",
                                Some("When asides listens, sends, or something goes wrong."),
                                switch("sounds", c.sounds, t).on_toggle(sounds),
                                t,
                            )),
                            (!cfg!(target_os = "linux")).then(|| {
                                setting(
                                    "Wispr Flow dictations",
                                    Some(
                                        "What you dictate with Wispr Flow while the screen is frozen joins the aside.",
                                    ),
                                    switch("wispr", c.wispr_flow, t).on_toggle(wispr),
                                    t,
                                )
                            }),
                        ]
                        .into_iter()
                        .flatten(),
                        t,
                    )),
                )
                .child(section("Updates", t).child(rows(
                    // Only a Mac's copies update themselves (yet): elsewhere the version, and why.
                    cfg!(target_os = "macos")
                        .then(|| {
                            setting(
                                "Update automatically",
                                Some("Looks for a new asides every 6 hours, downloads it, and installs it when asides quits."),
                                switch("auto-update", c.auto_update, t).on_toggle(auto_update),
                                t,
                            )
                        })
                        .into_iter()
                        .chain([self.update_row(cx)]),
                    t,
                )))
                .child(
                    section("Permissions", t)
                        .child(rows(permissions, t))
                        .child(footnote(
                            match () {
                                _ if cfg!(windows) => {
                                    "Freezing the screen, naming what's pinned and typing in need no permission."
                                }
                                _ if cfg!(target_os = "linux") => {
                                    "Freezing the screen, hearing and naming what's pinned need nothing allowed here; a \
                                     Wayland desktop may ask about the screenshot once."
                                }
                                _ => "macOS asks for each the first time asides needs it.",
                            },
                            t,
                        )),
                )
                .child(
                    section("Setup", t).child(rows(
                        [setting(
                            "Set up asides again",
                            Some("How it works, where sessions open, what each pin says, the permissions, the voice model, the shortcuts and opening at login, step by step."),
                            set_up,
                            t,
                        )],
                        t,
                    )),
                ),
        )
    }

    /// asides' version, where its update is, and the button that moves it on.
    fn update_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let update = &self.state.update;
        let version = update.release.as_ref().map_or("", |r| r.version.as_str());
        let detail = match update.phase {
            Phase::Idle | Phase::UpToDate => match update.checked_ms {
                Some(ms) => {
                    format!("Up to date (checked {}).", ago(SystemTime::UNIX_EPOCH + Duration::from_millis(ms)))
                }
                None => "Not checked yet.".into(),
            },
            Phase::Available => format!("asides {version} is out."),
            Phase::Ready => format!("asides {version} is ready: restart to update."),
            _ => format!("{}.", update.summary().trim_end_matches('.')),
        };
        let step = |step: Step| {
            move |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| {
                let _ = send_link(&Link::Update { step, request: None });
            }
        };
        let main = match update.phase {
            Phase::Available => button("update-now", "Update", t).accent().on_click(step(Step::Install)),
            Phase::Ready => button("update-now", "Restart to Update", t).accent().on_click(step(Step::Install)),
            phase => button("update-check", "Check Now", t)
                .disabled(matches!(phase, Phase::Off | Phase::Checking | Phase::Downloading | Phase::Installing))
                .on_click(step(Step::Check)),
        };
        let notes = !update.notes.is_empty() || update.release.is_some();
        let whats_new = notes.then(|| {
            button("whats-new", "What's New", t).on_click(cx.listener(|this, _, _, cx| this.go(Page::WhatsNew, cx)))
        });
        setting(
            format!("asides {}", env!("CARGO_PKG_VERSION")),
            Some(&detail),
            div().flex().gap(px(8.)).children(whats_new).child(main),
            t,
        )
    }

    // --- What's New ---

    /// The update found (with its button), then what came in this asides and the ones before.
    fn whats_new(&mut self) -> AnyElement {
        let t = self.theme;
        let update = &self.state.update;
        let pending = matches!(update.phase, Phase::Available | Phase::Downloading | Phase::Ready | Phase::Installing);
        let offered = update.release.as_ref().filter(|_| pending).map(|release| {
            let action = match update.phase {
                Phase::Available => button("update-now", "Update", t).accent(),
                Phase::Ready => button("update-now", "Restart to Update", t).accent(),
                _ => button("update-now", update.summary(), t).disabled(true),
            };
            let action = action.on_click(|_, _, _| {
                let _ = send_link(&Link::Update { step: Step::Install, request: None });
            });
            let title = if update.phase == Phase::Available { "Update available" } else { "Ready to install" };
            section(title, t).child(release_card(t, release, Some(action.into_any_element())))
        });
        let installed: Vec<AnyElement> = update
            .notes
            .iter()
            .enumerate()
            .map(|(i, notes)| {
                let title = if i == 0 && notes.version == env!("CARGO_PKG_VERSION") { "This version" } else { "" };
                section(title, t).child(release_card(t, notes, None)).into_any_element()
            })
            .collect();
        if offered.is_none() && installed.is_empty() {
            // The logo alone, as on setup's welcome.
            let logo = icon("logo", 56., t.primary).into_any_element();
            return empty_with(
                t,
                self.own_title_bar,
                logo,
                "No release notes yet",
                "They show here once asides has looked for updates.",
            );
        }
        page(
            "whats-new",
            &self.page_scroll,
            t,
            self.own_title_bar,
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .child(page_header("What's new", Some(format!("asides {}", env!("CARGO_PKG_VERSION")).into()), t))
                .children(offered)
                .children(installed),
        )
    }

    fn voice(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let chosen = ModelSpec::find(&self.config.model);
        // Only the multilingual models choose between languages.
        let languages = (!chosen.english).then(|| {
            let codes = self.config.languages.join(", ");
            let field = self.field("languages", codes, "Any", 160., window, cx);
            setting(
                "Languages",
                Some("What you speak, as codes like en, ro: each recording is transcribed in the likeliest."),
                field,
                t,
            )
        });
        let c = &self.config;
        let downloading = (self.state.status == "downloading").then(|| self.state.detail.clone()).flatten();
        let choices = MODELS
            .iter()
            .map(|m| {
                let what = format!("{}, {}", m.name(), m.size_label());
                Choice::new(model_name(m)).detail(if m.downloaded() { format!("{what}, downloaded") } else { what })
            })
            .collect();
        let pick_model = self.setter(cx, |c, i: usize| c.model = MODELS[i].id.into());
        let model_state: AnyElement = if chosen.downloaded() {
            chip("Downloaded", t.fresh).into_any_element()
        } else if let Some(progress) = downloading {
            div().text_size(px(12.)).text_color(t.tertiary).child(progress).into_any_element()
        } else {
            let id = chosen.id;
            button("download", format!("Download {}", chosen.size_label()), t)
                .accent()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = send_link(&Link::Download { model: id.into(), request: None });
                    this.toast("Downloading…");
                    cx.notify();
                }))
                .into_any_element()
        };
        let devices: Vec<String> = std::iter::once(String::new()).chain(self.state.input_devices.clone()).collect();
        let chosen_device = devices.iter().position(|d| *d == c.input_device);
        let device_choices = devices
            .iter()
            .map(|d| Choice::new(if d.is_empty() { "System default".to_string() } else { d.clone() }))
            .collect();
        let pick_device = self.setter(cx, move |c, i: usize| c.input_device = devices[i].clone());
        let listen = self.setter(cx, |c, on| c.mic_on_open = on);
        page(
            "voice",
            &self.page_scroll,
            self.theme,
            self.own_title_bar,
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .child(page_header(
                    "Voice",
                    Some(format!("What you say is transcribed on {THIS_COMPUTER} by Whisper, word for word.").into()),
                    t,
                ))
                .child(
                    section("Model", t)
                        .child(rows(
                            [
                                setting(
                                    "Voice model",
                                    Some("English models never take your words for another language."),
                                    select("model", choices, MODELS.iter().position(|m| m.id == chosen.id), t)
                                        .width(220.)
                                        .on_select(pick_model),
                                    t,
                                ),
                                setting(model_name(chosen), Some(model_note(chosen)), model_state, t),
                            ]
                            .into_iter()
                            .chain(languages),
                            t,
                        ))
                        .child(footnote(
                            "Downloaded only when you ask, into ~/Library/Application Support/asides/models.",
                            t,
                        )),
                )
                .child(section("Microphone", t).child(rows(
                    [
                        setting(
                            "Input",
                            None,
                            select("device", device_choices, chosen_device, t).width(220.).on_select(pick_device),
                            t,
                        ),
                        setting(
                            "Listen as soon as asides opens",
                            Some("The pill's microphone, and holding Space, still turn it on and off."),
                            switch("mic-on-open", c.mic_on_open, t).on_toggle(listen),
                            t,
                        ),
                    ],
                    t,
                ))),
        )
    }

    fn pins(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let color =
            self.field("color", self.config.measure.color.clone(), "#FF2D55", controls::Metrics::STEPPER, window, cx);
        let c = &self.config;
        let picked =
            COLORS.iter().position(|rgb| color_hex(&format!("{rgb:06x}")).as_deref() == Some(c.measure.color.as_str()));
        let pick_color = self.setter(cx, |c, i: usize| c.measure.color = format!("#{:06X}", COLORS[i]));
        let tolerance = self.setter(cx, |c, step: i32| {
            c.measure.tolerance = (c.measure.tolerance as i32 + step).clamp(0, 100) as u8;
        });
        let padding = self
            .setter(cx, |c, step: i32| c.measure.padding = (c.measure.padding + 8.0 * step as f64).clamp(0.0, 200.0));
        let identify = self.setter(cx, |c, on| c.measure.identify_elements = on);
        let pick_detail = self.setter(cx, |c, i: usize| c.annotation_detail = DETAILS[i].0);
        let pick_units = self.setter(cx, |c, i: usize| c.measure.units = if i == 0 { Units::Pt } else { Units::Px });
        page(
            "pins",
            &self.page_scroll,
            self.theme,
            self.own_title_bar,
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .child(page_header(
                    "Pins",
                    Some("Click to pin what's under the pointer; drag to pin an area.".into()),
                    t,
                ))
                .child(section("", t).child(rows(
                    [
                        setting(
                            "Name what's under each pin",
                            Some("Its role and label, and in browsers the page and a CSS selector. Needs Accessibility."),
                            switch("identify", c.measure.identify_elements, t).on_toggle(identify),
                            t,
                        ),
                        choice_setting(
                            "How much each pin says",
                            DETAILS.map(|(.., line)| line),
                            DETAILS.iter().position(|(d, ..)| *d == c.annotation_detail),
                            segmented(
                                "detail",
                                DETAILS.map(|(_, name, ..)| name),
                                DETAILS.iter().position(|(d, ..)| *d == c.annotation_detail),
                                t,
                            )
                            .on_select(pick_detail),
                            t,
                        ),
                        setting(
                            "Measure in",
                            None,
                            segmented("units", ["Points", "Pixels"], Some(usize::from(c.measure.units == Units::Px)), t)
                                .on_select(pick_units),
                            t,
                        ),
                    ],
                    t,
                )))
                .child(section("Look", t).child(rows(
                    [
                        setting(
                            "Color",
                            Some("Of measurements, guides and drawings."),
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(swatches("color", &COLORS, picked, t, pick_color))
                                .child(color),
                            t,
                        ),
                        setting(
                            "Room around a pin",
                            Some("How much of the screen around what you pinned its screenshot keeps."),
                            stepper("padding", format!("{} pt", c.measure.padding.round()), t, padding),
                            t,
                        ),
                    ],
                    t,
                )))
                .child(section("Measuring", t).child(rows(
                    [setting(
                        "Tolerance",
                        Some("How different two pixels must be to make an edge. - and = change it on the frozen screen."),
                        stepper("tolerance", format!("{}%", c.measure.tolerance), t, tolerance),
                        t,
                    )],
                    t,
                ))),
        )
    }
}

/// An aside's Markdown, edited: a quiet surface, near solid like the cards.
fn editor_look(t: Theme) -> Look {
    Look {
        text: t.primary,
        placeholder: t.quaternary,
        border: t.card_stroke,
        background: t.card,
        caret: t.accent,
        selection: t.accent.opacity(0.35),
    }
}

/// The History list: between its entries, and its rows' lines (whole points: GPUI's own line
/// heights, 1.618 times the text's size, made a row 56.83 points, rounded to 113 or 114 pixels
/// where it landed).
const LIST_GAP: f32 = 1.;
const TITLE_LINE: f32 = 21.;
const META_LINE: f32 = 18.;

/// A page: the strip along the title bar (when a Mac's or our own caption buttons sit over it),
/// then its content in a column, scrolling.
fn page(
    id: &'static str,
    scroll: &ScrollHandle,
    t: Theme,
    own_title_bar: bool,
    content: impl IntoElement,
) -> AnyElement {
    let top = if cfg!(target_os = "macos") || own_title_bar {
        page_strip()
    } else {
        div().flex_none().h(px(Metrics::SIDEBAR_EDGE))
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(top)
        .child(scrolled(
            div().id(id).size_full().overflow_y_scroll().track_scroll(scroll).child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .px(px(28.))
                    .pb(px(32.))
                    .child(div().w_full().min_w_0().max_w(px(Metrics::FORM + 60.)).child(content)),
            ),
            SharedString::from(format!("{id}-bar")),
            scroll,
            t,
        ))
        .into_any_element()
}

/// What scrolls fades toward an edge with more beyond it: in as it leaves the edge, as far as it
/// scrolled from it, up to this (points).
const EDGE_FADE: f32 = 20.;

/// A scroll area, filling what's left, with its bar beside it.
fn scrolled(area: Stateful<Div>, bar: SharedString, scroll: &ScrollHandle, t: Theme) -> impl IntoElement {
    let scrolled = -f32::from(scroll.offset().y);
    let left = f32::from(scroll.max_offset().height) - scrolled;
    let area = area.fade_y(px(scrolled.clamp(0., EDGE_FADE)), px(left.clamp(0., EDGE_FADE)));
    div().flex_1().min_h_0().relative().child(area).child(scrollbar(bar, scroll, t))
}

/// A page with nothing on it yet, under `mark`, and a way on.
fn empty_with_action(
    t: Theme,
    own_title_bar: bool,
    mark: AnyElement,
    title: &str,
    text: &str,
    action: AnyElement,
) -> AnyElement {
    below_strip(own_title_bar, empty_div(t, mark, title, text).child(div().pt(px(10.)).child(action)))
}

/// A page with nothing on it yet, under `mark`.
fn empty_with(t: Theme, own_title_bar: bool, mark: AnyElement, title: &str, text: &str) -> AnyElement {
    below_strip(own_title_bar, empty_div(t, mark, title, text))
}

/// A page centered in the window: under our own title bar's strip (`page_strip`) when caption
/// buttons sit over it. A Mac's title bar is over the page; a desktop's own title bar sits above.
fn below_strip(own_title_bar: bool, content: impl IntoElement) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .when(own_title_bar, |d| d.child(page_strip()))
        .child(div().flex_1().min_h_0().child(content))
        .into_any_element()
}

fn empty_div(t: Theme, mark: AnyElement, title: &str, text: &str) -> gpui::Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .p(px(40.))
        .child(mark)
        .child(div().pt(px(4.)).text_size(px(Type::TITLE)).font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
        .child(div().max_w(px(380.)).text_color(t.tertiary).text_center().child(text.to_string()))
}

/// A choice among several, as a row: its icon, what it is, and a round mark where it's chosen.
fn choice_row(
    id: impl Into<gpui::ElementId>,
    t: Theme,
    glyph: &str,
    label: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    chosen: bool,
) -> gpui::Stateful<gpui::Div> {
    let mark = div()
        .flex_none()
        .size(px(18.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .when(chosen, |d| d.bg(t.accent).child(icon("check", 11., t.on_accent)))
        .when(!chosen, |d| d.border_1().border_color(t.control_stroke));
    div()
        .id(id)
        .min_h(px(Metrics::SETTINGS_ROW))
        .px(px(12.))
        .py(px(8.))
        .flex()
        .items_center()
        .gap(px(12.))
        .cursor_pointer()
        .hover(move |s| s.bg(t.hover))
        .child(tile(t, glyph))
        .child(label_stack(label, Some(detail.into()), t))
        .child(mark)
}

/// The terminal app new sessions open in, as Settings has it ("" is Terminal).
fn terminal_app(configured: &str) -> &'static str {
    let first = deliver::installed_terminals().first().copied().unwrap_or(deliver::TERMINALS[0]);
    deliver::TERMINALS.iter().copied().find(|n| n.eq_ignore_ascii_case(configured.trim())).unwrap_or(first)
}

/// Each of Windows' caption buttons' width, as Windows 11 draws them (46 × 32).
const CAPTION_BUTTON: f32 = 46.;

/// Windows: minimize, maximize (or restore) and close at the window's top right, in Windows' own
/// glyphs (`native::caption_font`), and its red under the close button; Windows handles the presses
/// (the maximize button's snap layouts too). Its title bar would sit opaque above the glass. A Mac
/// has its traffic lights.
fn caption_buttons(window: &Window, t: Theme) -> Option<AnyElement> {
    if cfg!(target_os = "linux") {
        return native::draws_its_title_bar(window).then(|| linux_caption_buttons(window, t));
    }
    if !cfg!(windows) {
        return None;
    }
    let ink = if window.is_window_active() { t.primary } else { t.tertiary };
    let button = |id: &'static str, glyph: &'static str, area: WindowControlArea| {
        let close = area == WindowControlArea::Close;
        div()
            .id(id)
            .occlude()
            .window_control_area(area)
            .w(px(CAPTION_BUTTON))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(10.))
            .text_color(ink)
            .hover(move |s| match close {
                true => s.bg(hex(0xc42b1c, 1.0)).text_color(gpui::white()),
                false => s.bg(t.hover),
            })
            .active(move |s| match close {
                true => s.bg(hex(0xc42b1c, 0.9)).text_color(gpui::white()),
                false => s.bg(t.pressed),
            })
            .child(glyph)
    };
    let (zoom, zoom_glyph) =
        if window.is_maximized() { ("caption-restore", "\u{e923}") } else { ("caption-maximize", "\u{e922}") };
    Some(
        div()
            .absolute()
            .top_0()
            .right_0()
            .h(px(Metrics::TITLE_BAR))
            .flex()
            .font_family(native::caption_font())
            .child(button("caption-minimize", "\u{e921}", WindowControlArea::Min))
            .child(button(zoom, zoom_glyph, WindowControlArea::Max))
            .child(button("caption-close", "\u{e8bb}", WindowControlArea::Close))
            .into_any_element(),
    )
}

/// Linux, where the desktop leaves the title bar to the window (GNOME on Wayland): minimize, maximize
/// (or restore) and close at the window's top right; the app handles the presses.
fn linux_caption_buttons(window: &Window, t: Theme) -> AnyElement {
    let ink = if window.is_window_active() { t.primary } else { t.tertiary };
    let button = |id: &'static str, glyph: &'static str| {
        div()
            .id(id)
            .occlude()
            .w(px(CAPTION_BUTTON))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(t.hover))
            .active(move |s| s.bg(t.pressed))
            .child(icon(glyph, 14., ink))
    };
    let glyph = if window.is_maximized() { "caption-restore" } else { "caption-maximize" };
    div()
        .absolute()
        .top_0()
        .right_0()
        .h(px(Metrics::TITLE_BAR))
        .flex()
        .child(button("caption-minimize", "caption-minimize").on_click(|_, window, _| window.minimize_window()))
        .child(button("caption-maximize", glyph).on_click(|_, window, _| window.zoom_window()))
        .child(button("caption-close", "caption-close").on_click(|_, window, _| window.remove_window()))
        .into_any_element()
}

/// The soft shadow around a window drawing its own frame, inside its surface: the desktop leaves
/// that to the window too.
const FRAME_SHADOW: f32 = 12.;
/// How far into the window itself its resize edges reach, and how far along the sides its corners.
const FRAME_GRIP: f32 = 2.;
const FRAME_CORNER: f32 = 12.;

/// The room around the window for its shadow: none where the desktop draws its frame, or it's
/// maximized or tiled, and its sides are the screen's.
fn frame_shadow(window: &Window) -> f32 {
    let tiled = matches!(window.window_decorations(), gpui::Decorations::Client { tiling } if tiling.is_tiled());
    if native::draws_its_title_bar(window) && !tiled { FRAME_SHADOW } else { 0. }
}

/// The window's content in its frame. On Linux nothing blurs behind it: the glass's tints go on a
/// solid base. Where the desktop leaves the frame to the window (GNOME on Wayland), it has a shadow,
/// and its sides and corners resize it.
fn framed(body: gpui::Div, window: &mut Window, t: Theme) -> AnyElement {
    if !cfg!(target_os = "linux") {
        return body.into_any_element();
    }
    let body = body.bg(Hsla { a: 1.0, ..t.reading });
    let shadow = frame_shadow(window);
    if native::draws_its_title_bar(window) {
        window.set_client_inset(px(shadow));
    }
    if shadow == 0. {
        return body.into_any_element();
    }
    let edge = |edge: ResizeEdge, cursor: CursorStyle| {
        div().absolute().occlude().cursor(cursor).on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(edge);
        })
    };
    let (side, corner) = (px(shadow + FRAME_GRIP), px(shadow + FRAME_CORNER));
    let (updown, leftright) = (CursorStyle::ResizeUpDown, CursorStyle::ResizeLeftRight);
    let (falling, rising) = (CursorStyle::ResizeUpLeftDownRight, CursorStyle::ResizeUpRightDownLeft);
    let cast = gpui::BoxShadow {
        color: gpui::black().opacity(0.3),
        offset: point(px(0.), px(2.)),
        blur_radius: px(shadow / 1.5),
        spread_radius: px(0.),
    };
    div()
        .size_full()
        .relative()
        .p(px(shadow))
        .child(
            div()
                .size_full()
                .rounded(px(Radius::PANEL))
                .border_1()
                .border_color(t.hairline)
                .shadow(vec![cast])
                .child(body.rounded(px(Radius::PANEL - 1.)).overflow_hidden()),
        )
        .child(edge(ResizeEdge::Top, updown).top_0().left(corner).right(corner).h(side))
        .child(edge(ResizeEdge::Bottom, updown).bottom_0().left(corner).right(corner).h(side))
        .child(edge(ResizeEdge::Left, leftright).left_0().top(corner).bottom(corner).w(side))
        .child(edge(ResizeEdge::Right, leftright).right_0().top(corner).bottom(corner).w(side))
        .child(edge(ResizeEdge::TopLeft, falling).top_0().left_0().size(corner))
        .child(edge(ResizeEdge::BottomRight, falling).bottom_0().right_0().size(corner))
        // Short of the close button.
        .child(edge(ResizeEdge::TopRight, rising).top_0().right_0().size(side))
        .child(edge(ResizeEdge::BottomLeft, rising).bottom_0().left_0().size(corner))
        .into_any_element()
}

/// The system, by name: what must allow what, where its settings are.
const SYSTEM: &str = match () {
    _ if cfg!(windows) => "Windows",
    _ if cfg!(target_os = "linux") => "Linux",
    _ => "macOS",
};
/// Where the agents asides types into run.
const AGENT_TERMINALS: &str = if cfg!(target_os = "macos") {
    "Terminal, iTerm, Ghostty, WezTerm, Diri, or tmux in any terminal"
} else {
    "any terminal"
};

/// The agents asides types into, said shortly: "Claude Code, Codex, Cursor CLI and 19 more".
fn agents_named() -> String {
    let named = [AgentKind::Claude, AgentKind::Codex, AgentKind::Cursor];
    format!(
        "{}, {}, {} or one of {} more",
        named[0].name(),
        named[1].name(),
        named[2].name(),
        AgentKind::ALL.len() - named.len()
    )
}
/// Where asides' mark is while it runs.
const STATUS_PLACE: &str = match () {
    _ if cfg!(windows) => "the notification area",
    _ if cfg!(target_os = "linux") => "the background",
    _ => "the menu bar",
};
/// This computer, as its owner calls it.
const THIS_COMPUTER: &str = match () {
    _ if cfg!(windows) => "this PC",
    _ if cfg!(target_os = "linux") => "this computer",
    _ => "this Mac",
};
/// Where the system's settings are.
const SETTINGS_APP: &str = match () {
    _ if cfg!(target_os = "macos") => "System Settings",
    _ if cfg!(target_os = "linux") => "the Guide",
    _ => "Settings",
};
/// What the system calls letting asides see the screen.
const SCREEN_PERMISSION: &str = if cfg!(target_os = "linux") { "Screenshots" } else { "Screen Recording" };

/// Whether Linux's desktop asks before asides' first screenshot, with this window in front (GNOME on
/// Wayland), so setup shows a button for it.
fn screen_question() -> bool {
    #[cfg(target_os = "linux")]
    return asides_core::portal::asks_for_screenshots();
    #[cfg(not(target_os = "linux"))]
    false
}

/// What shows a file where it is.
const SHOW_IN_FILES: &str = match () {
    _ if cfg!(windows) => "Show in Explorer",
    _ if cfg!(target_os = "linux") => "Show in Files",
    _ => "Show in Finder",
};

/// An icon on a quiet square.
fn tile(t: Theme, glyph: &str) -> impl IntoElement + use<> {
    div()
        .flex_none()
        .size(px(28.))
        .rounded(px(Radius::ROW))
        .bg(t.control_hover)
        .flex()
        .items_center()
        .justify_center()
        .child(icon(glyph, 15., t.secondary))
}

/// "English, more accurate" (the catalog's label without its size).
fn model_name(m: &ModelSpec) -> String {
    m.label.split(" (").next().unwrap_or(m.label).to_string()
}

fn model_note(m: &ModelSpec) -> &'static str {
    if m.english { "Transcribes English only." } else { "Transcribes any language it hears." }
}

/// Where an aside last went, for the list: its icon, its text, and whether it failed.
fn delivered(aside: &Aside) -> (&'static str, String, bool) {
    match aside.last_delivery() {
        Some(d) if d.error.is_none() => ("send", format!("Sent to {}", d.to), false),
        Some(d) => ("close", format!("Not sent to {}", d.to), true),
        None => ("clock", "Only saved in History".into(), false),
    }
}

/// What an aside says, piece by piece, as History shows it.
#[derive(Debug, PartialEq)]
enum Piece {
    /// Where the user was: the app, and its window and page.
    Place {
        app: String,
        window: Option<String>,
        page: Option<String>,
    },
    /// What was said, with the pins' numbers (`[2]`) where they were placed.
    Said(String),
    Image(String),
    /// A pin: its number, what it's on, and its details (label, value).
    Pin {
        number: u32,
        title: String,
        fields: Vec<(String, String)>,
    },
    /// How it was measured (label, value), and what.
    Measured {
        fields: Vec<(String, String)>,
        items: Vec<String>,
    },
}

fn plain(text: &str) -> String {
    text.replace("**", "").replace('`', "")
}

/// `**Label:** value` (or `**Measured** in pt`), as (label, value).
fn field_of(line: &str) -> Option<(String, String)> {
    let (label, value) = line.trim().strip_prefix("**")?.split_once("**")?;
    Some((label.trim_end_matches(':').to_string(), plain(value.trim())))
}

/// `Safari ("Settings — Shop", http://localhost:3000)`: the app, the window, the page.
fn place_of(text: &str) -> Piece {
    let (app, rest) = text.split_once(" (").map_or((text, ""), |(app, rest)| (app, rest.trim_end_matches(')')));
    let (window, page) = match rest.strip_prefix('"').and_then(|r| r.split_once('"')) {
        Some((window, page)) => (Some(window.to_string()), page.trim_start_matches(", ").to_string()),
        None => (None, rest.to_string()),
    };
    Piece::Place { app: app.to_string(), window, page: (!page.is_empty()).then_some(page) }
}

/// An aside's message, in pieces.
fn pieces(parts: Vec<Part>) -> Vec<Piece> {
    let mut pieces = Vec::new();
    for part in parts {
        let text = match part {
            Part::Image(path) => {
                pieces.push(Piece::Image(path));
                continue;
            }
            Part::Text(text) => text,
        };
        for block in text.split("\n\n").map(str::trim).filter(|b| !b.is_empty()) {
            let lines: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            if let Some(number) = asides_core::markdown::pin_number(block) {
                let head = lines[0].trim_start_matches("### ");
                let title = head.split_once(". ").map_or(head, |(_, title)| title);
                let fields = lines[1..].iter().filter_map(|l| field_of(l)).collect();
                pieces.push(Piece::Pin { number, title: plain(title), fields });
            } else if lines.iter().all(|l| l.starts_with("- ")) {
                let items = lines.iter().map(|l| plain(&l[2..])).collect();
                match pieces.last_mut() {
                    Some(Piece::Measured { items: list, .. }) => list.extend(items),
                    _ => pieces.push(Piece::Measured { fields: Vec::new(), items }),
                }
            } else if lines.iter().all(|l| field_of(l).is_some()) {
                let mut fields = Vec::new();
                for line in lines {
                    match line.strip_prefix(asides_core::inspect::PLACE) {
                        Some(place) => pieces.push(place_of(place)),
                        None => fields.extend(field_of(line)),
                    }
                }
                if !fields.is_empty() {
                    pieces.push(Piece::Measured { fields, items: Vec::new() });
                }
            } else {
                pieces.push(Piece::Said(plain(&lines.join(" "))));
            }
        }
    }
    pieces
}

/// A pin's color: as on its screenshot, else its type's, else an element's.
fn pin_color(aside: &Aside, number: u32, fields: &[(String, String)]) -> Hsla {
    let kept = aside.record.pins.iter().find(|p| p.number == number);
    let intent = fields.iter().find(|(l, _)| l == "Intent").and_then(|(_, v)| intent_named(v));
    let value = match (kept, intent) {
        (Some(pin), _) => style::rgb_hex(style::parse_color(&pin.color)),
        (None, Some(intent)) => style::intent_color(intent),
        _ => style::ANNOTATION_BLUE,
    };
    hex(value, 1.0)
}

fn intent_named(name: &str) -> Option<Intent> {
    [Intent::Fix, Intent::Change, Intent::Question, Intent::Approve].into_iter().find(|i| i.as_str() == name)
}

/// An aside as History shows it: where it was, what was said with its pins' numbers, the
/// screenshots, each pin's card and what was measured.
fn aside_body(t: Theme, aside: &Aside, column: f32) -> Vec<AnyElement> {
    let pieces = pieces(aside.parts());
    let colors: HashMap<u32, Hsla> = pieces
        .iter()
        .filter_map(|p| match p {
            Piece::Pin { number, fields, .. } => Some((*number, pin_color(aside, *number, fields))),
            _ => None,
        })
        .collect();
    let mut body: Vec<AnyElement> = Vec::new();
    let mut pins: Vec<AnyElement> = Vec::new();
    let card = |children: Vec<AnyElement>| {
        div()
            .flex()
            .flex_col()
            .rounded(px(Radius::CARD))
            .border_1()
            .border_color(t.card_stroke)
            .bg(t.card)
            .children(children.into_iter().enumerate().map(|(i, row)| {
                div().flex().flex_col().when(i > 0, |d| d.border_t_1().border_color(t.hairline)).child(row)
            }))
            .into_any_element()
    };
    for piece in pieces {
        if !matches!(piece, Piece::Pin { .. }) && !pins.is_empty() {
            body.push(card(std::mem::take(&mut pins)));
        }
        match piece {
            Piece::Place { app, window, page } => body.push(card(vec![place(t, app, window, page)])),
            Piece::Said(text) => body.push(said(t, text, &colors)),
            Piece::Image(path) => body.push(screenshot(t, path, column)),
            Piece::Pin { number, title, fields } => {
                let color = colors.get(&number).copied().unwrap_or(hex(style::ANNOTATION_BLUE, 1.0));
                pins.push(pin_card(t, number, title, fields, color));
            }
            Piece::Measured { fields, items } => {
                let rows = fields
                    .into_iter()
                    .map(|(label, value)| detail_row(t, label, value).into_any_element())
                    .chain(items.into_iter().map(|item| {
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(div().flex_none().pt(px(2.)).child(icon("measure", 13., t.tertiary)))
                            .child(div().flex_1().min_w_0().text_color(t.secondary).child(item))
                            .into_any_element()
                    }))
                    .collect::<Vec<_>>();
                body.push(card(vec![
                    div().flex().flex_col().gap(px(6.)).px(px(12.)).py(px(10.)).children(rows).into_any_element(),
                ]));
            }
        }
    }
    if !pins.is_empty() {
        body.push(card(pins));
    }
    body
}

/// Where the user was: the app, its window and the page, as a pin's details.
fn place(t: Theme, app: String, window: Option<String>, page: Option<String>) -> AnyElement {
    let rows = [Some(("App", app)), window.map(|w| ("Window", w)), page.map(|p| ("Page", short_address(&p)))];
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .px(px(12.))
        .py(px(10.))
        .children(rows.into_iter().flatten().map(|(label, value)| detail_row(t, label.into(), value)))
        .into_any_element()
}

/// A page's address without its scheme or last slash, cut short (GPUI's own "…" doesn't fit text to
/// a width it learns later).
fn short_address(url: &str) -> String {
    let url = url.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
    match url.chars().count() > 90 {
        true => format!("{}…", url.chars().take(89).collect::<String>()),
        false => url.to_string(),
    }
}

/// What was said, its pins' numbers in their colors.
fn said(t: Theme, text: String, colors: &HashMap<u32, Hsla>) -> AnyElement {
    let mut highlights = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find('[').map(|i| from + i) {
        let Some(close) = text[open..].find(']').map(|i| open + i) else { break };
        if let Some(color) = text[open + 1..close].parse::<u32>().ok().and_then(|n| colors.get(&n)) {
            let style =
                gpui::HighlightStyle { color: Some(*color), font_weight: Some(FontWeight::BOLD), ..Default::default() };
            highlights.push((open..close + 1, style));
        }
        from = close + 1;
    }
    div()
        .text_size(px(14.))
        .line_height(px(22.))
        .text_color(t.primary)
        .child(gpui::StyledText::new(text).with_highlights(highlights))
        .into_any_element()
}

/// A screenshot: as wide as the column, at most its own size (in points); as tall as that makes it.
fn screenshot(t: Theme, path: String, column: f32) -> AnyElement {
    let (w, h) = png_size(Path::new(&path)).unwrap_or((1120, 560));
    let width = (w as f32 / 2.).min(column);
    div()
        .w(px(width))
        .h(px(width * h as f32 / w.max(1) as f32))
        .rounded(px(Radius::CARD))
        .overflow_hidden()
        .border_1()
        .border_color(t.card_stroke)
        .child(img(ImageSource::from(PathBuf::from(path))).size_full())
        .into_any_element()
}

/// One pin: its number in its color and what it's on, its type, what was typed or said about it,
/// then where it is.
fn pin_card(t: Theme, number: u32, title: String, fields: Vec<(String, String)>, color: Hsla) -> AnyElement {
    let mut tags = Vec::new();
    let mut notes = Vec::new();
    let mut details = Vec::new();
    for (label, value) in fields {
        match label.as_str() {
            "Intent" | "Severity" => tags.push(value),
            "Feedback" | "Said" => notes.push((label, value)),
            // Where it goes first: it's what's asked.
            "Move to" => details.insert(0, (label, value)),
            _ => details.push((label, value)),
        }
    }
    let badge = div()
        .flex_none()
        .size(px(20.))
        .rounded_full()
        .bg(color)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(hex(0xffffff, 1.0))
        .child(number.to_string());
    // Its type with the type's dot (as on its card); its severity alone.
    let tag = |text: String| {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(7.))
            .py(px(1.))
            .rounded(px(Radius::CHIP))
            .bg(t.hover)
            .text_size(px(Type::META))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.secondary)
            .children(
                intent_named(&text).map(|i| div().size(px(7.)).rounded_full().bg(hex(style::intent_color(i), 1.0))),
            )
            .child(capitalized(&text))
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(12.))
        .py(px(10.))
        .child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(badge)
                .child(div().flex_1().min_w_0().pt(px(1.)).font_weight(FontWeight::SEMIBOLD).child(title))
                .children(tags.into_iter().map(tag)),
        )
        // What was typed, and said (the microphone under its number).
        .children(notes.into_iter().map(|(label, value)| {
            div()
                .w_full()
                .flex()
                .gap(px(10.))
                .text_color(t.primary)
                .child(
                    div()
                        .flex_none()
                        .w(px(20.))
                        .pt(px(3.))
                        .flex()
                        .justify_center()
                        .when(label == "Said", |d| d.child(icon("mic", 12., t.tertiary))),
                )
                .child(div().flex_1().min_w_0().child(format!("“{value}”")))
        }))
        .when(!details.is_empty(), |d| {
            d.child(
                div()
                    .pl(px(30.))
                    .pt(px(2.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .children(details.into_iter().map(|(label, value)| detail_row(t, label, value))),
            )
        })
        .into_any_element()
}

/// A detail: its label in a column of its own, the value wrapping beside it.
fn detail_row(t: Theme, label: String, value: String) -> impl IntoElement {
    div()
        .flex()
        .gap(px(10.))
        .text_size(px(12.))
        .line_height(px(17.))
        .child(div().flex_none().w(px(92.)).text_color(t.tertiary).child(label))
        .child(div().flex_1().min_w_0().text_color(t.secondary).child(value))
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A PNG's size in pixels, from its header.
fn png_size(path: &Path) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut header = [0u8; 24];
    std::fs::File::open(path).ok()?.read_exact(&mut header).ok()?;
    let be = |at: usize| u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    (&header[..8] == b"\x89PNG\r\n\x1a\n").then(|| (be(16), be(20)))
}

fn history_time(ms: u64) -> String {
    Local.timestamp_millis_opt(ms as i64).single().map(|t| t.format("%H:%M").to_string()).unwrap_or_default()
}

/// A key as the window names it: an overlay action's (the shortest of its keys, as set in
/// `config`), or the shortcut (`open` and `send`, `live`); anything else as it is.
fn key_label_of(config: &Config, name: &str) -> String {
    match name {
        "open" | "send" => pretty_shortcut(&config.shortcuts.asides),
        "live" => pretty_shortcut(&config.shortcuts.freeze),
        _ => match config.measure.keys.get(name) {
            Some(keys) => keys::parse(keys)
                .iter()
                .map(Chord::label)
                .min_by_key(|label| label.chars().count())
                .unwrap_or_else(|| "none".into()),
            None => name.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_reads_what_it_wrote_and_older_files() {
        let placement = Placement {
            display: Some("37d8832a-2d66-02ca-b9f7-8f30a301b230".into()),
            x: 60.,
            y: 90.,
            width: 1000.,
            height: 640.,
            shown: Shown::Maximized,
        };
        let layout = Layout { sidebar: 240., list: 410., window: Some(placement) };
        let text = serde_json::to_string(&layout).unwrap();
        assert_eq!(serde_json::from_str::<Layout>(&text).unwrap(), layout);
        // Only the panels (before the window was kept), or nothing: the rest as at first.
        let panels: Layout = serde_json::from_str(r#"{"sidebar": 200}"#).unwrap();
        assert_eq!(panels, Layout { sidebar: 200., ..Layout::default() });
        let placed: Layout =
            serde_json::from_str(r#"{"window": {"display": null, "x": 1, "y": 2, "width": 3, "height": 4}}"#).unwrap();
        assert_eq!(placed.window.map(|p| p.shown), Some(Shown::Windowed));
    }

    #[test]
    fn a_window_off_its_display_is_not_where_it_was() {
        let (screen, size) = (size(px(1512.), px(945.)), size(px(1000.), px(640.)));
        let shows = |x: f32, y: f32| Placement::shows(point(px(x), px(y)), size, screen);
        assert!(shows(60., 90.));
        // Its title bar along the bottom, or a sliver at either side: still there.
        assert!(shows(-850., 900.) && shows(1400., 0.));
        if cfg!(target_os = "macos") {
            assert!(!shows(4000., 300.) && !shows(100., 940.) && !shows(100., -20.) && !shows(-950., 90.));
        }
    }
}
