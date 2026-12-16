//! The asides window's look, after pingpong's (`pingpong-ui`): quiet surfaces, one hairline weight,
//! a glass pill behind what's selected, settings as cards of rows that each say what they do, color
//! kept for status, and asides' soft blue for the one main action. Warm grays in dark mode, white in
//! light mode. Each control takes the [`Theme`] it paints with.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationElement, AnimationExt, AnyElement, AnyView, App, BorderStyle, Bounds, BoxShadow, ClickEvent,
    DispatchPhase, Div, ElementId, Entity, FocusHandle, FontWeight, HitboxBehavior, Hsla, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle, SharedString, Stateful, Window,
    WindowAppearance, anchored, canvas, deferred, div, point, prelude::*, px, quad, size, svg,
};

use crate::style;

/// What a control calls with its new value.
type Handler<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;
type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Type sizes (points).
pub struct Type;

impl Type {
    pub const META: f32 = 11.0;
    pub const BODY: f32 = 13.0;
    pub const TITLE: f32 = 15.0;
    pub const DISPLAY: f32 = 22.0;
}

pub struct Radius;

impl Radius {
    pub const CHIP: f32 = 5.0;
    pub const CONTROL: f32 = 6.0;
    pub const ROW: f32 = 7.0;
    pub const CARD: f32 = 10.0;
    pub const PANEL: f32 = 12.0;
}

pub struct Metrics;

impl Metrics {
    /// A page's own strip of actions along its top (History's): on a Mac it's the title bar, on
    /// Windows under it.
    pub const TOOLBAR: f32 = 44.0;
    /// The strip along the window's top, its title bar, as helio has it: on a Mac the traffic
    /// lights' lane, a page's title beneath it; on Windows the caption buttons' height (they're
    /// over a page's strip).
    pub const TITLE_BAR: f32 = if cfg!(target_os = "macos") { 44.0 } else { 32.0 };
    /// Windows: the air above the sidebar's first row, as below its foot (no traffic lights).
    pub const SIDEBAR_EDGE: f32 = 14.0;
    /// The air the sidebar's rows keep above the first.
    pub const NAV_TOP: f32 = 6.0;
    pub const SIDEBAR: f32 = 216.0;
    pub const NAV_ROW: f32 = 28.0;
    pub const SETTINGS_ROW: f32 = 50.0;
    pub const CONTROL: f32 = 26.0;
    /// A stepper: its value in 56 points between two arrows of `CONTROL - 4`. A field in the rows
    /// around one is as wide (the color's, over Room around a pin).
    pub const STEPPER: f32 = 104.0;
    /// A page's column.
    pub const FORM: f32 = 640.0;
}

/// What floats over the window paints in this order (`deferred` priorities).
pub const MENU_LAYER: usize = 3;

// --- Transitions ---

/// How long what opens and closes (menus, lists, pages, cards, tips) takes to fade.
pub const FADE: Duration = Duration::from_millis(140);

/// How long a width takes to ease (`Grow`): shorter than a fade, for the edges to be there as the
/// words they go around have faded in (`Slot`). As long, they still closed in on short words for
/// as long again, after the words had changed.
pub const RESIZE: Duration = Duration::from_millis(100);

/// Eased out: quick to start, gentle to settle.
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// `element` fades in when it first shows under `id`, rising `rise` points into place (its top
/// margin: none of its own).
pub fn fade_in<E: IntoElement + Styled + 'static>(
    element: E,
    id: impl Into<ElementId>,
    rise: f32,
) -> AnimationElement<E> {
    element
        .with_animation(id, Animation::new(FADE).with_easing(ease), move |el, d| el.opacity(d).mt(px(rise * (1.0 - d))))
}

/// A selection whose glass pill slides from one item to the next: each item notes where it's laid
/// out (`Glide::item`), and a layer behind them paints the pill there (`Glide::layer`), after.
#[derive(Clone)]
pub struct Glide(Entity<GlideState>);

#[derive(Default)]
pub struct GlideState {
    /// Where each item is in the window, this frame.
    items: HashMap<usize, Bounds<Pixels>>,
    selected: Option<usize>,
    /// Where the pill slides from, and since when; where it was last drawn.
    from: Option<(Bounds<Pixels>, Instant)>,
    last: Option<Bounds<Pixels>>,
}

impl Glide {
    pub fn new(cx: &mut App) -> Glide {
        Glide(cx.new(|_| GlideState::default()))
    }

    /// One kept in the window under `id` (for a control drawn anew each frame).
    pub fn keyed(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Glide {
        Glide(window.use_keyed_state(id, cx, |_, _| GlideState::default()))
    }

    /// Goes in item `i`, which is `relative()`: notes where it is.
    pub fn item(&self, i: usize) -> impl IntoElement + use<> {
        let state = self.0.clone();
        canvas(
            move |bounds, _, cx| {
                state.update(cx, |s, _| {
                    s.items.insert(i, bounds);
                })
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// Goes behind the items (their container's first child): the pill behind item `selected`.
    pub fn layer(&self, selected: Option<usize>, fill: Hsla, stroke: Hsla, radius: f32) -> impl IntoElement + use<> {
        let state = self.0.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let (rect, moving) = state.update(cx, |s, _| s.step(selected));
                if let Some(r) = rect {
                    window.paint_quad(quad(r, px(radius), fill, px(1.), stroke, BorderStyle::Solid));
                }
                if moving {
                    window.request_animation_frame();
                }
            },
        )
        // It paints where the items are: it takes no room (in a scroll area, none to scroll).
        .absolute()
        .top_0()
        .left_0()
        .size_0()
    }
}

impl GlideState {
    /// Where the pill is now, and whether it's still sliding. Selected anew, it slides from where
    /// it was; the same one moving (scrolled), it follows.
    fn step(&mut self, selected: Option<usize>) -> (Option<Bounds<Pixels>>, bool) {
        let target = selected.and_then(|i| self.items.get(&i).copied());
        if selected != self.selected {
            self.from = self.last.filter(|_| target.is_some()).map(|last| (last, Instant::now()));
            self.selected = selected;
        }
        let (rect, moving) = match (self.from, target) {
            (Some((from, since)), Some(to)) => {
                let t = since.elapsed().as_secs_f32() / FADE.as_secs_f32();
                (Some(lerp(from, to, ease(t))), t < 1.0)
            }
            _ => (target, false),
        };
        if !moving {
            self.from = None;
        }
        self.last = rect;
        // Measured again next frame.
        self.items.clear();
        (rect, moving)
    }
}

fn lerp(a: Bounds<Pixels>, b: Bounds<Pixels>, t: f32) -> Bounds<Pixels> {
    let l = |x: Pixels, y: Pixels| x + (y - x) * t;
    Bounds::new(
        point(l(a.origin.x, b.origin.x), l(a.origin.y, b.origin.y)),
        size(l(a.size.width, b.size.width), l(a.size.height, b.size.height)),
    )
}

/// What fades in as it opens and out as it closes: open or not, where it started from, and since
/// when. Reversing mid-fade starts from where it currently is instead of snapping to 0 or 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fade {
    open: bool,
    from: f32,
    since: Option<Instant>,
}

impl Fade {
    pub fn new(open: bool) -> Fade {
        Fade { open, from: if open { 1.0 } else { 0.0 }, since: None }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set(&mut self, open: bool) {
        if self.open != open {
            *self = Fade { open, from: self.shown(), since: Some(Instant::now()) };
        }
    }

    /// Still fading: draw it again next frame.
    pub fn moving(&self) -> bool {
        let Some(since) = self.since else { return false };
        let distance = (if self.open { 1.0 } else { 0.0 } - self.from).abs();
        distance > f32::EPSILON && since.elapsed().as_secs_f32() < FADE.as_secs_f32() * distance
    }

    /// How much of it shows, 0 to 1.
    pub fn shown(&self) -> f32 {
        self.shown_within(1.0)
    }

    /// How much of it shows, 0 to 1, fading in that `part` of the time.
    fn shown_within(&self, part: f32) -> f32 {
        let target = if self.open { 1.0 } else { 0.0 };
        let Some(since) = self.since else { return target };
        let distance = (target - self.from).abs();
        if distance <= f32::EPSILON {
            return target;
        }
        let t = since.elapsed().as_secs_f32() / (FADE.as_secs_f32() * part * distance);
        self.from + (target - self.from) * ease(t)
    }
}

/// A width easing to another (`RESIZE` long), a step at a time: what grows in or shrinks away beside
/// others, which move along with it. It changes only when stepped, for its window to take the new
/// size as it's drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Grow {
    drawn: f32,
    from: f32,
    to: f32,
    since: Option<Instant>,
}

impl Grow {
    /// At `width`, going nowhere.
    pub fn at(width: f32) -> Grow {
        Grow { drawn: width, from: width, to: width, since: None }
    }

