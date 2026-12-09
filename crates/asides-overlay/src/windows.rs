//! The overlay's windows: one per screen while it's frozen, and the pill's, above them and over the
//! live screen, the same window both ways (it stays put, and looks the same). They open hidden; the
//! clock (`sync`) shows, hides and moves them, between GPUI's updates: a window can't change from
//! inside an event GPUI is handling for it, and what AppKit tells GPUI about a change (a new size,
//! the keyboard) is dropped while GPUI is updating. Each is drawn before it shows, so it never shows
//! what it showed last (an earlier freeze, where the pointer was then).

use std::time::{Duration, Instant};

use asides_core::helper::SpecScreen;
use asides_core::inspect::PtRect;
use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, Bounds, Context, DisplayId, Entity, FontWeight, IntoElement,
    ParentElement, Render, Styled, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div,
    point, px, size,
};

use crate::native;
use crate::ui::{
    ClipTipView, KEYS_WIDTH, LIST_GAP, LIST_ROWS_HEIGHT, LIST_WIDTH, NOTES_HEIGHT, NOTES_WIDTH, NotesBy, NotesView,
    Overlay, PILL_TOP, ScreenView, ScreenWindow, TOOLBAR_MARGIN, ToolbarView,
};

/// Rounded rectangles in a window's points, their radii and how much of each shows: where the
/// pill's glass is.
pub type Shapes = Vec<(PtRect, f64, f64)>;

/// The pill's window before it's first drawn, big enough to lay the pill out at its size (it then
/// fits it), and about how big the pill is until then.
const TOOLBAR_GUESS: (f64, f64) = (640.0, 120.0);
const PILL_GUESS: (f64, f64) = (300.0, 40.0);
/// Back in front, an app redraws as the active one (macOS draws one in the background
/// differently): the frozen screens stay up this much longer...
const HANDOFF_SETTLE: Duration = Duration::from_millis(50);
/// ...or, with the Dock showing, this much: it slides back in and only then drops the overlay's
/// icon (it was a regular app while frozen), about half a second in all (measured on macOS 26).
const HANDOFF_SETTLE_DOCK: Duration = Duration::from_millis(520);
/// The frozen screens give way after this at most, whatever came back.
const HANDOFF_TIMEOUT: Duration = Duration::from_millis(1000);
/// Shown, the frozen screens take the system after this at most, on screen or not.
const TAKEOVER_TIMEOUT: Duration = Duration::from_millis(200);

/// The frozen screens giving way: the system went back to the app the user was in (when, and
/// when it was seen back: in front, with the Dock and the menu bar where they were).
pub struct Handoff {
    since: Instant,
    back: Option<Instant>,
    /// The frozen screens show just the screen now, under the pill.
    swapped: bool,
}

impl Handoff {
    pub fn swapped(&self) -> bool {
        self.swapped
    }
}

/// The screen (index into the spec's) under the pointer.
pub fn pointer_screen(screens: &[SpecScreen]) -> Option<usize> {
    let (mx, my) = native::mouse();
    screens.iter().position(|s| {
        let f = s.frame;
        mx >= f.x && mx < f.x + f.width && my >= f.y && my < f.y + f.height
    })
}

/// A screen's window opened while standing by, hidden. Opening a window takes 25 ms (Metal compiles
/// GPUI's shaders for each, longer once its compiler has gone idle), and GPUI draws it as it opens:
/// the frozen screens take these instead.
pub struct Spare {
    handle: AnyWindowHandle,
    display: u32,
    frame: PtRect,
    number: isize,
    view: usize,
}

/// What a spare window draws as it opens (hidden): text in the sizes and weights the overlay's
/// labels and pill use, so the frozen screen it becomes finds the font matched and the glyphs
/// drawn in its atlas (its first draw took 7 ms longer).
struct WarmUp;

impl Render for WarmUp {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = "Claude Code () Codex OpenCode Measure Annotate Draw Shot 0123456789:‘’“” px pt × · \
                    abcdefghijklmnopqrstuvwxyz ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let line = |size: f32, weight: FontWeight| div().text_size(px(size)).font_weight(weight).child(text);
        div()
            .child(line(11., FontWeight::NORMAL))
            .child(line(12., FontWeight::NORMAL))
            .child(line(13., FontWeight::NORMAL))
            .child(line(12., FontWeight::SEMIBOLD))
            .child(line(12., FontWeight::BOLD))
            // A measurement's label (its figures all as wide) and a pin's number: R can bring back
            // hundreds at once, and the first loaded these fonts.
            .child(crate::faces::tabular(line(11., FontWeight::SEMIBOLD)))
            .child(line(11., FontWeight::BOLD))
    }
}

/// A spare window for the pill.
pub fn open_spare_toolbar(cx: &mut App) -> Option<Spare> {
    let frame = PtRect::new(0.0, 0.0, TOOLBAR_GUESS.0, TOOLBAR_GUESS.1);
    let mut made = (0, 0);
    let opened = cx.open_window(toolbar_options(None, frame), |window, cx| {
        made = native::make_toolbar(window, frame);
        native::set_glass(made.1, &[]);
        cx.new(|_| WarmUp)
    });
    match opened {
        Ok(handle) => Some(Spare { handle: handle.into(), display: 0, frame, number: made.0, view: made.1 }),
        Err(err) => {
            eprintln!("asides-overlay: no spare pill window: {err:#}");
            None
        }
    }
}

/// A spare window for each screen.
pub fn open_spares(cx: &mut App) -> Vec<Spare> {
    native::screens()
        .into_iter()
        .filter_map(|(display, frame)| {
            let display_id = cx.displays().into_iter().find(|d| u32::from(d.id()) == display).map(|d| d.id());
            let mut made = (0, 0);
            let opened = cx.open_window(screen_options(display_id, (frame.width, frame.height)), |window, cx| {
                made = native::make_overlay(window, frame);
                cx.new(|_| WarmUp)
            });
            match opened {
                Ok(handle) => Some(Spare { handle: handle.into(), display, frame, number: made.0, view: made.1 }),
                Err(err) => {
                    eprintln!("asides-overlay: no spare window: {err:#}");
                    None
                }
            }
        })
        .collect()
}

/// A frozen screen's window, `w` × `h` points (hidden until `sync` shows it).
fn screen_options(display_id: Option<DisplayId>, (w, h): (f64, f64)) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(w as f32), px(h as f32)),
        ))),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id,
        // Not opaque, though the screenshot covers every pixel: an opaque window occludes the
        // apps under it, and many (web views, Electron, terminals) stop drawing while occluded,
        // then show a stale, blurred frame for a moment when it goes.
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

