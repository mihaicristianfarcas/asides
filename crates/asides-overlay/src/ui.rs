//! The overlay's windows: one per screen, borderless, above everything, showing the frozen screen
//! and what's on it, with the pill: the microphone, where the aside goes, send and close. The tools
//! (Annotate, the default; Measure, Draw, Shot) are on keys and in the right-click menu.
//!
//! `Overlay` holds the session (`asides_core::overlay::Session`) and everything around it; each
//! window's `ScreenView` draws its screen from it and feeds it the mouse and keyboard.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use asides_core::agents::AgentKind;
use asides_core::config::OverlayKeys;
use asides_core::helper::{ClipArea, Command, Event, Item, Spec, SpecScreen, Target};
use asides_core::inspect::{Annotation, Axis, Element, Intent, Measurement, PtRect, Said, Severity, Shape, num};
use asides_core::keys::{self, Chord, Mods};
use asides_core::measure::{Frame, Tolerance};
use asides_core::overlay::{MARKER, Part, Placed, Restore, Saved, Session, Tool, lookups, move_lookup};
use futures::StreamExt;
use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, Context, Corner, CursorStyle, DispatchPhase, Div, Entity, FocusHandle,
    Focusable, FontWeight, Hitbox, HitboxBehavior, Hsla, ImageSource, KeyDownEvent, KeyUpEvent, Modifiers,
    ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render,
    RenderImage, Rgba, ScrollHandle, SharedString, Stateful, Window, anchored, canvas, deferred, div, img, point,
    prelude::*, px, svg, transparent_black,
};

use crate::controls::{self, Fade, Glide, Note, Slot, Theme, fade_in};
use crate::export::{self, Exporter};
use crate::faces::{
    CLIP_TIP_HEIGHT, CLIP_TIP_WIDTH, ClipStop, Emphasis, PILL_GAP, Prim, agent_picker, agent_segment, agents_track,
    arrow_prims, button_face, card_button, card_camera, card_cluster, card_tool, choose_folder_content, clip_face,
    clip_tip_face, clip_tip_place, clip_tip_status, folder_content, glass_panel, group, help_face, icon, intent_dot,
    keys_sheet_face, label_at, list_hairline, list_heading, list_lines, list_panel, list_row_face, list_rows,
    marker_face, mic_face, new_session_row, paint, pill_row, pill_tint, sep, talk_face, target_name, tool_box,
    tool_face, tool_icon,
};
use crate::input::{self, TextInput};
use crate::{finish, glass, io, style};

const TOAST: Duration = Duration::from_millis(1600);
/// A recording about an annotation ended: shown as being transcribed this long at most, until the
/// app says it is (it doesn't for one too short to keep).
const AWAIT_TRANSCRIPT: Duration = Duration::from_millis(1500);
/// Esc pressed again within this closes without adding anything.
const CLOSE_AGAIN: Duration = Duration::from_millis(2500);
/// In a card, Space held this long talks about its annotation; shorter, it types a space.
const SPACE_HOLD: Duration = Duration::from_millis(300);
const NOTICE: Duration = Duration::from_millis(5000);
/// The pill's list, opened by pointing at where the aside goes, stays this long after the pointer
/// leaves the name and the list.
const LIST_LINGER: Duration = Duration::from_millis(200);
/// How long the pointer rests on `?` or where the aside goes before its sheet opens on hover
/// (clicking opens at once; sweeping across the pill to another button doesn't flash them open).
const HOVER_OPEN: Duration = Duration::from_millis(160);
/// The clock running this often in a second is a spin (something changing each time it runs, so it
/// runs again at once): the log says so. Pointer moves and keys wake it a few hundred times at most.
const SPIN: u32 = 1000;
/// Tab held moves to the next session this often, slower than keys repeat: each name can be read.
const TARGET_REPEAT: Duration = Duration::from_millis(240);
pub(crate) const CARD_WIDTH: f64 = 440.0;
/// The card's trash button, touching the microphone.
const TRASH_WIDTH: f64 = 28.0;
/// How much wider a card is with its camera (a clip of its pin's area), touching its tools.
pub(crate) const CAMERA_WIDTH: f64 = 28.0;
/// The tooltip of a clip of a pin's area: the lines its field grows to.
const CLIP_TIP_LINES: usize = 3;
/// The card opens above its annotation when there's less than this below it.
const CARD_ROOM: f64 = 240.0;
const MENU_WIDTH: f64 = 260.0;
/// The pill's place, unless the user moved it: this far below the menu bar, in the middle.
pub const PILL_TOP: f64 = 10.0;

/// A screen's window: where it is and what part of the screen it shows (all of it, unless
/// windowed for development).
pub struct ScreenWindow {
    pub handle: Option<AnyWindowHandle>,
    pub focus: Option<FocusHandle>,
    /// The screen it's on (AppKit's coordinates).
    pub screen: PtRect,
    /// The screen point at the window's top-left corner.
    pub offset: (f64, f64),
    pub size: (f64, f64),
    /// AppKit's window number, for screenshots of it (development).
    pub number: isize,
    /// Its view, for development replays.
    pub view: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cmd {
    Tool(Tool),
    HoldH,
    HoldV,
    GuideH,
    GuideV,
    TolUp,
    TolDown,
    TolHigh,
    Units,
    CopyDims,
    CopyImage,
    CopyMarkdown,
    Undo,
    Redo,
    Clear,
    Hide,
    Restore,
    Help,
    Mic,
    Target,
    Sessions,
    Done,
    DoneWhole,
    Restart,
    Live,
    Clip,
    Close,
}

/// The overlay's keys, parsed.
pub(crate) struct Keys {
    list: Vec<(Vec<Chord>, Cmd)>,
    pub(crate) talk: Vec<Chord>,
}

impl Keys {
    pub(crate) fn new(k: &OverlayKeys) -> Keys {
        let p = keys::parse;
        Keys {
            list: vec![
                (p(&k.measure), Cmd::Tool(Tool::Measure)),
                (p(&k.annotate), Cmd::Tool(Tool::Annotate)),
                (p(&k.draw), Cmd::Tool(Tool::Draw)),
                (p(&k.shot), Cmd::Tool(Tool::Shot)),
                (p(&k.guide_horizontal), Cmd::GuideH),
                (p(&k.guide_vertical), Cmd::GuideV),
                (p(&k.hold_horizontal), Cmd::HoldH),
                (p(&k.hold_vertical), Cmd::HoldV),
                (p(&k.tolerance_up), Cmd::TolUp),
                (p(&k.tolerance_down), Cmd::TolDown),
                (p(&k.tolerance_high), Cmd::TolHigh),
                (p(&k.units), Cmd::Units),
                (p(&k.copy_markdown), Cmd::CopyMarkdown),
                (p(&k.copy_dimensions), Cmd::CopyDims),
                (p(&k.copy_image), Cmd::CopyImage),
                (p(&k.undo), Cmd::Undo),
                (p(&k.redo), Cmd::Redo),
                (p(&k.clear), Cmd::Clear),
                (p(&k.hide), Cmd::Hide),
                (p(&k.restore), Cmd::Restore),
                (p(&k.help), Cmd::Help),
                (p(&k.mic), Cmd::Mic),
                (p(&k.target), Cmd::Target),
                (p(&k.sessions), Cmd::Sessions),
                (p(&k.done_whole_screen), Cmd::DoneWhole),
                (p(&k.done), Cmd::Done),
                (p(&k.restart), Cmd::Restart),
                (p(&k.live), Cmd::Live),
                (p(&k.clip), Cmd::Clip),
                (p(&k.close), Cmd::Close),
            ],
            talk: p(&k.talk),
        }
    }

    fn command(&self, key: &str, mods: Mods) -> Option<Cmd> {
        self.list.iter().find(|(chords, _)| keys::matches(chords, key, mods)).map(|(_, c)| *c)
    }