    /// Heads for `to`, from the width drawn now.
    pub fn set(&mut self, to: f32) {
        if !self.heads_for(to) {
            *self = Grow { drawn: self.drawn, from: self.drawn, to, since: Some(Instant::now()) };
        }
    }

    pub fn heads_for(&self, to: f32) -> bool {
        (self.to - to).abs() < 0.01
    }

    /// The width to draw now; whether it changed.
    pub fn step(&mut self) -> bool {
        let Some(since) = self.since else { return false };
        let t = since.elapsed().as_secs_f32() / RESIZE.as_secs_f32();
        let before = self.drawn;
        if t >= 1.0 {
            (self.drawn, self.since) = (self.to, None);
        } else {
            self.drawn = self.from + (self.to - self.from) * ease(t);
        }
        self.drawn != before
    }

    pub fn moving(&self) -> bool {
        self.since.is_some()
    }

    pub fn drawn(&self) -> f32 {
        self.drawn
    }

    /// How much of it shows, 0 to 1: growing in from nothing or shrinking away to nothing, as wide
    /// as it's drawn of the most it takes; otherwise all of it.
    pub fn shown(&self) -> f32 {
        let most = self.from.max(self.to);
        if self.from.min(self.to) > 0.0 {
            1.0
        } else if most > 0.0 {
            self.drawn / most
        } else {
            0.0
        }
    }
}

/// A place in a row whose width changes smoothly (`Grow`), what's after it moving along: what it
/// shows, its width as drawn (none before it's measured: as wide as it takes), and the width it
/// takes, measured as it's drawn. Something else comes in unseen, at the width drawn, until it's
/// measured; then it fades in as what it showed fades out (`was`), while the width eases to its
/// own: shown at once, the new words were there before the edge moved, which trailed them. With
/// nothing to show, it shrinks away. It changes only when stepped, for its window to take the
/// row's new width as it's drawn.
#[derive(Clone, Debug)]
pub struct Slot<T> {
    shows: Option<T>,
    width: Option<Grow>,
    natural: Option<f32>,
    /// What it showed before, fading out, and how much of it showed as it began to.
    was: Option<(T, f32)>,
    /// What it shows, fading in (open from the moment it's measured).
    swap: Fade,
}

impl<T: Clone + PartialEq> Slot<T> {
    /// Showing `shows`, as wide as it takes.
    pub fn new(shows: T) -> Slot<T> {
        Slot { shows: Some(shows), width: None, natural: None, was: None, swap: Fade::new(true) }
    }

    /// Showing nothing: what comes grows in.
    pub fn empty() -> Slot<T> {
        Slot { shows: None, width: Some(Grow::default()), natural: None, was: None, swap: Fade::new(true) }
    }

    pub fn shows(&self) -> Option<&T> {
        self.shows.as_ref()
    }

    /// Drawn, what it shows takes `width`.
    pub fn measured(&mut self, width: f32) {
        self.natural = Some(width);
        self.width.get_or_insert(Grow::at(width));
    }

    /// Its width as drawn, on a screen's pixels (`scale` of them to a point); none: as wide as what
    /// it shows takes.
    pub fn width(&self, scale: f32) -> Option<f32> {
        self.width.map(|g| (g.drawn() * scale).round() / scale)
    }

    /// How much of what it shows shows, growing in or shrinking away (`Grow::shown`).
    pub fn shown(&self) -> f32 {
        self.width.map_or(1.0, |g| g.shown())
    }

    /// How much of what it shows shows as it comes in for what it showed, 0 to 1.
    pub fn fading_in(&self) -> f32 {
        self.swap.shown()
    }

    /// What it showed before, fading out, and how much of it shows: gone halfway, for the two not
    /// to show as one blur.
    pub fn was(&self) -> Option<(&T, f32)> {
        self.was.as_ref().map(|(was, from)| (was, from * (1.0 - self.swap.shown_within(0.5))))
    }

    /// The width it heads for, to show `wanted`: none until that's measured.
    fn target(&self, wanted: Option<&T>) -> Option<f32> {
        if wanted.is_some() { self.natural } else { Some(0.0) }
    }

    /// Still to change, to show `wanted`: what it shows, or its width.
    pub fn moving(&self, wanted: Option<&T>) -> bool {
        let heading = |g: &Grow| g.moving() || self.target(wanted).is_some_and(|to| !g.heads_for(to));
        wanted != self.shows.as_ref() || self.width.as_ref().is_some_and(heading) || self.was.is_some()
    }

    /// A step on, to show `wanted`: how much wider it's drawn (on a screen's pixels, as `width`),
    /// when anything changed or its width is easing. Each step is drawn, and the drawing asks for
    /// the next: one too small to show (the first, as the ease starts) stopped them until something
    /// else drew the pill, and the width jumped most of the way.
    pub fn step(&mut self, wanted: Option<&T>, scale: f32) -> Option<f32> {
        let before = self.width(scale).unwrap_or_default();
        let mut changed = false;
        if wanted.is_some() && wanted != self.shows.as_ref() {
            // What shows more fades out from there: another comes before the last came in.
            let shown = self.was().map(|(_, shown)| shown);
            let was = self.was.take().zip(shown).map(|((was, _), shown)| (was, shown));
            self.was = match (self.shows.take().map(|shows| (shows, self.swap.shown())), was) {
                (Some(shows), Some(was)) => Some(if shows.1 >= was.1 { shows } else { was }),
                (shows, was) => shows.or(was),
            };
            self.swap = Fade::new(self.was.is_none());
            (self.shows, self.natural, changed) = (wanted.cloned(), None, true);
        }
        let to = self.target(wanted);
        if wanted.is_some() && to.is_some() {
            self.swap.set(true);
        }
        if let Some(g) = &mut self.width {
            if let Some(to) = to {
                g.set(to);
            }
            changed |= g.step() || g.moving();
            if wanted.is_none() && self.shows.is_some() && !g.moving() {
                (self.shows, changed) = (None, true);
            }
        }
        changed |= self.swap.moving();
        if self.was.is_some() && self.swap.is_open() && !self.swap.moving() {
            (self.was, changed) = (None, true);
        }
        changed.then(|| self.width(scale).unwrap_or_default() - before)
    }
}

/// A note by the pill (a toast, a button's name): it fades in as it shows and out as it goes, and as
/// it says something else its width eases to it, the words fading from one to the other (`Slot`).
/// It changes only when stepped, a frame at a time while it does.
#[derive(Clone, Debug)]
pub struct Note<T> {
    says: Slot<T>,
    fade: Fade,
    height: Option<f32>,
}

impl<T: Clone + PartialEq> Note<T> {
    /// Saying `says`, fading in.
    pub fn new(says: T) -> Note<T> {
        let mut fade = Fade::new(false);
        fade.set(true);
        Note { says: Slot::new(says), fade, height: None }
    }

    /// What it says as last stepped (fading out, what it said last): drawn before the step, what's
    /// wanted showed in full for a frame, before the words it was to fade in for.
    pub fn says(&self) -> Option<&T> {
        self.says.shows()
    }

    /// Its words' width as drawn (`Slot::width`).
    pub fn width(&self, scale: f32) -> Option<f32> {
        self.says.width(scale)
    }

    /// How much of its words show, coming in for what it said (`Slot::fading_in`).
    pub fn fading_in(&self) -> f32 {
        self.says.fading_in()
    }

    /// What it said before, fading out, and how much of it shows (`Slot::was`).
    pub fn said(&self) -> Option<(&T, f32)> {
        self.says.was()
    }

    /// Drawn, its words take `width`.
    pub fn measured(&mut self, width: f32) {
        self.says.measured(width);
    }

    /// Drawn, it's `height` tall.
    pub fn sized(&mut self, height: f32) {
        self.height = Some(height);
    }

    /// The room it takes among the others, `gap` after it, as much as it shows: fading in, it
    /// pushes them along; fading out, they close in on its place.
    pub fn room(&self, gap: f32) -> f32 {
        self.height.map_or(0.0, |h| (h + gap) * self.shown())
    }

    /// How much of it shows, 0 to 1.
    pub fn shown(&self) -> f32 {
        self.fade.shown()
    }

    /// A step on, to say `wanted` (none: it fades out, as wide as it was): whether to draw it again.
    pub fn step(&mut self, wanted: Option<&T>, scale: f32) -> bool {
        self.fade.set(wanted.is_some());
        let eased = wanted.is_some() && self.says.step(wanted, scale).is_some();
        eased || self.fade.moving()
    }

