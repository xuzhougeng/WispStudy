//! Staying in the background: while `Settings::keep_running` is on, closing
//! the window does not quit. The window and everything under way in it (a
//! screening run, an import, the scheduled searches that `watch_searches`
//! looks at once a minute) stay as they are, only out of sight: on macOS the
//! window leaves the screen and the app's Dock icon brings it back; on Windows the
//! window is hidden and an icon in the notification area brings it back, restarts it or
//! quits. ⌘Q (macOS) and the tray's 退出 quit. Elsewhere closing quits as before.
//!
//! The first window may be off the screen while a PDF is read in the reading window (`away`): put away before the PDF
//! was opened, or never shown, the app having been started by the PDF (`start_away`). The reading window comes alone
//! then, and only what asks for the first window brings it (`come_front`: the Dock, the tray, 打开主窗口, 主窗口 on the
//! reading window). The last PDF closed, the app is as it was: in the background, or, with 后台 off, gone (`left_alone`).
//!
//! A window that closes leaves the screen first (`out`), and what is to be kept or cleared away is done after that
//! (`GONE`), so nothing of it is waited for with the window standing there.
//!
//! Quitting while the assistant answers (closing the window without 后台, ⌘Q, the tray's 退出) asks first: the
//! answer would be cut off. What it did is kept, and the conversation offers to go on when it is opened again.
//! The same is asked of a window opened beside the first (新建窗口) that is closed while an answer is under way in it.

use gpui::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

actions!(app, [Quit, HideApp, HideOthers, ShowAll, ShowMain]);

/// How long a window that leaves the screen has to be gone before what its closing brings is done.
pub const GONE: Duration = Duration::from_millis(60);

/// The first window is off the screen: put away, or not shown yet.
static AWAY: AtomicBool = AtomicBool::new(false);
/// It was not shown since the start: whether it is to fill the screen is settled when it first comes.
static UNSEEN: AtomicBool = AtomicBool::new(false);

pub fn away() -> bool {
    AWAY.load(Ordering::SeqCst)
}

/// The first window is in front, however it came there.
pub fn seen() {
    AWAY.store(false, Ordering::SeqCst)
}

/// The app was started to read a PDF: its first window is made and not shown.
pub fn start_away() {
    AWAY.store(true, Ordering::SeqCst);
    UNSEEN.store(true, Ordering::SeqCst);
}

/// Whether this platform has a place for an app without a window to come back from.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// The app-wide part, before any window opens: the app menu's actions.
pub fn install(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| quit(cx, leave));
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &ShowMain, cx| show_main(cx));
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
            MenuItem::action(t("打开主窗口"), ShowMain),
            MenuItem::separator(),
            MenuItem::action(t("隐藏 Wisp Study"), HideApp),
            MenuItem::action(t("隐藏其他"), HideOthers),
            MenuItem::action(t("全部显示"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(t("退出 Wisp Study"), Quit),
        ],
    }]);
    // With a PDF being read, a click on the Dock icon brings that and not the window put away: its menu has the way there.
    cx.set_dock_menu(vec![MenuItem::action(t("打开主窗口"), ShowMain)]);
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
    if first {
        #[cfg(target_os = "windows")]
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
        if ask(workspace.read(cx).answering(), Ends::Window, window, cx, close.clone()) { return false }
        out(window, cx);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(GONE).await;
            cx.update(close).ok();
        })
        .detach();
        return false;
    }
    let keep = workspace.read(cx).settings.keep_running;
    // Closed, the app quits, the windows opened beside this one with it: not before the person said so while an
    // answer is under way in any of them.
    let answering = workspace.update(cx, |workspace, cx| workspace.answering_everywhere(cx));
    if !(SUPPORTED && keep) && ask_first(answering, window, cx, leave) { return false }
    let others = workspace.update(cx, |workspace, cx| workspace.has_other_windows(cx));
    // The first window is the app: closed for good, the windows opened beside it go with it, as they do on 退出.
    if close(keep, others, window, cx) {
        out(window, cx);
        leave(cx);
        return false;
    }
    // Put away, the window would come back on a PDF that was looked at and done with.
    let (handle, workspace) = (window.window_handle(), workspace.clone());
    cx.spawn(async move |cx| {
        cx.background_executor().timer(GONE).await;
        handle.update(cx, |_, window, cx| if away() || !window.is_window_active() { workspace.update(cx, |workspace, cx| workspace.leave_glance(window, cx)) }).ok();
    })
    .detach();
    false
}

