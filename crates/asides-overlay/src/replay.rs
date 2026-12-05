//! Development: plays mouse and key steps in the overlay's windows, as GPUI events, and takes
//! screenshots of the windows, to check what the user would see and do without anyone at the
//! keyboard. The events are AppKit's, sent to GPUI's view, so they take the path real ones take.
//! Steps (`Spec::replay`), in screen points:
//!
//! ```json
//! [{"move": [200, 140]}, {"down": [50, 160]}, {"drag": [175, 205]}, {"up": [175, 205]},
//!  {"key": "shift+h"}, {"type": "Too tight"}, {"keyup": "space"}, {"wait": 300},
//!  {"answer": {"name": "button \"Save\"", "app": "Safari"}}, {"capture": "after.png"}]
//! ```
//!
//! `shift`, `alt`, `cmd` and `right` modify mouse steps; `screen` picks the window. `{"press":
//! "tab"}` is a key pressed and let go (its release, as Return's on a button, can do more). `answer`
//! answers the overlay's pending lookups as the app would (frames in global points), `answers`
//! answers them one each, oldest first (an arrow's two ends), and
//! `{"recording": 14}` says a recording is 14 s in (`"card": true`: for the open card's annotation),
//! `{"level": 0.4}` how loud the microphone hears,
//! `{"transcribing": true}` that what was said about it is being transcribed, and `{"said": "…"}`
//! that it was, as the app would. `"toolbar": true` sends a step to the pill's window (in its points),
//! `{"toggle": true}` is ⌃⌥P (live, or frozen again) and `{"frozen": true}` answers a freeze with
//! the spec's screens, as the app would; `{"clip": 2}` says a clip is 2 s into being recorded, and
//! `{"clip_over": true}` that it ended; `"clip_tip": true` sends a step to the tooltip of a clip of a
//! pin's area (in its points). `{"stall": 3000}` holds the main thread that long (the
//! watchdog's to notice: `native::watch_main_thread`). A capture is
//! of where a screen's window is, as it shows (the pill above it; live, what's on screen there), or
//! of the pill's window alone (`"toolbar": true`, or opened live).

use std::time::Duration;

use asides_core::helper::Command;
use asides_core::inspect::Element;
use asides_core::keys;
use gpui::{App, Entity};
use serde::Deserialize;

use crate::native::synthetic::{self, Mouse};
use crate::ui::Overlay;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Step {
    screen: usize,
    #[serde(rename = "move")]
    to: Option<(f64, f64)>,
    down: Option<(f64, f64)>,
    drag: Option<(f64, f64)>,
    up: Option<(f64, f64)>,
    right: bool,
    shift: bool,
    alt: bool,
    cmd: bool,
    key: Option<String>,
    /// The key down again, as the keyboard repeats it while it's held.
    held: bool,
    keyup: Option<String>,
    /// Down, then up.
    press: Option<String>,
    #[serde(rename = "type")]
    text: Option<String>,
    wait: Option<u64>,
    answer: Option<Element>,
    /// Answers the pending lookups one each, oldest first.
    answers: Option<Vec<Element>>,
    /// The app says it's recording, this many seconds in...
    recording: Option<f32>,
    /// ...for the open card's annotation.
    card: bool,
    /// How loud the microphone hears (0 to 1).
    level: Option<f32>,
    /// What was said about the open card's annotation is being transcribed...
    transcribing: bool,
    /// ...and here it is.
    said: Option<String>,
    /// To the pill's window.
    toolbar: bool,
    /// To the tooltip of a clip of a pin's area.
    clip_tip: bool,
    /// ⌃⌥P, as the app passes it on.
    toggle: bool,
    /// The app froze the screens (the spec's).
    frozen: bool,
    /// The app says a clip is being recorded, this many seconds in; and that it ended.
    clip: Option<f32>,
    clip_over: bool,
    /// Milliseconds the main thread is held, as if stuck.
    stall: Option<u64>,
    /// A trackpad's scroll at a point of the asides window, this many points down (up, negative).
    scroll: Option<(f32, f32, f32)>,
    capture: Option<String>,
}