    /// Faded out.
    pub fn gone(&self) -> bool {
        !self.fade.is_open() && !self.fade.moving()
    }
}

// --- Keyboard focus ---

thread_local! {
    /// The keyboard moved the focus last (Tab, the arrows), not a click: what has it shows a ring.
    /// A click hides it again, as in macOS.
    static KEYBOARD: Cell<bool> = const { Cell::new(false) };
    /// What the keyboard just moved to is still to be scrolled into view.
    static REVEAL: Cell<bool> = const { Cell::new(false) };
    /// The window's scroll areas, as last drawn: what the keyboard moves to is scrolled into view in
    /// the one it's in.
    static SCROLL_AREAS: RefCell<Vec<ScrollHandle>> = const { RefCell::new(Vec::new()) };
}

/// The keyboard moved the focus: what has it shows a ring, scrolled into view.
pub fn keyboard_moved() {
    KEYBOARD.set(true);
    REVEAL.set(true);
}

/// A click: rings go. Whether one showed (to draw again).
pub fn clicked() -> bool {
    KEYBOARD.replace(false)
}

/// The ring shows on what has the focus.
pub fn keyboard_focus() -> bool {
    KEYBOARD.get()
}

/// The scroll areas drawn, for what the keyboard moves to to be scrolled into view.
pub fn scroll_areas(areas: impl IntoIterator<Item = ScrollHandle>) {
    SCROLL_AREAS.set(areas.into_iter().collect());
}

/// A control's focus handle, in the tab order: kept under `id` while the control is drawn.
pub fn focus_handle(id: String, window: &mut Window, cx: &mut App) -> FocusHandle {
    let id = ElementId::Name(id.into());
    window.use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true)).read(cx).clone()
}

/// Whether `focus` shows a ring: it has the focus, and the keyboard moved it there.
pub fn ringed(focus: &FocusHandle, window: &Window) -> bool {
    keyboard_focus() && focus.is_focused(window)
}

/// The ring around what has the focus (in a parent with `relative()`), `outset` outside its edge
/// (negative: inside, where a scroll area or a card would cut it), its corners `radius` round as
/// the edge's. Just moved to, it's scrolled into view.
pub fn focus_ring(t: Theme, radius: f32, outset: f32) -> impl IntoElement {
    // On white, the soft blue is faint: the deeper one, as the basics' step that's playing.
    let ink = if t.dark { t.accent.opacity(0.85) } else { hex(style::UI_DEEP, 1.0) };
    canvas(
        |bounds, window, _| {
            if REVEAL.replace(false) {
                reveal(bounds, window);
            }
        },
        move |bounds, _, window, _| {
            let corner = px((radius + outset).max(2.));
            window.paint_quad(quad(bounds, corner, hex(0, 0.0), px(2.), ink, BorderStyle::Solid));
        },
    )
    .absolute()
    .top(px(-outset))
    .left(px(-outset))
    .right(px(-outset))
    .bottom(px(-outset))
}

/// Scrolls the area `bounds` is drawn in (as its clip says) to show all of it, or its top.
fn reveal(bounds: Bounds<Pixels>, window: &mut Window) {
    let clip = window.content_mask().bounds;
    // In a scroll area, it's clipped to it: inside it across, from its top down (scrolled out of
    // view below, the clip is empty, past its bottom). The strip above a page isn't.
    let area = SCROLL_AREAS.with_borrow(|areas| {
        areas
            .iter()
            .find(|a| {
                let view = a.bounds();
                clip.left() >= view.left() - px(1.)
                    && clip.right() <= view.right() + px(1.)
                    && clip.top() >= view.top() - px(1.)
            })
            .cloned()
    });
    if let Some(area) = area {
        scroll_into_view(&area, bounds, px(12.), window);
    }
}

/// Scrolls `area` to show all of `bounds` (drawn in it), `margin` clear of its edges, or its top.
pub fn scroll_into_view(area: &ScrollHandle, bounds: Bounds<Pixels>, margin: Pixels, window: &mut Window) {
    let (view, offset) = (area.bounds(), area.offset());
    let mut y = offset.y;
    if bounds.bottom() + margin > view.bottom() {
        y -= bounds.bottom() + margin - view.bottom();
    }
    let top = bounds.top() + (y - offset.y);
    if top - margin < view.top() {
        y += view.top() - (top - margin);
    }
    let y = y.clamp(-area.max_offset().height, px(0.));
    if y != offset.y {
        area.set_offset(point(offset.x, y));
        // Drawn again next frame (`refresh` does nothing while drawing).
        window.request_animation_frame();
    }
}

/// Up and Down (Left and Right, `across`), Home and End, among `count` things side by side, the
/// `at`th one the keyboard's: the one they go to, with no modifier down.
pub fn arrow_step(e: &KeyDownEvent, at: Option<usize>, count: usize, across: bool) -> Option<usize> {
    let m = &e.keystroke.modifiers;
    if m.platform || m.alt || m.control || m.shift {
        return None;
    }
    step(&e.keystroke.key, at, count, across)
}

/// `key` among `count` things, the `at`th one the keyboard's: the one it goes to, if it's an arrow
/// (Left and Right, `across`; else Up and Down), Home or End. The ends stop it; from none, the first
/// arrow goes to the first, or back to the last, as in a menu.
pub fn step(key: &str, at: Option<usize>, count: usize, across: bool) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let (back, on) = if across { ("left", "right") } else { ("up", "down") };
    Some(match (key, at) {
        ("home", _) => 0,
        ("end", _) => last,
        (k, None) if k == on => 0,
        (k, None) if k == back => last,
        (k, Some(i)) if k == on => (i + 1).min(last),
        (k, Some(i)) if k == back => i.saturating_sub(1),
        _ => return None,
    })
}