    pub(crate) fn label(&self, cmd: Cmd) -> String {
        self.list.iter().find(|(_, c)| *c == cmd).map(|(chords, _)| keys::label(chords)).unwrap_or_default()
    }
}

struct Card {
    screen: usize,
    index: usize,
    number: u32,
    /// The annotation's key: what's recorded while the card is open is about it.
    key: u32,
    input: Entity<TextInput>,
    intent: Option<Intent>,
    severity: Option<Severity>,
}

/// A clip of a pin's area, recording (or about to): the pin (its key), and what the user
/// types about it in the tooltip beside the area (`ClipTipView`): the pin's feedback, as its card left
/// it. Its freeze is kept once the clip ends, with what was typed (`keep_last`).
struct ClipNote {
    key: u32,
    input: Entity<TextInput>,
}

impl ClipNote {
    /// What's typed in the tooltip, as its pin's feedback in `session` (the freeze the pin is on).
    fn put_in(&self, session: &mut Session, cx: &App) {
        let text = self.input.read(cx).text();
        let found = session.screens.iter().enumerate().find_map(|(screen, s)| {
            let index = s.annotations.iter().position(|a| a.key == self.key)?;
            let a = &s.annotations[index];
            Some((screen, index, a.intent, a.severity))
        });
        if let Some((screen, index, intent, severity)) = found {
            session.set_feedback(screen, index, &text, intent, severity);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum MenuItem {
    Cmd(Cmd),
    Tool(Tool),
    RemoveAnnotation(usize),
    ClipOf(usize),
    RemoveHeld(usize),
    AnnotateHeld(usize),
    AnnotateHere,
    ShotOfHeld(usize),
    EditAnnotation(usize),
}

struct Menu {
    screen: usize,
    at: (f64, f64),
    items: Vec<(String, String, MenuItem)>,
    /// The row under the pointer (a glass pill behind it).
    hovered: Option<usize>,
}

/// An annotation whose element the app is looking up.
#[derive(Clone, Copy, Debug)]
struct Lookup {
    screen: usize,
    index: usize,
    number: u32,
    part: Part,
}

/// How loud what the microphone hears is (0 to 1), as the pill shows it: from where it was when
/// the app last said (every 50 ms), easing toward what it said, quickly up and gently down.
#[derive(Clone, Copy)]
struct Level {
    from: f32,
    to: f32,
    at: Instant,
}

impl Default for Level {
    fn default() -> Level {
        Level { from: 0.0, to: 0.0, at: Instant::now() }
    }
}

impl Level {
    fn now(&self) -> f32 {
        let tau = if self.to > self.from { 0.05 } else { 0.2 };
        self.to + (self.from - self.to) * (-self.at.elapsed().as_secs_f32() / tau).exp()
    }

    fn set(&mut self, to: f32) {
        *self = Level { from: self.now(), to, at: Instant::now() };
    }

    fn settled(&self) -> bool {
        (self.now() - self.to).abs() < 0.002
    }
}

/// A freeze's work, for the aside: drawing its images takes a moment, done once the live screen
/// shows.
struct Keeping {
    session: Session,
    frames: Vec<Arc<Frame>>,
    exporter: Option<Exporter>,
    shots: Vec<(f32, String)>,
    /// Which freeze it was, when (seconds into the session), and the screen under the pointer.
    freeze: usize,
    frozen_at: f32,
    screen: usize,
}

pub struct Overlay {
    pub session: Session,
    spec: Spec,
    keys: Keys,
    accent: u32,
    /// The colors of the pill, its list and the surfaces on the frozen screens: the asides window's,
    /// in the system's appearance (`set_theme`).
    pub theme: Theme,
    images: Vec<Arc<RenderImage>>,
    /// Each frozen screen, small and blurred: the glass of what's drawn on it.
    backdrops: Vec<Arc<glass::Backdrop>>,
    /// The parts of them drawn under surfaces (by screen and part), as images.
    glass: glass::Pieces,
    frames: Vec<Arc<Frame>>,
    exporter: Option<Exporter>,
    pub windows: Vec<ScreenWindow>,
    dir: PathBuf,
    opened: Instant,
    card: Option<Card>,
    menu: Option<Menu>,
    /// A short message by the pill, and until when. It waits for the pill to be drawn as it is now
    /// (`toast_waits`), and its window to fit it: placed under the pill as it was, it jumped. The
    /// one shown (`toast_shown`) stays until then, and the new one takes its place.
    pub toast: Option<(SharedString, Instant)>,
    pub toast_waits: bool,
    pub toast_shown: Option<SharedString>,
    /// When the next session was last chosen by key (`TARGET_REPEAT`).
    target_switched: Option<Instant>,
    /// The pill's window is asked to follow the pill at once (`windows::follow_now`).
    pub following: bool,
    /// `windows::follow_now` is drawing the pill right now: don't schedule another animation step
    /// from inside that draw (let `request_animation_frame` pace it to the display).
    pub drawing_follow: bool,
    /// On the pill, where the aside goes (Tab, the list) and the tool (none for Annotate, or
    /// live; the gap before it included): their widths ease to what they show, the pill's with
    /// them. Each step shows as the pill's window follows (`take_next`), which takes the pill's
    /// width as it's drawn: drawn first in the old window, a longer name was cut off for a frame,
    /// and the glass showed past a shorter one.
    pub label: Slot<SharedString>,
    pub badge: Slot<Tool>,
    /// The toast and the name of the button under the pointer, by the pill (`ScreenView::notes`),
    /// as drawn: fading in and out, their widths easing as they say something else.
    pub notes: [Option<Note<SharedString>>; 4],
    /// The keys under the pill: shown (`?`, its button, the first freeze), or while the pointer is
    /// on its button; fading in and out.
    help: bool,
    help_hover: bool,
    /// Pointer resting on `?` (`"help"`) or where the aside goes (`"target"`), waiting `HOVER_OPEN`
    /// before opening its sheet on hover.
    hover_open: Option<(&'static str, Instant)>,
    pub keys_sheet: Fade,
    /// Where the aside goes, and whether the user picked it (the app's choice no longer applies).
    target: Option<Target>,
    chose_target: bool,
    /// The pill's list of sessions: open, or fading in or out.
    pub list: Fade,
    /// It opened as the pointer came onto where the aside goes (not clicked): it closes once the
    /// pointer leaves that and the list (since when it's away).
    list_hovered: bool,
    /// The row the arrows are on (of `list_choices`), lit as the pointer lights one.
    list_lit: Option<usize>,
    /// The arrows just lit a row: it's scrolled into view as it's drawn.
    list_reveal: bool,
    list_left_at: Option<Instant>,
    /// Where its rows are scrolled to (its bar), past `LIST_ROWS_HEIGHT`.
    list_scroll: ScrollHandle,
    /// The agent a new session starts (the list's segmented control or dropdown).
    new_agent: AgentKind,
    /// The new-session agent dropdown (when too many agents are installed for a single row).
    agent_menu: Fade,
    /// Which item is lit inside the agent dropdown (hover or arrows).
    agent_lit: Option<usize>,
    /// Where the agent dropdown button was last drawn, to anchor its floating menu.
    agent_picker_bounds: Option<Bounds<Pixels>>,
    /// Choose Folder… was clicked (the clock opens the panel, after the click), or its panel shows.
    pub folder_asked: bool,
    pub folder_panel: bool,
    /// The app was asked to download the speech model.
    asked_model: bool,
    /// Seconds recorded when the app last said so, and when it did.
    recording: Option<(f32, Instant)>,
    /// How loud what the microphone hears is, as the pill's microphone fills.
    level: Level,
    /// The annotation that recording is about (started from its card).
    recording_for: Option<u32>,
    /// Recordings about annotations being transcribed: (annotation key, take).
    transcribing: Vec<(u32, u64)>,
    /// A recording about this annotation just ended, and when (until the app says it's being
    /// transcribed): the card shows it as such, without a gap.
    awaiting: Option<(u32, Instant)>,
    shown_seconds: u32,
    pending: HashMap<u64, Lookup>,
    next_id: u64,
    talking: bool,
    /// A toolbar button's name while the pointer is on it.
    hint: Option<(&'static str, SharedString)>,
    /// The toolbar button under the pointer, as GPUI last said (pressed, its name goes; it stays).
    pointing: Option<&'static str>,
    /// The pointer left the pill from a button: GPUI is to hear where it is (`windows::sync`).
    pub left_pill: bool,
    /// The same for a clip's tooltip (`Overlay::left_pill`).
    pub left_clip_tip: bool,
    /// The card's dot under the pointer, named above the card.
    card_tip: Option<SharedString>,
    /// Screenshots taken: when, and the file in the session directory.
    shots: Vec<(f32, String)>,
    shot_count: usize,
    commands: Receiver<Command>,
    done: bool,
    /// Over the live screen: only the pill shows, and the user's apps take the mouse and the
    /// keyboard. Frozen, the screens show under it, and take them.
    pub live: bool,
    /// The app was asked to freeze the screens, and the tool to pick then.
    freezing: Option<Option<Tool>>,
    /// A clip is being recorded (seconds so far, and when the app said so), and one asked for while
    /// frozen: it starts once the live screen shows. Of a pin's area (its card's camera), which.
    clip: Option<(f32, Instant)>,
    clip_wanted: bool,
    clip_area: Option<ClipArea>,
    /// The outline's strips around a pin's area while a clip of it records (their views), and the
    /// area they're around now (`windows::sync_outline`).
    pub outline: Vec<usize>,
    pub outline_at: Option<PtRect>,
    /// While a clip of a pin's area records, its note (`ClipNote`), and the tooltip beside the area:
    /// its window (its view), where it shows now and how big it was drawn (`windows::sync_clip_tip`),
    /// the name of what the pointer is on in it, and the clip's seconds as shown.
    clip_note: Option<ClipNote>,
    pub clip_tip: Option<usize>,
    pub clip_tip_at: Option<PtRect>,
    clip_tip_size: Option<(f64, f64)>,
    clip_tip_hint: Option<SharedString>,
    shown_clip_seconds: u32,
    /// Its field was clicked (`Some(true)`: the window takes the keyboard), or Return or Esc pressed
    /// there (`Some(false)`: it gives it back), for the clock to do; and whether it has it, taken from
    /// which app.
    pub clip_tip_keys: Option<bool>,
    pub clip_tip_typing: bool,
    pub clip_tip_front: Option<i32>,
    /// Over the live screen, the notes' window (its view, `NotesView`), and where it shows now
    /// (`windows::sync_notes`).
    pub notes_window: Option<usize>,
    pub notes_at: Option<PtRect>,
    /// The window of the note under a clip's tooltip, and where it is (`clip_notes`).
    pub clip_notes_window: Option<usize>,
    pub clip_notes_at: Option<PtRect>,
    /// The pill's window, frozen and live, and the screen it's on.
    pub toolbar_window: Option<ScreenWindow>,
    pub toolbar_screen: usize,
    /// Which windows show: the pill's alone (`Some(true)`, live) or over the screens' (`Some(false)`).
    pub shown: Option<bool>,
    /// Where the user put the pill (its top middle, as a fraction of the screen).
    pub toolbar_at: Option<(f64, f64)>,
    /// In the pill's window, as last drawn: the pill with its list, the pill, the list. Its window
    /// fits them, and macOS blurs what's behind the pill and the list (`windows::follow_toolbar`):
    /// the shapes it last did, with the window's size.
    pub toolbar_bounds: Option<Bounds<Pixels>>,
    pub pill_bounds: Option<Bounds<Pixels>>,
    pub list_bounds: Option<Bounds<Pixels>>,
    /// Where the aside goes, on the pill: pointed at, the list opens.
    pub target_bounds: Option<Bounds<Pixels>>,
    pub keys_bounds: Option<Bounds<Pixels>>,
    pub glass_shapes: Option<(crate::windows::Shapes, (f64, f64))>,
    /// How much of the list and of the keys showed then (fading, the glass behind them fades too).
    pub glass_fades: (f32, f32),
    /// Where the pill is: its screen, and its frame there (points from the screen's top left), for
    /// what goes with it on the frozen screen (`ScreenView::notes`).
    pub pill_rect: Option<(usize, PtRect)>,
    /// Which way the list opens: to the pill's left (near the screen's right edge) and above it
    /// (near the bottom).
    pub list_left: bool,
    pub list_up: bool,
    /// The pill is hidden with the rest (`Cmd::Hide`).
    pub pill_hidden: bool,
    /// The pill being moved: where it was grabbed, from its top-left corner; and let go (macOS may
    /// still say the button's down as the mouse-up comes).
    pub moving_toolbar: Option<(f64, f64)>,
    pub let_go: bool,
    /// The keys still to show, the first time a screen freezes.
    tips: bool,
    /// Space down in a card: since when, and whether it's talking yet (`SPACE_HOLD`).
    space_hold: Option<(Instant, bool)>,
    /// Something was said in the session (there's something to lose by closing it).
    talked: bool,
    /// Esc pressed once, with something to lose: when.
    close_armed: Option<Instant>,
    /// What earlier freezes add to the aside, and how many there were.
    kept: Vec<Item>,
    freezes: usize,
    /// When the screens last froze, in seconds into the session: where its screenshots go.
    frozen_at: f32,
    /// The last freeze, still to be kept (`Keeping`).
    keeping: Option<Keeping>,
    /// The last freeze's guides and held measurements, for next time.
    saved: Saved,
    /// The app the user was in when the screens froze, for the keyboard to go back to.
    pub previous_app: Option<i32>,
    /// The last freeze's screens, to drop from the windows once the new ones are drawn.
    pub stale_images: Vec<Arc<RenderImage>>,
    /// The part of each screen the Dock and the menu bar leave (AppKit's coordinates), measured
    /// over the live screen: the toolbar sits as high above the Dock, frozen or live, and the frozen
    /// screens give way once they're back (`windows::Handoff`).
    pub visible: Vec<PtRect>,
    /// The frozen screens are giving way (to the live screen, or closing): the system goes back to
    /// the app the user was in first.
    pub handoff: Option<crate::windows::Handoff>,
    /// Done or closed while frozen: the overlay quits once it has handed the system back.
    pub closing: bool,
    /// The frozen screens just showed: the system is the overlay's once they're on screen (taken
    /// at once, the menu bar hid a frame before they covered it), and since when.
    pub taking_over: Option<Instant>,
    /// Windows opened for the screens and the pill before the session (`windows::Spare`).
    pub spares: Vec<crate::windows::Spare>,
    pub spare_toolbar: Option<crate::windows::Spare>,
}

impl Overlay {
    pub fn new(spec: Spec, frames: Vec<Frame>, dir: PathBuf, commands: Receiver<Command>, theme: Theme) -> Overlay {
        // The session's pixels: shared, a screen's are tens of megabytes.
        let frames: Vec<Arc<Frame>> = frames.into_iter().map(Arc::new).collect();
        let screens = spec.screens.iter().zip(&frames).map(|(s, f)| Session::from_spec(s, f.clone())).collect();
        let mut session = Session::new(screens, Tolerance(spec.tolerance.min(100)), spec.units);
        // A click pins what's under it; Measure is a key away.
        session.tool = Tool::Annotate;
        // Opened over the live screen, there are no frozen screens yet.
        session.cursor = pointer(&spec).filter(|_| !spec.live);
        let images = frames.iter().map(|f| render_image(f)).collect();
        let backdrops = frames.iter().map(|f| Arc::new(glass::Backdrop::of(f))).collect();
        let visible = visible_frames(&spec.screens);
        let accent = style::rgb_hex(style::parse_color(&spec.color));
        let recording = spec.recording.map(|s| (s, Instant::now()));
        Overlay {
            session,
            keys: Keys::new(&spec.keys),
            accent,
            theme,
            images,
            backdrops,
            glass: glass::Pieces::default(),
            frames,
            exporter: None,
            windows: Vec::new(),
            dir,
            opened: Instant::now(),
            card: None,
            menu: None,
            toast: None,
            toast_waits: false,
            toast_shown: None,
            target_switched: None,
            following: false,
            drawing_follow: false,
            label: Slot::new(spec.targets.label(spec.targets.chosen.as_ref()).into()),
            badge: Slot::empty(),
            notes: [None, None, None, None],
            help: spec.tips && !spec.live,
            help_hover: false,
            hover_open: None,
            keys_sheet: Fade::default(),
            target: spec.targets.chosen.clone(),
            chose_target: false,
            list: Fade::default(),
            list_hovered: false,
            list_lit: None,
            list_reveal: false,
            list_left_at: None,
            list_scroll: ScrollHandle::new(),
            folder_asked: false,
            folder_panel: false,
            new_agent: spec.targets.agents.first().copied().unwrap_or(AgentKind::Claude),
            agent_menu: Fade::default(),
            agent_lit: None,
            agent_picker_bounds: None,
            asked_model: false,
            recording,
            level: Level::default(),
            recording_for: None,
            transcribing: Vec::new(),
            awaiting: None,
            shown_seconds: 0,
            pending: HashMap::new(),
            next_id: 1,
            talking: false,
            hint: None,
            pointing: None,
            left_pill: false,
            left_clip_tip: false,
            card_tip: None,
            shots: Vec::new(),
            shot_count: 0,
            commands,
            done: false,
            live: spec.live,
            freezing: None,
            clip: None,
            clip_wanted: false,
            clip_area: None,
            outline: Vec::new(),
            outline_at: None,
            clip_note: None,
            clip_tip: None,
            clip_tip_at: None,
            clip_tip_size: None,
            clip_tip_hint: None,
            shown_clip_seconds: 0,
            clip_tip_keys: None,
            clip_tip_typing: false,
            clip_tip_front: None,
            notes_window: None,
            notes_at: None,
            clip_notes_window: None,
            clip_notes_at: None,
            toolbar_window: None,
            toolbar_screen: 0,
            shown: None,
            toolbar_at: spec.pill_at,
            toolbar_bounds: None,
            pill_bounds: None,
            list_bounds: None,
            target_bounds: None,
            keys_bounds: None,
            glass_shapes: None,
            glass_fades: (0.0, 0.0),
            pill_rect: None,
            list_left: false,
            list_up: false,
            pill_hidden: false,
            moving_toolbar: None,
            let_go: false,
            tips: spec.tips && spec.live,
            space_hold: None,
            talked: spec.recording.is_some(),
            close_armed: None,
            kept: Vec::new(),
            freezes: 0,
            frozen_at: 0.0,
            keeping: None,
            saved: Saved::default(),
            previous_app: None,
            stale_images: Vec::new(),
            visible,
            handoff: None,
            closing: false,
            taking_over: None,
            spares: Vec::new(),
            spare_toolbar: None,
            spec,
        }
    }

    pub fn spec(&self) -> &Spec {
        &self.spec
    }

    // --- Live and frozen ---

    /// Freezes the screens to work on them (the app captures them), picking `tool` then.
    pub fn freeze(&mut self, tool: Option<Tool>) {
        if !self.live {
            if let Some(tool) = tool {
                self.session.set_tool(tool);
            }
            return;
        }
        if self.freezing.is_none() {
            io::emit(&Event::Freeze);
        }
        self.freezing = Some(tool.or(self.freezing.flatten()));
        // The app ends a clip as the screens freeze.
        self.clip_wanted = false;
        if self.clip.is_none() {
            self.clip_area = None;
        }
    }

    /// The pill's record button, or its key: a clip of what the app in front shows from now on
    /// (frozen, the screen goes live first), or the end of the one being recorded.
    fn clip(&mut self, cx: &mut Context<Self>) {
        if !self.spec.clips || self.done {
            return;
        }
        if self.clip.is_some() || self.clip_wanted {
            self.clip_wanted = false;
            return io::emit(&Event::Clip { on: false, area: None });
        }
        self.clip_area = None;
        if self.live && self.shown == Some(true) {
            return io::emit(&Event::Clip { on: true, area: None });
        }
        // Once the frozen screens are gone and the user's app is in front again (`live_shown`):
        // their leaving isn't what happened.
        self.clip_wanted = true;
        self.go_live(cx);
    }

    /// A pin's card's camera (or `⌘K` in it): the screen goes live, and a clip records only what
    /// shows in the pin's part of it (`clip_area_of`).
    fn clip_of(&mut self, screen: usize, index: usize, cx: &mut Context<Self>) {
        if !self.spec.clips || self.done || self.recording_clip() {
            return;
        }
        let Some(area) = self.clip_area_of(screen, index) else { return };
        self.clip_area = Some(area);
        self.clip_wanted = true;
        self.go_live(cx);
        // Beside the area, what happens there: the pin's feedback, as its card (put away now) left it.
        let comment = self.pin(area.annotation).map(|a| a.comment.clone()).unwrap_or_default();
        let theme = self.theme;
        let input = cx.new(|cx| {
            let mut input = TextInput::note(&comment, "What happens here?", cx);
            input.look = card_look(theme);
            input.max_lines = CLIP_TIP_LINES;
            input
        });
        (self.clip_tip_size, self.clip_tip_hint, self.clip_tip_keys) = (None, None, None);
        self.notes[NOTE_CLIP] = None;
        self.clip_note = Some(ClipNote { key: area.annotation, input });
    }

    /// Pin `key`: on the frozen screen, or on the freeze still to be kept.
    fn pin(&self, key: u32) -> Option<&Annotation> {
        fn on(session: &Session, key: u32) -> Option<&Annotation> {
            session.screens.iter().flat_map(|s| &s.annotations).find(|a| a.key == key)
        }
        on(&self.session, key).or_else(|| self.keeping.as_ref().and_then(|k| on(&k.session, key)))
    }

    /// Where the tooltip goes beside the pin's area while a clip of it records, live (AppKit's
    /// coordinates; `clip_tip_place`), as big as it was last drawn.
    pub fn clip_tip_wanted(&self) -> Option<PtRect> {
        // In a development window too: it's where its part of the screen is.
        if !self.live || self.shown != Some(true) || self.closing || self.done || self.clip.is_none() {
            return None;
        }
        let key = self.clip_note.as_ref()?.key;
        let area = self.clip_area.filter(|a| a.annotation == key)?;
        let s = self.spec.screens.iter().find(|s| s.display == area.display)?;
        let size = self
            .clip_tip_size
            .unwrap_or((CLIP_TIP_WIDTH + 2.0 * TOOLBAR_MARGIN, CLIP_TIP_HEIGHT + 2.0 * TOOLBAR_MARGIN));
        let (x, y) = (area.rect.x - s.origin.0, area.rect.y - s.origin.1);
        let local = PtRect::new(x, y, area.rect.width, area.rect.height);
        let at = clip_tip_place(local, (s.frame.width, s.frame.height), s.menu_bar, size);
        Some(PtRect::new(s.frame.x + at.x, s.frame.y + s.frame.height - at.y - at.height, at.width, at.height))
    }

    /// Over the live screen, where the window of the note under the tooltip of a clip of a pin's area
    /// goes (AppKit's coordinates), as long as it shows or fades, and whether it's under the tooltip
    /// (above it when the tooltip is above the area, away from it): as wide as notes may be, in the
    /// tooltip's middle, on its screen.
    pub fn clip_notes(&self) -> Option<(PtRect, bool)> {
        let window = self.clip_tip_wanted()?;
        if self.notes_wanted()[NOTE_CLIP].is_none() && self.notes[NOTE_CLIP].is_none() {
            return None;
        }
        // The tooltip as drawn, inside its window's margin: the note as far from it as the card's.
        let m = TOOLBAR_MARGIN;
        let tip = PtRect::new(window.x + m, window.y + m, window.width - 2.0 * m, window.height - 2.0 * m);
        let area = self.outline_wanted()?;
        let below = tip.y < area.y;
        let f = self.spec.screens.iter().find(|s| self.clip_area.is_some_and(|a| a.display == s.display))?.frame;
        let x = (tip.x + tip.width / 2.0 - NOTES_WIDTH / 2.0).clamp(f.x, (f.x + f.width - NOTES_WIDTH).max(f.x));
        let y = match below {
            true => tip.y - NOTES_GAP - NOTES_HEIGHT,
            false => tip.y + tip.height + NOTES_GAP,
        };
        Some((PtRect::new(x, y, NOTES_WIDTH, NOTES_HEIGHT), below))
    }

    /// The tooltip, just drawn (`bounds`, in its window): its window fits it, at once.
    fn drawn_clip_tip(&mut self, bounds: Bounds<Pixels>) {
        let p = |v: Pixels| (f64::from(f32::from(v)) + 2.0 * TOOLBAR_MARGIN).ceil();
        let size = Some((p(bounds.size.width), p(bounds.size.height)));
        if self.clip_tip_size != size {
            self.clip_tip_size = size;
            wake_clock();
        }
    }

    /// The tooltip's Stop (`freeze`: and freeze the screen again): the clip ends, and is in the aside.
    fn stop_clip_tip(&mut self, freeze: bool, cx: &mut Context<Self>) {
        self.clip_tip_hint = None;
        match freeze {
            // The app ends the clip as the screens freeze.
            true => self.freeze(None),
            false if self.recording_clip() => self.clip(cx),
            false => {}
        }
    }

    /// The tooltip's Discard: the clip is thrown away, and the screens are frozen again on the freeze
    /// it was asked from, as they were (what was typed in the tooltip in its pin), without freezing
    /// anew.
    fn discard_clip(&mut self, cx: &App) {
        if self.done || !self.live || self.clip_note.is_none() {
            return;
        }
        let Some(mut k) = self.keeping.take() else { return };
        if let Some(note) = self.clip_note.take() {
            note.put_in(&mut k.session, cx);
        }
        io::emit(&Event::Back);
        (self.clip_wanted, self.clip_area, self.clip_tip_hint) = (false, None, None);
        self.session = k.session;
        self.frames = k.frames;
        self.exporter = k.exporter;
        self.shots = k.shots;
        (self.freezes, self.frozen_at) = (k.freeze, k.frozen_at);
        self.live = false;
        wake_clock();
    }

    /// The tooltip's microphone: what's said is about the pin whose area is recorded.
    fn clip_tip_talk(&mut self, down: bool) {
        if down && !self.talking && self.needs_model() {
            return;
        }
        let Some(key) = self.clip_note.as_ref().map(|n| n.key) else { return };
        if down != self.talking {
            self.talking = down;
            io::emit(&Event::Talk { down, annotation: Some(key) });
        }
    }

    /// A clip of a pin's area records, or is about to: its tooltip says what happens there.
    pub fn describing_clip(&self) -> bool {
        self.clip_note.is_some()
    }

    /// The app was asked to freeze the screens.
    pub fn freezing(&self) -> bool {
        self.freezing.is_some()
    }

    /// The clip's seconds so far.
    fn clip_seconds(&self) -> Option<u32> {
        self.clip.map(|(s, at)| (s + at.elapsed().as_secs_f32()) as u32)
    }

    /// A pin's part of the screen, for a clip of it (`ClipArea::of`).
    fn clip_area_of(&self, screen: usize, index: usize) -> Option<ClipArea> {
        ClipArea::of(self.session.screens.get(screen)?.annotations.get(index)?, self.spec.screens.get(screen)?)
    }

    /// The live screen shows, the frozen ones gone: a clip asked for while frozen starts.
    pub fn live_shown(&mut self) {
        if std::mem::take(&mut self.clip_wanted) {
            io::emit(&Event::Clip { on: true, area: self.clip_area });
        }
    }

    /// Where the outline goes: around the pin's area while a clip of it records, live (AppKit's
    /// coordinates).
    pub fn outline_wanted(&self) -> Option<PtRect> {
        // In a development window too: it's where its part of the screen is.
        if !self.live || self.clip.is_none() {
            return None;
        }
        let area = self.clip_area?;
        let s = self.spec.screens.iter().find(|s| s.display == area.display)?;
        let (x, top) = (s.frame.x + area.rect.x - s.origin.0, area.rect.y - s.origin.1);
        Some(PtRect::new(x, s.frame.y + s.frame.height - top - area.rect.height, area.rect.width, area.rect.height))
    }

    /// The number of the pin whose area the clip being recorded is of, if it's of one.
    fn clip_pin(&self) -> Option<u32> {
        let key = self.clip_area?.annotation;
        self.session.screens.iter().flat_map(|s| &s.annotations).find(|a| a.key == key).map(|a| a.number)
    }

    /// A clip is being recorded, or about to be.
    fn recording_clip(&self) -> bool {
        self.clip.is_some() || self.clip_wanted
    }

    /// The screens, frozen: the work goes on on them, numbered on from the last freeze.
    fn frozen(&mut self, screens: Vec<SpecScreen>, cx: &App) {
        self.keep_last(cx);
        let tool = self.freezing.take().flatten();
        let mut frames = Vec::new();
        for s in &screens {
            match io::pixels(&self.dir, s) {
                Ok(frame) => frames.push(Arc::new(frame)),
                Err(_) => return self.notice("Could not freeze the screen."),
            }
        }
        let states = screens.iter().zip(&frames).map(|(s, f)| Session::from_spec(s, f.clone())).collect();
        self.session = self.session.refrozen(states);
        if let Some(tool) = tool {
            self.session.set_tool(tool);
        }
        let images = frames.iter().map(|f| render_image(f)).collect();
        self.stale_images.extend(std::mem::replace(&mut self.images, images));
        self.backdrops = frames.iter().map(|f| Arc::new(glass::Backdrop::of(f))).collect();
        self.stale_images.extend(self.glass.clear());
        self.frames = frames;
        self.exporter = None;
        // Over the live screen still: the Dock is where the user keeps it.
        self.visible = visible_frames(&screens);
        self.spec.screens = screens;
        // Measure's lines start where the pointer is, not where it was when the screen last froze.
        self.session.cursor = pointer(&self.spec);
        self.live = false;
        self.frozen_at = self.elapsed();
        self.help = std::mem::take(&mut self.tips);
        self.hint = None;
    }

    /// Back to the live screen: what was done on the frozen one goes in the aside, in order (once
    /// the live screen shows: `keep_last`).
    fn go_live(&mut self, cx: &mut Context<Self>) {
        if self.live || self.done {
            return;
        }
        self.put_card_away(cx);
        (self.menu, self.help, self.hint) = (None, false, None);
        self.keeping = Some(self.this_freeze());
        self.live = true;
        io::emit(&Event::Live);
    }

    /// This freeze's work, taken to be kept.
    fn this_freeze(&mut self) -> Keeping {
        let keeping = Keeping {
            session: self.session.clone(),
            frames: std::mem::take(&mut self.frames),
            exporter: self.exporter.take(),
            shots: std::mem::take(&mut self.shots),
            freeze: self.freezes,
            frozen_at: self.frozen_at,
            screen: self.cursor_screen(),
        };
        self.saved = keeping.session.saved();
        self.freezes += 1;
        keeping
    }

    /// The last freeze, kept for the aside if it isn't yet: what the tooltip of a clip of one of its
    /// pins' areas says goes in that pin first (its feedback, as the card's field would).
    pub fn keep_last(&mut self, cx: &App) {
        if let Some(note) = self.clip_note.take()
            && let Some(k) = &mut self.keeping
        {
            note.put_in(&mut k.session, cx);
        }
        if let Some(keeping) = self.keeping.take()
            && let Err(err) = self.keep(keeping, false)
        {
            eprintln!("could not keep the frozen screen: {err:#}");
        }
    }

    /// What was done on a freeze, kept for the aside: only that, unless `whole`, all of the screen
    /// (even with nothing on it).
    fn keep(&mut self, k: Keeping, whole: bool) -> anyhow::Result<()> {
        if k.session.inspections().is_empty() && k.shots.is_empty() && !whole {
            return Ok(());
        }
        let exporter = k.exporter.unwrap_or_else(|| {
            let frames: Vec<&Frame> = k.frames.iter().map(|f| &**f).collect();
            Exporter::new(&frames, style::parse_color(&self.spec.color))
        });
        let freeze = (k.freeze, k.frozen_at);
        let items = finish::items(&k.session, &exporter, &self.spec, &self.dir, whole, &k.shots, k.screen, freeze)?;
        self.kept.extend(items);
        Ok(())
    }

    /// The pill, pressed at `at` (in its window) anywhere but its buttons: it follows the pointer
    /// until let go (`windows::follow_toolbar`), its buttons and names quiet meanwhile.
    fn grab_toolbar(&mut self, at: Point<Pixels>) {
        let origin = self.pill_bounds.map_or(at, |b| b.origin);
        self.moving_toolbar = Some((f64::from(f32::from(at.x - origin.x)), f64::from(f32::from(at.y - origin.y))));
        (self.let_go, self.hint, self.hover_open) = (false, None, None);
    }

    /// Opens or closes the pill's list, fading.
    pub fn show_list(&mut self, open: bool) {
        self.hover_open = None;
        self.list.set(open);
        if !open {
            self.agent_menu.set(false);
            (self.list_hovered, self.list_left_at, self.list_lit, self.list_reveal, self.agent_lit) =
                (false, None, None, false, None);
        }
    }

    /// The list's key: it opens (staying until it's closed), the arrows on where the aside goes; or
    /// it closes.
    fn list_by_key(&mut self) {
        if self.list.is_open() {
            return self.show_list(false);
        }
        self.show_list(true);
        let current = self.target.clone().map(Pick::Target);
        self.list_lit = Some(self.list_choices().iter().position(|p| Some(p) == current.as_ref()).unwrap_or(0));
        self.list_reveal = true;
    }

    /// What the pill's list offers, in its order: the sessions asides can type into, a new session
    /// in each folder (with the agent picked) and Choose Folder…, and History only.
    fn list_choices(&self) -> Vec<Pick> {
        let targets = &self.spec.targets;
        let mut picks: Vec<Pick> = targets
            .sessions
            .iter()
            .filter(|s| s.unreachable.is_none())
            .map(|s| Pick::Target(Target::Session { id: s.id.clone() }))
            .collect();
        if !targets.agents.is_empty() {
            let agent = self.new_agent;
            picks.extend(self.list_folders().into_iter().map(|(dir, _)| Pick::Target(Target::New { agent, dir })));
            if !self.folder_panel {
                picks.push(Pick::ChooseFolder);
            }
        }
        picks.push(Pick::Target(Target::History));
        picks
    }

    /// The folders the list starts a new session in (their paths and names): one chosen in the
    /// panel leads, as it isn't among the app's.
    fn list_folders(&self) -> Vec<(PathBuf, String)> {
        let folders = &self.spec.targets.folders;
        let picked = match &self.target {
            Some(Target::New { dir, .. }) if !folders.iter().any(|f| &f.path == dir) => Some(dir.clone()),
            _ => None,
        };
        picked
            .iter()
            .map(|dir| (dir.clone(), dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
            .chain(folders.iter().map(|f| (f.path.clone(), f.name.clone())))
            .take(LIST_FOLDERS)
            .collect()
    }

    /// A row of the list picked (clicked, or Return on it).
    fn pick(&mut self, pick: Pick) {
        match pick {
            Pick::Target(target) => self.choose_target(target),
            Pick::ChooseFolder => {
                self.show_list(false);
                self.folder_asked = true;
            }
        }
    }

    /// The list open: the arrows go through its rows (← and → through the agents a new session
    /// starts), Return picks the one they're on, Escape closes it. Whether `key` was the list's.
    fn list_key(&mut self, key: &str, mods: Mods) -> bool {
        if mods != Mods::default() {
            return false;
        }
        if self.agent_menu.is_open() {
            let agents = &self.spec.targets.agents;
            match key {
                "up" | "down" | "home" | "end" => {
                    self.agent_lit = controls::step(key, self.agent_lit, agents.len(), false);
                }
                "enter" => {
                    if let Some(&agent) = self.agent_lit.and_then(|i| agents.get(i)) {
                        self.new_agent = agent;
                    }
                    self.agent_menu.set(false);
                    self.agent_lit = None;
                }
                "escape" => {
                    self.agent_menu.set(false);
                    self.agent_lit = None;
                }
                _ => return false,
            }
            return true;
        }
        let choices = self.list_choices();
        match key {
            "up" | "down" | "home" | "end" => {
                self.list_lit = controls::step(key, self.list_lit, choices.len(), false);
                // On the first row, the heading above it shows too.
                match self.list_lit {
                    Some(0) => self.list_scroll.set_offset(point(px(0.), px(0.))),
                    _ => self.list_reveal = true,
                }
            }
            "left" | "right" => {
                let agents = &self.spec.targets.agents;
                let Some(at) = agents.iter().position(|&a| a == self.new_agent) else { return true };
                let to =
                    if key == "left" { at.checked_sub(1).unwrap_or(agents.len() - 1) } else { (at + 1) % agents.len() };
                self.new_agent = agents[to];
            }
            "enter" => match self.list_lit.and_then(|i| choices.get(i).cloned()) {
                Some(pick) => self.pick(pick),
                None => self.show_list(false),
            },
            "escape" => self.show_list(false),
            _ => return false,
        }
        true
    }

    /// The pointer came onto where the aside goes: the list opens, as the keys do on `?`, until the
    /// pointer leaves it (`tick`). A click then keeps it open.
    fn hover_list(&mut self) {
        if !self.list.is_open() && self.moving_toolbar.is_none() {
            self.show_list(true);
            (self.list_hovered, self.help_hover) = (true, false);
        }
    }

    /// Where the aside goes, clicked: the list opened by pointing stays; otherwise it opens or
    /// closes.
    fn click_list(&mut self) {
        self.hover_open = None;
        match self.list_hovered {
            true => (self.list_hovered, self.list_left_at) = (false, None),
            false => self.show_list(!self.list.is_open()),
        }
    }

    /// The keys under the pill, as `help` and `help_hover` say (not over its list): whether that
    /// changed.
    fn show_keys(&mut self) -> bool {
        let open = (self.help || self.help_hover) && !self.list.is_open() && !self.pill_hidden;
        let changed = open != self.keys_sheet.is_open();
        self.keys_sheet.set(open);
        changed
    }

    /// GPUI says the pointer is on the pill's button `id`, or left it (`pointing`).
    fn pointed(&mut self, id: &'static str, hovered: bool) {
        if hovered {
            self.pointing = Some(id);
        } else if self.pointing == Some(id) {
            self.pointing = None;
        }
    }

    /// The name of the pill's button `id` under the pointer, by the pill. Leaving a button clears
    /// only its own name (whichever of the two GPUI tells first): going straight to the next one, the
    /// name changes without a gap. A press clears it, as a tooltip goes.
    fn show_hint(&mut self, id: &'static str, name: SharedString, hovered: bool, cx: &mut Context<Self>) {
        self.pointed(id, hovered);
        if id == "target" {
            if hovered && self.moving_toolbar.is_none() {
                if !self.list.is_open() {
                    self.hover_open = Some(("target", Instant::now()));
                }
            } else if self.hover_open.is_some_and(|(who, _)| who == "target") {
                self.hover_open = None;
            }
            cx.notify();
            return;
        }
        if hovered && self.moving_toolbar.is_none() {
            self.hover_open = None;
            self.hint = Some((id, name));
            if self.list_hovered {
                self.show_list(false);
            }
        } else if self.hint.as_ref().is_some_and(|(shown, _)| *shown == id) {
            self.hint = None;
        }
        cx.notify();
    }

    /// The pill, just drawn (`bounds`, in its window): what goes with it waits for this.
    pub fn drawn_pill(&mut self, bounds: Bounds<Pixels>) {
        self.pill_bounds = Some(bounds);
    }

    /// The pill and what's under it, just drawn (`bounds`, in its window): whether its window must
    /// follow at once (`windows::follow_now`). A name or a tool to show, or their widths to ease,
    /// the pill or what's under it drawn at a size the window isn't, the list or the keys fading
    /// (the glass behind them fades too), or a toast waits.
    pub fn drawn_toolbar(&mut self, bounds: Bounds<Pixels>) -> bool {
        self.toolbar_bounds = Some(bounds);
        let p = |v: Pixels| f64::from(f32::from(v));
        let size = |v: Pixels| (p(v) + 2.0 * TOOLBAR_MARGIN).ceil();
        let fits = self.glass_shapes.as_ref().is_some_and(|(_, (w, h))| {
            (w - size(bounds.size.width)).abs() < 0.5 && (h - size(bounds.size.height)).abs() < 0.5
        });
        // Only macOS blurs glass shapes behind the fading list and keys sheet.
        let fading = cfg!(target_os = "macos") && (self.list.shown(), self.keys_sheet.shown()) != self.glass_fades;
        // Drawn by `follow_now` itself: let `ToolbarView`'s `request_animation_frame` pace the
        // next animation step instead of re-entering `follow_now` immediately (on platforms whose
        // `draw_now` doesn't wait for vsync, re-entering spins thousands of times a second).
        let animating = !self.drawing_follow && (self.pill_moving() || fading);
        (animating || !self.pill_fits() || !fits || self.toast_waits) && self.shown.is_some()
    }

    /// The tool whose name the pill shows: none for Annotate, or live.
    fn badge_wanted(&self) -> Option<Tool> {
        (!self.live && self.session.tool != Tool::Annotate).then_some(self.session.tool)
    }

    /// The name or the tool on the pill is still to change, or their widths to ease.
    pub fn pill_moving(&self) -> bool {
        self.label.moving(Some(&self.target_label())) || self.badge.moving(self.badge_wanted().as_ref())
    }

    /// The pill's screen's pixels to a point: the pill is drawn on them.
    pub fn pill_scale(&self) -> f32 {
        self.spec.screens.get(self.toolbar_screen).map_or(2.0, |s| s.screen.scale) as f32
    }

    /// Where the aside goes, as its name reads.
    fn target_label(&self) -> SharedString {
        self.spec.targets.label(self.target.as_ref()).into()
    }

    /// The name and the tool on the pill, a step on, show now, and the pill's width with them (for
    /// its window to take as it's drawn).
    pub fn take_next(&mut self, cx: &mut Context<Self>) -> Option<f64> {
        let (label, badge, scale) = (self.target_label(), self.badge_wanted(), self.pill_scale());
        let grew = [self.label.step(Some(&label), scale), self.badge.step(badge.as_ref(), scale)];
        if grew.iter().all(Option::is_none) {
            return None;
        }
        cx.notify();
        let drawn = self.pill_bounds.map(|b| f64::from(f32::from(b.size.width)))?;
        Some(drawn + grew.iter().flatten().map(|&g| f64::from(g)).sum::<f64>())
    }

    /// The pill's window fits the pill as last drawn, and what goes with it is placed for it.
    fn pill_fits(&self) -> bool {
        let p = |v: Pixels| f64::from(f32::from(v));
        match (self.pill_rect, self.pill_bounds) {
            (Some((_, r)), Some(b)) => {
                (r.width - p(b.size.width)).abs() < 0.5 && (r.height - p(b.size.height)).abs() < 0.5
            }
            _ => false,
        }
    }

    /// The moved pill, remembered for next time.
    pub fn placed_toolbar(&mut self) {
        io::emit(&Event::PillPlaced { at: self.toolbar_at });
    }

    /// The frozen screen `screen` under `bounds` (in a window `offset` points into it), blurred: the
    /// glass under a surface drawn on it. Its images stay while the surface stays put.
    pub fn glass_under(
        &mut self,
        screen: usize,
        (ox, oy): (f64, f64),
        bounds: Bounds<Pixels>,
    ) -> Option<Arc<RenderImage>> {
        let backdrop = self.backdrops.get(screen)?.clone();
        let scale = self.session.screens.get(screen)?.screen.scale;
        let p = |v: Pixels| f32::from(v) as f64;
        let (left, top) = (p(bounds.origin.x) + ox, p(bounds.origin.y) + oy);
        let (right, bottom) = (left + p(bounds.size.width), top + p(bounds.size.height));
        let cover = backdrop.cover([left * scale, top * scale, right * scale, bottom * scale]);
        Some(self.glass.get(screen, &backdrop, cover))
    }

    /// Screen `screen` starts drawing a frame: the glass its last one didn't draw goes.
    pub fn glass_frame(&mut self, screen: usize) {
        let gone = self.glass.next_frame(screen);
        self.stale_images.extend(gone);
    }

    pub fn start(&mut self) {
        self.opened = Instant::now();
    }

    fn elapsed(&self) -> f32 {
        self.opened.elapsed().as_secs_f32()
    }

    fn exporter(&mut self) -> &Exporter {
        if self.exporter.is_none() {
            let frames: Vec<&Frame> = self.frames.iter().map(|f| &**f).collect();
            self.exporter = Some(Exporter::new(&frames, style::parse_color(&self.spec.color)));
        }
        self.exporter.as_ref().unwrap()
    }

    fn cursor_screen(&self) -> usize {
        self.session.cursor.map_or(0, |c| c.0)
    }

    /// What the notes say (`NOTE_…`): by the pill, the toast and the name of the button under the
    /// pointer (unless the list or the keys are open where it would show); by the card and by a
    /// clip's tooltip, the name of their button under it.
    fn notes_wanted(&self) -> [Option<SharedString>; 4] {
        // Wait until the keys sheet and sessions list have fully faded out before showing a button
        // tip under the pill, so they never overlap in the same spot.
        let tip = (self.keys_sheet.shown() == 0.0 && self.list.shown() == 0.0)
            .then(|| self.hint.as_ref().map(|(_, name)| name.clone()))
            .flatten();
        let card = self.card.as_ref().and(self.card_tip.clone());
        let clip = self.clip_tip_wanted().and(self.clip_tip_hint.clone());
        [self.toast_shown.clone(), tip, card, clip]
    }

    /// The name of the card's button `name`, pointed at or left (`hovered`): leaving one clears only
    /// its own name, so going straight to the next, the note names it without fading (as the pill's).
    fn card_hint(&mut self, name: SharedString, hovered: bool) {
        if hovered {
            self.card_tip = Some(name);
        } else if self.card_tip.as_ref() == Some(&name) {
            self.card_tip = None;
        }
    }

    /// The pill (its screen, and where it is on it), for the notes by it. None while it moves
    /// (they'd trail behind it, in another window) or is drawn at a size its window isn't yet (they
    /// wait for it to fit, and a new toast for the pill to be drawn as it is now).
    fn notes_by(&self) -> Option<(usize, PtRect)> {
        self.pill_rect.filter(|_| self.moving_toolbar.is_none() && self.pill_fits())
    }

    /// Over the live screen, where the notes' window goes (AppKit's coordinates), as long as a note
    /// shows or fades: as wide as they may be, in the pill's middle, under it in the upper half of
    /// its screen and above it in the lower half, as on a frozen screen (`ScreenView::notes`). While
    /// the pill moves, it stays (its notes not drawn, `notes_by`) and follows it once it's let go.
    pub fn live_notes(&self) -> Option<PtRect> {
        if !self.live || self.shown != Some(true) || self.closing {
            return None;
        }
        if self.notes_wanted()[..2].iter().all(Option::is_none) && self.notes[..2].iter().all(Option::is_none) {
            return None;
        }
        let (index, pill) = self.pill_rect?;
        let f = self.spec.screens.get(index)?.frame;
        let x = pill.x + pill.width / 2.0 - NOTES_WIDTH / 2.0;
        let top = match notes_below(pill, f.height) {
            true => pill.y + pill.height + NOTES_GAP,
            false => pill.y - NOTES_GAP - NOTES_HEIGHT,
        };
        Some(PtRect::new(f.x + x, f.y + f.height - top - NOTES_HEIGHT, NOTES_WIDTH, NOTES_HEIGHT))
    }

    fn toast(&mut self, text: impl Into<SharedString>) {
        self.toast = Some((text.into(), Instant::now() + TOAST));
        self.toast_waits = true;
    }

    /// A message the user must read (an error from the app): it stays longer.
    pub fn notice(&mut self, text: impl Into<SharedString>) {
        self.toast = Some((text.into(), Instant::now() + NOTICE));
        self.toast_waits = true;
    }

    /// Without a speech model there's nothing to listen with: the app is asked to download one (the
    /// first time), and the user is told.
    fn needs_model(&mut self) -> bool {
        if self.spec.model.ready {
            return false;
        }
        if !std::mem::replace(&mut self.asked_model, true) {
            io::emit(&Event::DownloadModel);
        }
        let text = match self.spec.model.downloading {
            Some(p) => format!("Getting the voice model ready… {:.0}%", p * 100.0),
            None => format!("Downloading the voice model, {}…", self.spec.model.label),
        };
        self.notice(text);
        true
    }

    /// Where the aside goes now.
    fn choose_target(&mut self, target: Target) {
        self.target = Some(target.clone());
        self.chose_target = true;
        self.show_list(false);
        io::emit(&Event::Target { target });
    }

    /// Choose Folder… was clicked: where its panel opens (beside the latest folder). `None` unless
    /// it was just asked for, or while the panel shows.
    pub fn take_folder_request(&mut self) -> Option<PathBuf> {
        if !std::mem::take(&mut self.folder_asked) || self.folder_panel {
            return None;
        }
        self.folder_panel = true;
        let latest = self.spec.targets.folders.first().and_then(|f| f.path.parent().map(Path::to_path_buf));
        Some(latest.or_else(|| std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("/")))
    }

    /// The folder chosen in the panel (`None`: cancelled): a new session there, with the agent picked.
    pub fn folder_chosen(&mut self, dir: Option<PathBuf>) {
        self.folder_panel = false;
        if let Some(dir) = dir {
            self.choose_target(Target::New { agent: self.new_agent, dir });
        }
    }

    /// Tab: the next session the aside can go to.
    fn next_target(&mut self) {
        self.target_switched = Some(Instant::now());
        let next = self.spec.targets.next(self.target.as_ref());
        let label = self.spec.targets.label(Some(&next));
        self.choose_target(next);
        self.toast(format!("Sends to {label}"));
    }

    /// The pill's microphone: listening, or not (a model first, when there's none).
    fn mic(&mut self) {
        if self.needs_model() {
            return;
        }
        io::emit(&Event::Mic { on: !self.listening() });
    }

    /// The pill's microphone is on: what's said goes in the aside (not in one pin's card).
    fn listening(&self) -> bool {
        self.recording.is_some() && self.recording_for.is_none()
    }

    /// Measure's modifiers. With ⌃ down, they're part of one of asides' shortcuts (⌃⌥P, ⌃⌥Space),
    /// not for Measure: its lines don't change while it's pressed.
    fn set_modifiers(&mut self, m: &Modifiers) {
        let measure = !m.control;
        self.session.crosshair = m.shift && measure;
        self.session.snapping = !(m.secondary() && measure);
        self.session.alternate = m.alt && measure;
    }

    // --- Mouse ---

    fn mouse_down(
        &mut self,
        screen: usize,
        (x, y): (f64, f64),
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::native::debug(&format!("mouse down at {x},{y}"));
        // Live, the frozen screens are only still up while they give way: what's done is kept.
        if self.done || self.live {
            return;
        }
        self.session.clock = self.elapsed();
        self.set_modifiers(&e.modifiers);
        // A click away from a menu, the keys or the pill's list closes them, and only that.
        if self.menu.take().is_some() || self.help || self.list.is_open() {
            self.help = false;
            self.show_list(false);
            return cx.notify();
        }
        // Closing the card, the click goes on: to the next annotation, or whatever it's on. What
        // was said about this one is still being transcribed meanwhile, for it.
        if self.card.is_some() {
            self.close_card(window, cx);
        }
        // Control-click is a right-click.
        let right = e.button == MouseButton::Right || (e.button == MouseButton::Left && e.modifiers.control);
        if e.button != MouseButton::Left && e.button != MouseButton::Right {
            return;
        }
        self.session.mouse_down(screen, x, y, right);
        cx.notify();
    }

    fn mouse_move(&mut self, screen: usize, (x, y): (f64, f64), e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        self.set_modifiers(&e.modifiers);
        self.session.move_to(screen, x, y);
        cx.notify();
    }

    fn mouse_up(
        &mut self,
        screen: usize,
        (x, y): (f64, f64),
        e: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.done || self.live || self.session.drag.is_none() {
            return;
        }
        self.set_modifiers(&e.modifiers);
        let right = self.session.drag.as_ref().is_some_and(|d| !d.snap);
        let click = self.session.drag.as_ref().is_some_and(|d| d.is_click());
        if right && click {
            self.session.drag = None;
            self.open_menu(screen, x, y);
            return cx.notify();
        }
        if right && self.session.tool != Tool::Measure {
            // A right-drag only means something to Measure (an area as drawn).
            self.session.drag = None;
            return cx.notify();
        }
        let placed = self.session.mouse_up(screen, x, y, self.elapsed());
        self.placed(placed, window, cx);
        cx.notify();
    }

    fn placed(&mut self, placed: Placed, window: &mut Window, cx: &mut Context<Self>) {
        match placed {
            // A pin is enough: what the user says goes with it. A click on its number opens its card,
            // to type. With the microphone off, the user writes instead: the card opens at once.
            Placed::Annotation { screen, index } => {
                self.look_up(screen, index);
                if !self.listening() {
                    self.open_card(screen, index, window, cx);
                }
            }
            // A follow-up is a pin like any other: what's there now is looked up again, and where
            // it was moved to.
            Placed::Again { screen, index } => {
                self.look_up(screen, index);
                self.look_up_move(screen, index);
                if !self.listening() {
                    self.open_card(screen, index, window, cx);
                }
            }
            Placed::Edit { screen, index } => self.open_card(screen, index, window, cx),
            Placed::Moved { screen, index } => self.look_up_move(screen, index),
            Placed::Shot { screen, rect } => self.take_shot(screen, rect),
            Placed::Measurement { .. } | Placed::Nothing => {}
        }
    }

    /// Asks the app what a new annotation is on.
    fn look_up(&mut self, screen: usize, index: usize) {
        let Some(a) = self.session.screens[screen].annotations.get(index) else { return };
        let (ox, oy) = self.spec.screens[screen].origin;
        for (part, x, y) in lookups(a) {
            let id = self.next_id;
            self.next_id += 1;
            self.pending.insert(id, Lookup { screen, index, number: a.number, part });
            io::emit(&Event::Identify { id, x: ox + x, y: oy + y });
        }
    }

    /// Asks the app what's where a pin was moved to.
    fn look_up_move(&mut self, screen: usize, index: usize) {
        let Some(a) = self.session.screens[screen].annotations.get(index) else { return };
        let Some((x, y)) = move_lookup(a) else { return };
        let (ox, oy) = self.spec.screens[screen].origin;
        let id = self.next_id;
        self.next_id += 1;
        self.pending.insert(id, Lookup { screen, index, number: a.number, part: Part::Target });
        io::emit(&Event::Identify { id, x: ox + x, y: oy + y });
    }

    fn take_shot(&mut self, screen: usize, rect: PtRect) {
        let time = self.elapsed();
        let session = self.session.clone();
        // Full size on the clipboard; for the aside, no larger than the agent reads.
        let Some(png) = self.exporter().render(&session, screen, rect) else { return };
        let small = self.exporter().render_within(&session, screen, rect, export::ASIDE_MAX_SIDE);
        self.shot_count += 1;
        let name = format!("shot-{}.png", self.shot_count);
        if std::fs::write(self.dir.join(&name), small.as_deref().unwrap_or(&png)).is_ok() {
            self.shots.push((time, name));
        }
        export::copy_png(&png);
        io::emit(&Event::Copied);
        self.toast(format!("Screenshot copied ({} × {})", self.n(screen, rect.width), self.n(screen, rect.height)));
    }

    fn n(&self, screen: usize, v: f64) -> String {
        num(v, self.session.screens[screen].screen.scale, self.session.units)
    }

    // --- The context menu (right-click) ---

    fn open_menu(&mut self, screen: usize, x: f64, y: f64) {
        let k = |c: Cmd| self.keys.label(c);
        let mut items = Vec::new();
        let marker = self.session.marker_at(screen, x, y);
        if let Some(index) = marker {
            let number = self.session.screens[screen].annotations[index].number;
            items.push((format!("Edit Annotation {number}"), String::new(), MenuItem::EditAnnotation(index)));
            if self.spec.clips && self.clip_area_of(screen, index).is_some() {
                let key = format!("{}K", keys::COMMAND);
                items.push((format!("Record Annotation {number}'s Area"), key, MenuItem::ClipOf(index)));
            }
            items.push((format!("Remove Annotation {number}"), String::new(), MenuItem::RemoveAnnotation(index)));
        }
        // On a measured section, annotating means that section; elsewhere, what's under the pointer.
        match self.session.held_at(screen, x, y) {
            Some(index) => items.extend([
                ("Annotate This".to_string(), String::new(), MenuItem::AnnotateHeld(index)),
                ("Screenshot of This".into(), String::new(), MenuItem::ShotOfHeld(index)),
                ("Remove This Measurement".into(), String::new(), MenuItem::RemoveHeld(index)),
            ]),
            None if marker.is_none() => items.push(("Annotate Here".into(), String::new(), MenuItem::AnnotateHere)),
            None => {}
        }
        items.extend([
            ("Add Horizontal Guide".to_string(), k(Cmd::GuideH), MenuItem::Cmd(Cmd::GuideH)),
            ("Add Vertical Guide".into(), k(Cmd::GuideV), MenuItem::Cmd(Cmd::GuideV)),
            ("Hold Horizontal Distance".into(), k(Cmd::HoldH), MenuItem::Cmd(Cmd::HoldH)),
            ("Hold Vertical Distance".into(), k(Cmd::HoldV), MenuItem::Cmd(Cmd::HoldV)),
            ("Take a Screenshot".into(), k(Cmd::Tool(Tool::Shot)), MenuItem::Tool(Tool::Shot)),
            ("Copy as Markdown".into(), k(Cmd::CopyMarkdown), MenuItem::Cmd(Cmd::CopyMarkdown)),
        ]);
        self.menu = Some(Menu { screen, at: (x, y), items, hovered: None });
    }

    fn menu_item(&mut self, item: MenuItem, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else { return };
        let (screen, (x, y)) = (menu.screen, menu.at);
        self.session.clock = self.elapsed();
        // Guides and holds go where the menu was opened.
        self.session.move_to(screen, x, y);
        match item {
            MenuItem::Cmd(cmd) => self.command(cmd, window, cx),
            MenuItem::Tool(tool) => self.session.set_tool(tool),
            MenuItem::RemoveAnnotation(index) => self.session.remove_annotation(screen, index),
            MenuItem::ClipOf(index) => self.clip_of(screen, index, cx),
            MenuItem::RemoveHeld(index) => self.session.remove_held(screen, index),
            MenuItem::EditAnnotation(index) => self.open_card(screen, index, window, cx),
            MenuItem::ShotOfHeld(index) => self.shot_of_held(screen, index),
            MenuItem::AnnotateHeld(index) => {
                let placed = self.session.annotate_held(screen, index, self.elapsed());
                self.placed(placed, window, cx);
            }
            MenuItem::AnnotateHere => {
                let placed = self.session.annotate_at(screen, x, y, self.elapsed());
                self.placed(placed, window, cx);
            }
        }
        cx.notify();
    }

    fn shot_of_held(&mut self, screen: usize, index: usize) {
        let padding = self.spec.padding.clamp(0.0, 24.0);
        if let Placed::Shot { screen, rect } = self.session.shot_of_held(screen, index, padding, self.elapsed()) {
            self.take_shot(screen, rect);
        }
    }

    /// The system's appearance changed: the pill and the surfaces follow, the card's text too.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        if let Some(card) = &self.card {
            card.input.update(cx, |input, _| input.look = card_look(theme));
        }
        cx.notify();
    }

    // --- The card (an annotation's feedback) ---

    fn open_card(&mut self, screen: usize, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.session.screens[screen].annotations.get(index) else { return };
        let (comment, number, key, intent, severity) = (a.comment.clone(), a.number, a.key, a.intent, a.severity);
        let theme = self.theme;
        let input = cx.new(|cx| {
            let mut input = TextInput::note(&comment, "What should change?", cx);
            input.look = card_look(theme);
            input
        });
        // The card opens where the click was: `window` is that screen's.
        window.focus(&input.read(cx).focus_handle(cx));
        self.card = Some(Card { screen, index, number, key, input, intent, severity });
    }

    /// Closes the card, keeping what was typed; the annotation stays, and a click on its number
    /// opens the card again. A recording for it ends with it.
    fn close_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(screen) = self.put_card_away(cx) else { return };
        if let Some(focus) = self.windows.get(screen).and_then(|w| w.focus.clone()) {
            window.focus(&focus);
        }
    }

    /// The card closed (see `close_card`); the screen it was on.
    fn put_card_away(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let card = self.card.take()?;
        // Its note goes with it (the next card's comes in).
        (self.card_tip, self.notes[NOTE_CARD]) = (None, None);
        let still_there =
            self.session.screens[card.screen].annotations.get(card.index).is_some_and(|a| a.number == card.number);
        if still_there {
            let text = card.input.read(cx).text();
            self.session.set_feedback(card.screen, card.index, &text, card.intent, card.severity);
        }
        if self.recording.is_some() && self.recording_for == Some(card.key) {
            io::emit(&Event::Stop);
            // Stopped: the next annotation's card opens right away.
            (self.talking, self.recording, self.recording_for) = (false, None, None);
        }
        Some(card.screen)
    }

    /// Annotation `key`: on the frozen screen, or on the freeze still to be kept (a clip of its area
    /// recording: what's said about it from the tooltip goes in it).
    fn annotation(&mut self, key: u32) -> Option<&mut Annotation> {
        let kept = self.keeping.as_mut().map(|k| &mut k.session);
        std::iter::once(&mut self.session)
            .chain(kept)
            .flat_map(|session| session.screens.iter_mut())
            .flat_map(|s| s.annotations.iter_mut())
            .find(|a| a.key == key)
    }

    /// The card's trash: what was said about the annotation goes, to say it again; still being said,
    /// that recording goes too.
    fn unsay(&mut self, key: u32) {
        if let Some(a) = self.annotation(key) {
            a.said.clear();
        }
        self.transcribing.retain(|&(k, _)| k != key);
        self.awaiting = self.awaiting.filter(|&(k, _)| k != key);
        if self.recording_for == Some(key) {
            (self.talking, self.recording, self.recording_for) = (false, None, None);
        }
        io::emit(&Event::Unsay { annotation: key });
    }

    // --- Keys ---

    /// A key, on screen `screen`'s window.
    fn key_down(&mut self, screen: usize, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        crate::native::debug(&format!("key down {:?} card={}", e.keystroke, self.card.is_some()));
        if self.done || self.live {
            return;
        }
        let key = keys::normalize(&e.keystroke.key);
        let m = &e.keystroke.modifiers;
        let mods = Mods::of(m.platform, m.control, m.alt, m.shift);
        self.session.clock = self.elapsed();
        // ⌘1–⌘4: what the annotation asks for (the card's dots; with no card, the last one's).
        let intent = (mods.cmd && !m.shift && !m.alt)
            .then(|| key.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| Intent::ALL.get(i)))
            .flatten()
            .copied();
        if self.card.is_some() {
            // Space held talks about the annotation; tapped, it's a space (typed when it's let go,
            // or when the next key comes first).
            let plain = !m.platform && !m.alt && !m.control;
            if key == "space" && plain && (self.space_hold.is_some() || self.recording.is_none()) {
                if !e.is_held && self.space_hold.is_none() {
                    self.space_hold = Some((Instant::now(), false));
                    // Nothing shows yet: the clock only learns when it's long enough (`due`).
                    wake_clock();
                }
                cx.stop_propagation();
                return;
            }
            self.type_held_space(cx);
            let plain = !m.platform && !m.alt && !m.control;
            match (key.as_str(), intent) {
                ("escape", _) => self.close_card(window, cx),
                ("enter", _) if !m.shift => self.close_card(window, cx),
                // Tab and ⇧Tab: the next pin's card on this screen, or the one before.
                ("tab", _) if plain => self.next_card(m.shift, window, cx),
                // ⌘K: a clip of its pin's area (the card's camera).
                ("k", _) if mods.cmd && !m.shift && !m.alt => {
                    if let Some(card) = &self.card {
                        self.clip_of(card.screen, card.index, cx);
                    }
                }
                (_, Some(intent)) => self.choose_intent(intent),
                _ => return,
            }
            cx.stop_propagation();
            return cx.notify();
        }
        if let Some(intent) = intent {
            if let Some((number, now)) = self.session.set_last_intent(intent) {
                let now = now.map_or("no type", |i| capitalized(i.as_str()));
                self.toast(format!("Pin {number} ({now})"));
            }
            return cx.notify();
        }
        // The right-click menu: the arrows go through it, Return picks.
        if let Some(menu) = &mut self.menu
            && mods == Mods::default()
        {
            match key.as_str() {
                "up" | "down" | "home" | "end" => {
                    menu.hovered = controls::step(&key, menu.hovered, menu.items.len(), false);
                    return cx.notify();
                }
                "enter" => {
                    match menu.hovered.and_then(|i| menu.items.get(i)).map(|(.., item)| *item) {
                        Some(item) => self.menu_item(item, window, cx),
                        None => self.menu = None,
                    }
                    return cx.notify();
                }
                _ => {}
            }
        }
        if self.list.is_open() && self.list_key(&key, mods) {
            return cx.notify();
        }
        if key == "escape" && (self.menu.is_some() || self.help) {
            self.menu = None;
            self.help = false;
            return cx.notify();
        }
        // Space while dragging moves the area; otherwise it's the talk key.
        if key == "space" && self.session.drag.is_some() {
            self.session.moving = true;
            return;
        }
        if keys::matches(&self.keys.talk, &key, mods) {
            // Held while the microphone is off, it listens until it's let go.
            let listening = self.recording.is_some() && !self.talking;
            if !e.is_held && !self.talking && !listening && !self.needs_model() {
                self.talking = true;
                asides_core::log::write(format_args!("{} down, no card open: talking", keys::label(&self.keys.talk)));
                io::emit(&Event::Talk { down: true, annotation: None });
            }
            return cx.notify();
        }
        if let Some(delta) = arrow(&key) {
            let step = if m.shift { 10.0 } else { 1.0 / self.session.screens[self.cursor_screen()].screen.scale };
            self.session.nudge_guide(delta * step);
            return cx.notify();
        }
        if let Some(cmd) = self.keys.command(&key, mods) {
            let soon = self.target_switched.is_some_and(|at| at.elapsed() < TARGET_REPEAT);
            if cmd == Cmd::Target && e.is_held && soon {
                return;
            }
            // Held, a tool's key would put the tool down and pick it up again.
            if matches!(cmd, Cmd::Tool(_)) && e.is_held {
                return;
            }
            self.help = self.help && cmd == Cmd::Help;
            match cmd {
                Cmd::Close => self.close_by_key(cx),
                _ => self.command(cmd, window, cx),
            }
            return cx.notify();
        }
        // A pin's number: its card.
        if let Some(number) = key.parse::<u32>().ok().filter(|n| (1..=9).contains(n) && mods == Mods::default()) {
            self.open_numbered(screen, number, window, cx);
            cx.notify();
        }
    }

    /// Pin `number`'s card, when it's on `screen` (the window with the keyboard).
    fn open_numbered(&mut self, screen: usize, number: u32, window: &mut Window, cx: &mut Context<Self>) {
        let on = |s: usize| self.session.screens[s].annotations.iter().position(|a| a.number == number);
        if let Some(index) = on(screen) {
            return self.open_card(screen, index, window, cx);
        }
        if (0..self.session.screens.len()).any(|s| on(s).is_some()) {
            self.toast(format!("Pin {number} is on another screen: click its number there"));
        }
    }

    /// Tab in a card: the card of the next pin on its screen (`back`: the one before), the text
    /// typed in this one kept.
    fn next_card(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((screen, number)) = self.card.as_ref().map(|c| (c.screen, c.number)) else { return };
        let mut pins: Vec<(u32, usize)> =
            self.session.screens[screen].annotations.iter().enumerate().map(|(i, a)| (a.number, i)).collect();
        pins.sort_unstable();
        let Some(at) = pins.iter().position(|&(n, _)| n == number) else { return };
        let to = if back { (at + pins.len() - 1) % pins.len() } else { (at + 1) % pins.len() };
        if to == at {
            return;
        }
        self.put_card_away(cx);
        self.open_card(screen, pins[to].1, window, cx);
    }

    fn key_up(&mut self, e: &KeyUpEvent, cx: &mut Context<Self>) {
        let key = keys::normalize(&e.keystroke.key);
        if key == "space"
            && let Some((_, talking)) = self.space_hold
        {
            if talking {
                self.space_hold = None;
                self.talking = false;
                io::emit(&Event::Stop);
            } else {
                self.type_held_space(cx);
            }
            return cx.notify();
        }
        if key == "space" {
            self.session.moving = false;
        }
        if self.talking && self.keys.talk.iter().any(|c| c.key == key) {
            self.talking = false;
            io::emit(&Event::Talk { down: false, annotation: None });
        }
        cx.notify();
    }

    fn command(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        let s = &mut self.session;
        match cmd {
            Cmd::Tool(tool) => s.toggle_tool(tool),
            Cmd::HoldH => drop(s.hold_axis(Axis::X)),
            Cmd::HoldV => drop(s.hold_axis(Axis::Y)),
            // A horizontal guide is a line across, placed by its y.
            Cmd::GuideH => drop(s.add_guide(Axis::Y)),
            Cmd::GuideV => drop(s.add_guide(Axis::X)),
            Cmd::TolUp => s.raise_tolerance(),
            Cmd::TolDown => s.lower_tolerance(),
            Cmd::TolHigh => s.toggle_high_tolerance(),
            Cmd::Units => s.toggle_units(),
            Cmd::CopyDims => {
                if let Some(text) = s.dimensions() {
                    export::copy_text(&text);
                    io::emit(&Event::Copied);
                    self.toast(format!("Copied {text}"));
                }
            }
            Cmd::CopyImage => {
                let screen = self.cursor_screen();
                let crop = export::crop(&self.session, screen, self.spec.padding, false);
                let session = self.session.clone();
                if let Some(png) = self.exporter().render(&session, screen, crop) {
                    export::copy_png(&png);
                    io::emit(&Event::Copied);
                    self.toast("Image copied");
                }
            }
            Cmd::CopyMarkdown => {
                let text = self.session.markdown(self.spec.detail);
                if !text.is_empty() {
                    export::copy_text(&text);
                    io::emit(&Event::Copied);
                    self.toast("Markdown copied");
                }
            }
            // On a marker or a held measurement: that one; elsewhere, the last thing added.
            Cmd::Undo => match s.cursor {
                Some((screen, x, y)) if s.marker_at(screen, x, y).is_some() => {
                    let index = s.marker_at(screen, x, y).unwrap_or_default();
                    s.undo_annotation(screen, index);
                }
                Some((screen, x, y)) if s.tool == Tool::Measure && s.held_at(screen, x, y).is_some() => {
                    let index = s.held_at(screen, x, y).unwrap_or_default();
                    s.undo_held(screen, index);
                }
                _ => drop(s.undo()),
            },
            // What Undo took back, back as it was; named again if what it's on wasn't known yet.
            Cmd::Redo => match s.redo() {
                Some(Placed::Annotation { screen, index })
                    if s.screens[screen].annotations[index].element.is_none() =>
                {
                    self.look_up(screen, index)
                }
                Some(Placed::Moved { screen, index }) if s.screens[screen].annotations[index].target.is_none() => {
                    self.look_up_move(screen, index)
                }
                _ => {}
            },
            Cmd::Clear => {
                s.clear();
                self.shots.clear();
            }
            Cmd::Hide => s.hidden = !s.hidden,
            // R, then again: the last aside's pins go, and come back (`Session::press_restore`).
            Cmd::Restore => match self.session.press_restore(&self.spec.saved, &self.spec.earlier) {
                Restore::Back { pins: true, measured: true } => {
                    self.toast("The last pins, guides and measurements are back")
                }
                Restore::Back { pins: true, measured: false } | Restore::Showed(_) => {
                    self.toast("The last aside's pins are back: click one to follow up")
                }
                Restore::Back { pins: false, .. } => self.toast("Restored the last guides and measurements"),
                Restore::Hid(_) => self.toast(format!(
                    "The last aside's pins are hidden ({} shows them again)",
                    self.keys.label(Cmd::Restore)
                )),
                Restore::Nothing => {}
            },
            Cmd::Help => self.help = !self.help,
            Cmd::Mic => self.mic(),
            Cmd::Target => self.next_target(),
            Cmd::Sessions => self.list_by_key(),
            Cmd::Restart => self.restart(window),
            Cmd::Done => self.finish(false, window, cx),
            Cmd::DoneWhole => self.finish(true, window, cx),
            Cmd::Live => self.go_live(cx),
            Cmd::Clip => self.clip(cx),
            Cmd::Close => self.cancel(cx),
        }
    }

    /// A microphone: with the card open, what's said is about its annotation.
    fn talk_button(&mut self, down: bool) {
        if down && !self.talking && self.needs_model() {
            return;
        }
        if down != self.talking {
            self.talking = down;
            let annotation = self.card.as_ref().map(|c| c.key);
            io::emit(&Event::Talk { down, annotation });
        }
    }

    /// Space, down in a card but not held long enough to talk: a space after all.
    fn type_held_space(&mut self, cx: &mut Context<Self>) {
        if let Some((_, false)) = self.space_hold.take()
            && let Some(card) = &self.card
        {
            card.input.update(cx, |input, cx| input.insert(" ", cx));
        }
    }

    /// Space held in a card long enough: talking about its annotation until it's let go. Whether
    /// it started (what shows changes only then).
    fn space_talks(&mut self) -> bool {
        let Some((since, false)) = self.space_hold else { return false };
        let Some(key) = self.card.as_ref().map(|c| c.key) else { return false };
        if since.elapsed() < SPACE_HOLD || self.recording.is_some() || self.needs_model() {
            return false;
        }
        self.space_hold = Some((since, true));
        self.talking = true;
        asides_core::log::write(format_args!(
            "Space held {} ms in pin {key}'s card: talking",
            since.elapsed().as_millis()
        ));
        io::emit(&Event::Talk { down: true, annotation: Some(key) });
        true
    }

    /// The card's dots (⌘1–⌘4): a second click on the chosen one clears it.
    fn choose_intent(&mut self, intent: Intent) {
        if let Some(card) = &mut self.card {
            card.intent = if card.intent == Some(intent) { None } else { Some(intent) };
        }
    }

    // --- Finishing ---

    fn finish(&mut self, whole: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        self.close_card(window, cx);
        self.finish_now(whole, cx);
    }

    fn finish_now(&mut self, whole: bool, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        if let Some(card) = self.card.take() {
            let text = card.input.read(cx).text();
            self.session.set_feedback(card.screen, card.index, &text, card.intent, card.severity);
        }
        self.done = true;
        if self.talking {
            io::emit(&Event::Talk { down: false, annotation: None });
        }
        self.keep_last(cx);
        // Only what was done on the frozen screen: with nothing on it, what was said goes alone.
        let kept = match self.live {
            true => Ok(()),
            false => {
                let keeping = self.this_freeze();
                self.keep(keeping, whole)
            }
        };
        let outcome = finish::outcome(std::mem::take(&mut self.kept), self.saved.clone(), self.target.clone());
        match kept.and_then(|()| finish::write(&self.dir, &outcome)) {
            Ok(()) => io::emit(&Event::Finished),
            Err(err) => {
                eprintln!("could not write the result: {err:#}");
                io::emit(&Event::Cancelled { saved: self.saved_now() });
            }
        }
        self.quit(cx);
    }

    /// Closes the overlay; with the frozen screens up (still giving way too), once the system is
    /// back with the app the user was in (`windows::sync`), so it shows as it was, not as an app in
    /// the background.
    fn quit(&mut self, cx: &mut Context<Self>) {
        match self.shown == Some(false) {
            true => self.closing = true,
            false => cx.quit(),
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        self.done = true;
        if self.talking {
            io::emit(&Event::Talk { down: false, annotation: None });
        }
        io::emit(&Event::Cancelled { saved: self.saved_now() });
        self.quit(cx);
    }

    /// The pill's start over: what was pinned, measured, drawn and said on every freeze goes, and
    /// the session goes on from here, frozen or live (the app throws away what was said).
    fn restart(&mut self, window: &mut Window) {
        if self.done {
            return;
        }
        if let Some(card) = self.card.take()
            && let Some(focus) = self.windows.get(card.screen).and_then(|w| w.focus.clone())
        {
            window.focus(&focus);
        }
        self.session.start_over();
        self.shots.clear();
        self.kept.clear();
        self.keeping = None;
        self.clip_note = None;
        (self.transcribing, self.awaiting) = (Vec::new(), None);
        (self.talking, self.space_hold, self.talked, self.close_armed) = (false, None, false, None);
        io::emit(&Event::Restart);
        self.toast("Started over");
    }

    /// Esc: closes without adding anything, at once with nothing to lose, otherwise on a second
    /// press within `CLOSE_AGAIN`.
    fn close_by_key(&mut self, cx: &mut Context<Self>) {
        let armed = self.close_armed.is_some_and(|at| at.elapsed() < CLOSE_AGAIN);
        let work = !self.session.is_empty()
            || !self.kept.is_empty()
            || !self.shots.is_empty()
            || self.talked
            || self.recording.is_some();
        if armed || !work {
            return self.cancel(cx);
        }
        self.close_armed = Some(Instant::now());
        self.toast(format!("{} again closes without sending anything", self.keys.label(Cmd::Close)));
    }

    /// The guides and held measurements to restore next time: the frozen screen's, or the last's.
    fn saved_now(&self) -> Saved {
        if self.live { self.saved.clone() } else { self.session.saved() }
    }

    // --- The clock: the app's commands, toasts, the recording's time, the hover lookup ---

    pub fn tick(&mut self, cx: &mut Context<Self>) {
        crate::native::debug_focus();
        let mut changed = false;
        while let Ok(command) = self.commands.try_recv() {
            // How loud it is redraws only the pill (`Command::Level`).
            changed |= !matches!(command, Command::Level { .. });
            self.apply_command(command, cx);
        }
        if self.toast.as_ref().is_some_and(|(_, until)| Instant::now() > *until) {
            (self.toast, self.toast_shown) = (None, None);
            changed = true;
        }
        let seconds = self.recording.map_or(0, |(s, at)| (s + at.elapsed().as_secs_f32()) as u32);
        if seconds != self.shown_seconds {
            self.shown_seconds = seconds;
            changed = true;
        }
        // The tooltip's time, a second at a time.
        let clip = self.clip_seconds().filter(|_| self.clip_note.is_some()).unwrap_or(0);
        if clip != self.shown_clip_seconds {
            self.shown_clip_seconds = clip;
            changed = true;
        }
        // Only once it talks: a change each tick ran the clock again at once, thousands of times a
        // second while Space was down, and a tap's release waited behind it until it talked.
        changed |= self.space_talks();
        if self.awaiting.is_some_and(|(_, at)| at.elapsed() >= AWAIT_TRANSCRIPT) {
            self.awaiting = None;
            changed = true;
        }
        // GPUI isn't told when the pointer leaves the pill's window: the keys go with it, and the
        // list opened by pointing, a moment after. Left straight from a button, the button stayed
        // lit and its name up, until the pointer came back: GPUI is told where it is.
        if self.help_hover && !self.pointer_on_pill() {
            self.help_hover = false;
        }
        if self.pointing.is_some() && !self.pointer_on_pill() {
            (self.pointing, self.hint, self.hover_open, self.left_pill) = (None, None, None, true);
            changed = true;
        }
        if let Some((id, since)) = self.hover_open {
            if !self.pointer_on_pill() || self.moving_toolbar.is_some() {
                self.hover_open = None;
            } else if since.elapsed() >= HOVER_OPEN {
                self.hover_open = None;
                match id {
                    "help" => {
                        self.help_hover = true;
                        changed = true;
                    }
                    "target" => {
                        self.hover_list();
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        if self.list_hovered && self.list.is_open() {
            match self.pointer_on_list() {
                true => self.list_left_at = None,
                false => {
                    if self.list_left_at.get_or_insert_with(Instant::now).elapsed() >= LIST_LINGER {
                        self.show_list(false);
                        changed = true;
                    }
                }
            }
        }
        changed |= self.show_keys();
        // Nor when it leaves the tooltip's: the name of what it was on goes.
        if self.clip_tip_hint.is_some() && !self.pointer_on_clip_tip() {
            (self.clip_tip_hint, self.left_clip_tip) = (None, true);
            changed = true;
        }
        crate::native::watch_pointer(
            self.help_hover
                || self.hover_open.is_some()
                || self.pointing.is_some()
                || (self.list_hovered && self.list.is_open())
                || self.clip_tip_hint.is_some(),
        );
        if changed {
            cx.notify();
        }
    }

    /// What the clock may be running for, for the log.
    pub fn doing(&self) -> String {
        let card = self.card.as_ref().map(|c| c.number);
        let space = self.space_hold.map(|(since, talking)| (since.elapsed().as_millis(), talking));
        format!(
            "card {card:?}, Space held {space:?}, talking {}, recording {:?}, toast {}, awaiting {:?}, pointing {:?}, \
             list {}, help {}, closing {}, live {}",
            self.talking,
            self.recording.map(|(seconds, _)| seconds),
            self.toast.is_some(),
            self.awaiting.map(|(key, _)| key),
            self.pointing,
            self.list.is_open(),
            self.help,
            self.closing,
            self.live,
        )
    }

    /// When what shows next changes with time (the clock runs then, `run_clock`): a toast ends, the
    /// recording's next second (or the clip's, in its tooltip), Space held long enough to talk, a
    /// transcript waited for long enough, the list opened by pointing closes.
    pub fn due(&self) -> Option<Instant> {
        let toast = self.toast.as_ref().map(|(_, until)| *until);
        let second = self.recording.map(|(seconds, at)| {
            let next = (seconds + at.elapsed().as_secs_f32()).floor() + 1.0;
            at + Duration::from_secs_f32((next - seconds).max(0.0))
        });
        let space = self.space_hold.filter(|(_, talking)| !talking).map(|(since, _)| since + SPACE_HOLD);
        let awaiting = self.awaiting.map(|(_, at)| at + AWAIT_TRANSCRIPT);
        let linger = self.list_left_at.filter(|_| self.list_hovered).map(|at| at + LIST_LINGER);
        let hover_open = self.hover_open.map(|(_, at)| at + HOVER_OPEN);
        let clip = self.clip.filter(|_| self.clip_note.is_some()).map(|(seconds, at)| {
            let next = (seconds + at.elapsed().as_secs_f32()).floor() + 1.0;
            at + Duration::from_secs_f32((next - seconds).max(0.0))
        });
        [toast, second, space, awaiting, linger, hover_open, clip].into_iter().flatten().min()
    }

    /// The pointer is on where the aside goes, the list, or between them (always, in development
    /// windows).
    fn pointer_on_list(&self) -> bool {
        if self.spec.windowed.is_some() {
            return true;
        }
        let view = self.toolbar_window.as_ref().map(|t| t.view);
        let (Some(target), Some(list), Some(f)) =
            (self.target_bounds, self.list_bounds, view.and_then(crate::native::frame))
        else {
            return false;
        };
        let (mx, my) = crate::native::mouse();
        // In the window's points, from its top left, as GPUI lays it out.
        let (x, y) = (mx - f.x, f.y + f.height - my);
        let p = |v: Pixels| f64::from(f32::from(v));
        let edges = |b: Bounds<Pixels>| (p(b.left()), p(b.top()), p(b.right()), p(b.bottom()));
        let (t, l) = (edges(target), edges(list));
        // Between them: the pill's padding and the gap, above the list or under it.
        let bridge = (t.0.min(l.0), t.3.min(l.3), t.2.max(l.2), t.1.max(l.1));
        let inside =
            |(left, top, right, bottom): (f64, f64, f64, f64)| x >= left && x <= right && y >= top && y <= bottom;
        inside(t) || inside(l) || inside(bridge)
    }

    /// The pointer is on the tooltip of a clip of a pin's area.
    fn pointer_on_clip_tip(&self) -> bool {
        // Always in development windows, as the pill: it's someone else's pointer.
        if self.spec.windowed.is_some() {
            return true;
        }
        let Some(r) = self.clip_tip_at else { return false };
        let (mx, my) = crate::native::mouse();
        mx >= r.x && mx <= r.x + r.width && my >= r.y && my <= r.y + r.height
    }

    /// The pointer is on the pill (always, in development windows: it's someone else's pointer).
    fn pointer_on_pill(&self) -> bool {
        let Some((screen, pill)) = self.pill_rect.filter(|_| self.spec.windowed.is_none()) else { return true };
        let Some(f) = self.spec.screens.get(screen).map(|s| s.frame) else { return true };
        let (mx, my) = crate::native::mouse();
        let (x, y) = (mx - f.x, f.y + f.height - my);
        x >= pill.x && x <= pill.x + pill.width && y >= pill.y && y <= pill.y + pill.height
    }

    pub fn apply_command(&mut self, command: Command, cx: &mut Context<Self>) {
        match command {
            Command::Element { id, element } => self.identified(id, element.map(|e| *e)),
            Command::Recording { seconds, annotation } => {
                // What was said about an annotation shows in its card.
                if let (Some(key), None) = (self.recording_for, seconds) {
                    self.awaiting = Some((key, Instant::now()));
                }
                self.recording = seconds.map(|s| (s, Instant::now()));
                self.recording_for = seconds.and(annotation);
                self.talked |= seconds.is_some();
            }
            Command::Level { level } => {
                self.level.set(level);
                if let Some(handle) = self.toolbar_window.as_ref().and_then(|t| t.handle) {
                    let _ = handle.update(cx, |_, window, _| window.refresh());
                }
            }
            Command::Transcribing { annotation, take } => {
                self.awaiting = self.awaiting.filter(|&(key, _)| key != annotation);
                self.transcribing.push((annotation, take));
            }
            Command::Said { annotation, take, text } => {
                // Unless it was thrown away meanwhile.
                if let Some(i) = self.transcribing.iter().position(|&t| t == (annotation, take)) {
                    self.transcribing.remove(i);
                    if let Some(a) = self.annotation(annotation) {
                        a.said.push(Said { take, text });
                    }
                }
            }
            Command::Finish => self.finish_now(false, cx),
            Command::Targets { targets } => {
                // The user's own pick stays while it's there; otherwise the app's.
                let gone = match &self.target {
                    Some(Target::Session { id }) => !targets.sessions.iter().any(|s| &s.id == id),
                    _ => false,
                };
                if !self.chose_target || gone {
                    self.target = targets.chosen.clone();
                }
                if !targets.agents.contains(&self.new_agent)
                    && let Some(&first) = targets.agents.first()
                {
                    self.new_agent = first;
                }
                self.spec.targets = targets;
            }
            Command::Model { model } => {
                let ready = model.ready && !self.spec.model.ready;
                self.spec.model = model;
                if ready {
                    self.toast("The voice model is ready: talk away");
                }
            }
            Command::Clip { seconds } => {
                let (was, now) = (self.clip.is_some(), seconds.is_some());
                self.clip = seconds.map(|s| (s, Instant::now()));
                if was && !now && !self.done && self.live {
                    self.toast("The clip is in the aside");
                }
                if !now && !self.clip_wanted {
                    self.clip_area = None;
                    // A clip of a pin's area ended (or never started): its freeze is kept, with what
                    // the tooltip says.
                    if self.clip_note.is_some() {
                        self.keep_last(cx);
                    }
                }
            }
            Command::ToggleFreeze if self.live => self.freeze(None),
            Command::ToggleFreeze => self.go_live(cx),
            Command::Frozen { screens } => self.frozen(screens, cx),
            Command::Close => self.cancel(cx),
            Command::Notice { text } => self.notice(text),
            // Already open.
            Command::Open { .. } => {}
        }
        cx.notify();
    }

    /// Development (replay): answers every pending lookup with `element`.
    pub fn answer_all(&mut self, element: Element, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self.pending.keys().copied().collect();
        for id in ids {
            self.identified(id, Some(element.clone()));
        }
        cx.notify();
    }

    /// Development (replay): answers the pending lookups one element each, oldest first.
    pub fn answer_each(&mut self, elements: Vec<Element>, cx: &mut Context<Self>) {
        let mut ids: Vec<u64> = self.pending.keys().copied().collect();
        ids.sort();
        for (id, element) in ids.into_iter().zip(elements) {
            self.identified(id, Some(element));
        }
        cx.notify();
    }

    pub fn dir(&self) -> PathBuf {
        self.dir.clone()
    }

    /// Development (replay): the open card's annotation.
    pub fn card_key(&self) -> Option<u32> {
        self.card.as_ref().map(|c| c.key)
    }

    fn identified(&mut self, id: u64, element: Option<Element>) {
        let Some(Lookup { screen, index, number, part }) = self.pending.remove(&id) else { return };
        let Some(mut element) = element else { return };
        let (ox, oy) = self.spec.screens[screen].origin;
        element.frame = element.frame.map(|f| PtRect::new(f.x - ox, f.y - oy, f.width, f.height));
        let same = self.session.screens[screen].annotations.get(index).is_some_and(|a| a.number == number);
        if same {
            self.session.set_element(screen, index, part, element);
        }
    }

    fn recording_seconds(&self) -> Option<u32> {
        self.recording.map(|(s, at)| (s + at.elapsed().as_secs_f32()) as u32)
    }
}

fn arrow(key: &str) -> Option<f64> {
    match key {
        "left" | "up" => Some(-1.0),
        "right" | "down" => Some(1.0),
        _ => None,
    }
}

/// A frame as GPUI wants it: BGRA, swapped by a few threads at once.
fn render_image(frame: &Frame) -> Arc<RenderImage> {
    let mut bgra = vec![0; frame.rgba.len()];
    let part = (bgra.len() / 4).div_ceil(io::threads()).max(1) * 4;
    std::thread::scope(|scope| {
        for (to, from) in bgra.chunks_mut(part).zip(frame.rgba.chunks(part)) {
            scope.spawn(move || {
                for (to, px) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
                    *to = [px[2], px[1], px[0], px[3]];
                }
            });
        }
    });
    let buffer = image::RgbaImage::from_raw(frame.width, frame.height, bgra)
        .unwrap_or_else(|| image::RgbaImage::new(frame.width.max(1), frame.height.max(1)));
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

fn color(value: u32, alpha: f32) -> Hsla {
    let mut c: Rgba = gpui::rgb(value);
    c.a = alpha;
    c.into()
}

// --- Drawing ---

/// A glass label, centered on `(x, y)` (window points, in a window `offset` points into screen
/// `screen`). Its digits are all as wide, and it's never narrower than a short number:
/// a measurement changing as it's dragged doesn't make it jump.
fn pill(
    overlay: &Entity<Overlay>,
    t: Theme,
    screen: usize,
    offset: (f64, f64),
    text: impl Into<SharedString>,
    (x, y): (f64, f64),
) -> AnyElement {
    label_at(frozen_glass(overlay, t, screen, offset, 5.), t, text, (x, y))
}

/// About how wide a pill is, to keep it on screen.
fn pill_width(text: &str) -> f64 {
    text.chars().count() as f64 * 6.6 + 12.0
}

pub struct ScreenView {
    overlay: Entity<Overlay>,
    screen: usize,
    focus: FocusHandle,
}

impl ScreenView {
    pub fn new(overlay: Entity<Overlay>, screen: usize, cx: &mut Context<Self>) -> ScreenView {
        cx.observe(&overlay, |_, _, cx| cx.notify()).detach();
        ScreenView { overlay, screen, focus: cx.focus_handle() }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ScreenView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = self.screen;
        let overlay = self.overlay.clone();
        // The glass this frame draws is kept; what the last one didn't draw goes.
        self.overlay.update(cx, |o, _| o.glass_frame(screen));
        let o = self.overlay.read(cx);
        let t = o.theme;
        let state = &o.session.screens[screen];
        let win = &o.windows[screen];
        let (ox, oy) = win.offset;
        let (ww, wh) = win.size;
        let (sw, sh) = (state.screen.width, state.screen.height);
        let screenshot = || {
            img(ImageSource::Render(o.images[screen].clone()))
                .absolute()
                .left(px(-ox as f32))
                .top(px(-oy as f32))
                .w(px(sw as f32))
                .h(px(sh as f32))
        };
        // Giving way (back to the live screen, or closing): the screen as it was, nothing on it, until
        // the user's app is back (`windows::handed_back`). It looks live at once.
        if o.handoff.as_ref().is_some_and(|h| h.swapped()) || o.closing {
            return div()
                .id("screen")
                .size_full()
                .relative()
                .overflow_hidden()
                .bg(gpui::black())
                .child(screenshot())
                .into_any_element();
        }
        let (scale, units) = (state.screen.scale, o.session.units);
        let n = |v: f64| num(v, scale, units);
        let accent = o.accent;
        let thin = (1.0 / window.scale_factor() as f64).max(0.5);
        let to = |(x, y): (f64, f64)| (x - ox, y - oy);
        // Where the menu bar ends (and the notch): nothing of the overlay's goes above it.
        let menu_bar = o.spec.screens[screen].menu_bar;
        let top = (menu_bar - oy).max(0.0);
        // A label's place, below the menu bar.
        let label = |at: (f64, f64)| {
            let (x, y) = to(at);
            (x, y.max(top + 12.0))
        };
        let rect = |r: PtRect| PtRect::new(r.x - ox, r.y - oy, r.width, r.height);
        let cursor = o.session.cursor.filter(|c| c.0 == screen).map(|c| (c.1, c.2));
        let session = &o.session;

        let mut prims: Vec<Prim> = Vec::new();
        let mut labels: Vec<AnyElement> = Vec::new();
        let mut markers: Vec<AnyElement> = Vec::new();
        // What pins were moved by their numbers are on, again where they go.
        let mut ghosts: Vec<AnyElement> = Vec::new();
        let hline = |prims: &mut Vec<Prim>, x0: f64, x1: f64, y: f64, c: Hsla, w: f64| {
            prims.push(Prim::Fill(PtRect::new(x0 - ox, y - oy, x1 - x0, w), c))
        };
        let vline = |prims: &mut Vec<Prim>, y0: f64, y1: f64, x: f64, c: Hsla, w: f64| {
            prims.push(Prim::Fill(PtRect::new(x - ox, y0 - oy, w, y1 - y0), c))
        };
        let accent_c = color(accent, 1.0);

        if !session.hidden {
            // Guides, with the gaps between them at the screen's top or left edge.
            for axis in [Axis::X, Axis::Y] {
                let mut positions: Vec<f64> =
                    state.guides.iter().filter(|g| g.axis == axis).map(|g| g.position).collect();
                if positions.is_empty() {
                    continue;
                }
                positions.sort_by(f64::total_cmp);
                for &p in &positions {
                    match axis {
                        Axis::X => vline(&mut prims, 0.0, sh, p, color(style::GUIDE, 1.0), thin),
                        Axis::Y => hline(&mut prims, 0.0, sw, p, color(style::GUIDE, 1.0), thin),
                    }
                }
                let limit = if axis == Axis::X { sw } else { sh };
                let mut stops = vec![0.0];
                stops.extend(positions);
                stops.push(limit);
                for pair in stops.windows(2) {
                    let gap = pair[1] - pair[0];
                    if gap >= 16.0 {
                        let mid = (pair[0] + pair[1]) / 2.0;
                        let at = if axis == Axis::X { (mid, 14.0) } else { (28.0, mid) };
                        labels.push(pill(&overlay, t, screen, (ox, oy), n(gap), label(at)));
                    }
                }
            }

            // What's held.
            for (i, m) in state.held.iter().enumerate() {
                match m {
                    Measurement::Distance { x, y, across, down } => {
                        if !across.is_empty() {
                            hline(&mut prims, across.start, across.end, *y, accent_c, thin);
                            for (edge, open) in [(across.start, across.open_start), (across.end, across.open_end)] {
                                if !open {
                                    vline(&mut prims, y - 4.0, y + 4.0, edge, accent_c, thin);
                                }
                            }
                            let ly = if *y < 30.0 { y + 14.0 } else { y - 14.0 };
                            labels.push(pill(
                                &overlay,
                                t,
                                screen,
                                (ox, oy),
                                n(across.len()),
                                label(((across.start + across.end) / 2.0, ly)),
                            ));
                        }
                        if !down.is_empty() {
                            vline(&mut prims, down.start, down.end, *x, accent_c, thin);
                            for (edge, open) in [(down.start, down.open_start), (down.end, down.open_end)] {
                                if !open {
                                    hline(&mut prims, x - 4.0, x + 4.0, edge, accent_c, thin);
                                }
                            }
                            let text = n(down.len());
                            let w = pill_width(&text);
                            let lx = if x + w + 16.0 > sw { x - w / 2.0 - 8.0 } else { x + w / 2.0 + 8.0 };
                            labels.push(pill(
                                &overlay,
                                t,
                                screen,
                                (ox, oy),
                                text,
                                label((lx, (down.start + down.end) / 2.0)),
                            ));
                        }
                    }
                    Measurement::Area { rect: r, .. } => {
                        prims.push(Prim::Fill(rect(*r), color(accent, style::AREA_TINT)));
                        prims.push(Prim::Border(rect(*r), accent_c, thin as f32, false));
                        let text = format!("{} × {}", n(r.width), n(r.height));
                        let at = style::area_label(*r, pill_width(&text), sh);
                        labels.push(pill(&overlay, t, screen, (ox, oy), text, label(at)));
                        // Over a held object: its camera.
                        let over = cursor.is_some_and(|(x, y)| r.contains(x, y))
                            && session.drag.is_none()
                            && session.tool == Tool::Measure;
                        if over {
                            let (cx_, cy_) = to(at);
                            let o2 = overlay.clone();
                            labels.push(
                                div()
                                    .id(SharedString::from(format!("camera-{screen}-{i}")))
                                    .absolute()
                                    .left(px((cx_
                                        + pill_width(&format!("{} × {}", n(r.width), n(r.height))) / 2.0
                                        + 4.0) as f32))
                                    .top(px(cy_ as f32 - 11.))
                                    .size(px(22.))
                                    .rounded(px(11.))
                                    .bg(color(style::LABEL, style::LABEL_ALPHA))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .occlude()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(color(style::UI_DEEP, 1.0)))
                                    .child(svg().path("icons/camera.svg").size(px(13.)).text_color(gpui::white()))
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        cx.stop_propagation();
                                        o2.update(cx, |o, cx| {
                                            o.shot_of_held(screen, i);
                                            cx.notify();
                                        });
                                    })
                                    .into_any_element(),
                            );
                        }
                    }
                }
            }

            // The last aside's pins, where they were (R): hollow, until a click follows up on one.
            let on_earlier = cursor
                .filter(|_| session.tool == Tool::Annotate && session.drag.is_none() && o.card.is_none())
                .filter(|&(x, y)| session.marker_at(screen, x, y).is_none())
                .and_then(|(x, y)| session.earlier_at(screen, x, y));
            for (i, e) in state.earlier.iter().enumerate() {
                let lit = on_earlier == Some(i);
                let line = Hsla { a: if lit { 1.0 } else { 0.85 }, ..gpui::white() };
                if let Some(area) = e.area {
                    prims.push(Prim::Fill(rect(area), Hsla { a: if lit { 0.22 } else { 0.12 }, ..gpui::black() }));
                    prims.push(Prim::Border(rect(area), line, 1.5, true));
                }
                // Its drawing, pale: it's drawn again, in this aside's color, once followed up on.
                if let Some(shape) = &e.shape {
                    earlier_drawing(&mut prims, shape, lit, &to);
                }
                // Moved by its number: where it asked what it marked to go, and an arrow there.
                if let Some(dest) = e.moved_region() {
                    if dest.width >= 1.0 && dest.height >= 1.0 {
                        prims.push(Prim::Border(
                            rect(dest),
                            Hsla { a: if lit { 0.6 } else { 0.4 }, ..gpui::black() },
                            3.0,
                            false,
                        ));
                        prims.push(Prim::Border(rect(dest), line, 1.5, true));
                    }
                    let (start, end) = style::move_arrow(e.from(), dest);
                    pale_arrow(&mut prims, to(start), to(end), lit);
                }
                let (mx, my) = to(e.at);
                markers.push(
                    div()
                        .absolute()
                        .left(px((mx - MARKER / 2.0) as f32))
                        .top(px((my - MARKER / 2.0) as f32))
                        .size(px(MARKER as f32))
                        .rounded_full()
                        .bg(Hsla { a: if lit { 0.6 } else { 0.42 }, ..gpui::black() })
                        .border_2()
                        .border_dashed()
                        .border_color(line)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(line)
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .child(e.number.to_string())
                        .into_any_element(),
                );
                if lit {
                    let text: String = format!("Follow up on pin {}: {}", e.number, e.title).chars().take(90).collect();
                    markers.push(
                        frozen_glass(&overlay, t, screen, (ox, oy), 6.)
                            .absolute()
                            .left(px((mx + MARKER / 2.0 + 6.0) as f32))
                            .top(px((my - 11.0) as f32))
                            .max_w(px(360.))
                            .px(px(8.))
                            .py(px(3.))
                            .text_color(t.primary)
                            .text_size(px(12.))
                            .child(text)
                            .into_any_element(),
                    );
                }
            }

            // Annotations.
            for a in &state.annotations {
                // The open card's type shows as it's chosen.
                let intent = match &o.card {
                    Some(card) if card.key == a.key => card.intent,
                    _ => a.intent,
                };
                let (r, g, b, alpha) = style::annotation_color(a, intent, accent);
                let ink = Hsla::from(Rgba { r: r as f32, g: g as f32, b: b as f32, a: 1.0 });
                match (&a.shape, a.area) {
                    (Some(Shape::Sketch { points }), _) => {
                        prims.push(Prim::Stroke(points.iter().map(|p| to(*p)).collect(), style::DRAW_WIDTH, ink));
                    }
                    (Some(Shape::Arrow { from, to: end }), _) => arrow_prims(&mut prims, to(*from), to(*end), ink),
                    (None, Some(area)) => {
                        prims.push(Prim::Fill(rect(area), Hsla { a: alpha, ..ink }));
                        prims.push(Prim::Border(rect(area), ink, 1.5, true));
                    }
                    (None, None) => {
                        if let Some(frame) = a.element.as_ref().and_then(|e| e.frame) {
                            prims.push(Prim::Border(rect(frame), Hsla { a: 0.9, ..ink }, 1.5, false));
                        }
                    }
                }
                // Moved by its number, or being dragged by it: a copy of what it's on where it goes,
                // and an arrow there.
                let dragged = session
                    .moving_pin()
                    .filter(|&(s, i, _)| s == screen && state.annotations.get(i).is_some_and(|m| m.key == a.key));
                let moved = match dragged {
                    Some((.., offset)) => Some(Annotation { moved: Some(offset), ..a.clone() }.moved_region()),
                    None => a.moved.map(|_| a.moved_region()),
                };
                if let Some(Some(dest)) = moved {
                    let from = a.region().unwrap_or(PtRect::new(a.at.0, a.at.1, 0.0, 0.0));
                    if from.width >= 1.0 && from.height >= 1.0 {
                        ghosts.push(
                            div()
                                .absolute()
                                .left(px((dest.x - ox) as f32))
                                .top(px((dest.y - oy) as f32))
                                .w(px(dest.width as f32))
                                .h(px(dest.height as f32))
                                .overflow_hidden()
                                .opacity(0.92)
                                .shadow_lg()
                                .child(
                                    img(ImageSource::Render(o.images[screen].clone()))
                                        .absolute()
                                        .left(px(-from.x as f32))
                                        .top(px(-from.y as f32))
                                        .w(px(sw as f32))
                                        .h(px(sh as f32)),
                                )
                                .into_any_element(),
                        );
                        prims.push(Prim::Border(rect(dest), ink, 1.5, false));
                    }
                    let (start, end) = style::move_arrow(from, dest);
                    arrow_prims(&mut prims, to(start), to(end), ink);
                }
                let (mx, my) = to(a.at);
                let hovered_marker = cursor.is_some_and(|(x, y)| (a.at.0 - x).hypot(a.at.1 - y) <= MARKER / 2.0 + 1.0);
                markers.push(
                    marker_face(a.number, ink)
                        .absolute()
                        .left(px((mx - MARKER / 2.0) as f32))
                        .top(px((my - MARKER / 2.0) as f32))
                        .into_any_element(),
                );
                if hovered_marker && o.card.is_none() {
                    let mut text = a.title(scale, units);
                    if !a.comment.is_empty() {
                        text = format!("{text}: {}", a.comment);
                    }
                    let text: String = text.chars().take(90).collect();
                    markers.push(
                        frozen_glass(&overlay, t, screen, (ox, oy), 6.)
                            .absolute()
                            .left(px((mx + MARKER / 2.0 + 6.0) as f32))
                            .top(px((my - 11.0) as f32))
                            .max_w(px(360.))
                            .px(px(8.))
                            .py(px(3.))
                            .text_color(t.primary)
                            .text_size(px(12.))
                            .child(text)
                            .into_any_element(),
                    );
                }
            }
        }

        // Live: what the cursor measures, the drag, the drawing, the hover.
        if !session.hidden && o.menu.is_none() {
            if let (Some((x, y)), Some(m)) = (cursor, session.hover()) {
                if session.crosshair {
                    hline(&mut prims, 0.0, sw, y, color(accent, 0.6), thin);
                    vline(&mut prims, 0.0, sh, x, color(accent, 0.6), thin);
                }
                if let Measurement::Distance { x: px_, y: py_, across, down } = &m {
                    if !across.is_empty() {
                        hline(&mut prims, across.start, across.end, *py_, accent_c, thin);
                        for (edge, open) in [(across.start, across.open_start), (across.end, across.open_end)] {
                            if !open {
                                vline(&mut prims, py_ - 4.0, py_ + 4.0, edge, accent_c, thin);
                            }
                        }
                    }
                    if !down.is_empty() {
                        vline(&mut prims, down.start, down.end, *px_, accent_c, thin);
                        for (edge, open) in [(down.start, down.open_start), (down.end, down.open_end)] {
                            if !open {
                                hline(&mut prims, px_ - 4.0, px_ + 4.0, edge, accent_c, thin);
                            }
                        }
                    }
                    // One pill, at the cursor's lower right (PixelSnap's), kept on screen.
                    let text = m.dimensions(scale, units);
                    let w = pill_width(&text);
                    let lx = if x + 14.0 + w > sw { x - 14.0 - w / 2.0 } else { x + 14.0 + w / 2.0 };
                    let ly = if y + 34.0 > sh { y - 18.0 } else { y + 22.0 };
                    labels.push(pill(&overlay, t, screen, (ox, oy), text, label((lx, ly))));
                }
            }
            if let Some(drag) = session.drag.as_ref().filter(|d| d.screen == screen) {
                match session.tool {
                    Tool::Draw => {
                        if session.drawing_arrow() {
                            arrow_prims(&mut prims, to(drag.start), to(drag.current), accent_c);
                        } else {
                            prims.push(Prim::Stroke(
                                drag.points.iter().map(|p| to(*p)).collect(),
                                style::DRAW_WIDTH,
                                accent_c,
                            ));
                        }
                    }
                    Tool::Measure if session.alternate => {
                        prims.push(Prim::Border(rect(drag.rect()), color(accent, 0.7), 1.0, true));
                        for r in session.drag_objects() {
                            prims.push(Prim::Fill(rect(r), color(accent, style::AREA_TINT)));
                            prims.push(Prim::Border(rect(r), accent_c, thin as f32, false));
                        }
                    }
                    tool => {
                        if let Some((_, r, snapped)) = session.drag_area() {
                            let (fill_c, line_c) = match tool {
                                Tool::Annotate => {
                                    (color(style::ANNOTATION_GREEN, 0.1), color(style::ANNOTATION_GREEN, 1.0))
                                }
                                Tool::Shot => (color(0xffffff, 0.12), color(0xffffff, 0.9)),
                                _ => (color(accent, style::AREA_TINT), accent_c),
                            };
                            if snapped {
                                prims.push(Prim::Border(rect(drag.rect()), color(accent, 0.5), 1.0, true));
                            }
                            prims.push(Prim::Fill(rect(r), fill_c));
                            prims.push(Prim::Border(
                                rect(r),
                                line_c,
                                if tool == Tool::Measure { thin as f32 } else { 1.5 },
                                tool != Tool::Measure,
                            ));
                            let text = format!("{} × {}", n(r.width), n(r.height));
                            let at = style::area_label(r, pill_width(&text), sh);
                            labels.push(pill(&overlay, t, screen, (ox, oy), text, label(at)));
                        }
                    }
                }
            }
            // Annotate: what a click annotates, a measured section.
            let section = cursor
                .filter(|_| session.tool == Tool::Annotate && session.drag.is_none() && o.card.is_none())
                .filter(|&(x, y)| session.marker_at(screen, x, y).is_none())
                .and_then(|(x, y)| session.section_at(screen, x, y));
            if let Some(r) = section {
                prims.push(Prim::Fill(rect(r), color(style::ANNOTATION_BLUE, 0.12)));
                prims.push(Prim::Border(rect(r), color(style::ANNOTATION_BLUE, 1.0), 1.5, false));
            }
        }

        // A pin's number can be dragged (it moves what it's on).
        let on_marker = cursor.is_some_and(|(x, y)| session.marker_at(screen, x, y).is_some());
        // An earlier aside's pin can be clicked (it's followed up on).
        let on_earlier =
            !session.hidden && !on_marker && cursor.is_some_and(|(x, y)| session.earlier_at(screen, x, y).is_some());
        let cursor_style = match session.tool {
            _ if session.moving_pin().is_some() => CursorStyle::ClosedHand,
            Tool::Annotate | Tool::Draw if on_marker && session.drag.is_none() => CursorStyle::OpenHand,
            Tool::Annotate if on_earlier && session.drag.is_none() => CursorStyle::PointingHand,
            Tool::Annotate => CursorStyle::Arrow,
            _ => CursorStyle::Crosshair,
        };
        // The pill (its own window, above) is on this screen: what goes with it is too.
        let pill_here = o.pill_rect.is_some_and(|(s, _)| s == screen);
        let card = o.card.as_ref().filter(|c| c.screen == screen).map(|c| self.card(o, c, (ox, oy), (ww, wh)));
        let menu = o.menu.as_ref().filter(|m| m.screen == screen).map(|m| self.menu(m, t, (ox, oy), (ww, wh), top));
        let notes = (pill_here && !session.hidden).then(|| self.notes(o, (ox, oy), wh)).flatten();
        let hidden_hint = (session.hidden && pill_here).then(|| {
            pill(
                &overlay,
                t,
                screen,
                (ox, oy),
                format!("Hidden ({} shows everything again)", o.keys.label(Cmd::Hide)),
                (ww / 2.0, top + 20.0),
            )
        });
        let image = screenshot();

        let view = cx.entity();
        div()
            .id("screen")
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(gpui::black())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                let screen = this.screen;
                this.overlay.update(cx, |o, cx| o.key_down(screen, e, window, cx));
            }))
            .on_key_up(cx.listener(|this, e: &KeyUpEvent, _, cx| {
                this.overlay.update(cx, |o, cx| o.key_up(e, cx));
            }))
            .on_modifiers_changed(cx.listener(|this, e: &ModifiersChangedEvent, _, cx| {
                this.overlay.update(cx, |o, cx| {
                    o.set_modifiers(&e.modifiers);
                    cx.notify();
                });
            }))
            .child(image)
            .children(ghosts)
            .child(
                canvas(
                    move |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, hitbox: Hitbox, window, _| {
                        for prim in prims {
                            paint(prim, window);
                        }
                        window.set_cursor_style(cursor_style, &hitbox);
                        listen(window, view, overlay, screen, (ox, oy), hitbox);
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(labels)
            .children(markers)
            .children(hidden_hint)
            .children(notes)
            // On top of everything else.
            .children(card.map(|c| deferred(c).with_priority(1)))
            .children(menu.map(|m| deferred(m).with_priority(2)))
            .into_any_element()
    }
}

/// The mouse, for the whole window: presses only where nothing (a toolbar, a card) is on top,
/// moves and releases everywhere (a drag can cross the toolbar).
fn listen(
    window: &mut Window,
    view: Entity<ScreenView>,
    overlay: Entity<Overlay>,
    screen: usize,
    (ox, oy): (f64, f64),
    hitbox: Hitbox,
) {
    let at = move |p: Point<Pixels>| (f64::from(p.x) + ox, f64::from(p.y) + oy);
    // Another app took over meanwhile (one macOS doesn't hold back, like Notification Center): a
    // press anywhere on the frozen screen takes the system back.
    window.on_mouse_event(|_: &MouseDownEvent, phase, _, _| {
        if phase == DispatchPhase::Capture && !crate::native::is_active() {
            crate::native::activate();
        }
    });
    let (o, h, v) = (overlay.clone(), hitbox.clone(), view.clone());
    window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !h.is_hovered(window) {
            return;
        }
        // The keyboard follows the screen being worked on. (A click moves it between a Mac's or
        // Windows' windows by itself; nothing moves it between X11's override-redirect ones.)
        #[cfg(target_os = "linux")]
        crate::native::click_takes_keyboard(crate::native::view_pointer(window));
        let focus = v.read(cx).focus_handle();
        if o.read(cx).card.is_none() {
            window.focus(&focus);
        }
        o.update(cx, |o, cx| o.mouse_down(screen, at(e.position), e, window, cx));
    });
    let o = overlay.clone();
    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            o.update(cx, |o, cx| o.mouse_move(screen, at(e.position), e, cx));
        }
    });
    window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble {
            overlay.update(cx, |o, cx| o.mouse_up(screen, at(e.position), e, window, cx));
        }
    });
}

