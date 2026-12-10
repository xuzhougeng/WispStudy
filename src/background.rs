//! Staying in the background: while `Settings::keep_running` is on, closing
//! the window does not quit. The window and everything under way in it (a
//! screening run, an import, the scheduled searches that `watch_searches`
//! looks at once a minute) stay as they are, only out of sight: on macOS the
//! app is hidden and its Dock icon brings it back; on Windows the window is
//! hidden and an icon in the notification area brings it back, restarts it or
//! quits. ⌘Q (macOS) and the tray's 退出 quit. Elsewhere closing quits as before.
//!
//! Quitting while the assistant answers (closing the window without 后台, ⌘Q, the tray's 退出) asks first: the
//! answer would be cut off. What it did is kept, and the conversation offers to go on when it is opened again.
//! The same is asked of a window opened beside the first (新建窗口) that is closed while an answer is under way in it.

use gpui::*;
use std::sync::atomic::{AtomicBool, Ordering};

actions!(app, [Quit, HideApp, HideOthers, ShowAll]);

/// Whether this platform has a place for an app without a window to come back from.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// The app-wide part, before any window opens: the app menu's actions.
pub fn install(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| quit(cx, |cx| cx.quit()));
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
}

/// macOS: the Dock icon of a hidden app (or the app launched again) brings the window back.
pub fn on_reopen(app: &Application) {
    app.on_reopen(show);
}