/// A window per screen, to show it frozen (hidden until `sync` shows them).
fn open_screens(overlay: &Entity<Overlay>, cx: &mut App) {
    let spec = overlay.read(cx).spec().clone();
    let windows: Vec<ScreenWindow> = spec
        .screens
        .iter()
        .map(|s| {
            let (offset, size) = match spec.windowed {
                Some(r) => ((r.x, r.y), (r.width, r.height)),
                None => ((0.0, 0.0), (s.screen.width, s.screen.height)),
            };
            ScreenWindow { handle: None, focus: None, screen: s.frame, offset, size, number: 0, view: 0 }
        })
        .collect();
    let mut spares = overlay.update(cx, |o, _| {
        o.windows = windows;
        std::mem::take(&mut o.spares)
    });
    for (i, s) in spec.screens.iter().enumerate() {
        if spec.windowed.is_none()
            && let Some(at) = spares.iter().position(|w| w.display == s.display && w.frame == s.frame)
            && take_spare(overlay, i, spares.swap_remove(at), cx)
        {
            continue;
        }
        let (offset, (w, h)) = {
            let o = overlay.read(cx);
            (o.windows[i].offset, o.windows[i].size)
        };
        // AppKit's coordinates: from the bottom-left corner of the main screen.
        let frame = match spec.windowed {
            Some(_) => PtRect::new(s.frame.x + offset.0, s.frame.y + s.frame.height - offset.1 - h, w, h),
            None => s.frame,
        };
        let display_id = cx.displays().into_iter().find(|d| u32::from(d.id()) == s.display).map(|d| d.id());
        let o = overlay.clone();
        let opened = cx.open_window(screen_options(display_id, (w, h)), move |window, cx| {
            let (number, view_pointer) = native::make_overlay(window, frame);
            let view = cx.new(|cx| ScreenView::new(o.clone(), i, cx));
            let focus = view.read(cx).focus_handle();
            window.focus(&focus);
            o.update(cx, |o, _| {
                o.windows[i].focus = Some(focus);
                o.windows[i].number = number;
                o.windows[i].view = view_pointer;
            });
            view
        });
        match opened {
            Ok(handle) => overlay.update(cx, |o, _| o.windows[i].handle = Some(handle.into())),
            Err(err) => eprintln!("asides-overlay: no window for screen {i}: {err:#}"),
        }
    }
    // The screens changed since they were opened.
    for spare in spares {
        let _ = spare.handle.update(cx, |_, window, _| window.remove_window());
    }
}

/// Makes a spare window screen `i`'s; false if it's gone.
fn take_spare(overlay: &Entity<Overlay>, i: usize, spare: Spare, cx: &mut App) -> bool {
    let o = overlay.clone();
    let focus = spare.handle.update(cx, |_, window, cx| {
        let view = window.replace_root(cx, |_, cx| ScreenView::new(o, i, cx));
        let focus = view.read(cx).focus_handle();
        window.focus(&focus);
        focus
    });
    let Ok(focus) = focus else { return false };
    overlay.update(cx, |o, _| {
        let w = &mut o.windows[i];
        (w.handle, w.focus, w.number, w.view) = (Some(spare.handle), Some(focus), spare.number, spare.view);
    });
    true
}

/// Where the pill goes on `screen`, `w` × `h` (its frame, in points from the screen's top left):
/// where the user put it (`at`: its top middle, so it grows and shrinks about its middle and stays
/// put whatever it shows), or at the top in the middle; always on the screen (in the development
/// window, on its part), below the menu bar and the notch.
fn pill_place(screen: &SpecScreen, windowed: Option<PtRect>, at: Option<(f64, f64)>, (w, h): (f64, f64)) -> PtRect {
    let f = screen.frame;
    let area = windowed.unwrap_or(PtRect::new(0.0, 0.0, f.width, f.height));
    let top = screen.menu_bar.max(area.y);
    let (x, y) = match at {
        Some((fx, fy)) => (fx * f.width - w / 2.0, fy * f.height),
        None => (area.x + (area.width - w) / 2.0, top + PILL_TOP),
    };
    let x = x.clamp(area.x, (area.x + area.width - w).max(area.x)).round();
    let y = y.clamp(top, (area.y + area.height - h).max(top)).round();
    PtRect::new(x, y, w, h)
}

/// The pill's window on `screen` (AppKit's coordinates): the pill at `pill`, and its list (`size`
/// is both, as drawn) under it, or above it where there's more room there than below; to its right,
/// or to its left near the right edge; the margin around them. And which ways the list goes.
///
/// The window is in whole points, and kept by the corner the pill is drawn in (`ToolbarView`): its
/// top left, or with the list above or to the left, its bottom or right edge, the same whatever the
/// list's size. Kept by its top, the list going up as tall as 277.5 points made its window 280:
/// half a point lower at the bottom, which macOS rounded to a whole one, and the pill dropped a point
/// as its list opened.
fn toolbar_frame(
    screen: &SpecScreen,
    windowed: Option<PtRect>,
    pill: PtRect,
    (w, h): (f64, f64),
) -> (PtRect, bool, bool) {
    let f = screen.frame;
    let area = windowed.unwrap_or(PtRect::new(0.0, 0.0, f.width, f.height));
    let list = LIST_GAP + LIST_ROWS_HEIGHT + 2.0;
    let left = pill.x + LIST_WIDTH.max(KEYS_WIDTH) > area.x + area.width;
    let (above, below) = (pill.y - screen.menu_bar.max(area.y), area.y + area.height - pill.y - pill.height);
    let up = below < list && above > below;
    let (width, height) = ((w + 2.0 * TOOLBAR_MARGIN).ceil(), (h + 2.0 * TOOLBAR_MARGIN).ceil());
    let x = match left {
        true => (pill.x + pill.width + TOOLBAR_MARGIN).ceil() - width,
        false => (pill.x - TOOLBAR_MARGIN).floor(),
    };
    let y = match up {
        true => (pill.y + pill.height + TOOLBAR_MARGIN).ceil() - height,
        false => (pill.y - TOOLBAR_MARGIN).floor(),
    };
    (PtRect::new(f.x + x, f.y + f.height - y - height, width, height), left, up)
}

/// Where macOS blurs behind the pill and what's with it (`native::set_glass`), in its window `size`
/// big: `shapes` as last drawn (each with the width it's about to take, its radius and how much of
/// it shows), in the pill's part of the window drawn then (`drawn`). The window may have grown or
/// shrunk since: what's drawn keeps its distance from the side it's kept by, as the pill does
/// (`toolbar_frame`: its right side with the list to the left, its bottom with the list above), and
/// takes its new width from there. Masked where they were, the glass behind the pill went for a
/// frame as its list opened above it, the window taller and the pill at its bottom.
fn glass_in(
    shapes: Vec<(PtRect, f64, f64, f64)>,
    drawn: Option<PtRect>,
    (left, up): (bool, bool),
    (width, height): (f64, f64),
) -> Shapes {
    let m = TOOLBAR_MARGIN;
    shapes
        .into_iter()
        .map(|(r, w, radius, shown)| {
            let Some(d) = drawn else { return (PtRect { width: w, ..r }, radius, shown) };
            let x = match left {
                true => width - m - (d.x + d.width - (r.x + r.width)) - w,
                false => m + r.x - d.x,
            };
            let y = match up {
                true => height - m - (d.y + d.height - (r.y + r.height)) - r.height,
                false => m + r.y - d.y,
            };
            (PtRect::new(x, y, w, r.height), radius, shown)
        })
        .collect()
}