/// An earlier pin's drawing (R), pale: a white line on a dark band, as its number is drawn, so it
/// shows on a light page as on a dark one. `to` puts a screen's point in the window.
fn earlier_drawing(prims: &mut Vec<Prim>, shape: &Shape, lit: bool, to: &impl Fn((f64, f64)) -> (f64, f64)) {
    let band = Hsla { a: if lit { 0.55 } else { 0.4 }, ..gpui::black() };
    let line = Hsla { a: if lit { 1.0 } else { 0.85 }, ..gpui::white() };
    let (wide, thin) = (style::DRAW_WIDTH + 2.0, style::DRAW_WIDTH - 1.0);
    match shape {
        Shape::Sketch { points } => {
            let points: Vec<_> = points.iter().map(|p| to(*p)).collect();
            prims.push(Prim::Stroke(points.clone(), wide, band));
            prims.push(Prim::Stroke(points, thin, line));
        }
        Shape::Arrow { from, to: end } => pale_arrow(prims, to(*from), to(*end), lit),
    }
}

/// An earlier pin's arrow (drawn, or where it was moved to), pale as its drawing is, in the window.
fn pale_arrow(prims: &mut Vec<Prim>, from: (f64, f64), end: (f64, f64), lit: bool) {
    if (end.0 - from.0).hypot(end.1 - from.1) < 2.0 {
        return;
    }
    let band = Hsla { a: if lit { 0.55 } else { 0.4 }, ..gpui::black() };
    let line = Hsla { a: if lit { 1.0 } else { 0.85 }, ..gpui::white() };
    let (wide, thin) = (style::DRAW_WIDTH + 2.0, style::DRAW_WIDTH - 1.0);
    let [tip, left, right] = style::arrow_head(from, end);
    let base = ((left.0 + right.0) / 2.0, (left.1 + right.1) / 2.0);
    // The head's band: the head, half as large again about its middle.
    let middle = ((tip.0 + left.0 + right.0) / 3.0, (tip.1 + left.1 + right.1) / 3.0);
    let grown = |p: (f64, f64)| (middle.0 + (p.0 - middle.0) * 1.5, middle.1 + (p.1 - middle.1) * 1.5);
    prims.push(Prim::Stroke(vec![from, base], wide, band));
    prims.push(Prim::Polygon(vec![grown(tip), grown(left), grown(right)], band));
    prims.push(Prim::Stroke(vec![from, base], thin, line));
    prims.push(Prim::Polygon(vec![tip, left, right], line));
}