/// The macOS app menu, in the interface language; made again when that changes.
pub fn set_menus(cx: &mut App) {
    if !cfg!(target_os = "macos") { return }
    use crate::i18n::t;
    cx.set_menus(vec![Menu {
        name: "Wisp Study".into(),
        items: vec![
            MenuItem::action(t("设置…"), crate::shortcuts::ShowSettings),
            MenuItem::action(t("新建窗口"), crate::shortcuts::NewWindow),
            MenuItem::separator(),
            MenuItem::action(t("隐藏 Wisp Study"), HideApp),
            MenuItem::action(t("隐藏其他"), HideOthers),
            MenuItem::action(t("全部显示"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(t("退出 Wisp Study"), Quit),
        ],
    }]);
}

/// The fixed keys of the app menu, added to every rebuild of the bindings.
pub fn bindings() -> Vec<KeyBinding> {
    if !cfg!(target_os = "macos") { return vec![] }
    vec![KeyBinding::new("cmd-q", Quit, None), KeyBinding::new("cmd-h", HideApp, None), KeyBinding::new("alt-cmd-h", HideOthers, None)]
}

/// The window's part, once the workspace has set the interface language: the menus, and closing
/// the window puts the app away instead of quitting while the setting says so.
pub fn watch(workspace: Entity<crate::app::Workspace>, first: bool, window: &mut Window, cx: &mut App) {
    set_menus(cx);
    #[cfg(target_os = "windows")]
    if first {
        tray::start(window, cx);
        cx.set_global(Main(workspace.downgrade()));
    }
    window.on_window_should_close(cx, move |window, cx| should_close(&workspace, first, window, cx));
}

/// The close button of a window that is a workspace; true lets it close.
pub fn should_close(workspace: &Entity<crate::app::Workspace>, first: bool, window: &mut Window, cx: &mut App) -> bool {
    // A window opened beside the first one (新建窗口) closes as any window does, with what it keeps kept: not before
    // the person said so while an answer is under way in it, which ends with the window.
    if !first {
        let (handle, closing) = (window.window_handle(), workspace.clone());
        let close = move |cx: &mut App| {
            handle.update(cx, |_, window, cx| {
                closing.update(cx, |workspace, cx| workspace.wind_up(cx));
                window.remove_window();
            }).ok();
        };
        if ask(workspace.read(cx).answering(), Ends::Window, window, cx, close) { return false }
        workspace.update(cx, |workspace, cx| workspace.wind_up(cx));
        return true;
    }
    let keep = workspace.read(cx).settings.keep_running;
    // Put away, the window would come back on a PDF that was looked at and done with.
    if SUPPORTED && keep { workspace.update(cx, |workspace, cx| workspace.leave_glance(window, cx)) }
    // Closed, the app quits, the windows opened beside this one with it: not before the person said so while an
    // answer is under way in any of them.
    let answering = workspace.update(cx, |workspace, cx| workspace.answering_everywhere(cx));
    if !(SUPPORTED && keep) && ask_first(answering, window, cx, |cx| cx.quit()) { return false }
    let others = workspace.update(cx, |workspace, cx| workspace.has_other_windows(cx));
    let closes = close(keep, others, window, cx);
    // The first window is the app: closed for good, the windows opened beside it go with it, as they do on 退出.
    if closes && others { cx.quit() }
    closes
}

/// The workspace of the first window, where quitting asks, set once its window is there.
struct Main(WeakEntity<crate::app::Workspace>);
impl Global for Main {}

/// Quit, by `then`, unless an answer is under way in one of the windows: then the person is asked first, and `then`
/// runs on their word.
pub fn quit(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    let Some(workspace) = cx.try_global::<Main>().and_then(|main| main.0.upgrade()) else { return then(cx) };
    let handle = workspace.read(cx).main_window;
    let answering = workspace.update(cx, |workspace, cx| workspace.answering_everywhere(cx));
    if answering == 0 || AGREED.load(Ordering::SeqCst) { return then(cx) }
    // The window is the dialog's place; without one there is nobody to ask.
    if handle.update(cx, |_, window, cx| ask_first(answering, window, cx, then)).is_err() { cx.quit() }
}

/// The person said to quit while an answer was under way: it is not asked again.
static AGREED: AtomicBool = AtomicBool::new(false);

/// What a yes ends: the app, or one window of several (新建窗口).
#[derive(Clone, Copy, PartialEq)]
enum Ends { App, Window }

/// While `answering` conversations answer, ask whether to quit all the same, and run `then` on a yes; true when asked.
/// Answered yes once, quitting is not asked about again.
pub fn ask_first(answering: usize, window: &mut Window, cx: &mut App, then: impl FnOnce(&mut App) + 'static) -> bool {
    ask(answering, Ends::App, window, cx, then)
}

fn ask(answering: usize, ends: Ends, window: &mut Window, cx: &mut App, then: impl FnOnce(&mut App) + 'static) -> bool {
    use crate::i18n::t;
    if answering == 0 || AGREED.load(Ordering::SeqCst) { return false }
    let (message, yes) = match (ends, answering) {
        (Ends::App, 1) => (t("助手还在回答，现在退出会中断它").to_string(), t("仍然退出")),
        (Ends::App, _) => (tf!("有 {answering} 个对话还在回答，现在退出会中断它们", "{answering} conversations are still answering; quitting now cuts them off"), t("仍然退出")),
        (Ends::Window, 1) => (t("助手还在回答，现在关闭这个窗口会中断它").to_string(), t("仍然关闭")),
        (Ends::Window, _) => (tf!("有 {answering} 个对话还在回答，现在关闭这个窗口会中断它们", "{answering} conversations are still answering; closing this window now cuts them off"), t("仍然关闭")),
    };
    let detail = t("已经做完的步骤和写下的内容都会保留。下次打开这个对话时，可以从中断处继续。");
    let answer = window.prompt(PromptLevel::Warning, &message, Some(detail), &[PromptButton::Cancel(t("取消").into()), PromptButton::Ok(yes.into())], cx);
    cx.spawn(async move |cx| {
        if answer.await == Ok(1) {
            // A yes to quitting stands for the rest of the run; one to closing a window is about that window.
            if ends == Ends::App { AGREED.store(true, Ordering::SeqCst) }
            cx.update(then).ok();
        }
    })
    .detach();
    true
}

/// What the first window's close button does; true lets the window close (and the app quit with it). Put away while
/// other windows are open (`others`), it alone goes: on macOS into the Dock, since hiding the app would take the
/// others along, on Windows behind the tray icon as ever.
pub fn close(keep_running: bool, others: bool, _window: &mut Window, _cx: &mut App) -> bool {
    if !SUPPORTED || !keep_running { return true }
    #[cfg(target_os = "macos")]
    if others { _window.minimize_window() } else { _cx.hide() }
    #[cfg(target_os = "windows")]
    tray::hide(_window);
    let _ = others;
    false
}

/// Brings the window back to the front.
fn show(cx: &mut App) {
    cx.activate(true);
    for handle in cx.windows() {
        handle
            .update(cx, |_, window, _| {
                #[cfg(target_os = "windows")]
                tray::reveal(window);
                window.activate_window();
                window.refresh();
            })
            .ok();
    }
}

/// Windows: before the app starts, hand over to an instance already running for the same
/// settings file (its window brought back) and say so; such an instance may be in the tray.
#[cfg(target_os = "windows")]
pub fn hand_over() -> bool {
    tray::hand_over()
}

/// Windows: the PDFs a second launch (Explorer's 打开方式) left for this window, taken once.
#[cfg(target_os = "windows")]
pub fn take_handed() -> Vec<std::path::PathBuf> {
    tray::take_handed()
}

/// Windows: this instance is about to quit for another to start (an update): the next launch is not handed over to it.
#[cfg(target_os = "windows")]
pub fn forget() {
    tray::forget()
}

#[cfg(target_os = "windows")]
mod tray {
    use super::show;
    use gpui::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::path::PathBuf;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, IsWindow, GetWindowThreadProcessId, IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow};

    enum Event {
        Show,
        Restart,
        Quit,
    }

    fn hwnd(window: &Window) -> Option<HWND> {
        // GPUI's own `Window::window_handle` (an `AnyWindowHandle`) would win over the trait's.
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
            _ => None,
        }
    }

    pub fn hide(window: &Window) {
        if let Some(hwnd) = hwnd(window) {
            unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
    }

    pub fn reveal(window: &Window) {
        if let Some(hwnd) = hwnd(window) {
            bring_up(hwnd);
        }
    }

    fn bring_up(hwnd: HWND) {
        unsafe {
            ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
            SetForegroundWindow(hwnd);
        }
    }

    /// The tray icon with its menu, and the file that tells a second launch where this window is.
    pub fn start(window: &Window, cx: &mut App) {
        if let Some(hwnd) = hwnd(window) {
            std::fs::write(marker(), format!("{} {}", std::process::id(), hwnd as isize)).ok();
        }
        let (send, receive) = async_channel::unbounded::<Event>();
        let open = MenuItem::new(crate::i18n::t("打开 Wisp Study"), true, None);
        let again = MenuItem::new(crate::i18n::t("重启 Wisp Study"), true, None);
        let quit = MenuItem::new(crate::i18n::t("退出 Wisp Study"), true, None);
        let menu = Menu::new();
        let (open_id, restart_id, quit_id) = (open.id().clone(), again.id().clone(), quit.id().clone());
        if menu.append_items(&[&open, &again, &PredefinedMenuItem::separator(), &quit]).is_err() { return }
        let Some(icon) = icon() else { return };
        let Ok(tray) = TrayIconBuilder::new().with_tooltip("Wisp Study").with_icon(icon).with_menu(Box::new(menu)).with_menu_on_left_click(false).build() else { return };
        // The handlers run inside the tray's own window procedure; the app hears them through the channel.
        let clicks = send.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            let shown = matches!(event, TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. });
            if shown { clicks.try_send(Event::Show).ok(); }
        }));
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if event.id == open_id { send.try_send(Event::Show).ok(); }
            if event.id == restart_id { send.try_send(Event::Restart).ok(); }
            if event.id == quit_id { send.try_send(Event::Quit).ok(); }
        }));
        cx.spawn(async move |cx| {
            // The icon lives as long as this task: dropping it takes it out of the tray.
            let _tray: TrayIcon = tray;
            while let Ok(event) = receive.recv().await {
                let done = cx
                    .update(|cx| match event {
                        Event::Show => show(cx),
                        Event::Restart => restart(cx),
                        Event::Quit => super::quit(cx, |cx| {
                            std::fs::remove_file(marker()).ok();
                            cx.quit()
                        }),
                    })
                    .is_err();
                if done { break }
            }
        })
        .detach();
    }

    /// A new instance of the same program, with the same arguments and environment (`WISP_STUDY_HOME`
    /// included), then this one quits, as after an update: what was written on disk since (a skill, a
    /// connector, the settings file) is read anew. The marker goes first, or the new instance would
    /// hand over to this window.
    fn restart(cx: &mut App) {
        let Ok(exe) = std::env::current_exe() else { return };
        forget();
        if std::process::Command::new(exe).args(std::env::args_os().skip(1)).spawn().is_ok() { cx.quit() }
    }

    fn icon() -> Option<tray_icon::Icon> {
        use gpui::AssetSource;
        let bytes = crate::assets::Assets.load("branding/app-icon.png").ok()??;
        let small = image::imageops::resize(&image::load_from_memory(&bytes).ok()?.into_rgba8(), 32, 32, image::imageops::FilterType::Lanczos3);
        tray_icon::Icon::from_rgba(small.into_raw(), 32, 32).ok()
    }

    /// One file per settings file (`WISP_STUDY_HOME` makes another), so a demo runs beside the real library.
    fn marker() -> PathBuf {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        wisp_core::settings::settings_file().hash(&mut hasher);
        std::env::temp_dir().join(format!("wisp-study-{:016x}.window", hasher.finish()))
    }

    pub fn forget() {
        std::fs::remove_file(marker()).ok();
    }

    /// The files a second launch was given, one path a line, beside the marker: the window reads them when it
    /// comes to the front (`open_file::listen_for_files`).
    fn handed() -> PathBuf {
        marker().with_extension("open")
    }

    pub fn take_handed() -> Vec<PathBuf> {
        let Ok(text) = std::fs::read_to_string(handed()) else { return vec![] };
        std::fs::remove_file(handed()).ok();
        text.lines().filter(|line| !line.trim().is_empty()).map(PathBuf::from).collect()
    }

    pub fn hand_over() -> bool {
        let Ok(text) = std::fs::read_to_string(marker()) else { return false };
        let mut words = text.split_whitespace().map(|w| w.parse::<isize>().ok());
        let (Some(Some(pid)), Some(Some(handle))) = (words.next(), words.next()) else { return false };
        let hwnd = handle as HWND;
        unsafe {
            if IsWindow(hwnd) == 0 { return false }
            // The window must still be a GPUI window of that process: a handle can be given out again.
            let mut owner = 0u32;
            GetWindowThreadProcessId(hwnd, &mut owner);
            if owner as isize != pid || owner == std::process::id() { return false }
            let mut class = [0u16; 64];
            let length = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            if String::from_utf16_lossy(&class[..length.max(0) as usize]) != "Zed::Window" { return false }
        }
        // A PDF this launch was given is left for that window, which reads it once it is in front.
        let named = crate::open_file::from_args();
        if !named.is_empty() {
            use std::io::Write;
            let lines: String = named.iter().map(|path| format!("{}\n", path.display())).collect();
            if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(handed()) { file.write_all(lines.as_bytes()).ok(); }
        }
        bring_up(hwnd);
        true
    }
}