/// A scroll area's bar, beside it (in a parent with `relative()`, after it): a thin thumb as long as
/// the part that shows, when there's more than shows. Dragged, it scrolls; a click beside it jumps
/// there.
pub fn scrollbar(id: impl Into<ElementId>, handle: &ScrollHandle, t: Theme) -> impl IntoElement {
    let (handle, id) = (handle.clone(), id.into());
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let view = handle.bounds().size.height;
            let max = handle.max_offset().height;
            if max <= px(0.5) || view <= px(0.) {
                return;
            }
            let length = (view * (view / (view + max))).max(px(28.)).min(bounds.size.height);
            let room = bounds.size.height - length;
            let thumb = |offset: Pixels| bounds.origin.y + room * (-offset / max).clamp(0., 1.);
            // Where the thumb was grabbed, from its top, while it's dragged.
            let grab = window.use_keyed_state(id.clone(), cx, |_, _| None::<Pixels>);
            let dragging = grab.read(cx).is_some();
            let hovered = hitbox.is_hovered(window) || dragging;
            let top = thumb(handle.offset().y);
            let width = if hovered { px(7.) } else { px(5.) };
            let rect = Bounds::new(point(bounds.right() - width - px(3.), top + px(2.)), size(width, length - px(4.)));
            let ink = t.primary.opacity(if hovered { 0.38 } else { 0.22 });
            window.paint_quad(quad(rect, px(3.5), ink, px(0.), ink, BorderStyle::Solid));
            // Scrolled to where the thumb's top goes.
            let scroll_to = {
                let handle = handle.clone();
                move |thumb_top: Pixels| {
                    let along = ((thumb_top - bounds.origin.y) / room).clamp(0., 1.);
                    handle.set_offset(point(handle.offset().x, -(max * along)));
                }
            };
            let (h, g, to) = (hitbox.clone(), grab.clone(), scroll_to.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !h.is_hovered(window) {
                    return;
                }
                let y = e.position.y;
                // On the thumb, it's held where it was grabbed; beside it, the thumb comes there.
                let at = if y >= top && y <= top + length { y - top } else { length / 2. };
                if !(y >= top && y <= top + length) {
                    to(y - at);
                }
                g.update(cx, |grab, _| *grab = Some(at));
                cx.stop_propagation();
                window.refresh();
            });
            let (g, to) = (grab.clone(), scroll_to);
            window.on_mouse_event(move |e: &MouseMoveEvent, _, window, cx| {
                if let Some(at) = *g.read(cx) {
                    if e.pressed_button.is_none() {
                        g.update(cx, |grab, _| *grab = None);
                    } else {
                        to(e.position.y - at);
                    }
                    window.refresh();
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, _, window, cx| {
                if grab.read(cx).is_some() {
                    grab.update(cx, |grab, _| *grab = None);
                    window.refresh();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .right_0()
    .h_full()
    .w(px(13.))
}

pub fn hex(value: u32, alpha: f32) -> Hsla {
    let mut c = Hsla::from(gpui::rgb(value));
    c.a = alpha;
    c
}

fn white(alpha: f32) -> Hsla {
    hex(0xffffff, alpha)
}

fn black(alpha: f32) -> Hsla {
    hex(0x000000, alpha)
}

/// Every color a page needs, for one appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    /// Text and marks, from the most to the least prominent.
    pub primary: Hsla,
    pub secondary: Hsla,
    pub tertiary: Hsla,
    pub quaternary: Hsla,
    /// Glass, after Diri's: the window blurs what's behind it, under these tints. The work surface
    /// (what's read) is the densest; the sidebar lets more of the desktop through.
    pub background: Hsla,
    pub sidebar: Hsla,
    /// Setup, read through at first launch: near solid, as over a page of text behind the window,
    /// the glass let its lines show through the words.
    pub reading: Hsla,
    /// Menus and tooltips.
    pub floating: Hsla,
    pub floating_stroke: Hsla,
    /// One-point separators.
    pub hairline: Hsla,
    /// A card of rows: its fill (near solid: over a bright or busy desktop, a faint one left its
    /// text hard to read) and outline.
    pub card: Hsla,
    pub card_stroke: Hsla,
    pub hover: Hsla,
    /// Held down (Windows' caption buttons), as helio's.
    pub pressed: Hsla,
    /// The glass pill behind a selected row or segment.
    pub selected: Hsla,
    pub selected_stroke: Hsla,
    /// A field or a quiet button (search, text, choices, steppers, keys): the cards' own fill and
    /// outline, so a control on a card and one beside it look alike. `control_hover` is one step
    /// on: hovered, and what's set in a surface (a segmented control's track, a switch turned off,
    /// an icon's square), solid, so it's one shade on the window and on a card.
    pub control: Hsla,
    pub control_hover: Hsla,
    pub control_stroke: Hsla,
    /// asides' soft blue: the main action (Send), as on the pill.
    pub accent: Hsla,
    pub on_accent: Hsla,
    /// Status: on and well, needs attention, wrong or destructive.
    pub fresh: Hsla,
    pub attention: Hsla,
    pub danger: Hsla,
}

impl Theme {
    pub fn dark() -> Theme {
        Theme {
            dark: true,
            primary: hex(0xedebe7, 1.0),
            secondary: white(0.62),
            tertiary: white(0.42),
            quaternary: white(0.26),
            background: hex(0x1d1c1a, 0.82),
            sidebar: hex(0x262422, 0.6),
            reading: hex(0x1d1c1a, 0.96),
            floating: hex(0x33312e, 1.0),
            floating_stroke: white(0.09),
            hairline: white(0.07),
            card: hex(0x2a2826, 0.94),
            card_stroke: white(0.10),
            hover: white(0.06),
            pressed: white(0.10),
            selected: white(0.10),
            selected_stroke: white(0.09),
            // Controls are near solid: on glass, translucent ones disappear over a light desktop.
            control: hex(0x2a2826, 0.94),
            control_hover: hex(0x33312f, 0.96),
            control_stroke: white(0.10),
            accent: hex(style::UI, 1.0),
            on_accent: hex(style::UI_INK, 1.0),
            fresh: hex(0x34c759, 1.0),
            attention: hex(0xf5a623, 1.0),
            danger: hex(0xf5453a, 1.0),
        }
    }

    pub fn light() -> Theme {
        Theme {
            dark: false,
            primary: hex(0x1c1b19, 1.0),
            secondary: black(0.58),
            tertiary: black(0.45),
            quaternary: black(0.26),
            background: hex(0xffffff, 0.86),
            sidebar: hex(0xf5f4f2, 0.74),
            reading: hex(0xffffff, 0.96),
            floating: hex(0xffffff, 1.0),
            floating_stroke: black(0.10),
            hairline: black(0.08),
            card: hex(0xffffff, 0.94),
            card_stroke: black(0.09),
            hover: black(0.045),
            pressed: black(0.08),
            selected: hex(0xffffff, 0.92),
            selected_stroke: black(0.09),
            control: hex(0xffffff, 0.94),
            control_hover: hex(0xf1f0ee, 0.97),
            control_stroke: black(0.10),
            accent: hex(style::UI, 1.0),
            on_accent: hex(style::UI_INK, 1.0),
            fresh: hex(0x248a3d, 1.0),
            attention: hex(0xb26a00, 1.0),
            danger: hex(0xd70015, 1.0),
        }
    }

    /// The theme for the system's appearance (in development, `ASIDES_WINDOW_APPEARANCE`'s, `light`
    /// or `dark`, whatever the system's): the asides window's and the overlay's alike.
    pub fn of(appearance: WindowAppearance) -> Theme {
        let forced = match std::env::var("ASIDES_WINDOW_APPEARANCE").as_deref() {
            Ok("light") => Some(WindowAppearance::Light),
            Ok("dark") => Some(WindowAppearance::Dark),
            _ => None,
        };
        match forced.unwrap_or(appearance) {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Theme::dark(),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Theme::light(),
        }
    }
}

static UI_FONT: std::sync::OnceLock<SharedString> = std::sync::OnceLock::new();
static MONO_FONT: std::sync::OnceLock<SharedString> = std::sync::OnceLock::new();

/// Once, before a window opens: the fonts, of those this system has (helio's). A Mac's own; on
/// Windows Segoe UI Variable (Windows 11's), else Segoe UI, and Cascadia Mono, else Consolas; on
/// Linux the desktop's own, as fontconfig names them, else the likeliest.
pub fn init_fonts(text_system: &gpui::TextSystem) {
    if cfg!(target_os = "macos") {
        return;
    }
    let names: std::collections::HashSet<String> = text_system.all_font_names().into_iter().collect();
    #[cfg_attr(target_os = "macos", allow(unused_variables))]
    let pick = |candidates: &[&'static str]| -> SharedString {
        candidates.iter().find(|c| names.contains(**c)).copied().unwrap_or(candidates[candidates.len() - 1]).into()
    };
    #[cfg(target_os = "linux")]
    {
        let desktop = |family: &str| -> Option<SharedString> {
            let out = std::process::Command::new("fc-match").args(["-f", "%{family[0]}", family]).output().ok()?;
            let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
            names.contains(&name).then(|| name.into())
        };
        let sans = desktop("sans-serif")
            .unwrap_or_else(|| pick(&["Inter", "Adwaita Sans", "Cantarell", "Ubuntu", "Noto Sans", "DejaVu Sans"]));
        let mono = desktop("monospace")
            .unwrap_or_else(|| pick(&["Adwaita Mono", "Ubuntu Mono", "Noto Sans Mono", "DejaVu Sans Mono"]));
        let _ = UI_FONT.set(sans);
        let _ = MONO_FONT.set(mono);
    }
    #[cfg(windows)]
    {
        let _ = UI_FONT.set(pick(&["Segoe UI Variable Text", "Segoe UI"]));
        let _ = MONO_FONT.set(pick(&["Cascadia Mono", "Consolas"]));
    }
}

/// The text's font ([`init_fonts`]).
pub fn font() -> SharedString {
    UI_FONT.get().cloned().unwrap_or_else(|| ".SystemUIFont".into())
}

/// Markdown's, as it's edited ([`init_fonts`]).
pub fn mono_font() -> SharedString {
    MONO_FONT.get().cloned().unwrap_or_else(|| {
        match () {
            _ if cfg!(windows) => "Consolas",
            _ if cfg!(target_os = "linux") => "DejaVu Sans Mono",
            _ => "Menlo",
        }
        .into()
    })
}

/// Where the window is moved from: an empty part of a strip along the top. Nothing on it may be
/// clickable: Windows takes a press there for its own (a move, a double-click maximizing). A Mac's
/// title bar moves it anyway.
pub fn drag_area() -> Div {
    let area = div().window_control_area(gpui::WindowControlArea::Drag);
    // Windows asks the app what's under the pointer; macOS and X11 window managers are asked to
    // move the window by this press.
    #[cfg(target_os = "linux")]
    let area = area
        .on_mouse_down(gpui::MouseButton::Left, |event, window, _| match event.click_count {
            2 => window.zoom_window(),
            _ => window.start_window_move(),
        })
        .on_mouse_down(gpui::MouseButton::Right, |event, window, _| window.show_window_menu(event.position));
    area
}

/// A page's strip along the top, above its title ([`Metrics::TITLE_BAR`]): nothing is on it, so
/// all of it moves the window.
pub fn page_strip() -> Div {
    drag_area().flex_none().h(px(Metrics::TITLE_BAR))
}

pub fn icon(name: &str, size: f32, color: Hsla) -> impl IntoElement + use<> {
    svg().path(format!("icons/{name}.svg")).flex_none().size(px(size)).text_color(color)
}

pub fn lift(alpha: f32) -> Vec<BoxShadow> {
    vec![BoxShadow { color: black(alpha), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.) }]
}

/// Menus and tooltips: a raised panel, its shadow soft and close (a deep one read as heavy).
pub fn floating(t: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(Radius::PANEL))
        .bg(t.floating)
        .border_1()
        .border_color(t.floating_stroke)
        .shadow(vec![BoxShadow {
            color: black(if t.dark { 0.18 } else { 0.07 }),
            offset: point(px(0.), px(4.)),
            blur_radius: px(14.),
            spread_radius: px(0.),
        }])
        .font_family(font())
        .text_size(px(Type::BODY))
        .text_color(t.primary)
}

// --- Buttons ---

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonKind {
    /// Bordered and quiet: most actions.
    #[default]
    Quiet,
    /// asides' soft blue: the one main action on a page.
    Accent,
    /// No chrome until hovered: icon buttons along a strip.
    Ghost,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: Option<SharedString>,
    icon: Option<&'static str>,
    kind: ButtonKind,
    theme: Theme,
    disabled: bool,
    tooltip: Option<SharedString>,
    on_click: Option<OnClick>,
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: Theme) -> Button {
    Button {
        id: id.into(),
        label: Some(label.into()),
        icon: None,
        kind: ButtonKind::Quiet,
        theme,
        disabled: false,
        tooltip: None,
        on_click: None,
    }
}

/// A square button with only an icon, and a tooltip saying what it does.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    tooltip: impl Into<SharedString>,
    theme: Theme,
) -> Button {
    Button {
        id: id.into(),
        label: None,
        icon: Some(icon),
        kind: ButtonKind::Ghost,
        theme,
        disabled: false,
        tooltip: Some(tooltip.into()),
        on_click: None,
    }
}