// --- The toolbar, the card, the menu, the cheat sheet ---

/// What a toolbar button does.
type OnPress = dyn Fn(&mut Overlay, &mut Window, &mut Context<Overlay>);

/// The pill: the microphone, where the aside goes (a click lists the sessions and New session…), the
/// tool when it isn't Annotate (frozen), start over, send and close. One window, frozen and live; it moves when
/// it's dragged anywhere but its buttons.
pub fn toolbar(overlay: &Entity<Overlay>, o: &Overlay, glide: &Glide) -> AnyElement {
    let session = &o.session;
    let t = o.theme;
    // Moving, the pointer runs over the buttons: they don't light up.
    let still = o.moving_toolbar.is_none();
    // An icon (or short text) button; its name shows by the pill while the pointer is on it.
    let button = |id: &'static str, name: String, emphasis: Emphasis, content: AnyElement, on: Box<OnPress>| {
        let (o1, o2, o3) = (overlay.clone(), overlay.clone(), overlay.clone());
        let name: SharedString = name.into();
        // The tool's box is its slot's (`slot`), easing with it.
        button_face(emphasis, id != "tool", t)
            .id(id)
            // Where the aside goes: pointed at, the list opens, and stays while the pointer is on it.
            .when(id == "target", |d| {
                d.relative().child(measured(move |b, cx| o3.update(cx, |o, _| o.target_bounds = Some(b))))
            })
            .when(emphasis == Emphasis::Primary && still, |d| d.hover(|s| s.bg(color(style::UI_LIGHT, 1.0))))
            .when(emphasis == Emphasis::Plain && still, |d| d.hover(|s| s.bg(t.hover)))
            .when(still, |d| d.cursor_pointer())
            .on_hover(move |hovered, _, cx| o1.update(cx, |o, cx| o.show_hint(id, name.clone(), *hovered, cx)))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                o2.update(cx, |o, cx| {
                    o.hint = None;
                    on(o, window, cx);
                    cx.notify();
                });
            })
            .child(content)
            .into_any_element()
    };
    // Room to grab the pill by, around the line.
    let sep = || sep(t);
    // Buttons side by side as one control: the pointer goes from one to the next without leaving
    // them, and the name by the pill changes at once.
    let group = |buttons: Vec<AnyElement>| group(buttons, t);
    let plain = Emphasis::Plain.ink(t);
    let open = o.list.is_open();
    let target = if open { Emphasis::On } else { Emphasis::Plain };
    let (hover, toggle) = (overlay.clone(), overlay.clone());
    let help = o.help;
    // The keys at a glance: the pill's first button, one control with the microphone.
    let help_button = help_face(help, t)
        .id("help")
        .when(still, |d| d.cursor_pointer().hover(|s| s.bg(t.hover)))
        .on_hover(move |hovered, _, cx| {
            let hovered = *hovered;
            hover.update(cx, |o, cx| {
                o.pointed("help", hovered);
                if hovered && o.moving_toolbar.is_none() {
                    if o.list_hovered {
                        o.show_list(false);
                    }
                    if o.keys_sheet.is_open() {
                        o.help_hover = true;
                    } else {
                        o.hover_open = Some(("help", Instant::now()));
                    }
                    cx.notify();
                } else {
                    o.help_hover = false;
                    if o.hover_open.is_some_and(|(who, _)| who == "help") {
                        o.hover_open = None;
                    }
                    if o.show_keys() {
                        cx.notify();
                    }
                }
            })
        })
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            toggle.update(cx, |o, cx| {
                o.hover_open = None;
                o.help = !o.help;
                o.show_list(false);
                o.show_keys();
                cx.notify();
            });
        })
        .into_any_element();
    // What a `Slot` shows, as wide as it's drawn (cut off on both sides while it's narrower, faded
    // while it grows in or shrinks away), noting the width it takes, over what it showed (`was`),
    // fading from one to the other; `under` them, a box as wide as it's drawn, `inset` from its
    // left (the gap before it, its own: cut off at the slot's edge, the tool's icon showed in the
    // gap). Both stay in its middle, which stays put as the pill grows from its own: the words
    // don't move as it eases.
    let scale = o.pill_scale();
    let slot =
        |width: Option<f32>,
         shown: f32,
         (inset, under): (f32, Option<Div>),
         (content, fading_in): (Div, f32),
         was: Option<(Div, f32)>,
         measure: fn(&mut Overlay, f32)| {
            let o4 = overlay.clone();
            let inside =
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .justify_center()
                    .when_some(width, |d, w| d.w(px((w - inset).max(0.))).overflow_hidden())
                    .children(under.map(|box_| box_.absolute().inset_0()))
                    .children(was.map(|(was, shown)| {
                        let was = was.flex_none();
                        div().absolute().inset_0().flex().items_center().justify_center().opacity(shown).child(was)
                    }))
                    .child(content.relative().flex_none().opacity(fading_in).child(measured(move |b, cx| {
                        o4.update(cx, |o, _| measure(o, f32::from(b.size.width) + inset))
                    })));
            div()
                .flex()
                .flex_none()
                .when_some(width, |d, w| d.w(px(w)).overflow_hidden())
                .opacity(shown)
                .child(div().flex_none().w(px(width.map_or(inset, |w| inset.min(w)))))
                .child(inside)
        };
    let name = target_name;
    let mut first = vec![help_button, mic_button(overlay, o)];
    if o.spec.clips {
        first.push(clip_button(overlay, o));
    }
    first.push(button(
        "target",
        match o.keys.label(Cmd::Sessions) {
            list if list.is_empty() => format!("Where it goes ({} switches)", o.keys.label(Cmd::Target)),
            list => format!("Where it goes ({} switches, {list} lists)", o.keys.label(Cmd::Target)),
        },
        target,
        slot(
            o.label.width(scale),
            o.label.shown(),
            (0., None),
            (name(o.label.shows().cloned()), o.label.fading_in()),
            o.label.was().map(|(was, shown)| (name(Some(was.clone())), shown)),
            |o, width| o.label.measured(width),
        )
        .into_any_element(),
        Box::new(|o, _, _| o.click_list()),
    ));
    let first = group(first);
    // A tool's icon and name: in its button, and fading out for another.
    let face = |tool: Tool| tool_face(tool, t);
    let badge = o.badge.shows().copied().map(|tool| {
        let back = if tool == Tool::Shot { session.previous_tool } else { Tool::Annotate };
        let name = format!(
            "{}: a click here, or {}, goes back to {}",
            tool.label(),
            o.keys.label(Cmd::Tool(tool)),
            back.label()
        );
        let badge = button(
            "tool",
            name,
            Emphasis::On,
            face(tool).into_any_element(),
            // Shrinking away, it's already put down.
            Box::new(move |o, _, _| {
                if o.session.tool == tool {
                    o.session.toggle_tool(tool)
                }
            }),
        );
        // Its box eases with the slot, one tool's name fading into the other's inside it: drawn by
        // the button, another tool's name was cut off at the box's edge, then the box moved what
        // came after it as the slot eased, a jump more than a change of length.
        let under = tool_box(t);
        slot(
            o.badge.width(scale),
            o.badge.shown(),
            (PILL_GAP, Some(under)),
            (div().flex().child(badge), o.badge.fading_in()),
            o.badge.was().map(|(&was, shown)| (face(was), shown)),
            |o, width| o.badge.measured(width),
        )
    });
    // The tool goes by the first buttons, the gap before it its own, for it to grow in from
    // nothing.
    let mut items: Vec<AnyElement> = vec![div().flex().items_center().child(first).children(badge).into_any_element()];
    items.push(sep());
    items.push(group(vec![
        button(
            "restart",
            with_key("Start over without sending", o.keys.label(Cmd::Restart)),
            Emphasis::Plain,
            icon("restart", plain).into_any_element(),
            Box::new(|o, w, _| o.restart(w)),
        ),
        button(
            "done",
            format!("Send ({} or {})", o.spec.record_shortcut, o.keys.label(Cmd::Done)),
            Emphasis::Primary,
            icon("check", Emphasis::Primary.ink(t)).into_any_element(),
            Box::new(|o, w, cx| o.command(Cmd::Done, w, cx)),
        ),
        button(
            "close",
            with_key("Close without sending", o.keys.label(Cmd::Close)),
            Emphasis::Plain,
            icon("close", plain).into_any_element(),
            Box::new(|o, w, cx| o.command(Cmd::Close, w, cx)),
        ),
    ]));
    // Open, or still fading out; else the keys.
    let below = match (o.list.shown() > 0.0, o.keys_sheet.shown() > 0.0) {
        (true, _) => Some(targets_list(overlay, o, glide)),
        (false, true) => Some(keys_sheet(overlay, o)),
        _ => None,
    };
    toolbar_panel(overlay, o, items, below)
}