pub fn run(overlay: Entity<Overlay>, steps: serde_json::Value, cx: &mut App) {
    let steps: Vec<Step> = match serde_json::from_value(steps) {
        Ok(steps) => steps,
        Err(err) => return eprintln!("asides-overlay: bad replay: {err}"),
    };
    cx.spawn(async move |cx| {
        // Let the windows draw first.
        cx.background_executor().timer(Duration::from_millis(400)).await;
        for step in steps {
            let wait = step.wait.unwrap_or(90);
            let Ok(Some((view, offset))) = cx.update(|cx| {
                let o = overlay.read(cx);
                match (step.toolbar, step.clip_tip) {
                    (true, _) => o.toolbar_window.as_ref().map(|w| (w.view, (0.0, 0.0))),
                    (_, true) => o.clip_tip.map(|view| (view, (0.0, 0.0))),
                    _ => o.windows.get(step.screen).map(|w| (w.view, w.offset)).or(Some((0, (0.0, 0.0)))),
                }
            }) else {
                return;
            };
            // Outside any update: GPUI updates the window to handle each event.
            send(view, offset, &step);
            if cx.update(|cx| after(&overlay, &step, cx)).is_err() {
                return;
            }
            cx.background_executor().timer(Duration::from_millis(wait)).await;
        }
        cx.background_executor().timer(Duration::from_millis(300)).await;
        let _ = cx.update(|cx| overlay.update(cx, |o, cx| o.apply_command(Command::Close, cx)));
    })
    .detach();
}

fn send(view: usize, offset: (f64, f64), step: &Step) {
    let at = |(x, y): (f64, f64)| (x - offset.0, y - offset.1);
    let right = step.right;
    let mouse = |kind: Mouse, p: (f64, f64)| synthetic::mouse(view, kind, at(p), step.shift, step.alt, step.cmd);
    if let Some(p) = step.to {
        mouse(Mouse::Move, p);
    }
    if let Some(p) = step.down {
        mouse(Mouse::Move, p);
        mouse(Mouse::Down { right }, p);
    }
    if let Some(p) = step.drag {
        mouse(Mouse::Drag { right }, p);
    }
    if let Some(p) = step.up {
        mouse(Mouse::Up { right }, p);
    }
    if let Some(chord) = step.key.as_deref().and_then(|k| keys::parse(k).into_iter().next()) {
        synthetic::key(view, &chord, true, step.held);
    }
    if let Some(chord) = step.keyup.as_deref().and_then(|k| keys::parse(k).into_iter().next()) {
        synthetic::key(view, &chord, false, false);
    }
    if let Some(chord) = step.press.as_deref().and_then(|k| keys::parse(k).into_iter().next()) {
        synthetic::key(view, &chord, true, false);
        synthetic::key(view, &chord, false, false);
    }
    if let Some(text) = &step.text {
        synthetic::text(view, text);
    }
}

/// Development (`ASIDES_WINDOW_REPLAY=<steps.json>`): plays steps in the asides window (its view
/// `view`, its window `handle`): keys (`press`, `key`, `keyup`, `type`), the mouse (`move`, `down`,
/// `up`, in the window's points from its top left), a trackpad's scroll (`{"scroll": [x, y, dy]}`, as
/// GPUI has it from the platform), `wait`, and `capture`s of the window as it shows, into `dir`. Then
/// it quits.
pub fn run_window(
    view: usize,
    handle: gpui::AnyWindowHandle,
    steps: serde_json::Value,
    dir: std::path::PathBuf,
    cx: &mut App,
) {
    let steps: Vec<Step> = match serde_json::from_value(steps) {
        Ok(steps) => steps,
        Err(err) => return eprintln!("asides-overlay: bad replay: {err}"),
    };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(600)).await;
        for step in steps {
            // Outside any update: GPUI updates the window to handle each event.
            send(view, (0.0, 0.0), &step);
            if let Some((x, y, dy)) = step.scroll {
                // Dispatched as the platform's own are (`replay` has none to make on Linux).
                let _ = gpui::AppContext::update_window(cx, handle, |_, window, cx| {
                    use gpui::{PlatformInput, ScrollDelta, ScrollWheelEvent, TouchPhase, point, px};
                    let event = ScrollWheelEvent {
                        position: point(px(x), px(y)),
                        delta: ScrollDelta::Pixels(point(px(0.), px(-dy))),
                        modifiers: Default::default(),
                        touch_phase: TouchPhase::Moved,
                    };
                    let _ = window.dispatch_event(PlatformInput::ScrollWheel(event), cx);
                });
            }
            cx.background_executor().timer(Duration::from_millis(step.wait.unwrap_or(120))).await;
            if let Some(name) = &step.capture {
                capture_window(view, &dir.join(name));
            }
        }
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

/// Where the window with view `view` is on screen, captured as it shows (glass shows what's behind).
#[cfg(not(target_os = "macos"))]
pub(crate) fn capture_window(view: usize, path: &std::path::Path) {
    let captured = crate::native::frame(view).is_some_and(|f| crate::native::capture(f, path));
    eprintln!("captured {} ({captured})", path.display());
}

