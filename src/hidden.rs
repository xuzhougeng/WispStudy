//! 隐藏文献库: libraries the person marked are put out of the window's sight and brought back together, with one row
//! of the palette (⌘K / Ctrl+K), so that the app can be shown to others or pictured without them.
//!
//! What is marked and whether the marked ones are hidden now is `Settings::hidden_libraries` and `hiding`; every list
//! of the window goes by `Settings::shelf` (or asks `Settings::hides`), and what the assistant runs goes by
//! `libraries::without`. Nothing of a library is changed or moved.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::theme::Theme;
use crate::ui;
use gpui::*;
use wisp_core::libraries::LibraryInfo;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    /// One library marked and hidden, by its id.
    Hide(String),
    /// Its mark taken away.
    Unhide(String),
    /// The marked ones hidden, or shown.
    All(bool),
}

impl Workspace {
    /// The libraries and conversations a run in the background may read and name: all but those hidden.
    pub(crate) fn libraries_in_sight(&self) -> Vec<LibraryInfo> {
        self.libraries.iter().filter(|info| !self.settings.hides(&info.id)).cloned().collect()
    }

    /// The ids of those hidden now, for what is run with `libraries::without`; not the library `own` it runs in.
    pub(crate) fn out_of_sight(&self, own: &str) -> Vec<String> {
        self.libraries.iter().map(|info| &info.id).filter(|id| *id != own && self.settings.hides(id)).cloned().collect()
    }

    pub(crate) fn hidden_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let hide = match what {
            Do::Hide(id) => {
                if !self.libraries.iter().any(|info| info.id == id && !info.draft) { return }
                self.settings.hide(&id);
                true
            }
            Do::Unhide(id) => {
                self.settings.unhide(&id);
                self.hidden_changed(window, cx);
                return self.save_settings(cx);
            }
            Do::All(hide) => {
                if self.settings.marked_count(&self.libraries) == 0 { return }
                self.settings.hiding = hide;
                hide
            }
        };
        self.hidden_changed(window, cx);
        // No name is said: what is said may stand in the picture being taken.
        let n = self.settings.marked_count(&self.libraries);
        if hide {
            self.say_with(tn!("已隐藏 {n} 个文献库", "{n} hidden", n, "library"), t("显示"), Cmd::Hidden(Do::All(false)), cx);
        } else {
            self.say_with(tn!("已显示隐藏的 {n} 个文献库", "{n} shown again", n, "library"), t("隐藏"), Cmd::Hidden(Do::All(true)), cx);
        }
        self.save_settings(cx);
    }

    /// Other libraries are in sight than before, by this window's doing or another's: one hidden is left, if it is the
    /// one on show, and what was read of the libraries is read again.
    pub(crate) fn hidden_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lib.as_ref().is_some_and(|lib| self.settings.hides(&lib.info.id)) { self.run(Cmd::GoHome, window, cx) }
        self.collected_read(cx);
        self.notebooks_read(cx);
        self.bulletin_shelf_read(cx);
        self.written_read(cx);
        self.talks_read(cx);
        let typed = self.home.talks.find.read(cx).text().to_string();
        if !typed.trim().is_empty() { self.talks_typed(typed, cx) }
        self.elsewhere.again();
        for lib in self.lib.iter_mut().chain(&mut self.parked) { lib.elsewhere.again() }
        self.explore_shelf_read(cx);
        cx.notify();
    }

    /// The switch in the home page's head, once a library is marked: an eye while the marked ones are shown, a struck
    /// one while they are hidden. It says in which way they are, and is the way back for who forgot.
    pub(crate) fn render_hidden_switch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.settings.marked_count(&self.libraries);
        if n == 0 { return None }
        let hiding = self.settings.hiding;
        let tip = if hiding { tn!("显示隐藏的文献库（{n} 个）", "Show hidden libraries ({n})", n, "library") } else { tn!("隐藏已标记的文献库（{n} 个）", "Hide marked libraries ({n})", n, "library") };
        Some(ui::ghost_button("home-hidden", Some(if hiding { "eye-off" } else { "eye" }), None).tooltip(ui::tip(tip)).on_click(self.on(Cmd::Hidden(Do::All(!hiding)), cx)).into_any_element())
    }

    /// On the card and the row of a library that is marked and on show: which ones the switch will hide.
    pub(crate) fn hidden_mark(&self, library: &str) -> Option<Div> {
        self.settings.marked(library).then(|| div().flex_none().child(ui::icon("eye-off", 14., Theme::text_tertiary())))
    }
}