/// The keys at a glance, under the pill (or above it, as its list): what asides does, and the keys
/// for it.
fn keys_sheet(overlay: &Entity<Overlay>, o: &Overlay) -> AnyElement {
    let measure = overlay.clone();
    let shown = o.keys_sheet.shown();
    let slide = px((1.0 - shown) * if o.list_up { 6.0 } else { -6.0 });
    keys_sheet_face(o.theme, &o.keys, &o.spec.freeze_shortcut, &o.spec.record_shortcut, o.live, o.spec.clips)
        .occlude()
        .id("keys")
        .top(slide)
        .opacity(shown)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(measured(move |bounds, cx| measure.update(cx, |o, _| o.keys_bounds = Some(bounds))))
        .into_any_element()
}

/// A button's name, with its key when it has one.
fn with_key(name: &str, key: String) -> String {
    if key.is_empty() { name.to_string() } else { format!("{name} ({key})") }
}

/// What a row of the pill's list does.
#[derive(Clone, Debug, PartialEq)]
enum Pick {
    Target(Target),
    ChooseFolder,
}

/// Whether `agents` fit cleanly in a single-row segmented control beside the "New session" heading
/// inside `LIST_WIDTH`. More or longer names use a normal dropdown instead.
fn agents_fit_inline(agents: &[AgentKind]) -> bool {
    agents.len() <= 3 && agents.iter().map(|a| a.name().len()).sum::<usize>() <= 31
}