/// The pill's window: a panel that never takes the keyboard, `frame` big (hidden until `sync`
/// shows it).
fn toolbar_options(display_id: Option<DisplayId>, frame: PtRect) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(frame.width as f32), px(frame.height as f32)),
        ))),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id,
        // Glass, as Diri's sidebar: macOS blurs what's behind, only behind the pill's shapes.
        // Windows can't keep a blur to them (its blur takes the whole window): the window is
        // see-through around the pill, which is its tint over what's behind.
        window_background: if cfg!(not(target_os = "macos")) {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::Blurred
        },
        ..Default::default()
    }
}

/// The pill's window, on the screen under the pointer (the spare one, or a new one): hidden until
/// `sync` puts it where it goes and shows it.
fn open_toolbar(overlay: &Entity<Overlay>, cx: &mut App) {
    let (spec, spare) = overlay.update(cx, |o, _| (o.spec().clone(), o.spare_toolbar.take()));
    let Some(index) = pointer_screen(&spec.screens).or((!spec.screens.is_empty()).then_some(0)) else { return };
    let screen = &spec.screens[index];
    let window = |number, view, frame: PtRect| ScreenWindow {
        handle: None,
        focus: None,
        screen: screen.frame,
        offset: (0.0, 0.0),
        size: (frame.width, frame.height),
        number,
        view,
    };
    if let Some(spare) = spare {
        let o = overlay.clone();
        let taken = spare.handle.update(cx, |_, window, cx| {
            window.replace_root(cx, |window, cx| ToolbarView::new(o, window, cx));
        });
        if taken.is_ok() {
            let mut toolbar = window(spare.number, spare.view, spare.frame);
            toolbar.handle = Some(spare.handle);
            overlay.update(cx, |o, _| (o.toolbar_screen, o.toolbar_window) = (index, Some(toolbar)));
            return;
        }
    }
    let frame = PtRect::new(screen.frame.x, screen.frame.y, TOOLBAR_GUESS.0, TOOLBAR_GUESS.1);
    let display_id = cx.displays().into_iter().find(|d| u32::from(d.id()) == screen.display).map(|d| d.id());
    let o = overlay.clone();
    let opened = cx.open_window(toolbar_options(display_id, frame), move |w, cx| {
        let (number, view) = native::make_toolbar(w, frame);
        // Nothing blurred until the pill is drawn and its shapes are known (`follow_toolbar`).
        native::set_glass(view, &[]);
        o.update(cx, |o, _| (o.toolbar_screen, o.toolbar_window) = (index, Some(window(number, view, frame))));
        cx.new(|cx| ToolbarView::new(o.clone(), w, cx))
    });
    match opened {
        Ok(handle) => overlay.update(cx, |o, _| {
            if let Some(t) = &mut o.toolbar_window {
                t.handle = Some(handle.into());
            }
        }),
        Err(err) => eprintln!("asides-overlay: no pill window: {err:#}"),
    }
}

/// The windows the overlay needs and doesn't have yet: the screens' while frozen (again, when the
/// screens changed since), and the pill's.
fn open_missing(overlay: &Entity<Overlay>, cx: &mut App) {
    let o = overlay.read(cx);
    let screens = &o.spec().screens;
    let changed = o.windows.len() != screens.len() || o.windows.iter().zip(screens).any(|(w, s)| w.screen != s.frame);
    if !o.live && changed {
        let old: Vec<_> = o.windows.iter().filter_map(|w| w.handle).collect();
        for handle in old {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        open_screens(overlay, cx);
    }
    if overlay.read(cx).toolbar_window.is_none() {
        open_toolbar(overlay, cx);
    }
}

/// Puts the windows in line with the overlay: the screens' while frozen, the pill's always (where
/// it goes, fitting the pill and its list). From the clock, outside updates.
pub fn sync(overlay: &Entity<Overlay>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (live, shown, closing, handing, taking_over, toolbar, notes, tip) = cx.update(|cx| {
        let o = overlay.read(cx);
        if !o.closing {
            open_missing(overlay, cx);
        }
        let o = overlay.read(cx);
        let toolbar = o.toolbar_window.as_ref().map(|t| t.view);
        let notes = o.notes_window.into_iter().chain(o.clip_notes_window).collect::<Vec<_>>();
        (o.live, o.shown, o.closing, o.handoff.is_some(), o.taking_over, toolbar, notes, o.clip_tip)
    })?;
    if closing {
        // The aside is on its way: the pill goes at once (what's by it too), the frozen screens once
        // the system is back.
        for view in toolbar.into_iter().chain(notes).chain(tip) {
            native::hide(view);
        }
        if shown == Some(false) && !handed_back(overlay, cx)? {
            return Ok(());
        }
        return cx.update(|cx| cx.quit());
    }
    if shown.is_some() {
        hide_pill(overlay, cx)?;
        let followed = follow_toolbar(overlay, cx, None)?;
        draw_now(&followed.redraw, cx);
    }
    // The pointer left the pill from a button, and GPUI hears only moves in the pill's window: it's
    // told where the pointer is now (`Overlay::left_pill`), for the button to go dark.
    let left = cx.update(|cx| overlay.update(cx, |o, _| std::mem::take(&mut o.left_pill)))?;
    if left && let Some(toolbar) = toolbar {
        pointer_moved(toolbar, cx);
    }
    // And from a clip's tooltip.
    let left = cx.update(|cx| overlay.update(cx, |o, _| std::mem::take(&mut o.left_clip_tip).then_some(o.clip_tip)))?;
    if let Some(Some(tip)) = left {
        pointer_moved(tip, cx);
    }
    sync_outline(overlay, cx)?;
    sync_clip_tip(overlay, cx)?;
    sync_notes(overlay, NotesBy::Pill, cx)?;
    sync_notes(overlay, NotesBy::ClipTip, cx)?;
    match (shown == Some(live), live) {
        (true, true) => Ok(()),
        // Frozen again while still giving way: the system comes back to the overlay.
        (true, false) if handing => show_frozen(overlay, cx),
        (true, false) => match taking_over {
            Some(since) => take_over(overlay, since, cx),
            None => drop_stale(overlay, cx),
        },
        (false, true) => show_live(overlay, cx),
        (false, false) => show_frozen(overlay, cx),
    }
}

/// How thick the outline around a pin's area is while a clip of it records.
const OUTLINE: f64 = crate::faces::CLIP_OUTLINE;

/// The outline's strips around `area` (AppKit's coordinates), just outside it (a clip of the area
/// never shows them, wherever a capture can't leave asides' windows out): bottom, top, left, right.
fn strips(area: PtRect) -> [PtRect; 4] {
    let (r, b) = (area, OUTLINE);
    [
        PtRect::new(r.x - b, r.y - b, r.width + 2.0 * b, b),
        PtRect::new(r.x - b, r.y + r.height, r.width + 2.0 * b, b),
        PtRect::new(r.x - b, r.y, b, r.height),
        PtRect::new(r.x + r.width, r.y, b, r.height),
    ]
}

/// A strip of the outline: the recording's color.
struct OutlineStrip;

impl Render for OutlineStrip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(gpui::rgb(crate::style::RECORDING_SOFT))
    }
}