/// Quit, the windows off the screen first: what the app keeps as it ends is not waited for in front of them.
pub fn leave(cx: &mut App) {
    // The window this is asked in is being worked in, and heard once that is over.
    cx.defer(|cx| {
        for handle in cx.windows() { handle.update(cx, |_, window, cx| out(window, cx)).ok(); }
        cx.spawn(async move |cx| {
            cx.background_executor().timer(GONE).await;
            cx.update(|cx| cx.quit()).ok();
        })
        .detach();
    });
}

/// A window leaves the screen. One that fills it on macOS has a space of its own, which only its closing takes away: it stays.
pub fn out(window: &Window, cx: &mut App) {
    #[cfg(target_os = "macos")]
    if !window.is_fullscreen() && let Some(window) = mac::window(window) {
        // Not in the middle of the app's own turn: the window that comes to the front draws itself at once.
        cx.spawn(async move |_| mac::order_out(&window)).detach();
    }
    #[cfg(target_os = "windows")]
    tray::hide(window);
    let _ = (window, cx);
}

/// A workspace's window comes to the front, on the screen again if it was off it (`first`: the app's first window).
pub fn come_front(first: bool, window: &mut Window) {
    if first { seen() }
    let unseen = first && UNSEEN.swap(false, Ordering::SeqCst);
    // One not shown yet is put where it belongs by its first activation, and is not to be seen elsewhere before.
    #[cfg(target_os = "windows")]
    if !unseen { tray::reveal(window) }
    window.activate_window();
    if unseen && crate::frames::filled() { window.toggle_fullscreen() }
    window.refresh();
}

/// 打开主窗口: the first window, wherever it is.
fn show_main(cx: &mut App) {
    let Some(workspace) = cx.try_global::<Main>().and_then(|main| main.0.upgrade()) else { return };
    let handle = workspace.read(cx).main_window;
    cx.activate(true);
    cx.defer(move |cx| { handle.update(cx, |_, window, _| come_front(true, window)).ok(); });
}

/// The last window beside the first closed while that one is away: with 后台 on the app rests as it did before, else
/// there is nothing left of it to see, and it ends.
pub fn left_alone(keep_running: bool, cx: &mut App) {
    if !away() || cx.windows().len() > 1 { return }
    if !keep_running { return quit(cx, leave) }
    #[cfg(target_os = "macos")]
    cx.hide();
}

#[cfg(target_os = "macos")]
mod mac {
    use gpui::Window;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// The system's window of one of ours.
    pub fn window(window: &Window) -> Option<Retained<AnyObject>> {
        // GPUI's own `Window::window_handle` (an `AnyWindowHandle`) would win over the trait's.
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else { return None };
        // SAFETY: the view is the open window's, asked on the main thread, where windows are.
        unsafe { msg_send![handle.ns_view.as_ptr().cast::<AnyObject>(), window] }
    }

