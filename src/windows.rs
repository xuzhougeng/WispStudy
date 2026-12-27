//! More than one window of the app (新建窗口): each is a workspace of its own, at its own place (the home page, a
//! library, a conversation), so two things are on show at once: the home page's assistant in one window and a
//! manuscript being written in another. What there is one of stays with the window the app started with
//! (`Workspace::first`): the session, MCP 服务, 手机, the release check, the files handed over. The settings are
//! one file: a window that writes them tells the others, which read them again. A library is in one window at a
//! time: asked for in another, it is that window that comes to the front.

use crate::app::Workspace;
use gpui::*;
use std::path::PathBuf;

/// The windows that are workspaces, in the order they were opened. One that closed is dropped when they are next asked for.
#[derive(Default)]
struct Open(Vec<(AnyWindowHandle, WeakEntity<Workspace>)>);

impl Global for Open {}

fn all(cx: &mut App) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
    let open = cx.default_global::<Open>();
    open.0.retain(|(_, workspace)| workspace.upgrade().is_some());
    open.0.iter().filter_map(|(window, workspace)| Some((*window, workspace.upgrade()?))).collect()
}

/// The other windows than the one this workspace is.
pub fn others(me: EntityId, cx: &mut App) -> Vec<(AnyWindowHandle, Entity<Workspace>)> {
    all(cx).into_iter().filter(|(_, workspace)| workspace.entity_id() != me).collect()
}

/// The workspace a window is, or, for a window that is none (a paper's own), the first one.
pub fn of(window: &Window, cx: &mut App) -> Option<Entity<Workspace>> {
    let all = all(cx);
    let own = all.iter().find(|(handle, _)| *handle == window.window_handle());
    own.or(all.first()).map(|(_, workspace)| workspace.clone())
}

/// The other window that has a library: on show there, or at work off its screen.
pub fn holder(library: &str, me: EntityId, cx: &mut App) -> Option<(AnyWindowHandle, Entity<Workspace>)> {
    others(me, cx).into_iter().find(|(_, workspace)| {
        let workspace = workspace.read(cx);
        workspace.lib.iter().chain(workspace.parked.iter()).any(|lib| lib.info.id == library)
    })
}

fn options(bounds: WindowBounds, display_id: Option<DisplayId>, show: bool) -> WindowOptions {
    WindowOptions {
        show,
        window_bounds: Some(bounds),
        display_id,
        app_id: Some(crate::APP_ID.into()),
        titlebar: Some(TitlebarOptions { title: Some("Wisp Study".into()), appears_transparent: crate::ui::custom_titlebar(), traffic_light_position: Some(point(px(14.), px(11.))) }),
        window_min_size: Some(size(px(crate::frames::MAIN_LEAST.0 as f32), px(crate::frames::MAIN_LEAST.1 as f32))),
        // A scripted debug start must not take the keyboard from whatever the user is doing.
        focus: wisp_core::settings::env("DEV").is_none(),
        ..Default::default()
    }
}

/// The window the app starts with: where it stood when it was last seen (`frames.rs`), back where it was left
/// (`start_session`), and the one that is handed the files the system opens with the app: `named` came with the start,
/// others come through `inbox`. Started to read one PDF, the app shows that and not this window (`background::away`).
pub fn open_first(named: Vec<PathBuf>, inbox: async_channel::Receiver<Vec<PathBuf>>, cx: &mut App) {
    let (mut bounds, display_id) = crate::frames::main_opening(cx);
    let quiet = crate::background::SUPPORTED && crate::open_file::one_to_read(&named);
    if quiet {
        crate::background::start_away();
        // Filling the screen would show it: that waits until it is asked for (`background::come_front`).
        if let WindowBounds::Fullscreen(stood) = bounds { bounds = WindowBounds::Windowed(stood) }
    }
    let window = cx.open_window(options(bounds, display_id, !quiet), |window, cx| cx.new(|cx| Workspace::new(true, window, cx))).expect("open window");
    window
        .update(cx, |workspace, window, cx| {
            let own = (window.window_handle(), cx.weak_entity());
            cx.default_global::<Open>().0.push(own);
            crate::background::watch(cx.entity(), true, window, cx);
            workspace.start_session(window, cx);
            // After the session is back: a file handed over at the start is what is read.
            workspace.listen_for_files(named, inbox, window, cx);
            // What other programs (`wisp`, an extension) wrote is taken up when the window comes back; they are told where `wisp` is.
            workspace.watch_outside(window, cx);
            #[cfg(debug_assertions)]
            workspace.dev_start(window, cx);
        })
        .ok();
}