impl Button {
    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn accent(self) -> Self {
        self.kind(ButtonKind::Accent)
    }

    pub fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.theme;
        // Tab reaches it, and Return or Space press it; a click leaves the focus where it was, so a
        // key pressed later doesn't press it again.
        let focus = (!self.disabled).then(|| focus_handle(format!("{}-focus", self.id), window, cx));
        let ring = focus.as_ref().is_some_and(|f| ringed(f, window));
        let icon_only = self.label.is_none();
        let clear = hex(0, 0.0);
        let (fill, hover, stroke, ink) = match self.kind {
            ButtonKind::Quiet => (t.control, t.control_hover, Some(t.control_stroke), t.primary),
            ButtonKind::Accent => (t.accent, hex(style::UI_LIGHT, 1.0), None, t.on_accent),
            ButtonKind::Ghost => (clear, t.hover, None, t.secondary),
        };
        let ink = if self.disabled { ink.opacity(0.45) } else { ink };
        let mut el = div()
            .id(self.id)
            .relative()
            .flex_none()
            .h(px(Metrics::CONTROL))
            .when(icon_only, |d| d.w(px(Metrics::CONTROL)).justify_center())
            .when(!icon_only, |d| d.px(px(10.)))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(Radius::CONTROL))
            .bg(fill)
            .when_some(stroke, |d, s| d.border_1().border_color(s))
            .text_size(px(12.))
            .font_weight(if self.kind == ButtonKind::Accent { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .text_color(ink)
            .whitespace_nowrap()
            .when_some(self.icon, |d, name| d.child(icon(name, if icon_only { 16. } else { 14. }, ink)))
            .when_some(self.label, |d, l| d.child(l));
        if !self.disabled {
            let on_click = self.on_click.clone();
            el = el
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .active(|s| s.opacity(0.82))
                .when_some(focus, |d, f| d.track_focus(&f).on_mouse_down(MouseButton::Left, keep_focus))
                .when_some(on_click, |d, f| d.on_click(move |e, w, cx| f(e, w, cx)));
        }
        if let Some(tip) = self.tooltip {
            el = el.tooltip(move |_, cx| tooltip(tip.clone(), cx));
        }
        el.when(ring, |d| d.child(focus_ring(t, Radius::CONTROL, 2.)))
    }
}

/// A press on a control that leaves the focus where it was (a button's: Return or Space would
/// press it again).
fn keep_focus(_: &MouseDownEvent, window: &mut Window, _: &mut App) {
    window.prevent_default();
}

// --- Tooltips ---

pub struct Tooltip {
    text: SharedString,
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let t = Theme::of(window.appearance());
        let tip = div()
            .font_family(font())
            .max_w(px(300.))
            .px(px(8.))
            .py(px(5.))
            .rounded(px(Radius::CONTROL))
            .bg(t.floating)
            .border_1()
            .border_color(t.floating_stroke)
            .shadow(lift(0.25))
            .text_size(px(Type::META + 0.5))
            .text_color(t.secondary)
            .child(self.text.clone());
        fade_in(tip, "tooltip", 0.)
    }
}

pub fn tooltip(text: impl Into<SharedString>, cx: &mut App) -> AnyView {
    let text = text.into();
    cx.new(|_| Tooltip { text }).into()
}

// --- Switch, segmented control, select ---

#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    theme: Theme,
    on_toggle: Option<Handler<bool>>,
}

pub fn switch(id: impl Into<ElementId>, on: bool, theme: Theme) -> Switch {
    Switch { id: id.into(), on, theme, on_toggle: None }
}

impl Switch {
    pub fn on_toggle(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.theme;
        let on = self.on;
        // Off, a control's step: on glass, a faint track disappears.
        let track = if on { t.fresh.opacity(if t.dark { 0.72 } else { 0.85 }) } else { t.control_hover };
        let knob = if t.dark { t.primary } else { hex(0xffffff, 1.0) };
        let toggle = self.on_toggle.clone();
        // Tab reaches it; Space or Return turns it over.
        let focus = focus_handle(format!("{}-focus", self.id), window, cx);
        let ring = ringed(&focus, window);
        div()
            .id(self.id)
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, keep_focus)
            .relative()
            .flex_none()
            .w(px(30.))
            .h(px(18.))
            .p(px(2.))
            .rounded(px(9.))
            .bg(track)
            .when(!on, |d| d.border_1().border_color(t.control_stroke).p(px(1.)))
            .flex()
            .when(on, |d| d.justify_end())
            .child(div().size(px(14.)).rounded(px(7.)).bg(knob).shadow(lift(0.18)))
            .cursor_pointer()
            .when_some(toggle, |d, f| d.on_click(move |_, w, cx| f(!on, w, cx)))
            .when(ring, |d| d.child(focus_ring(t, 9., if on { 2. } else { 3. })))
    }
}

#[derive(IntoElement)]
pub struct Segmented {
    id: SharedString,
    items: Vec<SharedString>,
    selected: Option<usize>,
    theme: Theme,
    on_select: Option<Handler<usize>>,
}

pub fn segmented(
    id: &str,
    items: impl IntoIterator<Item = impl Into<SharedString>>,
    selected: Option<usize>,
    theme: Theme,
) -> Segmented {
    Segmented {
        id: id.to_string().into(),
        items: items.into_iter().map(Into::into).collect(),
        selected,
        theme,
        on_select: None,
    }
}

impl Segmented {
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.theme;
        let id = self.id.clone();
        // The glass pill slides to the segment picked.
        let glide = Glide::keyed(ElementId::Name(format!("{id}-glide").into()), window, cx);
        // One stop for Tab; the arrows pick the segment beside.
        let focus = focus_handle(format!("{id}-focus"), window, cx);
        let ring = ringed(&focus, window);
        let (count, selected, pick) = (self.items.len(), self.selected, self.on_select.clone());
        div()
            .id(ElementId::Name(self.id))
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, keep_focus)
            .on_key_down(move |e, window, cx| {
                let Some(to) = arrow_step(e, selected, count, true) else { return };
                cx.stop_propagation();
                keyboard_moved();
                if let Some(pick) = pick.as_ref().filter(|_| Some(to) != selected) {
                    pick(to, window, cx);
                }
            })
            .when(ring, |d| d.child(focus_ring(t, Radius::ROW, 2.)))
            .relative()
            .flex_none()
            .flex()
            .p(px(2.))
            .gap(px(2.))
            .rounded(px(Radius::ROW))
            .bg(t.control_hover)
            .child(glide.layer(self.selected, t.selected, t.selected_stroke, Radius::CONTROL - 1.))
            .children(self.items.into_iter().enumerate().map(|(i, label)| {
                let on = self.selected == Some(i);
                let select = self.on_select.clone();
                div()
                    .id(ElementId::Name(format!("{id}-{i}").into()))
                    .relative()
                    .child(glide.item(i))
                    .h(px(22.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(Radius::CONTROL - 1.))
                    .border_1()
                    .border_color(hex(0, 0.0))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if on { t.primary } else { t.secondary })
                    .when(!on, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.text_color(t.primary))
                            .when_some(select, |d, f| d.on_click(move |_, w, cx| f(i, w, cx)))
                    })
                    .child(label)
            }))
    }
}

