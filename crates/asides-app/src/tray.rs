//! The status item and its menu: the asides mark (what's happening) and a short menu: what's
//! going on (and an update, when there's one), opening asides (frozen or live), copying the last
//! aside, the settings wanted most often, History and Settings in the asides window, reporting a
//! problem, Quit.

use std::str::FromStr;

#[cfg(target_os = "linux")]
use crate::tray_icon;
use asides_core::config::Config;
use tray_icon::menu::accelerator::Accelerator;
use tray_icon::menu::{CheckMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder};

use crate::icons::{Mark, StatusIcon};

#[derive(Debug, Clone, PartialEq)]
pub enum MenuAction {
    /// Opens asides, or, open, sends the aside.
    Open,
    /// Opens asides live, or, open, switches between frozen and live.
    Live,
    /// The last aside on the clipboard: what was said with its screenshots.
    CopyLast,
    /// Turns a setting on or off.
    Listen,
    Sounds,
    Identify,
    CopyEach,
    /// The asides window, at History or the settings.
    History,
    Settings,
    /// GitHub's form for a problem, in the browser.
    Report,
    /// Downloads the update found and restarts into it.
    Update,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    /// Kept alive with the status item.
    menu: Menu,
    shown: Option<(Mark, Option<String>)>,
    status: MenuItem,
    /// Under the status line while there's an update to install.
    update: MenuItem,
    update_shown: bool,
    open: MenuItem,
    live: MenuItem,
    copy_last: MenuItem,
    listen: CheckMenuItem,
    sounds: CheckMenuItem,
    identify: CheckMenuItem,
    copy_each: CheckMenuItem,
    history: MenuItem,
    settings: MenuItem,
    report: MenuItem,
    quit: MenuItem,
}

/// What the menu should show; computed by the app on every change.
pub struct View {
    pub mark: Mark,
    pub icon: StatusIcon,
    /// Beside the brackets: only a recording's time or a download's progress.
    pub title: Option<String>,
    pub status: String,
    /// asides is open.
    pub open: bool,
    /// There's an aside to copy.
    pub has_last: bool,
    /// The update's item, and whether it can be clicked; `None` hides it.
    pub update: Option<(String, bool)>,
}

impl Tray {
    /// Whether a panel shows it. On Linux one may come later (GNOME loads its AppIndicator
    /// extension after the apps that open at login), and the item then shows by itself.
    pub fn shown(&self) -> bool {
        #[cfg(target_os = "linux")]
        return tray_icon::shown();
        #[cfg(not(target_os = "linux"))]
        true
    }