/// The pill's list, a menu under it: the sessions running (the ones asides can't type into, dimmed,
/// with why), a new session (the agent, then the folder, or Choose Folder…), and History only. Its
/// rows keep their height (`flex_none`): past `LIST_ROWS_HEIGHT` it scrolls (a truncated line can
/// shrink to nothing in a flex column, and with five sessions they overlapped).
fn targets_list(overlay: &Entity<Overlay>, o: &Overlay, glide: &Glide) -> AnyElement {
    let targets = &o.spec.targets;
    // Firmer than on a solid surface: what's behind shows through.
    let t = o.theme;
    // A row: a check where it's chosen, then what it is; hovered (or the arrows on it), a glass
    // pill.
    let choices = o.list_choices();
    let lit = o.list_lit.and_then(|i| choices.get(i).cloned());
    let row = |id: String, chosen: bool, enabled: bool, content: AnyElement, action: Option<Pick>| {
        let (pick, point) = (overlay.clone(), overlay.clone());
        let on = action.is_some() && action == lit;
        let index = action.as_ref().and_then(|a| choices.iter().position(|c| c == a));
        list_row_face(chosen, on, enabled, content, t)
            .id(SharedString::from(id))
            .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(t.selected).border_color(t.selected_stroke)))
            .when(on, |d| d.relative().child(reveal_lit(overlay, o)))
            // The pointer lights a row as the arrows do: one is lit at a time.
            .on_hover(move |hovered, _, cx| {
                if *hovered && index.is_some() {
                    point.update(cx, |o, cx| {
                        o.list_lit = index;
                        cx.notify();
                    });
                }
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                if let Some(action) = action.clone() {
                    pick.update(cx, |o, cx| {
                        o.pick(action);
                        cx.notify();
                    });
                }
            })
            .into_any_element()
    };
    let lines = |title: SharedString, detail: Option<SharedString>| list_lines(title, detail, t);
    let heading = |text: &str| list_heading(text, t);
    let hairline = || list_hairline(t);
    let mut rows: Vec<AnyElement> = Vec::new();
    if !targets.sessions.is_empty() || targets.looking {
        rows.push(heading("Sessions").into_any_element());
    }
    for (i, s) in targets.sessions.iter().enumerate() {
        let target = Target::Session { id: s.id.clone() };
        let chosen = o.target.as_ref() == Some(&target);
        let detail = s.unreachable.clone().unwrap_or_else(|| s.app.clone());
        rows.push(row(
            format!("session-{i}"),
            chosen,
            s.unreachable.is_none(),
            lines(s.label.clone().into(), Some(detail.into())),
            s.unreachable.is_none().then_some(Pick::Target(target)),
        ));
    }
    if targets.looking {
        rows.push(row("looking".into(), false, false, lines("Looking for sessions…".into(), None), None));
    }
    let mut agent_menu: Option<AnyElement> = None;
    if !targets.agents.is_empty() {
        if !rows.is_empty() {
            rows.push(hairline());
        }
        let inline = agents_fit_inline(&targets.agents);
        if inline {
            // The agent a new session starts: a single-row segmented control beside the heading.
            // Its glass pill slides to the agent picked.
            let segments = targets.agents.iter().enumerate().map(|(i, &agent)| {
                let pick = overlay.clone();
                let on = agent == o.new_agent;
                agent_segment(agent.name(), on, t)
                    .id(SharedString::from(format!("agent-{}", agent.program())))
                    .relative()
                    .child(glide.item(i))
                    .when(!on, |d| d.cursor_pointer().hover(|s| s.text_color(t.primary)))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        pick.update(cx, |o, cx| {
                            o.new_agent = agent;
                            cx.notify();
                        });
                    })
            });
            let track = agents_track(t)
                .child(glide.layer(
                    targets.agents.iter().position(|&a| a == o.new_agent),
                    t.selected,
                    t.selected_stroke,
                    5.,
                ))
                .children(segments);
            rows.push(new_session_row(track, t));
        } else {
            let (toggle, measure_btn) = (overlay.clone(), overlay.clone());
            let open = o.agent_menu.is_open();
            let menu_shown = o.agent_menu.shown();
            let picker = agent_picker(o.new_agent.name(), open, t)
                .id("agent-picker")
                .relative()
                .cursor_pointer()
                .when(!open, |d| d.hover(|s| s.bg(t.selected).border_color(t.selected_stroke)))
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    toggle.update(cx, |o, cx| {
                        let next = !o.agent_menu.is_open();
                        o.agent_menu.set(next);
                        o.agent_lit = None;
                        o.list_hovered = false;
                        o.list_left_at = None;
                        cx.notify();
                    });
                })
                .child(measured(move |bounds, cx| measure_btn.update(cx, |o, _| o.agent_picker_bounds = Some(bounds))));
            rows.push(new_session_row(picker, t));
            if menu_shown > 0.0 {
                let menu_rows = targets.agents.iter().enumerate().map(|(i, &agent)| {
                    let (pick, point) = (overlay.clone(), overlay.clone());
                    let chosen = agent == o.new_agent;
                    let lit = o.agent_lit == Some(i);
                    list_row_face(chosen, lit, true, lines(agent.name().into(), None), t)
                        .id(SharedString::from(format!("agent-choice-{i}")))
                        .h(px(26.))
                        .min_h(px(26.))
                        .py(px(0.))
                        .cursor_pointer()
                        .on_hover(move |over, _, cx| {
                            if *over {
                                point.update(cx, |o, cx| {
                                    o.agent_lit = Some(i);
                                    cx.notify();
                                });
                            }
                        })
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            pick.update(cx, |o, cx| {
                                o.new_agent = agent;
                                o.agent_menu.set(false);
                                o.agent_lit = None;
                                cx.notify();
                            });
                        })
                });
                let close = overlay.clone();
                let btn_bounds = o.agent_picker_bounds;
                let est_h = (targets.agents.len() as f32 * 26.0 + 10.0).min(240.0);
                // Open below the button when it fits; otherwise flip above so it never covers the
                // button itself.
                let (anchor_corner, anchor_pos, max_menu_h, above) = match (btn_bounds, o.list_bounds) {
                    (Some(b), Some(list)) => {
                        let space_below = f32::from(list.bottom() - b.bottom()) - 12.0;
                        let space_above = f32::from(b.top() - list.top()) - 12.0;
                        if space_below >= est_h || space_below >= space_above {
                            (
                                Corner::TopRight,
                                Some(point(b.right(), b.bottom() + px(4.))),
                                (space_below - 10.0).clamp(80., 240.),
                                false,
                            )
                        } else {
                            (
                                Corner::BottomRight,
                                Some(point(b.right(), b.top() - px(4.))),
                                (space_above - 10.0).clamp(80., 240.),
                                true,
                            )
                        }
                    }
                    (Some(b), None) => (Corner::TopRight, Some(point(b.right(), b.bottom() + px(4.))), 240.0, false),
                    (None, _) => (Corner::TopRight, None, 240.0, false),
                };
                let min_w = btn_bounds.map_or(120.0, |b| f32::from(b.size.width));
                let slide = px((1.0 - menu_shown) * if above { 4.0 } else { -4.0 });
                agent_menu = Some(
                    deferred(
                        anchored()
                            .anchor(anchor_corner)
                            .when_some(anchor_pos, |a, at| a.position(at))
                            .snap_to_window_with_margin(px(8.))
                            .child(
                                div().mt(slide).opacity(menu_shown).occlude().child(
                                    controls::floating(t)
                                        .min_w(px(min_w))
                                        .max_w(px(240.))
                                        .p(px(4.))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                        .on_mouse_down_out(move |e, _, cx| {
                                            if btn_bounds.is_some_and(|b| b.contains(&e.position)) {
                                                return;
                                            }
                                            close.update(cx, |o, cx| {
                                                if o.agent_menu.is_open() {
                                                    o.agent_menu.set(false);
                                                    o.agent_lit = None;
                                                    cx.notify();
                                                }
                                            });
                                        })
                                        .child(
                                            div()
                                                .id("agent-menu-rows")
                                                .max_h(px(max_menu_h))
                                                .overflow_y_scroll()
                                                .flex()
                                                .flex_col()
                                                .children(menu_rows),
                                        ),
                                ),
                            ),
                    )
                    .with_priority(10)
                    .into_any_element(),
                );
            }
        }
        for (i, (dir, name)) in o.list_folders().into_iter().enumerate() {
            let path = asides_core::paths::tilde(&dir);
            let target = Target::New { agent: o.new_agent, dir };
            let chosen = o.target.as_ref() == Some(&target);
            rows.push(row(
                format!("folder-{i}"),
                chosen,
                true,
                folder_content(name, path, t),
                Some(Pick::Target(target)),
            ));
        }
        rows.push(row(
            "choose-folder".into(),
            false,
            !o.folder_panel,
            choose_folder_content(t),
            (!o.folder_panel).then_some(Pick::ChooseFolder),
        ));
    }
    rows.push(hairline());
    let history = Target::History;
    rows.push(row(
        "history".into(),
        o.target.as_ref() == Some(&history),
        true,
        lines("History only".into(), Some("Send it later from the asides window".into())),
        Some(Pick::Target(history)),
    ));
    let measure = overlay.clone();
    let shown = o.list.shown();
    let slide = px((1.0 - shown) * if o.list_up { 6.0 } else { -6.0 });
    list_panel(t)
        .occlude()
        .id("targets")
        .top(slide)
        .opacity(shown)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            list_rows()
                .id("targets-rows")
                .max_h(px(LIST_ROWS_HEIGHT as f32))
                .overflow_y_scroll()
                .track_scroll(&o.list_scroll)
                .children(rows),
        )
        .child(controls::scrollbar("targets-bar", &o.list_scroll, t))
        .children(agent_menu)
        .child(measured(move |bounds, cx| measure.update(cx, |o, _| o.list_bounds = Some(bounds))))
        .into_any_element()
}