    pub fn order_out(window: &AnyObject) {
        // SAFETY: an `NSWindow`, held by the caller, on the main thread.
        let () = unsafe { msg_send![window, orderOut: None::<&AnyObject>] };
    }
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
    let asked = handle.update(cx, |_, window, cx| {
        if away() { come_front(true, window) }
        ask_first(answering, window, cx, then)
    });
    if asked.is_err() { cx.quit() }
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
/// other workspaces are open (`others`), it alone goes: on macOS into the Dock, where it is found again beside them, on
/// Windows behind the tray icon as ever. A PDF read in the reading window is read on. On macOS the app is hidden too when
/// nothing of it is left to see, so the one behind it comes to the front.
pub fn close(keep_running: bool, others: bool, _window: &mut Window, _cx: &mut App) -> bool {
    if !SUPPORTED || !keep_running { return true }
    #[cfg(target_os = "macos")]
    if others {
        _window.minimize_window()
    } else if _window.is_fullscreen() {
        _cx.hide()
    } else {
        AWAY.store(true, Ordering::SeqCst);
        out(_window, _cx);
        // After it is out: hidden while it still stood there, the app would bring it back with the next PDF.
        if _cx.windows().len() <= 1 { _cx.spawn(async move |cx| cx.update(|cx| cx.hide()).ok()).detach() }
    }
    #[cfg(target_os = "windows")]
    {
        AWAY.store(true, Ordering::SeqCst);
        tray::hide(_window);
    }
    let _ = others;
    false
}

/// Brings the windows back to the front.
fn show(cx: &mut App) {
    cx.activate(true);
    let main = cx.try_global::<Main>().and_then(|main| main.0.upgrade()).map(|workspace| workspace.read(cx).main_window);
    for handle in cx.windows() { handle.update(cx, |_, window, _| come_front(Some(handle) == main, window)).ok(); }
}

/// Windows: before the app starts, hand over to an instance already running for the same
/// settings file (its window brought back) and say so; such an instance may be in the tray.
#[cfg(target_os = "windows")]
pub fn hand_over() -> bool {
    tray::hand_over()
}

/// Windows: hears each time a second launch left files for this one (`take_handed`).
#[cfg(target_os = "windows")]
pub fn told() -> async_channel::Receiver<()> {
    tray::told()
}

/// Windows: the PDFs a second launch (Explorer's 打开方式) left for this one, taken once.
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
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, GWLP_WNDPROC, GetClassNameW, GetWindowThreadProcessId, HWND_MESSAGE, IsIconic, IsWindow, PostMessageW, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, WM_APP};

    /// What a second launch posts to `letterbox` once it left its files.
    const HANDED: u32 = WM_APP + 17;
    static TOLD: OnceLock<async_channel::Sender<()>> = OnceLock::new();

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

    /// A window nobody sees, for messages only, where a second launch says that it left files: said to the app's own
    /// window, that would have to come to the front to hear it, and a PDF is read without it. Null when there is none.
    fn letterbox() -> HWND {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a system class, no parent but the message-only one, and a procedure that lives as long as the program.
        unsafe {
            let hwnd = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            if !hwnd.is_null() { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, heard as *const () as isize); }
            hwnd
        }
    }

    unsafe extern "system" fn heard(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if message == HANDED {
            if let Some(told) = TOLD.get() { told.try_send(()).ok(); }
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    pub fn told() -> async_channel::Receiver<()> {
        let (send, receive) = async_channel::unbounded();
        TOLD.set(send).ok();
        receive
    }

    /// The tray icon with its menu, and the file that tells a second launch where this window and its letterbox are.
    pub fn start(window: &Window, cx: &mut App) {
        if let Some(hwnd) = hwnd(window) {
            std::fs::write(marker(), format!("{} {} {}", std::process::id(), hwnd as isize, letterbox() as isize)).ok();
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
                            super::leave(cx)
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

    /// The files a second launch was given, one path a line, beside the marker: read when the letterbox is told, or, left
    /// by a launch that found none, when the window comes to the front (`open_file::listen_for_files`).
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
        let letterbox = text.split_whitespace().nth(2).and_then(|w| w.parse::<isize>().ok()).unwrap_or_default() as HWND;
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
        // A PDF this launch was given is left for that instance and told to it, which brings up the window it is read in: this
        // launch, which the person just made, gives it the right to. An instance without a letterbox reads it once its window is in front.
        let named = crate::open_file::from_args();
        if !named.is_empty() {
            use std::io::Write;
            let lines: String = named.iter().map(|path| format!("{}\n", path.display())).collect();
            if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(handed()) { file.write_all(lines.as_bytes()).ok(); }
            let mut owner = 0u32;
            unsafe {
                if !letterbox.is_null() && IsWindow(letterbox) != 0 && GetWindowThreadProcessId(letterbox, &mut owner) != 0 && owner as isize == pid {
                    AllowSetForegroundWindow(owner);
                    if PostMessageW(letterbox, HANDED, 0, 0) != 0 { return true }
                }
            }
        }
        bring_up(hwnd);
        true
    }
}