/// The outline around a pin's area while a clip of it records, live (`Overlay::outline_wanted`),
/// shown there; hidden otherwise. Its strips open the first time, hidden.
fn sync_outline(overlay: &Entity<Overlay>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (wanted, at, open) = cx.update(|cx| {
        let o = overlay.read(cx);
        (o.outline_wanted(), o.outline_at, o.outline.len())
    })?;
    if wanted == at {
        return Ok(());
    }
    if wanted.is_some() && open == 0 {
        cx.update(|cx| open_outline(overlay, cx))?;
    }
    let views = cx.update(|cx| overlay.read(cx).outline.clone())?;
    match wanted {
        Some(area) => {
            for (&view, frame) in views.iter().zip(strips(area)) {
                native::set_frame(view, frame);
            }
            draw_now(&views, cx);
            for &view in &views {
                native::show(view, false);
            }
        }
        None => views.iter().for_each(|&view| native::hide(view)),
    }
    cx.update(|cx| overlay.update(cx, |o, _| o.outline_at = wanted))
}

/// Opens the outline's four strips, hidden (`native::make_outline`).
fn open_outline(overlay: &Entity<Overlay>, cx: &mut App) {
    let frame = PtRect::new(0.0, 0.0, OUTLINE, OUTLINE);
    for _ in 0..4 {
        let o = overlay.clone();
        let opened = cx.open_window(outline_options(frame), move |w, cx| {
            let view = native::make_outline(w, frame);
            o.update(cx, |o, _| o.outline.push(view));
            cx.new(|_| OutlineStrip)
        });
        if let Err(err) = opened {
            eprintln!("asides-overlay: no outline window: {err:#}");
        }
    }
}

fn outline_options(frame: PtRect) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(frame.width as f32), px(frame.height as f32)),
        ))),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

/// The tooltip beside a pin's area while a clip of it records (`Overlay::clip_tip_wanted`), shown
/// there, drawn first, fitting it as drawn; hidden otherwise, the keyboard back to the user's app if
/// it had it (unless the screens are freezing: then it's the overlay's). Its window opens the first
/// time, hidden. A click on its field takes the keyboard, Return or Esc gives it back
/// (`Overlay::clip_tip_keys`): GPUI can't from inside the window's event.
fn sync_clip_tip(overlay: &Entity<Overlay>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (wanted, at, open) = cx.update(|cx| {
        let o = overlay.read(cx);
        (o.clip_tip_wanted(), o.clip_tip_at, o.clip_tip)
    })?;
    if wanted.is_some() && open.is_none() {
        cx.update(|cx| open_clip_tip(overlay, cx))?;
    }
    let Some(view) = cx.update(|cx| overlay.read(cx).clip_tip)? else { return Ok(()) };
    let (keys, typing, front, freezing) = cx.update(|cx| {
        overlay
            .update(cx, |o, _| (o.clip_tip_keys.take(), o.clip_tip_typing, o.clip_tip_front, !o.live || o.freezing()))
    })?;
    let Some(frame) = wanted else {
        if at.is_some() {
            if typing && !freezing {
                native::give_keyboard_back(view, front);
            }
            native::hide(view);
            cx.update(|cx| overlay.update(cx, |o, _| (o.clip_tip_at, o.clip_tip_typing) = (None, false)))?;
        }
        return Ok(());
    };
    if wanted != at {
        native::set_frame(view, frame);
        let m = TOOLBAR_MARGIN;
        native::set_glass(view, &[(PtRect::new(m, m, frame.width - 2.0 * m, frame.height - 2.0 * m), 12.0, 1.0)]);
        draw_now(&[view], cx);
        if at.is_none() {
            native::show(view, false);
        }
        cx.update(|cx| overlay.update(cx, |o, _| o.clip_tip_at = wanted))?;
    }
    match keys {
        // Clicked again after the user went back to their app (it took the keyboard itself): taken
        // again, from the app it was first taken from.
        Some(true) => {
            let front = if typing { front } else { native::front_app() };
            native::show(view, true);
            cx.update(|cx| overlay.update(cx, |o, _| (o.clip_tip_typing, o.clip_tip_front) = (true, front)))?;
        }
        Some(false) if typing => {
            native::give_keyboard_back(view, front);
            cx.update(|cx| overlay.update(cx, |o, _| o.clip_tip_typing = false))?;
        }
        _ => {}
    }
    Ok(())
}

/// Opens the tooltip's window, hidden (`native::make_clip_tip`).
fn open_clip_tip(overlay: &Entity<Overlay>, cx: &mut App) {
    let frame = PtRect::new(0.0, 0.0, crate::faces::CLIP_TIP_WIDTH + 2.0 * TOOLBAR_MARGIN, 80.0);
    let o = overlay.clone();
    let opened = cx.open_window(toolbar_options(None, frame), move |w, cx| {
        let view = native::make_clip_tip(w, frame);
        native::set_glass(view, &[]);
        o.update(cx, |o, _| o.clip_tip = Some(view));
        cx.new(|cx| ClipTipView::new(o.clone(), cx))
    });
    if let Err(err) = opened {
        eprintln!("asides-overlay: no clip tooltip window: {err:#}");
    }
}

/// Over the live screen, the notes by the pill (`Overlay::live_notes`), or by a clip's tooltip
/// (`Overlay::clip_notes`), in their own window, shown where they go, drawn first; hidden once
/// they've gone. It opens the first time, hidden.
fn sync_notes(overlay: &Entity<Overlay>, by: NotesBy, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (wanted, at, open) = cx.update(|cx| {
        let o = overlay.read(cx);
        match by {
            NotesBy::Pill => (o.live_notes(), o.notes_at, o.notes_window),
            NotesBy::ClipTip => (o.clip_notes().map(|(frame, _)| frame), o.clip_notes_at, o.clip_notes_window),
        }
    })?;
    if wanted == at {
        return Ok(());
    }
    let view = match open {
        Some(view) => view,
        None if wanted.is_some() => match cx.update(|cx| open_notes(overlay, by, cx))? {
            Some(view) => view,
            None => return Ok(()),
        },
        None => return Ok(()),
    };
    match (wanted, at) {
        // It follows the pill, let go somewhere else (or the tooltip, grown).
        (Some(frame), Some(_)) => native::move_to(view, (frame.x, frame.y)),
        (Some(frame), None) => {
            native::set_frame(view, frame);
            draw_now(&[view], cx);
            native::show(view, false);
        }
        (None, _) => native::hide(view),
    }
    cx.update(|cx| {
        overlay.update(cx, |o, _| match by {
            NotesBy::Pill => o.notes_at = wanted,
            NotesBy::ClipTip => o.clip_notes_at = wanted,
        })
    })
}