/// A surface on a frozen screen (a window `offset` points into screen `screen`), glass like the
/// pill: the screen behind it, blurred (`glass::frozen`), under the pill's tint (`t`'s), a hairline
/// around it. What's added to it goes on top.
fn frozen_glass(overlay: &Entity<Overlay>, t: Theme, screen: usize, offset: (f64, f64), radius: f32) -> Div {
    // The tint is a layer of its own, over the blur (a child draws over its parent's background).
    let tint = div().absolute().top_0().left_0().size_full().rounded(px(radius - 1.)).bg(t.sidebar);
    div()
        .relative()
        .rounded(px(radius))
        .border_1()
        .border_color(t.card_stroke)
        .child(glass::frozen(overlay, screen, offset, radius - 1.))
        .child(tint)
}

/// An element's bounds in its window, as drawn.
fn measured(store: impl Fn(Bounds<Pixels>, &mut App) + 'static) -> impl IntoElement {
    canvas(move |bounds, _, cx| store(bounds, cx), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// The pill around its buttons, and its list under it when it's open (or above it, to its left:
/// `Overlay::list_left`, `list_up`). It notes where they're drawn, for its window to fit them and
/// macOS to blur behind them, and moves when it's dragged.
fn toolbar_panel(
    overlay: &Entity<Overlay>,
    o: &Overlay,
    items: Vec<AnyElement>,
    list: Option<AnyElement>,
) -> AnyElement {
    let (measure, measure_pill, grab) = (overlay.clone(), overlay.clone(), overlay.clone());
    div()
        .relative()
        .flex_none()
        .flex()
        .flex_col()
        .when(o.list_up, |d| d.flex_col_reverse())
        .when(o.list_left, |d| d.items_end())
        .when(!o.list_left, |d| d.items_start())
        .gap(px(LIST_GAP as f32))
        .font_family(controls::font())
        .child(
            glass_panel(o.theme)
                .occlude()
                .id("toolbar")
                .cursor(if o.moving_toolbar.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
                .on_mouse_down(MouseButton::Left, move |e, _, cx| {
                    cx.stop_propagation();
                    grab.update(cx, |o, cx| {
                        o.grab_toolbar(e.position);
                        cx.notify();
                    });
                })
                // Grabbed anywhere but its buttons; they fill it, their corners inside its own.
                .child(pill_row(items))
                .child(measured(move |bounds, cx| measure_pill.update(cx, |o, _| o.drawn_pill(bounds)))),
        )
        .children(list)
        .child(measured(move |bounds, cx| {
            if measure.update(cx, |o, _| o.drawn_toolbar(bounds)) {
                follow_soon(&measure, cx);
            }
        }))
        .child(dragged(overlay))
        .into_any_element()
}

/// The list's lit row, just moved to by the arrows: scrolled into view as it's drawn.
fn reveal_lit(overlay: &Entity<Overlay>, o: &Overlay) -> impl IntoElement {
    let (overlay, list) = (overlay.clone(), o.list_scroll.clone());
    canvas(
        move |bounds, window, cx| {
            if overlay.update(cx, |o, _| std::mem::take(&mut o.list_reveal)) {
                controls::scroll_into_view(&list, bounds, px(4.), window);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The notes by the pill a step on (`Note::step`), to say what's `wanted` (the toast, the tip): drawn
/// again while they change; faded out, they go, and come back at their own width.
fn step_notes(
    overlay: &Entity<Overlay>,
    wanted: [Option<SharedString>; 4],
    which: Vec<usize>,
    scale: f32,
) -> impl IntoElement {
    let overlay = overlay.clone();
    canvas(
        move |_, window, cx| {
            let (again, gone) = overlay.update(cx, |o, _| {
                let (mut again, mut gone) = (false, false);
                for (i, (note, wanted)) in o.notes.iter_mut().zip(&wanted).enumerate() {
                    if !which.contains(&i) {
                        continue;
                    }
                    if note.is_none() {
                        *note = wanted.clone().map(Note::new);
                    }
                    if let Some(n) = note {
                        again |= n.step(wanted.as_ref(), scale);
                        if n.gone() {
                            *note = None;
                            gone = true;
                        }
                    }
                }
                (again, gone)
            });
            if again || gone {
                window.request_animation_frame();
            }
            if gone {
                wake_clock();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
}

/// The pill's window follows the pill at once (`windows::follow_now`), unless it's about to.
fn follow_soon(overlay: &Entity<Overlay>, cx: &mut App) {
    if overlay.update(cx, |o, _| !std::mem::replace(&mut o.following, true)) {
        let overlay = overlay.clone();
        cx.spawn(async move |cx| crate::windows::follow_now(&overlay, cx)).detach();
    }
}

/// Grabbed, the pill moves with each move of the mouse, and stays where it's let go (macOS sends
/// them to the window it was grabbed in, wherever the pointer is).
fn dragged(overlay: &Entity<Overlay>) -> impl IntoElement {
    let overlay = overlay.clone();
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let (moved, let_go) = (overlay.clone(), overlay.clone());
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && moved.read(cx).moving_toolbar.is_some() {
                    follow_soon(&moved, cx);
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && let_go.read(cx).moving_toolbar.is_some() {
                    let_go.update(cx, |o, _| o.let_go = true);
                    follow_soon(&let_go, cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// The pill's microphone: listening (a soft red, filling with how loud it hears) or not (crossed
/// out); a click turns it on or off, and without a voice model, gets one. Always the same size.
fn mic_button(overlay: &Entity<Overlay>, o: &Overlay) -> AnyElement {
    let listening = o.listening();
    let (press, tip) = (overlay.clone(), overlay.clone());
    let mic_key = o.keys.label(Cmd::Mic);
    let name: SharedString = match (o.spec.model.ready, listening) {
        (false, _) => format!("Download the voice model ({})", o.spec.model.label).into(),
        (true, true) if mic_key.is_empty() => "Listening (click to mute)".into(),
        (true, true) => format!("Listening (click or {mic_key} to mute)").into(),
        (true, false) => format!("Muted (click to listen, or hold {})", keys::label(&o.keys.talk)).into(),
    };
    let t = o.theme;
    mic_face(listening, o.level.now(), t)
        .id("mic")
        .when(o.moving_toolbar.is_none(), |d| d.cursor_pointer())
        .when(!listening && o.moving_toolbar.is_none(), |d| d.hover(|s| s.bg(t.hover)))
        .on_hover(move |hovered, _, cx| tip.update(cx, |o, cx| o.show_hint("mic", name.clone(), *hovered, cx)))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            press.update(cx, |o, cx| {
                o.hint = None;
                o.mic();
                cx.notify();
            });
        })
        .into_any_element()
}

/// The pill's record button: a clip of what happens next on the live screen. Red while it records,
/// with the square that stops it.
fn clip_button(overlay: &Entity<Overlay>, o: &Overlay) -> AnyElement {
    let recording = o.recording_clip();
    let (press, tip) = (overlay.clone(), overlay.clone());
    let name: SharedString = match (recording, o.live) {
        (true, _) => match o.clip_pin() {
            Some(number) => format!("Recording pin {number}'s area (click to stop)").into(),
            None => "Recording a clip (click to stop)".into(),
        },
        (false, true) => "Record a clip of what happens next".into(),
        (false, false) => with_key("Record a clip of what happens next, live", o.keys.label(Cmd::Clip)).into(),
    };
    let t = o.theme;
    clip_face(recording, t)
        .id("clip")
        .when(o.moving_toolbar.is_none(), |d| d.cursor_pointer())
        .when(!recording && o.moving_toolbar.is_none(), |d| d.hover(|s| s.bg(t.hover)))
        .on_hover(move |hovered, _, cx| tip.update(cx, |o, cx| o.show_hint("clip", name.clone(), *hovered, cx)))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            press.update(cx, |o, cx| {
                o.hint = None;
                o.clip(cx);
                cx.notify();
            });
        })
        .into_any_element()
}

/// An annotation's card's microphone: tap to start or stop, hold to talk about the annotation. Red
/// while recording.
fn talk_button(overlay: &Entity<Overlay>, o: &Overlay, id: &str, timer: bool) -> AnyElement {
    let recording = o.recording_seconds();
    let (t1, t2, t3) = (overlay.clone(), overlay.clone(), overlay.clone());
    let name: SharedString = "Say what should change: hold, or tap to start and stop".into();
    talk_face(recording.is_some(), o.theme)
        .id(SharedString::from(id.to_string()))
        .cursor_pointer()
        .when(recording.is_none(), |d| d.hover(|s| s.bg(o.theme.hover)))
        .on_hover(move |hovered, _, cx| {
            let name = name.clone();
            t3.update(cx, |o, cx| {
                o.card_hint(name, *hovered);
                cx.notify();
            });
        })
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            t1.update(cx, |o, cx| {
                o.talk_button(true);
                cx.notify();
            });
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            t2.update(cx, |o, _| o.talk_button(false));
        })
        .children(recording.filter(|_| timer).map(|s| format!("{}:{:02}", s / 60, s % 60)))
        .into_any_element()
}

/// The pill's window, above the frozen screens and over the live one.
pub struct ToolbarView {
    overlay: Entity<Overlay>,
    /// The glass pill behind the list's agent picked.
    glide: Glide,
    /// Whether the keys sheet or sessions list was showing on the previous frame, so a waiting
    /// button tooltip is woken once it finishes fading out.
    sheet_shown: bool,
}

impl ToolbarView {
    pub fn new(overlay: Entity<Overlay>, window: &mut Window, cx: &mut Context<Self>) -> ToolbarView {
        cx.observe(&overlay, |_, _, cx| cx.notify()).detach();
        // The system's appearance, for every window: the pill's is there as long as the overlay.
        cx.observe_window_appearance(window, |this: &mut ToolbarView, window, cx| {
            let theme = Theme::of(window.appearance());
            this.overlay.update(cx, |o, cx| o.set_theme(theme, cx));
        })
        .detach();
        ToolbarView { overlay, glide: Glide::new(cx), sheet_shown: false }
    }
}

/// Room around the pill in its window, for its edges' antialiasing.
pub const TOOLBAR_MARGIN: f64 = 1.0;
/// The notes by the pill: as wide as they may be (in its middle), how far from it, and over the
/// live screen, how tall their window is (both notes, and a margin).
pub const NOTES_WIDTH: f64 = 640.0;
pub const NOTES_GAP: f64 = 8.0;
pub const NOTES_HEIGHT: f64 = 88.0;
/// Between the notes, and their corners.
const NOTE_GAP: f32 = 8.0;
const NOTE_RADIUS: f32 = 7.0;
/// The notes (`Overlay::notes`): the pill's toast, the name of its button under the pointer, and
/// the card's and a clip's tooltip's.
const NOTE_TOAST: usize = 0;
const NOTE_PILL: usize = 1;
const NOTE_CARD: usize = 2;
const NOTE_CLIP: usize = 3;

/// The notes go under the pill (`pill`, from the top of a screen `height` tall) in the upper half of
/// its screen, above it in the lower half.
fn notes_below(pill: PtRect, height: f64) -> bool {
    pill.y + pill.height / 2.0 < height / 2.0
}

/// Notes (`Overlay::notes`, those in `which`), as wide as they may be: by the pill, the toast, then
/// the name of the button under the pointer; by the card or a clip's tooltip, the name of theirs.
/// Each in the middle on glass (`glass(i)`, for note `i`), the side of them by what they're by first
/// (`below` it, or above). Drawn, they step on (`step_notes`): one view draws each at a time, a
/// frozen screen's or, live, a notes window (`NotesView`).
fn notes_column(
    overlay: &Entity<Overlay>,
    o: &Overlay,
    which: &[usize],
    below: bool,
    scale: f32,
    glass: impl Fn(usize) -> Div,
) -> Div {
    let wanted = o.notes_wanted();
    // Its words as wide as they're drawn (cut off on both sides while they're narrower), noting
    // the width they take, over what it said, fading from one to the other. Both stay in its
    // middle, which stays put (under the pill's), as its sides ease. It takes the room it shows
    // in (`Note::room`): a note going, the other one stayed where it was until it had gone,
    // then jumped to its place.
    let small = |i: usize| {
        let note = o.notes[i].as_ref();
        let text = note.map_or(wanted[i].as_ref(), |n| n.says()).cloned()?;
        let (measure, initial) = (overlay.clone(), text.clone());
        let words = div()
            .flex_none()
            .whitespace_nowrap()
            .relative()
            .opacity(note.map_or(1.0, |n| n.fading_in()))
            .child(text)
            .child(measured(move |b, cx| {
                measure.update(cx, |o, _| {
                    o.notes[i].get_or_insert_with(|| Note::new(initial.clone())).measured(f32::from(b.size.width));
                });
            }));
        let said = note.and_then(|n| n.said()).map(|(said, shown)| {
            let said = div().flex_none().whitespace_nowrap().child(said.clone());
            div().absolute().inset_0().flex().justify_center().opacity(shown).child(said)
        });
        let size = overlay.clone();
        let glass = glass(i)
            .px(px(9.))
            .py(px(5.))
            .font_family(controls::font())
            .text_color(o.theme.primary.opacity(0.86))
            .text_size(px(12.))
            .opacity(note.map_or(0.0, |n| n.shown()))
            .child(
                div()
                    .relative()
                    .flex()
                    .justify_center()
                    .when_some(note.and_then(|n| n.width(scale)), |d, w| d.w(px(w)))
                    .overflow_hidden()
                    .children(said)
                    .child(words),
            )
            .child(measured(move |b, cx| {
                size.update(cx, |o, _| o.notes[i].as_mut().map(|n| n.sized(f32::from(b.size.height))));
            }));
        let placed = div().absolute().left_0().right_0().flex().justify_center().child(glass);
        let placed = if below { placed.top_0() } else { placed.bottom_0() };
        Some(div().relative().w_full().h(px(note.map_or(0.0, |n| n.room(NOTE_GAP)))).child(placed))
    };
    div()
        .w(px(NOTES_WIDTH as f32))
        .flex()
        .flex_col()
        // The tip keeps its place (and doesn't fade again) as it names the next button.
        .children(which.iter().filter_map(|&i| small(i)))
        .child(step_notes(overlay, wanted, which.to_vec(), scale))
}

/// Over the live screen, the notes by the pill (`notes_column`), in a window of their own just under
/// the pill's (`windows::sync_notes`), where they'd be on a frozen screen: the clicks go through it to
/// the user's app. On glass like the pill's: macOS blurs what's behind only behind the notes, as
/// drawn (`native::set_glass`).
pub struct NotesView {
    overlay: Entity<Overlay>,
    /// Whose notes: the pill's, or a clip's tooltip's.
    by: NotesBy,
    /// The window's view, for its glass.
    view: usize,
    /// Each note's glass as last drawn, and the shapes macOS was last told to blur behind.
    drawn: Rc<RefCell<NotesGlass>>,
    blurred: Rc<RefCell<Option<crate::windows::Shapes>>>,
}

/// Over the live screen, notes by the pill, or by the tooltip of a clip of a pin's area (the name of
/// its button under the pointer), each in a window of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NotesBy {
    Pill,
    ClipTip,
}

/// Each note's glass, as drawn: where it is in the notes' window (points) and how much of it shows.
type NotesGlass = [Option<(PtRect, f64)>; 4];

impl NotesView {
    pub fn new(overlay: Entity<Overlay>, by: NotesBy, view: usize, cx: &mut Context<Self>) -> NotesView {
        cx.observe(&overlay, |_, _, cx| cx.notify()).detach();
        NotesView { overlay, by, view, drawn: Rc::default(), blurred: Rc::default() }
    }
}

impl Render for NotesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let o = self.overlay.read(cx);
        *self.drawn.borrow_mut() = [None, None, None, None];
        let (t, drawn) = (o.theme, self.drawn.clone());
        let glass = move |i: usize| {
            let (drawn, shown) = (drawn.clone(), o.notes[i].as_ref().map_or(0.0, |n| n.shown()) as f64);
            live_glass(t, NOTE_RADIUS).child(measured(move |b, _| {
                let p = |v: Pixels| f64::from(f32::from(v));
                let rect = PtRect::new(p(b.origin.x), p(b.origin.y), p(b.size.width), p(b.size.height));
                drawn.borrow_mut()[i] = Some((rect, shown));
            }))
        };
        // Only while they show: the frozen screens draw the pill's otherwise.
        let placed = match self.by {
            NotesBy::Pill => o.live_notes().and(o.notes_by()).map(|(index, pill)| {
                let below = notes_below(pill, o.spec.screens.get(index).map_or(0.0, |s| s.frame.height));
                (notes_column(&self.overlay, o, &[NOTE_TOAST, NOTE_PILL], below, o.pill_scale(), glass), below)
            }),
            NotesBy::ClipTip => o
                .clip_notes()
                .map(|(_, below)| (notes_column(&self.overlay, o, &[NOTE_CLIP], below, o.pill_scale(), glass), below)),
        };
        let column = placed.map(|(column, below)| {
            let column = column.absolute().left_0();
            if below { column.top_0() } else { column.bottom_0() }
        });
        let (drawn, blurred, view) = (self.drawn.clone(), self.blurred.clone(), self.view);
        // Once every note is laid out: the glass blurs behind them as drawn, in the same frame.
        let glass = canvas(
            |_, _, _| {},
            move |_, _, _, _| {
                let radius = f64::from(NOTE_RADIUS);
                let shapes: Vec<_> = drawn.borrow().iter().flatten().map(|&(r, shown)| (r, radius, shown)).collect();
                if blurred.borrow().as_ref() != Some(&shapes) {
                    crate::native::set_glass(view, &shapes);
                    *blurred.borrow_mut() = Some(shapes);
                }
            },
        )
        .absolute()
        .size_full();
        div().size_full().relative().children(column).child(glass)
    }
}

/// Beside a pin's area while a clip of it records, live, in a window of its own
/// (`windows::sync_clip_tip`): what happens there (the pin's feedback, typed: a click on the field
/// takes the keyboard from the user's app, Return or Esc gives it back), its microphone (what's said
/// goes in the pin), then Stop, staying live, and Stop and Freeze, laid out as the pin's card; the
/// recording's time under them, and the name of what the pointer is on. On glass like the pill's.
pub struct ClipTipView {
    overlay: Entity<Overlay>,
}

impl ClipTipView {
    pub fn new(overlay: Entity<Overlay>, cx: &mut Context<Self>) -> ClipTipView {
        cx.observe(&overlay, |_, _, cx| cx.notify()).detach();
        ClipTipView { overlay }
    }
}

impl Render for ClipTipView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let o = self.overlay.read(cx);
        let root = div().size_full().p(px(TOOLBAR_MARGIN as f32));
        let Some(note) = o.clip_note.as_ref().filter(|_| o.clip_tip_wanted().is_some()) else { return root };
        let t = o.theme;
        let key = note.key;
        let field = note.input.clone();
        let typing = self.overlay.clone();
        let field = div()
            .id("clip-tip-field")
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.focus(&field.read(cx).focus_handle(cx));
                typing.update(cx, |o, _| o.clip_tip_keys = Some(true));
                wake_clock();
            })
            .child(note.input.clone());
        // The name of the button under the pointer, in a note under the tooltip (`NotesBy::ClipTip`).
        let named = |name: String, d: Stateful<Div>| {
            let tip = self.overlay.clone();
            let name: SharedString = name.into();
            d.on_hover(move |hovered, _, cx| {
                let name = name.clone();
                tip.update(cx, |o, cx| {
                    match hovered {
                        true => o.clip_tip_hint = Some(name),
                        false if o.clip_tip_hint.as_ref() == Some(&name) => o.clip_tip_hint = None,
                        false => {}
                    }
                    cx.notify();
                });
            })
        };
        let recording_here = o.recording.is_some() && o.recording_for == Some(key);
        let (down, up) = (self.overlay.clone(), self.overlay.clone());
        let talk = named(
            "Say what happens: hold, or tap to start and stop".into(),
            talk_face(o.recording.is_some(), t).id("clip-tip-talk"),
        )
        .cursor_pointer()
        .when(o.recording.is_none(), |d| d.hover(|s| s.bg(t.hover)))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.stop_propagation();
            down.update(cx, |o, cx| {
                o.clip_tip_talk(true);
                cx.notify();
            });
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| up.update(cx, |o, _| o.clip_tip_talk(false)));
        // What was said about the pin, as its card shows it.
        let pin = o.pin(key);
        let said = pin
            .map(|a| a.said.iter().map(|s| s.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>())
            .unwrap_or_default()
            .join(" ");
        let transcribing = o.transcribing.iter().any(|&(k, _)| k == key)
            || o.awaiting.is_some_and(|(k, at)| k == key && at.elapsed() < AWAIT_TRANSCRIPT);
        let status = match (recording_here, transcribing) {
            (true, _) => {
                let s = o.recording_seconds().unwrap_or_default();
                Some(format!("Listening… {}:{:02}", s / 60, s % 60))
            }
            (false, true) => Some("Transcribing…".to_string()),
            _ => None,
        };
        let said = match (said.is_empty(), status) {
            (true, None) => None,
            (false, Some(status)) => Some(format!("“{said}” ({status})")),
            (false, None) => Some(format!("“{said}”")),
            (true, Some(status)) => Some(status),
        };
        let said = said.map(|text| {
            div()
                .px(px(8.))
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(t.secondary)
                .child(text)
                .into_any_element()
        });
        let stop = |id: &'static str, name: String, stop: ClipStop| {
            let press = self.overlay.clone();
            named(name, card_button(stop.icon(), t).id(id))
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    press.update(cx, |o, cx| {
                        match stop {
                            ClipStop::Live => o.stop_clip_tip(false, cx),
                            ClipStop::Freeze => o.stop_clip_tip(true, cx),
                            ClipStop::Discard => o.discard_clip(cx),
                        }
                        cx.notify();
                    });
                })
                .into_any_element()
        };
        let buttons = vec![
            talk.into_any_element(),
            stop("clip-tip-stop", "Stop and go Live".into(), ClipStop::Live),
            stop("clip-tip-freeze", format!("Stop and Freeze ({})", o.spec.freeze_shortcut), ClipStop::Freeze),
            stop("clip-tip-discard", "Discard, back to the frozen screen".into(), ClipStop::Discard),
        ];
        let status = clip_tip_status(o.clip_seconds().unwrap_or_default(), t);
        let measure = self.overlay.clone();
        let tip = clip_tip_face(live_glass(t, 12.), status, field.into_any_element(), buttons, said, t)
            .occlude()
            .font_family(controls::font())
            .child(measured(move |b, cx| measure.update(cx, |o, _| o.drawn_clip_tip(b))));
        let done = self.overlay.clone();
        root.child(tip).on_key_down(move |e: &KeyDownEvent, window, cx| {
            // Return or Esc: done typing, the keyboard back to the user's app (⇧Return breaks the line).
            let shift = e.keystroke.modifiers.shift;
            if matches!((e.keystroke.key.as_str(), shift), ("enter", false) | ("escape", _)) {
                cx.stop_propagation();
                window.blur();
                done.update(cx, |o, _| o.clip_tip_keys = Some(false));
                wake_clock();
            }
        })
    }
}