/// A choice in a select's menu: what it's called, and a line under it.
#[derive(Clone)]
pub struct Choice {
    pub label: SharedString,
    pub detail: Option<SharedString>,
    /// A hairline above it: it starts a group of its own.
    pub separated: bool,
}

impl Choice {
    pub fn new(label: impl Into<SharedString>) -> Choice {
        Choice { label: label.into(), detail: None, separated: false }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Choice {
        self.detail = Some(detail.into());
        self
    }

    pub fn separated(mut self) -> Choice {
        self.separated = true;
        self
    }
}

/// Development: the select to open when it's first drawn (`ASIDES_WINDOW_OPEN`), to capture its menu.
fn opens_at_first(id: &str) -> bool {
    std::env::var("ASIDES_WINDOW_OPEN").is_ok_and(|open| open == id)
}

/// A button showing the choice made, which opens a menu of the choices.
#[derive(IntoElement)]
pub struct Select {
    id: SharedString,
    choices: Vec<Choice>,
    selected: Option<usize>,
    width: Option<f32>,
    /// How narrow it gets, giving way to what's beside it (its menu stays as wide).
    least: Option<f32>,
    theme: Theme,
    on_select: Option<Handler<usize>>,
}

pub fn select(id: &str, choices: Vec<Choice>, selected: Option<usize>, theme: Theme) -> Select {
    Select { id: id.to_string().into(), choices, selected, width: None, least: None, theme, on_select: None }
}

impl Select {
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// Narrower, down to `w`, where there's no room for its width.
    pub fn shrinks_to(mut self, w: f32) -> Self {
        self.least = Some(w);
        self
    }

    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.theme;
        let first = opens_at_first(&self.id);
        let open = window.use_keyed_state(ElementId::Name(self.id.clone()), cx, move |_, _| Fade::new(first));
        // A press on the button while the menu is open closes it (as a press outside the menu), and
        // its click doesn't open it again: the button's bounds, and when that press was.
        let button = window
            .use_keyed_state(ElementId::Name(format!("{}-button", self.id).into()), cx, |_, _| None::<Bounds<Pixels>>);
        let dismissed = window
            .use_keyed_state(ElementId::Name(format!("{}-dismissed", self.id).into()), cx, |_, _| None::<Instant>);
        // The choice the arrows are on, while it's open (the pointer puts it where it is).
        let lit = window.use_keyed_state(ElementId::Name(format!("{}-lit", self.id).into()), cx, |_, _| None::<usize>);
        let fade = *open.read(cx);
        if fade.moving() {
            window.request_animation_frame();
        }
        let shown = self
            .selected
            .and_then(|i| self.choices.get(i))
            .map(|c| c.label.clone())
            .unwrap_or_else(|| "Choose…".into());
        // Tab reaches it. Space, Return or an arrow opens it; open, the arrows go through its
        // choices, Return or Space picks one, Escape closes it.
        let focus = focus_handle(format!("{}-focus", self.id), window, cx);
        let ring = ringed(&focus, window);
        let selected = self.selected;
        let keys = {
            let (open, lit, dismissed, pick) = (open.clone(), lit.clone(), dismissed.clone(), self.on_select.clone());
            let count = self.choices.len();
            move |e: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                let is_open = open.read(cx).is_open();
                let key = e.keystroke.key.as_str();
                let at = *lit.read(cx);
                if !is_open {
                    if matches!(key, "up" | "down") && !e.keystroke.modifiers.modified() {
                        lit.update(cx, |l, _| *l = selected);
                        open.update(cx, |o, cx| {
                            o.set(true);
                            cx.notify();
                        });
                        cx.stop_propagation();
                    }
                    return;
                }
                let close = |cx: &mut App| {
                    open.update(cx, |o, cx| {
                        o.set(false);
                        cx.notify();
                    });
                    // The key's release would click the button, opening it again.
                    dismissed.update(cx, |at, _| *at = Some(Instant::now()));
                };
                match key {
                    "escape" => close(cx),
                    "enter" | "space" => {
                        close(cx);
                        if let (Some(i), Some(pick)) = (at, &pick) {
                            pick(i, window, cx);
                        }
                    }
                    // Tab goes on to the next control, the menu closed.
                    "tab" => {
                        open.update(cx, |o, cx| {
                            o.set(false);
                            cx.notify();
                        });
                        return;
                    }
                    _ => match arrow_step(e, at, count, false) {
                        Some(to) => lit.update(cx, |l, cx| {
                            *l = Some(to);
                            cx.notify();
                        }),
                        None => return,
                    },
                }
                cx.stop_propagation();
            }
        };
        let (toggle, just_closed, lit_on_open) = (open.clone(), dismissed.clone(), lit.clone());
        let mut el = div()
            .id(ElementId::Name(self.id.clone()))
            .track_focus(&focus)
            .on_key_down(keys)
            .when(ring, |d| d.child(focus_ring(t, Radius::CONTROL, 2.)))
            .relative()
            .map(|d| match self.least {
                Some(least) => d.flex_shrink().min_w(px(least)),
                None => d.flex_none(),
            })
            .h(px(Metrics::CONTROL))
            .when_some(self.width, |d, w| d.w(px(w)))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(Radius::CONTROL))
            .bg(t.control)
            .border_1()
            .border_color(t.control_stroke)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.primary)
            .cursor_pointer()
            .hover(move |s| s.bg(t.control_hover))
            .on_click(move |e, _, cx| {
                if just_closed.update(cx, |at, _| at.take()).is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
                    return;
                }
                // Opened from the keyboard, the arrows start at the choice made.
                let lit = if e.is_keyboard() { selected } else { None };
                lit_on_open.update(cx, |l, _| *l = lit);
                toggle.update(cx, |o, cx| {
                    o.set(!o.is_open());
                    cx.notify();
                })
            })
            .child(div().flex_1().min_w_0().truncate().child(shown))
            .child(icon("chevron-up-down", 12., t.tertiary))
            .child({
                let button = button.clone();
                canvas(move |bounds, _, cx| button.update(cx, |b, _| *b = Some(bounds)), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
            });
        // Open, or still fading out.
        if fade.shown() > 0.0 {
            let lit_now = *lit.read(cx);
            let rows = self.choices.into_iter().enumerate().flat_map(|(i, c)| {
                let (select, close, point) = (self.on_select.clone(), open.clone(), lit.clone());
                let line = c.separated.then(|| div().mx(px(8.)).my(px(4.)).h(px(1.)).bg(t.hairline).into_any_element());
                let row = menu_row(ElementId::Name(format!("{}-choice-{i}", self.id).into()), t)
                    .when(lit_now == Some(i), |d| d.bg(t.selected).border_color(t.selected_stroke))
                    .on_hover(move |hovered, _, cx| {
                        if *hovered {
                            point.update(cx, |l, cx| {
                                *l = Some(i);
                                cx.notify();
                            });
                        }
                    })
                    .child(
                        div()
                            .w(px(14.))
                            .flex_none()
                            .when(self.selected == Some(i), |d| d.child(icon("check", 13., t.primary))),
                    )
                    .child(div().flex().flex_col().min_w_0().child(div().truncate().child(c.label)).when_some(
                        c.detail,
                        |d, detail| {
                            d.child(div().text_size(px(Type::META)).text_color(t.tertiary).truncate().child(detail))
                        },
                    ))
                    .on_click(move |_, w, cx| {
                        close.update(cx, |o, cx| {
                            o.set(false);
                            cx.notify();
                        });
                        if let Some(f) = &select {
                            f(i, w, cx);
                        }
                    })
                    .into_any_element();
                line.into_iter().chain([row])
            });
            let close = open.clone();
            let shown = fade.shown();
            // Under the button, its left edge on the button's, matching at least the button's
            // width (and growing naturally up to 420 pt only when an option needs more room).
            let btn = button.read(cx);
            let below = btn.map(|b| point(b.left(), b.bottom() + px(4.)));
            let min_w = btn.map(|b| f32::from(b.size.width)).or(self.width).unwrap_or(120.);
            el = el.child(
                deferred(
                    anchored().when_some(below, |a, at| a.position(at)).snap_to_window_with_margin(px(8.)).child(
                        div()
                            .mt(px(if below.is_some() { 0. } else { 30. }) - px(4. * (1. - shown)))
                            .opacity(shown)
                            .occlude()
                            .child(floating(t).min_w(px(min_w)).max_w(px(420.)).p(px(4.)).children(rows))
                            .on_mouse_down_out(move |e, _, cx| {
                                let closed = close.update(cx, |o, cx| {
                                    let was = o.is_open();
                                    if was {
                                        o.set(false);
                                        cx.notify();
                                    }
                                    was
                                });
                                if closed && button.read(cx).is_some_and(|b| b.contains(&e.position)) {
                                    dismissed.update(cx, |at, _| *at = Some(Instant::now()));
                                }
                            }),
                    ),
                )
                .with_priority(MENU_LAYER),
            );
        }
        el
    }
}