/// Opens a notes window, hidden (`native::make_notes`): the pill's, or a clip's tooltip's. Its view.
fn open_notes(overlay: &Entity<Overlay>, by: NotesBy, cx: &mut App) -> Option<usize> {
    let frame = PtRect::new(0.0, 0.0, NOTES_WIDTH, NOTES_HEIGHT);
    let o = overlay.clone();
    let opened = cx.open_window(toolbar_options(None, frame), move |w, cx| {
        let view = native::make_notes(w, frame);
        native::set_glass(view, &[]);
        o.update(cx, |o, _| match by {
            NotesBy::Pill => o.notes_window = Some(view),
            NotesBy::ClipTip => o.clip_notes_window = Some(view),
        });
        cx.new(|cx| NotesView::new(o.clone(), by, view, cx))
    });
    if let Err(err) = opened {
        eprintln!("asides-overlay: no notes window: {err:#}");
        return None;
    }
    let o = overlay.read(cx);
    match by {
        NotesBy::Pill => o.notes_window,
        NotesBy::ClipTip => o.clip_notes_window,
    }
}

/// Frozen, the glass under surfaces that moved since, out of the screens' windows.
fn drop_stale(overlay: &Entity<Overlay>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update(|cx| {
        let (handles, stale) = overlay.update(cx, |o, _| {
            let handles: Vec<_> = o.windows.iter().filter_map(|w| w.handle).collect();
            (handles, std::mem::take(&mut o.stale_images))
        });
        if stale.is_empty() {
            return;
        }
        for handle in handles {
            let _ = handle.update(cx, |_, window, _| {
                for image in &stale {
                    let _ = window.drop_image(image.clone());
                }
            });
        }
    })
}

/// Frozen, the pill hides with everything on the screen (`Cmd::Hide`), and shows again with it.
fn hide_pill(overlay: &Entity<Overlay>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (toolbar, hide, hidden) = cx.update(|cx| {
        let o = overlay.read(cx);
        (o.toolbar_window.as_ref().map(|t| t.view), !o.live && o.session.hidden, o.pill_hidden)
    })?;
    let Some(toolbar) = toolbar.filter(|_| hide != hidden) else { return Ok(()) };
    match hide {
        true => native::hide(toolbar),
        false => {
            draw_now(&[toolbar], cx);
            native::appear(toolbar);
        }
    }
    cx.update(|cx| overlay.update(cx, |o, _| o.pill_hidden = hide))
}

/// The pill's window, drawn at its size where it goes, before it shows: drawn once, the pill knows
/// its size, and the window fits it (`follow_toolbar` draws it again).
fn prepare_toolbar(overlay: &Entity<Overlay>, toolbar: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    pointer_moved(toolbar, cx);
    draw_now(&[toolbar], cx);
    let followed = follow_toolbar(overlay, cx, None)?;
    draw_now(&followed.redraw, cx);
    Ok(())
}

/// Draws these windows now (`native::draw_now`). On Linux GPUI draws only for the app, in hand here.
fn draw_now(views: &[usize], cx: &mut AsyncApp) {
    #[cfg(target_os = "linux")]
    let _ = cx.update(|cx| native::draw_now(views, cx));
    #[cfg(not(target_os = "linux"))]
    {
        let _ = &cx;
        native::draw_now(views);
    }
}

/// Tells the window where the pointer is now (`native::pointer_moved`).
fn pointer_moved(view: usize, cx: &mut AsyncApp) {
    #[cfg(target_os = "linux")]
    let _ = cx.update(|cx| native::pointer_moved(view, cx));
    #[cfg(not(target_os = "linux"))]
    {
        let _ = &cx;
        native::pointer_moved(view);
    }
}

/// The pill's window, following the pill at once (between the clock's ticks): it was just drawn at
/// a new size (where the aside goes changed), or a toast waits for it. What goes with it on the
/// frozen screen (`ScreenView::notes`) is drawn now too, so they change together.
pub fn follow_now(overlay: &Entity<Overlay>, cx: &mut AsyncApp) {
    // A new name for where the aside goes, and each step of the tool's name growing in or
    // shrinking away, shows as the window takes the pill's new width: the window is resized and
    // drawn, the glass and what goes with the pill too, in one transaction.
    native::transaction(|| follow_now_inside(overlay, cx));
}

/// In a transaction, each window is drawn once (`native::draw_now`): what they show is settled
/// first (the name to come, the toast), then the pill's window takes its place and size, then
/// they're drawn.
fn follow_now_inside(overlay: &Entity<Overlay>, cx: &mut AsyncApp) {
    let settled = cx.update(|cx| {
        overlay.update(cx, |o, cx| {
            let width = o.take_next(cx);
            let waited = std::mem::take(&mut o.toast_waits);
            if waited {
                // The new toast takes the last one's place, in the same frame as the pill.
                o.toast_shown = o.toast.as_ref().map(|(text, _)| text.clone());
                cx.notify();
            }
            // Drawn now and found still out of place, the pill asks again.
            o.following = false;
            (width, waited)
        })
    });
    let Ok((width, waited)) = settled else { return };
    let followed = follow_toolbar(overlay, cx, width).unwrap_or_else(|err| {
        eprintln!("asides-overlay: {err:#}");
        Followed::default()
    });
    let views = cx.update(|cx| {
        overlay.update(cx, |o, _| o.drawing_follow = true);
        let o = overlay.read(cx);
        let toolbar = o.toolbar_window.as_ref().map(|t| t.view);
        let frozen = o.shown == Some(false) && o.handoff.is_none();
        let screens = ((waited || followed.changed) && frozen).then(|| o.windows.iter().map(|w| w.view));
        // Live, the notes' own window, where it shows.
        let notes = o.notes_window.filter(|_| waited && o.notes_at.is_some());
        toolbar.into_iter().chain(screens.into_iter().flatten()).chain(notes).collect::<Vec<usize>>()
    });
    draw_now(&views.unwrap_or_default(), cx);
    let _ = cx.update(|cx| overlay.update(cx, |o, _| o.drawing_follow = false));
}

/// What following the pill did: whether what goes with it moved, and the pill's window when it
/// must be drawn again (resized or moved on its screen), for the caller to draw (once).
#[derive(Default)]
struct Followed {
    changed: bool,
    redraw: Vec<usize>,
}

/// Choose Folder…: its panel, after the click that asked for it (`native::choose_folder`). Live,
/// the keyboard goes back to the user's app once it closes; frozen, to the screen under the pointer.
pub fn ask_folder(overlay: &Entity<Overlay>, cx: &mut AsyncApp) {
    let Ok(Some(start)) = cx.update(|cx| overlay.update(cx, |o, _| o.take_folder_request())) else { return };
    let live = cx.update(|cx| overlay.read(cx).live).unwrap_or_default();
    let front = if live { native::front_app() } else { None };
    let (chosen, folder) = futures::channel::oneshot::channel();
    native::choose_folder(Some(&start), move |dir| {
        let _ = chosen.send(dir);
    });
    let overlay = overlay.clone();
    cx.spawn(async move |cx| {
        let dir = folder.await.ok().flatten();
        let key = cx.update(|cx| {
            overlay.update(cx, |o, cx| {
                o.folder_chosen(dir);
                #[cfg(target_os = "linux")]
                if native::no_folder_picker() {
                    o.notice(format!(
                        "This desktop offers no {} picker (asides log says why)",
                        asides_core::paths::DIRECTORY
                    ));
                }
                cx.notify();
                let key = pointer_screen(&o.spec().screens).unwrap_or(0);
                (!o.live).then(|| o.windows.get(key).map(|w| w.view)).flatten()
            })
        });
        match key {
            Ok(Some(view)) => native::show(view, true),
            _ if live => native::give_focus(front),
            _ => {}
        }
    })
    .detach();
}