/// A note's surface over the live screen: as the pill's (`glass_panel`), `radius` round.
fn live_glass(t: Theme, radius: f32) -> Div {
    div().relative().rounded(px(radius)).border_1().border_color(t.card_stroke).bg(pill_tint(t))
}
/// The pill's list: its width, the most its rows take before they scroll, and the gap above it.
pub const LIST_WIDTH: f64 = 360.0;
/// The keys under the pill: their width.
pub const KEYS_WIDTH: f64 = 460.0;
pub const LIST_ROWS_HEIGHT: f64 = 440.0;
pub const LIST_GAP: f64 = 6.0;
/// The folders a new session can start in, at most.
const LIST_FOLDERS: usize = 5;

impl Render for ToolbarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (sheet, has_hint) = {
            let o = self.overlay.read(cx);
            (o.list.shown() > 0.0 || o.keys_sheet.shown() > 0.0, o.hint.is_some())
        };
        if self.sheet_shown && !sheet && has_hint {
            self.overlay.update(cx, |_, cx| cx.notify());
        }
        self.sheet_shown = sheet;
        let o = self.overlay.read(cx);
        // Fading or growing, it's drawn every frame.
        if o.list.moving() || o.keys_sheet.moving() || o.agent_menu.moving() || !o.level.settled() || o.pill_moving() {
            window.request_animation_frame();
        }
        // As big as the pill and its list: its window fits them. Until it does, the pill stays in
        // the corner the window grows from.
        div()
            .size_full()
            .flex()
            .p(px(TOOLBAR_MARGIN as f32))
            .when(o.list_left, |d| d.justify_end())
            .when(o.list_up, |d| d.items_end())
            .when(!o.list_up, |d| d.items_start())
            .child(toolbar(&self.overlay, o, &self.glide))
    }
}

impl ScreenView {
    /// What goes with the pill, by it (in its own window, above): a toast, the name of the button
    /// under the pointer. Under it, or above it in the lower half of the screen. Live, their own
    /// window shows them (`NotesView`).
    fn notes(&self, o: &Overlay, (ox, oy): (f64, f64), wh: f64) -> Option<AnyElement> {
        let (_, pill) = o.notes_by().filter(|_| !o.live)?;
        let scale = o.session.screens[self.screen].screen.scale as f32;
        let (x, y) = (pill.x - ox, pill.y - oy);
        let below = notes_below(PtRect { y, ..pill }, wh);
        let glass = |_| frozen_glass(&self.overlay, o.theme, self.screen, (ox, oy), NOTE_RADIUS);
        let notes = notes_column(&self.overlay, o, &[NOTE_TOAST, NOTE_PILL], below, scale, glass)
            .absolute()
            .left(px((x + pill.width / 2.0 - NOTES_WIDTH / 2.0) as f32));
        let notes = match below {
            true => notes.top(px((y + pill.height + NOTES_GAP) as f32)),
            false => notes.bottom(px((wh - y + NOTES_GAP) as f32)),
        };
        Some(notes.into_any_element())
    }

    /// An annotation's card: what should change (typed, wrapping as it grows), what kind of request
    /// it is (the dots), the microphone, and, once something was said about it, what was said and a
    /// trash button to say it again.
    fn card(&self, o: &Overlay, card: &Card, (ox, oy): (f64, f64), (ww, wh): (f64, f64)) -> AnyElement {
        let t = o.theme;
        let state = &o.session.screens[card.screen];
        let Some(a) = state.annotations.get(card.index) else { return div().into_any_element() };
        let recording_here = o.recording.is_some() && o.recording_for == Some(card.key);
        let transcribing = o.transcribing.iter().any(|&(k, _)| k == card.key)
            || o.awaiting.is_some_and(|(k, at)| k == card.key && at.elapsed() < AWAIT_TRANSCRIPT);
        // Wider by its trash button from the moment something's said, until it's deleted: the text
        // field keeps its width, so what's typed doesn't wrap again. Placed for the wider card, it
        // doesn't move sideways when it widens.
        let has_said = !a.said.is_empty() || transcribing || recording_here;
        // Its camera, where clips can be recorded and the pin is on more than a point.
        let filmable = o.spec.clips && o.clip_area_of(card.screen, card.index).is_some();
        let camera_width = if filmable { CAMERA_WIDTH } else { 0.0 };
        let width = CARD_WIDTH + camera_width + if has_said { TRASH_WIDTH } else { 0.0 };
        let widest = CARD_WIDTH + camera_width + TRASH_WIDTH;
        let x = (a.at.0 - ox + MARKER / 2.0 + 6.0).clamp(8.0, (ww - widest - 8.0).max(8.0));
        let top = (o.spec.screens[card.screen].menu_bar - oy).max(0.0);
        let below = (a.at.1 - oy + MARKER / 2.0 + 6.0).max(top + 8.0);
        // Near the bottom, above the annotation, growing upward: what was said goes above the text
        // field, so the field stays put.
        let above = (wh - (a.at.1 - oy - MARKER / 2.0 - 6.0)).max(8.0);
        let up = below + CARD_ROOM > wh;
        let said = a.said.iter().map(|s| s.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
        let status = match (recording_here, transcribing) {
            (true, _) => {
                let s = o.recording_seconds().unwrap_or_default();
                Some(format!("Listening… {}:{:02}", s / 60, s % 60))
            }
            (false, true) => Some("Transcribing…".to_string()),
            _ if a.said.iter().any(|s| s.text.trim().is_empty()) && said.is_empty() => Some("Nothing heard".into()),
            _ => None,
        };
        let said_row = (!said.is_empty() || status.is_some()).then(|| {
            let text = match (said.is_empty(), &status) {
                (false, Some(status)) => format!("“{said}” ({status})"),
                (false, None) => format!("“{said}”"),
                (true, status) => status.clone().unwrap_or_default(),
            };
            div().px(px(8.)).pb(px(2.)).text_size(px(12.)).line_height(px(17.)).text_color(t.secondary).child(text)
        });
        let (unsay, tip) = (self.overlay.clone(), self.overlay.clone());
        let key = card.key;
        let trash = has_said.then(|| {
            card_button("trash", t)
                .id("card-unsay")
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .on_hover(move |hovered, _, cx| {
                    tip.update(cx, |o, cx| {
                        o.card_hint("Delete what you said, to say it again".into(), *hovered);
                        cx.notify();
                    });
                })
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    unsay.update(cx, |o, cx| {
                        o.unsay(key);
                        o.card_tip = None;
                        cx.notify();
                    });
                })
        });
        let dots = Intent::ALL.into_iter().enumerate().map(|(i, intent)| {
            let (pick, tip) = (self.overlay.clone(), self.overlay.clone());
            let on = card.intent == Some(intent);
            let name: SharedString = format!("{} {}{}", capitalized(intent.as_str()), keys::COMMAND, i + 1).into();
            intent_dot(intent, on, t)
                .id(SharedString::from(format!("intent-{}", intent.as_str())))
                .cursor_pointer()
                .on_hover(move |hovered, _, cx| {
                    let name = name.clone();
                    tip.update(cx, |o, cx| {
                        o.card_hint(name, *hovered);
                        cx.notify();
                    });
                })
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    pick.update(cx, |o, cx| {
                        o.choose_intent(intent);
                        cx.notify();
                    });
                })
        });
        // Draw and Measure, a click away: in the card, their keys type.
        let tools = [Tool::Draw, Tool::Measure].map(|tool| {
            let (pick, tip) = (self.overlay.clone(), self.overlay.clone());
            let on = o.session.tool == tool;
            let name: SharedString = format!("{} ({})", tool.label(), o.keys.label(Cmd::Tool(tool))).into();
            card_tool(tool, on, t)
                .id(SharedString::from(format!("card-{}", tool_icon(tool))))
                .cursor_pointer()
                .when(!on, |d| d.hover(|s| s.bg(t.hover)))
                .on_hover(move |hovered, _, cx| {
                    let name = name.clone();
                    tip.update(cx, |o, cx| {
                        o.card_hint(name, *hovered);
                        cx.notify();
                    });
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    pick.update(cx, |o, cx| {
                        o.card_tip = None;
                        o.close_card(window, cx);
                        o.session.set_tool(tool);
                        cx.notify();
                    });
                })
        });
        // A clip of what's in its pin's area, live: in the card, K types.
        let camera = filmable.then(|| {
            let (press, tip) = (self.overlay.clone(), self.overlay.clone());
            let (screen, index) = (card.screen, card.index);
            let name: SharedString = format!("Record this area, live ({}K)", keys::COMMAND).into();
            card_camera(t)
                .id("card-clip")
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .on_hover(move |hovered, _, cx| {
                    let name = name.clone();
                    tip.update(cx, |o, cx| {
                        o.card_hint(name, *hovered);
                        cx.notify();
                    });
                })
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    press.update(cx, |o, cx| {
                        o.card_tip = None;
                        o.clip_of(screen, index, cx);
                        cx.notify();
                    });
                })
        });
        let surface = frozen_glass(&self.overlay, t, card.screen, (ox, oy), 12.)
            .id("card")
            .occlude()
            .absolute()
            .left(px(x as f32))
            .when(!up, |d| d.top(px(below as f32)))
            .when(up, |d| d.bottom(px(above as f32)))
            .w(px(width as f32))
            .p(px(6.))
            .flex()
            .when(!up, |d| d.flex_col())
            .when(up, |d| d.flex_col_reverse())
            .gap(px(4.))
            .text_color(t.primary)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div().flex().items_start().gap(px(6.)).child(div().flex_1().child(card.input.clone())).child(
                    card_cluster(
                        dots.map(IntoElement::into_any_element)
                            .chain(tools.into_iter().map(IntoElement::into_any_element))
                            .chain(camera.map(IntoElement::into_any_element))
                            .chain([talk_button(&self.overlay, o, "card-talk", false)])
                            .chain(trash.map(IntoElement::into_any_element)),
                    ),
                ),
            )
            .children(said_row)
            .child(self.card_note(o, card, (ox, oy), width, up));
        // Opening, it drops into place.
        fade_in(surface, SharedString::from(format!("card-{}", card.key)), -4.).into_any_element()
    }

    /// The name of the card's button under the pointer, in a note as the pill's (`notes_column`): under
    /// the card, in its middle (above it when the card opens upward, away from its pin).
    fn card_note(&self, o: &Overlay, card: &Card, offset: (f64, f64), width: f64, up: bool) -> AnyElement {
        let scale = o.session.screens[card.screen].screen.scale as f32;
        let (overlay, t, screen) = (self.overlay.clone(), o.theme, card.screen);
        let glass = move |_| frozen_glass(&overlay, t, screen, offset, NOTE_RADIUS);
        let notes = notes_column(&self.overlay, o, &[NOTE_CARD], !up, scale, glass);
        let placed = div().absolute().left(px(((width - NOTES_WIDTH) / 2.0) as f32)).w(px(NOTES_WIDTH as f32));
        let placed = match up {
            false => placed.top(gpui::relative(1.)).pt(px(NOTES_GAP as f32)),
            true => placed.bottom(gpui::relative(1.)).pb(px(NOTES_GAP as f32)),
        };
        placed.child(notes).into_any_element()
    }

    /// The right-click menu, at the pointer, on the window (`ww` × `wh`, below `top`).
    fn menu(&self, menu: &Menu, t: Theme, (ox, oy): (f64, f64), (ww, wh): (f64, f64), top: f64) -> AnyElement {
        let height = menu.items.len() as f64 * 26.0 + 10.0;
        let x = (menu.at.0 - ox).min(ww - MENU_WIDTH - 6.0).max(6.0);
        let y = if menu.at.1 - oy + height > wh - 6.0 { menu.at.1 - oy - height } else { menu.at.1 - oy };
        let y = y.max(top + 6.0);
        let rows = menu.items.iter().enumerate().map(|(i, (label, key, item))| {
            let (overlay, hover) = (self.overlay.clone(), self.overlay.clone());
            let item = *item;
            let lit = menu.hovered == Some(i);
            div()
                .id(SharedString::from(format!("menu-{i}")))
                .flex()
                .justify_between()
                .items_center()
                .h(px(26.))
                .px(px(10.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(0, 0.0))
                .text_size(px(13.))
                .cursor_pointer()
                .when(lit, |d| d.bg(t.selected).border_color(t.selected_stroke))
                .on_hover(move |hovered, _, cx| {
                    hover.update(cx, |o, cx| {
                        if let Some(menu) = &mut o.menu {
                            if *hovered {
                                menu.hovered = Some(i);
                            } else if menu.hovered == Some(i) {
                                menu.hovered = None;
                            }
                        }
                        cx.notify();
                    });
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    overlay.update(cx, |o, cx| o.menu_item(item, window, cx));
                })
                .child(label.clone())
                .child(div().opacity(0.55).child(key.clone()))
        });
        let surface = frozen_glass(&self.overlay, t, menu.screen, (ox, oy), 12.)
            .id("menu")
            .occlude()
            .absolute()
            .left(px(x as f32))
            .top(px(y as f32))
            .w(px(MENU_WIDTH as f32))
            .p(px(4.))
            .font_family(controls::font())
            .text_color(t.primary)
            .children(rows);
        fade_in(surface, SharedString::from(format!("menu-{}-{}", menu.at.0, menu.at.1)), -4.).into_any_element()
    }
}

/// The card's text field, on its glass: only a hairline around it.
fn card_look(t: Theme) -> input::Look {
    input::Look {
        text: t.primary,
        placeholder: t.tertiary,
        border: t.card_stroke,
        background: transparent_black(),
        caret: t.accent,
        selection: t.accent.opacity(0.35),
    }
}

fn capitalized(s: &'static str) -> &'static str {
    match s {
        "fix" => "Fix",
        "change" => "Change",
        "question" => "Question",
        "approve" => "Approve",
        "blocking" => "Blocking",
        "important" => "Important",
        "suggestion" => "Suggestion",
        other => other,
    }
}

/// What wakes the clock before its tick (`wake_clock`).
static WAKE: std::sync::OnceLock<futures::channel::mpsc::UnboundedSender<()>> = std::sync::OnceLock::new();

/// Something the clock looks at happened: the overlay changed, a command came from the app, or
/// macOS says a window showed or hid, an app came to the front, the screens changed or the pointer
/// moved (`native::on_system_changes`).
pub fn wake_clock() {
    if let Some(wake) = WAKE.get() {
        let _ = wake.unbounded_send(());
    }
}

/// The clock: the app's commands and what changes with time, then the windows. It runs when
/// something happened (`wake_clock`) and when something is due (`Overlay::due`,
/// `windows::deadline`), never on a timer of its own.
pub fn run_clock(overlay: &Entity<Overlay>, cx: &mut App) {
    let (wake, mut woken) = futures::channel::mpsc::unbounded();
    let _ = WAKE.set(wake);
    crate::native::on_system_changes(wake_clock);
    // What changes the overlay may change its windows.
    cx.observe(overlay, |_, _| wake_clock()).detach();
    // It keeps the overlay as long as the app runs (its windows open from here).
    let overlay = overlay.clone();
    cx.spawn(async move |cx| {
        let mut spin = asides_core::watchdog::Spin::new(SPIN);
        loop {
            if let Some(times) = spin.ran(Instant::now()) {
                let doing = cx.update(|cx| overlay.read(cx).doing()).unwrap_or_default();
                asides_core::log::problem(format_args!("the clock ran {times} times in a second ({doing})"));
            }
            if overlay.update(cx, |o, cx| o.tick(cx)).is_err() {
                break;
            }
            if let Err(err) = crate::windows::sync(&overlay, cx) {
                eprintln!("asides-overlay: {err:#}");
                break;
            }
            crate::windows::ask_folder(&overlay, cx);
            // Only what's still to come: what was due and didn't change waits for something else.
            let now = Instant::now();
            let due = cx
                .update(|cx| {
                    let o = overlay.read(cx);
                    [o.due(), crate::windows::deadline(o)].into_iter().flatten().filter(|at| *at > now).min()
                })
                .ok()
                .flatten();
            let woke = match due {
                Some(at) => {
                    let due = cx.background_executor().timer(at - now);
                    futures::future::select(due, woken.next()).await;
                    true
                }
                None => woken.next().await.is_some(),
            };
            if !woke {
                break;
            }
            while let Ok(()) = woken.try_recv() {}
        }
    })
    .detach();
}

/// The pointer, as a session has it: the screen under it, and where on it (none in development
/// windows, which show only part of the screen).
fn pointer(spec: &Spec) -> Option<(usize, f64, f64)> {
    if spec.windowed.is_some() {
        return None;
    }
    let (mx, my) = crate::native::mouse();
    crate::windows::pointer_screen(&spec.screens).map(|i| {
        let f = spec.screens[i].frame;
        (i, mx - f.x, f.y + f.height - my)
    })
}

/// The part of each screen the Dock and the menu bar leave (see `Overlay::visible`).
fn visible_frames(screens: &[SpecScreen]) -> Vec<PtRect> {
    screens.iter().map(|s| crate::native::visible_frame(s.frame)).collect()
}

#[cfg(test)]
mod tests {
    use asides_core::inspect::{Earlier, Guide, Run, Screen, Units};
    use asides_core::overlay::Restore;
    use gpui::{Font, FontFeatures, font};

    use super::*;
    use crate::glass::{Backdrop, Pieces};

    /// R on a large aside, 300 pins and 300 measurements with 20 guides (720 labels): it all comes
    /// back, and its first frame's work for each label (shaping its text in the overlay's fonts,
    /// in each system's text system: CoreText, DirectWrite, cosmic-text; and its glass) goes
    /// through. Each line shaped once made its own copy of its font, which CoreText measured
    /// again: 18 ms on an M-series Mac, more than a frame; 4 ms after. Not timed here: on CI's
    /// shared machines it took 11 ms (macOS) to 31 ms (Windows), over a frame in some runs and not
    /// in others, and a test that fails by chance blocks every merge.
    #[test]
    fn restores_a_large_aside() {
        let screen = Screen { name: None, width: 1512.0, height: 945.0, scale: 2.0 };
        let n = |points: f64| num(points, 2.0, Units::Pt);
        let frame = Frame::filled(3024, 1890, 0xf6f7f9);
        let backdrop = Backdrop::of(&frame);
        let at = |i: usize| (40.0 + (i * 37 % 1400) as f64, 60.0 + (i * 53 % 840) as f64);
        let held: Vec<Measurement> = (0..300)
            .map(|i| {
                let (x, y) = at(i);
                let run = |a: f64, b: f64| Run { start: a, end: b, open_start: false, open_end: false };
                match i % 3 {
                    0 => Measurement::Distance {
                        x,
                        y,
                        across: run(x - 40.0, x + i as f64),
                        down: run(y - 20.0, y + 30.0),
                    },
                    _ => Measurement::Area { rect: PtRect::new(x, y, 20.0 + i as f64 / 3.0, 16.0), snapped: true },
                }
            })
            .collect();
        let guides =
            (0..20).map(|i| Guide { axis: [Axis::X, Axis::Y][i % 2], position: 30.0 + i as f64 * 41.0 }).collect();
        let saved = Saved { guides: vec![guides], held: vec![held] };
        let pins = (1..=300)
            .map(|n| {
                let (x, y) = at(n as usize + 7);
                let area = (n % 2 == 0).then(|| PtRect::new(x, y, 80.0, 30.0));
                let moved = (n % 3 == 0).then_some((60.0, 20.0));
                Earlier { number: n, at: (x, y), area, region: area, moved, ..Earlier::default() }
            })
            .collect();
        let earlier = vec![pins];

        let text_system = gpui::TextSystem::of_platform();
        crate::controls::init_fonts(&text_system);
        let label = Font {
            weight: FontWeight::SEMIBOLD,
            features: FontFeatures(Arc::new(vec![("tnum".into(), 1)])),
            ..font(crate::controls::font())
        };
        let number = Font { weight: FontWeight::BOLD, ..font(crate::controls::font()) };
        let mut session = Session::new(vec![Session::screen(screen, frame)], Tolerance::DEFAULT, Units::Pt);
        let mut glass = Pieces::default();
        glass.next_frame(0);
        assert_eq!(session.press_restore(&saved, &earlier), Restore::Back { pins: true, measured: true });
        let state = &session.screens[0];
        let mut texts = Vec::new();
        for m in &state.held {
            match m {
                Measurement::Distance { across, down, .. } => {
                    texts.push((n(across.len()), m.bounds()));
                    texts.push((n(down.len()), m.bounds()));
                }
                Measurement::Area { rect, .. } => {
                    texts.push((format!("{} × {}", n(rect.width), n(rect.height)), *rect))
                }
            }
        }
        for g in &state.guides {
            texts.push((n(g.position), PtRect::new(g.position, 14.0, 44.0, 20.0)));
        }
        for (text, r) in &texts {
            text_system.layout_line_in(text, &label, px(11.));
            glass.get(0, &backdrop, backdrop.cover([r.x * 2.0, r.y * 2.0, r.x * 2.0 + 88.0, r.y * 2.0 + 40.0]));
        }
        for e in &state.earlier {
            text_system.layout_line_in(&e.number.to_string(), &number, px(11.));
        }
        assert_eq!((texts.len(), state.earlier.len()), (420, 300));
    }
}