#[cfg(target_os = "macos")]
pub(crate) fn capture_window(view: usize, path: &std::path::Path) {
    // Left where it is (`ASIDES_WINDOW_QUIET`), the window may be under others: by its number.
    if std::env::var_os("ASIDES_WINDOW_QUIET").is_some()
        && let Some(number) = crate::native::window_number(view)
    {
        let status = std::process::Command::new("screencapture")
            .args(["-x", "-o", "-l", &number.to_string()])
            .arg(path)
            .status();
        return eprintln!("captured {} ({status:?})", path.display());
    }
    let main = crate::native::screens().into_iter().find(|(_, f)| f.x == 0.0 && f.y == 0.0).map(|(_, f)| f.height);
    let Some((f, main)) = crate::native::frame(view).zip(main) else { return };
    let rect = format!("{},{},{},{}", f.x, main - f.y - f.height, f.width, f.height);
    let status = std::process::Command::new("screencapture").args(["-x", "-o", "-R", &rect]).arg(path).status();
    eprintln!("captured {} ({status:?})", path.display());
}

fn after(overlay: &Entity<Overlay>, step: &Step, cx: &mut App) {
    if let Some(ms) = step.stall {
        std::thread::sleep(Duration::from_millis(ms));
    }
    if step.toggle {
        overlay.update(cx, |o, cx| o.apply_command(Command::ToggleFreeze, cx));
    }
    if step.frozen {
        let screens = overlay.read(cx).spec().screens.clone();
        overlay.update(cx, |o, cx| o.apply_command(Command::Frozen { screens }, cx));
    }
    if step.clip.is_some() || step.clip_over {
        let seconds = step.clip.filter(|_| !step.clip_over);
        overlay.update(cx, |o, cx| o.apply_command(Command::Clip { seconds }, cx));
    }
    if let Some(element) = &step.answer {
        overlay.update(cx, |o, cx| o.answer_all(element.clone(), cx));
    }
    if let Some(elements) = &step.answers {
        overlay.update(cx, |o, cx| o.answer_each(elements.clone(), cx));
    }
    if let Some(seconds) = step.recording {
        let annotation = step.card.then(|| overlay.read(cx).card_key()).flatten();
        overlay.update(cx, |o, cx| o.apply_command(Command::Recording { seconds: Some(seconds), annotation }, cx));
    }
    if let Some(level) = step.level {
        overlay.update(cx, |o, cx| o.apply_command(Command::Level { level }, cx));
    }
    if (step.transcribing || step.said.is_some())
        && let Some(annotation) = overlay.read(cx).card_key()
    {
        overlay.update(cx, |o, cx| {
            o.apply_command(Command::Recording { seconds: None, annotation: None }, cx);
            if step.transcribing {
                o.apply_command(Command::Transcribing { annotation, take: 1 }, cx);
            }
            if let Some(text) = step.said.clone() {
                o.apply_command(Command::Transcribing { annotation, take: 2 }, cx);
                o.apply_command(Command::Said { annotation, take: 2, text }, cx);
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(path) = &step.capture {
        // A screen's window as it shows, or the pill's window alone; the pill kept in captures.
        let o = overlay.read(cx);
        let pill = o.toolbar_window.as_ref().map(|w| w.view);
        if let Some(view) = pill {
            crate::native::show_in_captures(view);
        }
        let view = match step.toolbar {
            false => o.windows.get(step.screen).map(|w| w.view).or(pill),
            true => pill,
        };
        let path = o.dir().join(path);
        let captured = view.and_then(crate::native::frame).is_some_and(|f| crate::native::capture(f, &path));
        eprintln!("captured {} ({captured})", path.display());
    }
    #[cfg(target_os = "macos")]
    if let Some(path) = &step.capture {
        let o = overlay.read(cx);
        let mut args = vec!["-x".to_string(), "-o".into()];
        // Where the screen's window is, in global points from the main screen's top left.
        let main = crate::native::screens().into_iter().find(|(_, f)| f.x == 0.0 && f.y == 0.0).map(|(_, f)| f.height);
        let rect = o.windows.get(step.screen).and_then(|w| crate::native::frame(w.view)).zip(main);
        match rect {
            Some((f, main)) if !step.toolbar => {
                args.extend(["-R".into(), format!("{},{},{},{}", f.x, main - f.y - f.height, f.width, f.height)]);
            }
            _ => args.extend(["-l".into(), o.toolbar_window.as_ref().map_or(0, |w| w.number).to_string()]),
        }
        let path = o.dir().join(path);
        let status = std::process::Command::new("screencapture").args(&args).arg(&path).status();
        eprintln!("captured {} ({status:?})", path.display());
    }
}