    pub fn new(config: &Config, icon: &StatusIcon) -> anyhow::Result<Tray> {
        let status = MenuItem::new("", false, None);
        let update = MenuItem::new("", true, None);
        let open = MenuItem::new("Open asides", true, accelerator(&config.shortcuts.asides));
        let live = MenuItem::new("Open Live", true, accelerator(&config.shortcuts.freeze));
        let copy_last = MenuItem::new("Copy the Last Aside", false, None);
        let listen = CheckMenuItem::new("Listen When asides Opens", true, config.mic_on_open, None);
        let sounds = CheckMenuItem::new("Sounds", true, config.sounds, None);
        let identify = CheckMenuItem::new("Name What's Pinned", true, config.measure.identify_elements, None);
        let copy_each = CheckMenuItem::new("Copy Each Aside", true, config.copy_asides, None);
        // A Mac app's ⌘1 (the window's first page, as there), ⌘, and ⌘Q; Windows' tray menus show no
        // shortcuts, and elsewhere the window takes Ctrl+1 and Ctrl+, itself.
        let mac = |text: &str| Accelerator::from_str(text).ok().filter(|_| cfg!(target_os = "macos"));
        let history = MenuItem::new("History…", true, mac(HISTORY));
        let settings = MenuItem::new("Settings…", true, mac(SETTINGS));
        let report = MenuItem::new("Report a Problem…", true, None);
        let quit = MenuItem::new("Quit asides", true, mac("cmd+KeyQ"));
        let menu = Menu::new();
        menu.append_items(&[
            &status,
            &PredefinedMenuItem::separator(),
            &open,
            &live,
            &copy_last,
            &PredefinedMenuItem::separator(),
            &listen,
            &sounds,
            &identify,
            &copy_each,
            &PredefinedMenuItem::separator(),
            &history,
            &settings,
            &report,
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;
        let builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_menu_on_left_click(true)
            .with_tooltip("asides");
        #[cfg(target_os = "macos")]
        let builder = if icon.template {
            builder.with_icon_templated(icon.icon.clone())
        } else {
            builder.with_icon(icon.icon.clone())
        };
        // Windows tints no icon: the template ones are drawn in the taskbar's ink (`icons.rs`).
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon.icon.clone());
        let icon = builder.build()?;
        Ok(Tray {
            icon,
            menu,
            shown: None,
            status,
            update,
            update_shown: false,
            open,
            live,
            copy_last,
            listen,
            sounds,
            identify,
            copy_each,
            history,
            settings,
            report,
            quit,
        })
    }

    pub fn action(&self, id: &MenuId) -> Option<MenuAction> {
        [
            (self.open.id(), MenuAction::Open),
            (self.live.id(), MenuAction::Live),
            (self.copy_last.id(), MenuAction::CopyLast),
            (self.listen.id(), MenuAction::Listen),
            (self.sounds.id(), MenuAction::Sounds),
            (self.identify.id(), MenuAction::Identify),
            (self.copy_each.id(), MenuAction::CopyEach),
            (self.history.id(), MenuAction::History),
            (self.settings.id(), MenuAction::Settings),
            (self.report.id(), MenuAction::Report),
            (self.update.id(), MenuAction::Update),
            (self.quit.id(), MenuAction::Quit),
        ]
        .into_iter()
        .find(|(item, _)| *item == id)
        .map(|(_, action)| action)
    }

    pub fn show(&mut self, view: &View) {
        let shown = (view.mark, view.title.clone());
        if self.shown.as_ref().map(|s| s.0) != Some(view.mark) {
            let icon = Some(view.icon.icon.clone());
            #[cfg(target_os = "macos")]
            let _ = if view.icon.template { self.icon.set_icon_templated(icon) } else { self.icon.set_icon(icon) };
            #[cfg(not(target_os = "macos"))]
            let _ = self.icon.set_icon(icon);
        }
        if self.shown.as_ref().map(|s| &s.1) != Some(&view.title) {
            self.icon.set_title(view.title.as_deref());
        }
        self.shown = Some(shown);
        self.status.set_text(menu_text(&view.status));
        self.open.set_text(if view.open { "Send the Aside" } else { "Open asides" });
        self.live.set_text(if view.open { "Frozen or Live" } else { "Open Live" });
        self.copy_last.set_enabled(view.has_last);
        if let Some((text, enabled)) = &view.update {
            self.update.set_text(menu_text(text));
            self.update.set_enabled(*enabled);
        }
        if view.update.is_some() != self.update_shown {
            let changed =
                if self.update_shown { self.menu.remove(&self.update) } else { self.menu.insert(&self.update, 1) };
            self.update_shown ^= changed.is_ok();
        }
    }

    /// The settings changed: shortcuts, and what's on or off.
    pub fn sync_config(&self, config: &Config) {
        self.open.set_accelerator(accelerator(&config.shortcuts.asides)).ok();
        self.live.set_accelerator(accelerator(&config.shortcuts.freeze)).ok();
        self.listen.set_checked(config.mic_on_open);
        self.sounds.set_checked(config.sounds);
        self.identify.set_checked(config.measure.identify_elements);
        self.copy_each.set_checked(config.copy_asides);
    }
}

/// History… and Settings…'s shortcuts, as the asides window's (`secondary-1`, `secondary-,`).
const HISTORY: &str = "cmd+Digit1";
const SETTINGS: &str = "cmd+Comma";

/// muda drops a single `&` from menu titles (mnemonics): doubled, it shows.
fn menu_text(text: &str) -> String {
    text.replace('&', "&&")
}

/// A global shortcut beside its item, as a Mac's menus show them (Windows' tray menus show none).
fn accelerator(shortcut: &str) -> Option<Accelerator> {
    Accelerator::from_str(shortcut).ok().filter(|_| cfg!(target_os = "macos"))
}

// Only a Mac's menus have the shortcuts (Linux's stand-in for tray-icon has none to parse).
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use tray_icon::menu::accelerator::{Code, Modifiers};

    use super::*;

    #[test]
    fn history_and_settings_have_a_macs_shortcuts() {
        let shortcut = |text: &str| Accelerator::from_str(text).unwrap();
        assert_eq!(shortcut(HISTORY), Accelerator::new(Modifiers::META, Code::Digit1));
        assert_eq!(shortcut(SETTINGS), Accelerator::new(Modifiers::META, Code::Comma));
    }
}