/// A row in a floating menu: hovered, it lifts as a glass pill.
pub fn menu_row(id: impl Into<ElementId>, t: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .min_h(px(26.))
        .px(px(8.))
        .py(px(3.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(Radius::CONTROL))
        .border_1()
        .border_color(hex(0, 0.0))
        .text_size(px(Type::BODY))
        .cursor_pointer()
        .hover(move |s| s.bg(t.selected).border_color(t.selected_stroke))
}

// --- Pages, sections and rows ---

/// A page's title and a line under it.
pub fn page_header(title: impl Into<SharedString>, subtitle: Option<SharedString>, t: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(div().text_size(px(Type::DISPLAY)).font_weight(FontWeight::SEMIBOLD).child(title.into()))
        .when_some(subtitle, |d, s| d.child(div().text_color(t.tertiary).child(s)))
}

/// A titled group of rows.
pub fn section(title: &str, t: Theme) -> Div {
    div().flex().flex_col().gap(px(6.)).when(!title.is_empty(), |d| {
        d.child(
            div()
                .px(px(2.))
                .text_size(px(Type::META))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.tertiary)
                .child(title.to_string()),
        )
    })
}

/// A card of rows, hairlines between them.
pub fn rows(rows: impl IntoIterator<Item = AnyElement>, t: Theme) -> Div {
    let mut card = div()
        .flex()
        .flex_col()
        .rounded(px(Radius::ROW + 1.))
        .border_1()
        .border_color(t.card_stroke)
        .bg(t.card)
        .overflow_hidden();
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            card = card.child(div().mx(px(12.)).h(px(1.)).bg(t.hairline));
        }
        card = card.child(row);
    }
    card
}

/// A setting: its name and a line on what it does, the control at the right.
pub fn setting(
    label: impl Into<SharedString>,
    detail: Option<&str>,
    control: impl IntoElement,
    t: Theme,
) -> AnyElement {
    setting_row(label_stack(label, detail.map(|d| d.to_string().into()), t), control)
}

/// A setting whose line says what the chosen option does: as tall as the longest of `details`, so
/// the row keeps its height as the choice changes.
pub fn choice_setting(
    label: impl Into<SharedString>,
    details: impl IntoIterator<Item = &'static str>,
    chosen: Option<usize>,
    control: impl IntoElement,
    t: Theme,
) -> AnyElement {
    // All of them in one grid cell, only the chosen one drawn: the cell is as tall as the tallest.
    let lines = details
        .into_iter()
        .enumerate()
        .map(|(i, detail)| div().row_start(1).col_start(1).when(Some(i) != chosen, |d| d.invisible()).child(detail));
    setting_row(label_stack(label, None, t).child(detail_line(t).grid().grid_cols(1).children(lines)), control)
}

fn setting_row(labels: Div, control: impl IntoElement) -> AnyElement {
    div()
        .min_h(px(Metrics::SETTINGS_ROW))
        .px(px(12.))
        .py(px(8.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(labels)
        .child(div().flex_none().flex().items_center().gap(px(8.)).child(control))
        .into_any_element()
}

pub fn label_stack(label: impl Into<SharedString>, detail: Option<SharedString>, t: Theme) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().font_weight(FontWeight::MEDIUM).child(label.into()))
        .when_some(detail, |d, detail| d.child(detail_line(t).child(detail)))
}

/// The small print under a name.
fn detail_line(t: Theme) -> Div {
    div().text_size(px(Type::META)).line_height(px(15.)).text_color(t.tertiary)
}

/// Small print under a card.
pub fn footnote(text: impl Into<SharedString>, t: Theme) -> Div {
    div().px(px(2.)).text_size(px(Type::META)).line_height(px(15.)).text_color(t.tertiary).child(text.into())
}

/// A compact label in a quiet pill.
pub fn chip(label: impl Into<SharedString>, tint: Hsla) -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(Radius::CHIP))
        .bg(tint.opacity(0.14))
        .text_size(px(Type::META))
        .line_height(px(15.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tint)
        .whitespace_nowrap()
        .child(label.into())
}

/// A number between − and + buttons; `step` gets -1 or 1.
#[derive(IntoElement)]
pub struct Stepper {
    id: SharedString,
    value: SharedString,
    theme: Theme,
    step: Handler<i32>,
}

pub fn stepper(
    id: &str,
    value: impl Into<SharedString>,
    theme: Theme,
    step: impl Fn(i32, &mut Window, &mut App) + 'static,
) -> Stepper {
    Stepper { id: id.to_string().into(), value: value.into(), theme, step: Rc::new(step) }
}

impl RenderOnce for Stepper {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (t, id, step) = (self.theme, self.id, self.step);
        let side = |dir: i32, glyph: &'static str| {
            let step = step.clone();
            div()
                .id(ElementId::Name(format!("{id}-{glyph}").into()))
                .size(px(Metrics::CONTROL - 4.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(Radius::CONTROL - 1.))
                .cursor_pointer()
                .hover(move |s| s.bg(t.control_hover))
                .on_click(move |_, w, cx| step(dir, w, cx))
                .child(icon(glyph, 12., t.secondary))
        };
        let mut number = div()
            .flex_1()
            .flex()
            .justify_center()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.primary)
            .child(self.value);
        number.text_style().get_or_insert_with(Default::default).font_features =
            Some(gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])));
        // One stop for Tab: the arrows (or - and =) step it.
        let focus = focus_handle(format!("{id}-focus"), window, cx);
        let ring = ringed(&focus, window);
        let keys = {
            let step = step.clone();
            move |e: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                if e.keystroke.modifiers.modified() && !e.keystroke.modifiers.shift {
                    return;
                }
                let dir = match e.keystroke.key.as_str() {
                    "left" | "down" | "-" => -1,
                    "right" | "up" | "=" | "+" => 1,
                    _ => return,
                };
                cx.stop_propagation();
                keyboard_moved();
                step(dir, window, cx);
            }
        };
        div()
            .id(ElementId::Name(format!("{id}-stepper").into()))
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, keep_focus)
            .on_key_down(keys)
            .relative()
            .flex_none()
            .w(px(Metrics::STEPPER))
            .h(px(Metrics::CONTROL))
            .flex()
            .items_center()
            .px(px(1.))
            .rounded(px(Radius::CONTROL))
            .bg(t.control)
            .border_1()
            .border_color(t.control_stroke)
            .child(side(-1, "minus"))
            .child(number)
            .child(side(1, "plus"))
            .when(ring, |d| d.child(focus_ring(t, Radius::CONTROL, 3.)))
    }
}

/// Keys as keycaps (`labels`), which a click records anew: waiting, it asks for them; without
/// any, it says so.
pub fn key_recorder(id: impl Into<ElementId>, labels: Vec<String>, recording: bool, t: Theme) -> Stateful<Div> {
    let id = id.into();
    let group = SharedString::from(format!("{id}"));
    // Each key a control, as tall as the selects and steppers beside it (keycaps of 20 points
    // looked smaller than them), lighter as the pointer is over any of them.
    let key = |label: SharedString| {
        let group = group.clone();
        kbd(label, t)
            .h(px(Metrics::CONTROL))
            .px(px(9.))
            .rounded(px(Radius::CONTROL))
            .group_hover(group, move |s| s.bg(t.control_hover))
    };
    let chips: Vec<AnyElement> = if recording {
        vec![key("Type the keys…".into()).border_color(t.accent).text_color(t.primary).into_any_element()]
    } else if labels.is_empty() {
        vec![
            div()
                .h(px(Metrics::CONTROL))
                .flex()
                .items_center()
                .px(px(4.))
                .text_size(px(12.))
                .text_color(t.tertiary)
                .child("None")
                .into_any_element(),
        ]
    } else {
        labels.into_iter().map(|label| key(label.into()).into_any_element()).collect()
    };
    div()
        .id(id)
        .group(group)
        .flex_none()
        .flex()
        .items_center()
        .gap(px(4.))
        .rounded(px(Radius::CONTROL))
        .cursor_pointer()
        .children(chips)
}

/// Colors to pick from (`0xRRGGBB`): a ring around the one picked.
#[derive(IntoElement)]
pub struct Swatches {
    id: SharedString,
    colors: Vec<u32>,
    selected: Option<usize>,
    theme: Theme,
    pick: Handler<usize>,
}