/// 新建窗口, asked for in `from`: another workspace, at the home page. It opens on another screen than `from` is
/// on while there is one, else a step aside from the windows that stand where it would (`frames::another_opening`).
pub fn open_another(from: &Window, cx: &mut App) -> Option<Entity<Workspace>> {
    // The window asked in is being worked in, and so cannot be asked where it stands the way the others are.
    let mut taken = vec![crate::frames::frame_of(from, cx)];
    for (handle, _) in all(cx) {
        if let Ok(frame) = handle.update(cx, |_, window, cx| crate::frames::frame_of(window, cx)) { taken.push(frame) }
    }
    let (bounds, display_id) = crate::frames::another_opening(from, &taken, cx);
    let window = cx.open_window(options(bounds, display_id, true), |window, cx| cx.new(|cx| Workspace::new(false, window, cx))).ok()?;
    window
        .update(cx, |workspace, window, cx| {
            let own = (window.window_handle(), cx.weak_entity());
            cx.default_global::<Open>().0.push(own);
            crate::background::watch(cx.entity(), false, window, cx);
            workspace.wind_up_on_quit(cx);
            workspace.watch_outside(window, cx);
            cx.entity()
        })
        .ok()
}

impl Workspace {
    /// The settings were written here: the other windows read them again, once this one is done with what it is at.
    pub(crate) fn tell_windows(&self, cx: &mut Context<Self>) {
        let me = cx.entity_id();
        cx.defer(move |cx| {
            for (handle, workspace) in others(me, cx) {
                handle.update(cx, |_, window, cx| workspace.update(cx, |workspace, cx| workspace.settings_elsewhere(window, cx))).ok();
            }
        });
    }

    /// Another window wrote the settings: they are read again, and what this window draws by them follows. The
    /// language, the keys and the proxy are the app's, set by the window that changed them. A file that cannot be
    /// read leaves what this window has.
    fn settings_elsewhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(mut read) = wisp_core::settings::Settings::load(&self.settings_path) else { return };
        // Who writes here is this installation's, kept beside the file (`Workspace::new`).
        read.device = self.settings.device.clone();
        let before = std::mem::replace(&mut self.settings, read);
        self.apply_appearance(window, cx);
        self.apply_typography(window, cx);
        if before.obsidian != self.settings.obsidian { self.watch_vault(cx) }
        if before.connectors != self.settings.connectors { self.connect_all(cx) }
        if before.skills_off != self.settings.skills_off { self.load_skills() }
        if before.plugins_on != self.settings.plugins_on { self.load_plugins() }
        if (before.hiding, &before.hidden_libraries) != (self.settings.hiding, &self.settings.hidden_libraries) { self.hidden_changed(window, cx) }
        cx.notify();
    }

    /// A library another window has, on show or at work off its screen, is not opened a second time: two windows
    /// would each keep its conversations and its list as they last read them. Says so; true when it is so.
    pub(crate) fn elsewhere(&mut self, library: &str, cx: &mut Context<Self>) -> bool {
        if holder(library, cx.entity_id(), cx).is_none() { return false }
        let name = self.libraries.iter().find(|info| info.id == library).map(|info| info.name.clone()).unwrap_or_default();
        self.fail(tf!("「{name}」正在另一个窗口里，先在那个窗口回到首页。", "“{name}” is open in another window. Go back to the home page there first."), cx);
        true
    }

    /// Papers came into the library `id` from this window (moved, copied): where it is held it reads what came in. That
    /// is a library at work off this window's screen, and one another window has, on show there or off its screen.
    pub(crate) fn came_into(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(parked) = self.parked.iter_mut().find(|lib| lib.info.id == id) { let _ = parked.reload(); }
        let Some((handle, workspace)) = holder(id, cx.entity_id(), cx) else { return };
        let id = id.to_string();
        cx.defer(move |cx| {
            handle.update(cx, |_, _, cx| workspace.update(cx, |workspace, cx| {
                if workspace.lib.as_ref().is_some_and(|lib| lib.info.id == id) { workspace.change(cx, |_| Ok(())); } else if let Some(parked) = workspace.parked.iter_mut().find(|lib| lib.info.id == id) { let _ = parked.reload(); }
                // The home page's card of it counts its papers.
                workspace.libraries = wisp_core::libraries::list(&workspace.root);
                cx.notify();
            })).ok();
        });
    }

    /// A library asked for here that another window has: that window comes to the front with it on show. True when
    /// there is such a window.
    pub(crate) fn shown_elsewhere(&mut self, library: &str, cx: &mut Context<Self>) -> bool {
        let Some((handle, workspace)) = holder(library, cx.entity_id(), cx) else { return false };
        let library = library.to_string();
        cx.defer(move |cx| {
            handle
                .update(cx, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| workspace.open_library(&library, window, cx));
                    crate::background::come_front(workspace.read(cx).first, window);
                })
                .ok();
        });
        true
    }

    /// How many conversations are answering in all the windows, this one's among them: what quitting cuts off.
    pub(crate) fn answering_everywhere(&self, cx: &mut Context<Self>) -> usize {
        let elsewhere: usize = others(cx.entity_id(), cx).iter().map(|(_, workspace)| workspace.read(cx).answering()).sum();
        self.answering() + elsewhere
    }

    /// Whether there are other windows than this one.
    pub(crate) fn has_other_windows(&self, cx: &mut Context<Self>) -> bool {
        !others(cx.entity_id(), cx).is_empty()
    }
}