/// The frozen screens, drawn, under the pill; the one under the pointer takes the keyboard, and the
/// overlay's app the system (`native::kiosk`).
fn show_frozen(overlay: &Entity<Overlay>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (screens, key, toolbar, windowed, opening, hidden) = cx.update(|cx| {
        let o = overlay.read(cx);
        let views: Vec<usize> = o.windows.iter().map(|w| w.view).collect();
        let key = pointer_screen(&o.spec().screens).unwrap_or(0).min(views.len().saturating_sub(1));
        let toolbar = o.toolbar_window.as_ref().map(|t| t.view);
        (views, key, toolbar, o.spec().windowed.is_some(), o.shown.is_none(), o.session.hidden)
    })?;
    // GPUI still has the pointer where it was when they last showed (development windows show only
    // part of the screen: the pointer stays out of them).
    if !windowed && let Some(&view) = screens.get(key) {
        pointer_moved(view, cx);
    }
    draw_now(&screens, cx);
    // Opening, the pill first: over the live screen for a moment, it looks just the same. It comes
    // in (`native::appear`) over the frozen screens, which show the screen as it was.
    if opening && let Some(toolbar) = toolbar {
        prepare_toolbar(overlay, toolbar, cx)?;
        if !hidden {
            native::appear(toolbar);
        }
    }
    let previous = native::front_app();
    for (i, &view) in screens.iter().enumerate() {
        native::show(view, i == key);
    }
    cx.update(|cx| {
        let (focus, handles, stale) = overlay.update(cx, |o, _| {
            o.shown = Some(false);
            o.handoff = None;
            o.taking_over = Some(Instant::now());
            if opening {
                o.pill_hidden = hidden;
            }
            // The app the user was in, for the keyboard to go back to.
            if previous.is_some() {
                o.previous_app = previous;
            }
            let focus = o.windows.get(key).and_then(|w| w.handle.zip(w.focus.clone()));
            let handles: Vec<_> = o.windows.iter().filter_map(|w| w.handle).collect();
            (focus, handles, std::mem::take(&mut o.stale_images))
        });
        if let Some((handle, focus)) = focus {
            let _ = handle.update(cx, |_, window, _| window.focus(&focus));
        }
        // The last freeze's screens, drawn no more.
        for handle in handles {
            let _ = handle.update(cx, |_, window, _| {
                for image in &stale {
                    let _ = window.drop_image(image.clone());
                }
            });
        }
    })
}

/// The frozen screens on screen: the system is the overlay's (`native::kiosk`), the Dock and the
/// menu bar hidden under them.
fn take_over(overlay: &Entity<Overlay>, since: Instant, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let screens = cx.update(|cx| overlay.read(cx).windows.iter().map(|w| w.view).collect::<Vec<usize>>())?;
    if !screens.iter().all(|&view| native::on_screen(view)) && since.elapsed() < TAKEOVER_TIMEOUT {
        return Ok(());
    }
    native::kiosk(true);
    cx.update(|cx| overlay.update(cx, |o, _| o.taking_over = None))
}

/// The live screen: the pill alone. From frozen, the frozen screens show just the screen at once
/// (the pill stays where it is, above them), and give way once the system is back with the app the
/// user was in (`handed_back`): with the Dock always shown, that's about half a second, which the
/// user doesn't wait on to see ▶ worked.
fn show_live(overlay: &Entity<Overlay>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (screens, toolbar, frozen, started, hidden) = cx.update(|cx| {
        let o = overlay.read(cx);
        let views: Vec<usize> = o.windows.iter().map(|w| w.view).collect();
        let toolbar = o.toolbar_window.as_ref().map(|t| t.view);
        (views, toolbar, o.shown == Some(false), o.handoff.is_some(), o.pill_hidden)
    })?;
    if frozen {
        if !started {
            // At once, while the overlay's app is still the active one (drawn once it's in the
            // background, the frozen screens didn't show it): they show just the screen
            // (`ScreenView`); then the system goes back to the user's app.
            cx.update(|cx| {
                overlay.update(cx, |o, cx| {
                    o.handoff = Some(Handoff { since: Instant::now(), back: None, swapped: true });
                    cx.notify();
                })
            })?;
            draw_now(&screens, cx);
            return begin_handoff(overlay, cx);
        }
        if !handed_back(overlay, cx)? {
            return Ok(());
        }
    }
    // Opened live, or hidden with everything on the frozen screen.
    if let Some(toolbar) = toolbar.filter(|_| !frozen || hidden) {
        prepare_toolbar(overlay, toolbar, cx)?;
        native::appear(toolbar);
    }
    for view in screens {
        native::hide(view);
    }
    cx.update(|cx| {
        overlay.update(cx, |o, cx| {
            o.shown = Some(true);
            o.handoff = None;
            o.pill_hidden = false;
            // The live screen shows: what was done on the frozen one goes in the aside (with a clip
            // of one of its pins' areas to come, once it ends: what its tooltip says goes in the pin).
            if !o.describing_clip() {
                o.keep_last(cx);
            }
            o.live_shown();
        })
    })
}

/// The system goes back to the app the user was in (the keyboard, the Dock and the menu bar), and
/// the overlay's app is an accessory again.
fn begin_handoff(overlay: &Entity<Overlay>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let previous = cx.update(|cx| {
        overlay.update(cx, |o, _| {
            let swapped = o.handoff.as_ref().is_some_and(|h| h.swapped);
            o.handoff = Some(Handoff { since: Instant::now(), back: None, swapped });
            o.taking_over = None;
            o.previous_app
        })
    })?;
    native::kiosk(false);
    native::give_focus(previous);
    Ok(())
}

/// Whether the frozen screens can give way: the first time, the system goes back to the app the
/// user was in (the keyboard, the Dock and the menu bar); then, once that app is in front with the
/// Dock and the menu bar where they were, and had a moment to draw itself as the active app. Until
/// then the frozen screens cover it all, so the user sees their app as they left it, at once.
fn handed_back(overlay: &Entity<Overlay>, cx: &mut AsyncApp) -> anyhow::Result<bool> {
    let (started, back, frames, visible) = cx.update(|cx| {
        let o = overlay.read(cx);
        let frames: Vec<PtRect> = o.spec().screens.iter().map(|s| s.frame).collect();
        let (started, back) = o.handoff.as_ref().map_or((None, None), |h| (Some(h.since), h.back));
        (started, back, frames, o.visible.clone())
    })?;
    let Some(since) = started else {
        begin_handoff(overlay, cx)?;
        return Ok(false);
    };
    if since.elapsed() >= HANDOFF_TIMEOUT {
        return Ok(true);
    }
    let same = |a: &PtRect, b: &PtRect| {
        (a.x - b.x).abs() < 1.0
            && (a.y - b.y).abs() < 1.0
            && (a.width - b.width).abs() < 1.0
            && (a.height - b.height).abs() < 1.0
    };
    let in_place = frames.iter().zip(&visible).all(|(f, v)| same(&native::visible_frame(*f), v));
    let is_back = !native::is_active() && in_place;
    let settle = settle(&frames, &visible);
    match (is_back, back) {
        (true, Some(at)) => Ok(at.elapsed() >= settle),
        (true, None) => {
            cx.update(|cx| overlay.update(cx, |o, _| o.handoff.as_mut().map(|h| h.back = Some(Instant::now()))))?;
            Ok(false)
        }
        (false, _) => {
            cx.update(|cx| overlay.update(cx, |o, _| o.handoff.as_mut().map(|h| h.back = None)))?;
            Ok(false)
        }
    }
}