pub fn swatches(
    id: &str,
    colors: &[u32],
    selected: Option<usize>,
    theme: Theme,
    pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Swatches {
    Swatches { id: id.to_string().into(), colors: colors.to_vec(), selected, theme, pick: Rc::new(pick) }
}

impl RenderOnce for Swatches {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (t, id, selected, pick) = (self.theme, self.id, self.selected, self.pick);
        // One stop for Tab: the arrows pick the color beside.
        let focus = focus_handle(format!("{id}-focus"), window, cx);
        let ring = ringed(&focus, window);
        let keys = {
            let (pick, count) = (pick.clone(), self.colors.len());
            move |e: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                let Some(to) = arrow_step(e, selected, count, true) else { return };
                cx.stop_propagation();
                keyboard_moved();
                if Some(to) != selected {
                    pick(to, window, cx);
                }
            }
        };
        div()
            .id(ElementId::Name(format!("{id}-swatches").into()))
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, keep_focus)
            .on_key_down(keys)
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(13.))
            .children(self.colors.into_iter().enumerate().map(|(i, rgb)| {
                let pick = pick.clone();
                let on = selected == Some(i);
                div()
                    .id(ElementId::Name(format!("{id}-{i}").into()))
                    .size(px(22.))
                    .p(px(2.))
                    .rounded_full()
                    .border_2()
                    .border_color(if on { t.primary.opacity(0.75) } else { hex(0, 0.0) })
                    .cursor_pointer()
                    .on_click(move |_, w, cx| pick(i, w, cx))
                    .child(div().size_full().rounded_full().bg(hex(rgb, 1.0)))
            }))
            .when(ring, |d| d.child(focus_ring(t, 11., 3.)))
    }
}

/// A key or chord, as a keycap.
pub fn kbd(keys: impl Into<SharedString>, t: Theme) -> Div {
    div()
        .flex_none()
        .h(px(20.))
        .px(px(6.))
        .flex()
        .items_center()
        .rounded(px(Radius::CHIP))
        .border_1()
        .border_color(t.control_stroke)
        .bg(t.control)
        .text_size(px(Type::META + 0.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.secondary)
        .child(keys.into())
}

/// A page's own strip along the title bar, its actions at the right. Under a window's own title
/// bar (`under_title_bar`: Windows, or Linux drawing its own frame), it sits snugger and its empty
/// middle drags the window too.
pub fn toolbar_row(leading: Option<AnyElement>, trailing: Vec<AnyElement>, under_title_bar: bool) -> Div {
    div()
        .flex_none()
        .h(px(if under_title_bar { 36. } else { Metrics::TOOLBAR }))
        .px(px(14.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.))
        // Short of room, the actions give way (their selects, `Select::shrinks_to`), not what leads.
        .child(div().flex_none().flex().items_center().children(leading))
        // The room between moves the window, as the strip above does (a Mac's title bar does).
        .when(under_title_bar, |d| d.child(drag_area().flex_1().h_full()))
        .child(div().flex_shrink().min_w_0().flex().items_center().gap(px(6.)).children(trailing))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fade_reverses_from_where_it_is() {
        let mut fade = Fade::new(false);
        assert_eq!(fade.shown(), 0.0);
        // Opening briefly, then reversing before it finishes: it fades back from where it was
        // (~0.37), never flashing up to 1.0.
        fade.set(true);
        fade.since = Some(Instant::now() - Duration::from_millis(20));
        fade.set(false);
        let from_open = fade.from;
        assert!(from_open > 0.1 && from_open < 0.8, "expected mid-fade value, got {from_open}");
        assert!(fade.shown() <= from_open, "closing mid-fade flashed above {from_open}: {}", fade.shown());
        // Re-opening mid-close continues up from where it was instead of blinking down to 0.0.
        fade.since = Some(Instant::now() - Duration::from_millis(10));
        fade.set(true);
        let from_close = fade.from;
        assert!(from_close > 0.0 && from_close < from_open, "expected lower value, got {from_close}");
        assert!(fade.shown() >= from_close, "re-opening blinked below {from_close}: {}", fade.shown());
    }

    #[test]
    fn grows_a_step_at_a_time() {
        let mut grow = Grow::default();
        grow.set(90.0);
        assert_eq!((grow.drawn(), grow.shown()), (0.0, 0.0));
        // Halfway, and done: it changes only when stepped.
        grow.since = Some(Instant::now() - RESIZE / 2);
        assert!(grow.step() && grow.drawn() > 45.0 && grow.drawn() < 90.0);
        assert_eq!(grow.shown(), grow.drawn() / 90.0);
        grow.since = Some(Instant::now() - RESIZE);
        assert!(grow.step() && !grow.moving());
        assert_eq!((grow.drawn(), grow.shown()), (90.0, 1.0));
        // From one width to another, it shows all along; shrinking away, less and less.
        grow.set(60.0);
        assert_eq!(grow.shown(), 1.0);
        grow.set(0.0);
        grow.since = Some(Instant::now() - RESIZE / 2);
        grow.step();
        assert!(grow.shown() > 0.0 && grow.shown() < 1.0);
        assert!(grow.heads_for(0.0) && !grow.heads_for(60.0));
    }

    #[test]
    fn arrows_step_and_stop_at_the_ends() {
        assert_eq!(step("down", None, 3, false), Some(0));
        assert_eq!(step("up", None, 3, false), Some(2));
        assert_eq!(step("down", Some(1), 3, false), Some(2));
        assert_eq!(step("down", Some(2), 3, false), Some(2));
        assert_eq!(step("up", Some(0), 3, false), Some(0));
        assert_eq!((step("home", Some(2), 3, false), step("end", None, 3, false)), (Some(0), Some(2)));
        // Side by side, Left and Right; the others aren't theirs.
        assert_eq!(step("right", Some(0), 3, true), Some(1));
        assert_eq!(step("left", Some(1), 3, true), Some(0));
        assert_eq!((step("down", Some(0), 3, true), step("right", Some(0), 3, false)), (None, None));
        assert_eq!((step("down", None, 0, false), step("a", Some(0), 3, false)), (None, None));
    }

    /// Ends the step in progress, as if it had taken its time.
    fn done<T>(slot: &mut Slot<T>) {
        if let Some(g) = &mut slot.width {
            g.since = g.since.map(|_| Instant::now() - RESIZE);
        }
        slot.swap.since = slot.swap.since.map(|_| Instant::now() - FADE);
    }

    #[test]
    fn slots_ease_to_what_they_show() {
        // A name, as wide as it takes until it's measured; then another, unseen at that width until
        // it's measured too, fading in for the first as the width eases to its own.
        let mut name = Slot::new("shop");
        assert_eq!((name.width(2.0), name.moving(Some(&"shop"))), (None, false));
        name.measured(100.0);
        assert_eq!(name.width(2.0), Some(100.0));
        assert!(name.moving(Some(&"payments")));
        assert_eq!(name.step(Some(&"payments"), 2.0), Some(0.0));
        assert_eq!((name.shows(), name.width(2.0)), (Some(&"payments"), Some(100.0)));
        assert_eq!((name.fading_in(), name.was()), (0.0, Some((&"shop", 1.0))));
        name.measured(160.3);
        // Starting to ease, not wider yet: still a step, for the next to come.
        assert_eq!(name.step(Some(&"payments"), 2.0), Some(0.0));
        assert!(name.fading_in() < 0.1);
        done(&mut name);
        assert_eq!(name.step(Some(&"payments"), 2.0), Some(60.5));
        assert_eq!((name.width(2.0), name.shown(), name.fading_in(), name.was()), (Some(160.5), 1.0, 1.0, None));
        assert!(!name.moving(Some(&"payments")));
        // Another before that one came in: the one that shows more fades out from where it was.
        name.step(Some(&"shop"), 2.0);
        name.measured(100.0);
        name.step(Some(&"shop"), 2.0);
        name.swap.since = Some(Instant::now() - FADE / 20);
        name.step(Some(&"blog"), 2.0);
        assert_eq!((name.fading_in(), name.was().map(|(w, _)| *w)), (0.0, Some("payments")));
        assert!(name.was().is_some_and(|(_, shown)| shown > 0.25 && shown < 1.0));

        // A tool grows in from nothing, and shrinks away showing the last one.
        let mut tool = Slot::empty();
        assert!(tool.moving(Some(&"Measure")));
        tool.step(Some(&"Measure"), 2.0);
        assert_eq!((tool.width(2.0), tool.shown()), (Some(0.0), 0.0));
        tool.measured(90.0);
        assert_eq!(tool.step(Some(&"Measure"), 2.0), Some(0.0));
        done(&mut tool);
        assert_eq!(tool.step(Some(&"Measure"), 2.0), Some(90.0));
        tool.step(None, 2.0);
        assert_eq!(tool.shows(), Some(&"Measure"));
        done(&mut tool);
        assert_eq!(tool.step(None, 2.0), Some(-90.0));
        assert_eq!((tool.shows(), tool.moving(None)), (None, false));
    }
}