/// How long the frozen screens stay once the system is back (`HANDOFF_SETTLE`): where the Dock
/// shows (the visible part of a screen is short of a side other than the top, the menu bar's), it
/// slides back in first.
fn settle(frames: &[PtRect], visible: &[PtRect]) -> Duration {
    let dock = frames
        .iter()
        .zip(visible)
        .any(|(f, v)| v.y - f.y > 1.0 || v.x - f.x > 1.0 || (f.x + f.width) - (v.x + v.width) > 1.0);
    if dock { HANDOFF_SETTLE_DOCK } else { HANDOFF_SETTLE }
}

/// When the clock must look at the windows again: the frozen screens take the system over at the
/// latest, or give way (settled, or at the latest). What they wait for otherwise wakes it
/// (`ui::wake_clock`): the screens on screen, the user's app in front, the Dock and the menu bar
/// back.
pub fn deadline(o: &Overlay) -> Option<Instant> {
    let over = o.taking_over.map(|since| since + TAKEOVER_TIMEOUT);
    let handoff = o.handoff.as_ref().map(|h| {
        let latest = h.since + HANDOFF_TIMEOUT;
        let frames: Vec<PtRect> = o.spec().screens.iter().map(|s| s.frame).collect();
        h.back.map_or(latest, |back| (back + settle(&frames, &o.visible)).min(latest))
    });
    [over, handoff].into_iter().flatten().min()
}

/// The pill's window: the pill where it goes (`pill_place`), under the pointer while it's moved,
/// and the window as big as the pill and its list as drawn (`toolbar_frame`). macOS blurs what's
/// behind them only (`native::set_glass`). With `width`, the pill's width about to be drawn (a new
/// name, the tool's name a step on), not as last drawn. Whether what goes with the pill moved, and whether to draw it again.
fn follow_toolbar(overlay: &Entity<Overlay>, cx: &mut AsyncApp, width: Option<f64>) -> anyhow::Result<Followed> {
    let state = cx.update(|cx| {
        let o = overlay.read(cx);
        let p = |v: gpui::Pixels| f32::from(v) as f64;
        let size = |b: Option<gpui::Bounds<gpui::Pixels>>| b.map(|b| (p(b.size.width), p(b.size.height)));
        let (mut pill, mut whole) = (size(o.pill_bounds).unwrap_or(PILL_GUESS), size(o.toolbar_bounds));
        // About to be drawn wider (a new name): the window grows as much as the pill does, its
        // border with it. Narrower, the window shrinks once the pill is drawn (`drawn_toolbar`):
        // shrunk as it's drawn, the pill often showed a frame after the toast.
        if let Some(width) = width {
            whole = whole.map(|(w, h)| (w + (width - pill.0).max(0.0), h));
            pill.0 = width;
        }
        // The pill and, open, its list (fading with it): where macOS blurs what's behind (in the
        // window's points).
        let rect = |b: gpui::Bounds<gpui::Pixels>| {
            PtRect::new(p(b.origin.x), p(b.origin.y), p(b.size.width), p(b.size.height))
        };
        let (list, keys) = (o.list.shown(), o.keys_sheet.shown());
        let fades = (list, keys);
        // As drawn, and the pill as wide as it's about to be.
        let shapes: Vec<(PtRect, f64, f64, f64)> = o
            .pill_bounds
            .map(|b| (rect(b), pill.0, 12.0, 1.0))
            .into_iter()
            .chain(o.list_bounds.filter(|_| list > 0.0).map(|b| (rect(b), rect(b).width, 12.0, list as f64)))
            .chain(
                o.keys_bounds
                    .filter(|_| keys > 0.0 && list == 0.0)
                    .map(|b| (rect(b), rect(b).width, 12.0, keys as f64)),
            )
            .collect();
        let (spec, sides) = (o.spec(), (o.list_left, o.list_up));
        let drawn = o.toolbar_bounds.map(rect);
        o.toolbar_window.as_ref().map(|t| {
            let screens = spec.screens.clone();
            let place = (o.toolbar_at, o.toolbar_screen, o.pill_rect);
            let moved = (o.moving_toolbar.filter(|_| !o.let_go), o.moving_toolbar.is_some(), fades);
            let glass = (shapes, drawn);
            (t.view, pill, whole.unwrap_or(pill), glass, moved, place, screens, spec.windowed, sides)
        })
    })?;
    let Some((
        view,
        pill,
        whole,
        (shapes, drawn),
        (moving, grabbed, fades),
        (mut at, mut index, last),
        screens,
        windowed,
        sides,
    )) = state
    else {
        return Ok(Followed::default());
    };
    let Some(frame) = native::frame(view) else { return Ok(Followed::default()) };
    // Let go: the mouse-up came, or the button's up.
    let (mut moved, mut let_go) = (false, grabbed && moving.is_none());
    if let Some((gx, gy)) = moving {
        if native::mouse_pressed() {
            // Its top middle, on the screen under the pointer.
            let (mx, my) = native::mouse();
            if let Some(i) = screens.iter().position(|s| {
                let r = s.frame;
                mx >= r.x && mx < r.x + r.width && my >= r.y && my <= r.y + r.height
            }) {
                let r = screens[i].frame;
                let middle = mx - gx + pill.0 / 2.0 - r.x;
                (at, index, moved) = (Some((middle / r.width, (r.y + r.height - my - gy) / r.height)), i, true);
            }
        } else {
            let_go = true;
        }
    }
    let Some(screen) = screens.get(index) else { return Ok(Followed::default()) };
    let place = pill_place(screen, windowed, at, pill);
    let (f, left, up) = toolbar_frame(screen, windowed, place, whole);
    // Where it shows is where it's kept: let go past an edge, it comes back there next time too.
    if moved {
        at = Some(((place.x + place.width / 2.0) / screen.frame.width, place.y / screen.frame.height));
    }
    let same = |a: PtRect, b: PtRect| {
        (a.x - b.x).abs() < 0.5
            && (a.y - b.y).abs() < 0.5
            && (a.width - b.width).abs() < 0.5
            && (a.height - b.height).abs() < 0.5
    };
    let resized = (f.width - frame.width).abs() >= 0.5 || (f.height - frame.height).abs() >= 0.5;
    if resized {
        native::keep_corner(view, (left, up));
        native::set_frame(view, f);
    } else if !same(f, frame) {
        native::move_to(view, (f.x, f.y));
    }
    let shapes = glass_in(shapes, drawn.filter(|_| (left, up) == sides), (left, up), (f.width, f.height));
    // The mask is drawn at the window's size: again when it's resized.
    let glass = cx.update(|cx| {
        let last = overlay.read(cx).glass_shapes.as_ref();
        (last.map(|(s, size)| (s, *size)) != Some((&shapes, (f.width, f.height)))).then_some(shapes)
    })?;
    if let Some(shapes) = &glass {
        native::set_glass(view, shapes);
    }
    // Moving, only the window moves; what goes with the pill catches up once it's let go.
    let changed = (left, up) != sides || (last != Some((index, place)) && (moving.is_none() || let_go));
    cx.update(|cx| {
        overlay.update(cx, |o, cx| {
            if let Some(shapes) = glass {
                o.glass_shapes = Some((shapes, (f.width, f.height)));
            }
            o.glass_fades = fades;
            if moved {
                (o.toolbar_at, o.toolbar_screen) = (at, index);
            }
            if let_go {
                (o.moving_toolbar, o.let_go) = (None, false);
                o.placed_toolbar();
            }
            if changed {
                (o.list_left, o.list_up, o.pill_rect) = (left, up, Some((index, place)));
                cx.notify();
            }
        })
    })?;
    let redraw = if resized || changed { vec![view] } else { Vec::new() };
    Ok(Followed { changed, redraw })
}

#[cfg(test)]
mod tests {
    use super::*;
    use asides_core::inspect::Screen;

    fn screen() -> SpecScreen {
        SpecScreen {
            display: 1,
            screen: Screen { name: None, width: 1512.0, height: 982.0, scale: 2.0 },
            origin: (0.0, 0.0),
            frame: PtRect::new(0.0, 0.0, 1512.0, 982.0),
            pixels: String::new(),
            width: 3024,
            height: 1964,
            place: None,
            menu_bar: 38.0,
        }
    }

    #[test]
    fn the_pill_stays_put_as_its_list_opens() {
        let s = screen();
        let main = |f: PtRect| 982.0 - f.y - f.height;
        // Low near the right edge: the list opens above it, to its left, and its window grows that
        // way, its bottom and right edge where they were, in whole points.
        let pill = PtRect::new(1100.0, 800.0, 352.5, 36.0);
        let (closed, left, up) = toolbar_frame(&s, None, pill, (354.5, 38.0));
        let (open, ..) = toolbar_frame(&s, None, pill, (460.0, 277.5));
        assert!(left && up);
        assert_eq!((open.y, open.x + open.width), (closed.y, closed.x + closed.width));
        // High near the left edge: down and to its right, its top left corner where it was.
        let pill = PtRect::new(100.0, 60.0, 352.5, 36.0);
        let (closed, left, up) = toolbar_frame(&s, None, pill, (354.5, 38.0));
        let (open, ..) = toolbar_frame(&s, None, pill, (460.0, 277.5));
        assert!(!left && !up);
        assert_eq!((main(open), open.x), (main(closed), closed.x));
        for f in [closed, open] {
            assert_eq!((f.x.fract(), f.y.fract(), f.width.fract(), f.height.fract()), (0.0, 0.0, 0.0, 0.0));
        }
    }

    #[test]
    fn the_glass_follows_the_pill_as_its_window_grows() {
        // Drawn in a window 356 x 40: the pill alone, a point in. Its list opens above it: the
        // window grows to 462 x 280, and the pill is drawn at its bottom, a point in.
        let pill = PtRect::new(1.0, 1.0, 354.0, 38.0);
        let glass = glass_in(vec![(pill, 354.0, 12.0, 1.0)], Some(pill), (false, true), (462.0, 280.0));
        assert_eq!(glass, vec![(PtRect::new(1.0, 241.0, 354.0, 38.0), 12.0, 1.0)]);
        // Near the right edge, kept by its right side: the list (to the left) and the pill, about
        // to be 20 points wider, end where the window does.
        let (pill, list) = (PtRect::new(107.0, 1.0, 354.0, 38.0), PtRect::new(1.0, 45.0, 460.0, 200.0));
        let drawn = PtRect::new(1.0, 1.0, 460.0, 244.0);
        let shapes = vec![(pill, 374.0, 12.0, 1.0), (list, 460.0, 12.0, 0.5)];
        let glass = glass_in(shapes, Some(drawn), (true, false), (482.0, 246.0));
        assert_eq!(glass[0].0, PtRect::new(107.0, 1.0, 374.0, 38.0));
        assert_eq!(glass[1].0, PtRect::new(21.0, 45.0, 460.0, 200.0));
    }

    #[test]
    fn the_clip_tooltip_goes_beside_its_area_on_the_screen() {
        use crate::faces::{CLIP_TIP_GAP, clip_tip_place};
        let (screen, top, tip) = ((1512.0, 982.0), 38.0, (382.0, 80.0));
        let gap = OUTLINE + CLIP_TIP_GAP;
        // Under the outline, its left side with the outline's.
        let area = PtRect::new(200.0, 300.0, 120.0, 60.0);
        assert_eq!(clip_tip_place(area, screen, top, tip), PtRect::new(197.0, 360.0 + gap, 382.0, 80.0));
        // Near the bottom: above it.
        let low = PtRect::new(200.0, 860.0, 120.0, 60.0);
        assert_eq!(clip_tip_place(low, screen, top, tip).y, 860.0 - gap - 80.0);
        // Near the right edge: on the screen still.
        let right = PtRect::new(1400.0, 300.0, 100.0, 40.0);
        assert_eq!(clip_tip_place(right, screen, top, tip).x, 1512.0 - 382.0 - 8.0);
        // As tall as the screen: inside it, at its bottom, below the menu bar.
        let tall = PtRect::new(0.0, 38.0, 1512.0, 944.0);
        let inside = clip_tip_place(tall, screen, top, tip);
        assert_eq!((inside.x, inside.y), (8.0, 982.0 - 80.0 - 8.0));
    }

    #[test]
    fn keeps_the_pill_where_it_was_put_whatever_its_width() {
        let s = screen();
        let middle = |p: PtRect| p.x + p.width / 2.0;
        // A long session's name, then History: the same middle, so it doesn't creep.
        let at = Some((0.3, 0.2));
        let (wide, narrow) = (pill_place(&s, None, at, (420.0, 44.0)), pill_place(&s, None, at, (260.0, 44.0)));
        assert_eq!((middle(wide), wide.y), (454.0, 196.0));
        assert_eq!((middle(narrow), narrow.y), (454.0, 196.0));
        // Where it shows is where it's kept: kept so, it shows there again.
        let kept = Some((middle(wide) / 1512.0, wide.y / 982.0));
        assert_eq!(pill_place(&s, None, kept, (420.0, 44.0)), wide);
        // Past an edge, it stays on the screen.
        assert_eq!(pill_place(&s, None, Some((0.99, 0.2)), (420.0, 44.0)).x, 1512.0 - 420.0);
        // Never put anywhere: at the top in the middle, below the menu bar.
        let first = pill_place(&s, None, None, (300.0, 44.0));
        assert_eq!((middle(first), first.y), (756.0, 38.0 + PILL_TOP));
    }
}
