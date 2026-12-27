//! 视频和音频: a video or a sound among a paper's attachments plays in a small window of its own, to stand beside the
//! PDF that speaks of it. A window apart, because every new picture of a video has the whole window it is in drawn
//! anew: this one holds a picture and a row of controls, the library's window a whole library.
//!
//! What decodes is the system's (`media/macos.rs`, `media/windows.rs`), and which files are worth asking it for is
//! `wisp_core::media`. A file is opened before there is a window: one the system has no decoder for goes to the
//! application the person has for it, with nothing of ours flashing by.

#[cfg(target_os = "macos")]
#[path = "media/macos.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "media/windows.rs"]
mod system;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[path = "media/other.rs"]
mod system;

use crate::app::Workspace;
use crate::i18n::t;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::*;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use system::{Picture, Player, Source};
use wisp_core::media::{self, Kind, System};
use wisp_core::playback;

actions!(media, [PlayPause, Back, On, Louder, Softer, CloseMedia]);

/// What a file turned out to hold once the system had opened it.
pub struct Opened {
    pub length: f64,
    /// The proportions of its picture; none for a sound.
    pub shape: Option<(f32, f32)>,
}

// Elsewhere nothing is opened (`media/other.rs`).
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub enum Opening {
    Waiting,
    Ready(Opened),
    Failed,
}

/// How long the system is given to open a file, and how often it is asked.
const PATIENCE: Duration = Duration::from_secs(10);
const ASKED: Duration = Duration::from_millis(30);
/// How often the clock and the bar are looked at.
const TICK: Duration = Duration::from_millis(100);
/// After a place was gone to, its picture comes a moment later: that long it is waited for while nothing plays.
const SETTLING: Duration = Duration::from_millis(1500);

/// The row of controls, the least a window of this kind is, and the most a video's picture takes of the screen at first.
const CONTROLS_H: f32 = 48.;
const LEAST: (i32, i32) = (420, 240);
const LEAST_PICTURE: (f32, f32) = (480., 360.);
const MOST_PICTURE: (f32, f32) = (960., 720.);
const SOUND: (i32, i32) = (460, 84);
const VOLUME_W: f32 = 64.;

/// What the pointer holds.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    /// The bar, at this place of the file.
    Place(f64),
    Volume,
}

/// Where a bar was drawn last: its left edge and its width.
type Bar = Rc<Cell<(f32, f32)>>;

pub struct Media {
    workspace: WeakEntity<Workspace>,
    path: PathBuf,
    title: SharedString,
    /// The colour of its library, whatever the library's window is at.
    accent: String,
    player: Player,
    length: f64,
    shape: Option<(f32, f32)>,
    picture: Option<Picture>,
    /// As it was drawn last: the second, and whether it plays.
    shown: (f64, bool),
    held: Option<Held>,
    /// It played when the bar was taken hold of, and goes on when it is let go: held, it stands at the place.
    goes_on: bool,
    /// The place gone to last while the bar is held: the next one waits for the next tick, or none would be reached.
    sought: Option<f64>,
    /// Until when a picture is waited for though nothing plays.
    settling: Option<Instant>,
    /// The frames of the screen are being followed.
    following: bool,
    speed: f32,
    speeds: bool,
    speed_at: Rc<Cell<Option<Bounds<Pixels>>>>,
    volume: f32,
    muted: bool,
    place_bar: Bar,
    volume_bar: Bar,
    focus: FocusHandle,
    _ticks: Task<()>,
}

/// What a window of it is opened with.
struct Loaded {
    path: PathBuf,
    title: SharedString,
    accent: String,
    player: Player,
    opened: Opened,
}

impl Media {
    fn new(workspace: WeakEntity<Workspace>, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Loaded { path, title, accent, player, opened } = loaded;
        let (closing, here) = (workspace.clone(), window.window_handle());
        window.on_window_should_close(cx, move |_, cx| {
            closing.update(cx, |workspace, cx| workspace.media_gone(here, cx)).ok();
            true
        });
        if opened.shape.is_some() {
            cx.observe_window_bounds(window, |this, window, cx| {
                let frame = crate::frames::frame_of(window, cx);
                this.workspace.update(cx, |workspace, cx| workspace.player_moved(frame, cx)).ok();
            })
            .detach();
        }
        let focus = cx.focus_handle();
        window.focus(&focus);
        let ticks = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update_in(cx, |this, window, cx| this.tick(window, cx)).is_err() { return }
            }
        });
        player.play();
        Media { workspace, path, title, accent, player, length: opened.length, shape: opened.shape, picture: None, shown: (0., true), held: None, goes_on: false, sought: None, settling: Some(Instant::now() + SETTLING), following: false, speed: 1., speeds: false, speed_at: Default::default(), volume: 1., muted: false, place_bar: Default::default(), volume_bar: Default::default(), focus, _ticks: ticks }
    }

    /// The clock and the bar go on, and the frames of the screen are followed while pictures come.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Held::Place(to)) = self.held && self.sought != Some(to) { self.go(to) }
        let held = matches!(self.held, Some(Held::Place(_)));
        let now = (self.player.at(), if held { self.shown.1 } else { self.player.playing() });
        if now.1 != self.shown.1 || (now.0 - self.shown.0).abs() > 0.05 {
            self.shown = now;
            cx.notify();
        }
        if !self.following { self.follow(window, cx) }
    }

    /// Each frame of the screen asks for the video's picture of that moment; only another picture has the window drawn.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waited_for = self.settling.is_some_and(|until| Instant::now() < until);
        self.following = self.shape.is_some() && (self.player.playing() || waited_for);
        if !self.following { return }
        if let Some(picture) = self.player.picture() {
            self.picture = Some(picture);
            cx.notify();
        }
        let this = cx.weak_entity();
        window.on_next_frame(move |window, cx| { this.update(cx, |this, cx| this.follow(window, cx)).ok(); });
    }

    fn go(&mut self, to: f64) {
        self.player.seek(to);
        (self.sought, self.settling) = (Some(to), Some(Instant::now() + SETTLING));
    }

    fn play_pause(&mut self, cx: &mut Context<Self>) {
        if self.player.playing() {
            self.player.pause();
        } else {
            // Played to its end, it starts over.
            if media::over(self.player.at(), self.length) { self.go(0.) }
            self.player.play();
            self.workspace.update(cx, |workspace, cx| workspace.hush(cx)).ok();
        }
        self.shown.1 = self.player.playing();
        cx.notify();
    }

    fn step(&mut self, by: f64, cx: &mut Context<Self>) {
        let to = (self.player.at() + by * media::step(self.length)).clamp(0., self.length);
        self.go(to);
        self.shown.0 = to;
        cx.notify();
    }

    fn set_volume(&mut self, volume: f32, muted: bool, cx: &mut Context<Self>) {
        (self.volume, self.muted) = (volume.clamp(0., 1.), muted);
        self.player.set_volume(if muted { 0. } else { self.volume });
        cx.notify();
    }

    fn set_speed(&mut self, speed: f32, cx: &mut Context<Self>) {
        (self.speed, self.speeds) = (speed, false);
        self.player.set_speed(speed);
        cx.notify();
    }

    /// The pointer at `x` moves what it holds.
    fn drag(&mut self, x: f32, cx: &mut Context<Self>) {
        match self.held {
            Some(Held::Place(_)) => {
                let (left, width) = self.place_bar.get();
                self.held = Some(Held::Place(media::place(x, left, width, self.length)));
            }
            Some(Held::Volume) => {
                let (left, width) = self.volume_bar.get();
                return self.set_volume(media::place(x, left, width, 1.) as f32, false, cx);
            }
            None => return,
        }
        cx.notify();
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        if let Some(Held::Place(to)) = self.held.take() {
            if self.sought != Some(to) { self.go(to) }
            if std::mem::take(&mut self.goes_on) { self.player.play() }
            self.shown.0 = to;
        }
        self.sought = None;
        cx.notify();
    }

    /// Another sound begins in the app: this one waits.
    fn hush(&mut self, cx: &mut Context<Self>) {
        if !self.player.playing() { return }
        self.player.pause();
        self.shown.1 = false;
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = window.window_handle();
        self.workspace.update(cx, |workspace, cx| workspace.media_gone(here, cx)).ok();
        window.remove_window();
    }

    /// A bar held with a press: `share` of it filled, its place kept in `bar`.
    fn render_bar(&self, id: &'static str, share: f32, bar: &Bar, held: Held, cx: &mut Context<Self>) -> Stateful<Div> {
        let (bar, knob) = (bar.clone(), 10.);
        div()
            .id(id)
            .relative()
            .h(px(16.))
            .cursor_pointer()
            .child(canvas(move |bounds, _, _| bar.set((f32::from(bounds.origin.x), f32::from(bounds.size.width))), |_, _, _, _| {}).absolute().size_full())
            .child(div().absolute().left_0().right_0().top(px(6.)).h(px(4.)).rounded(px(2.)).bg(Theme::line_strong()))
            .child(div().absolute().left_0().top(px(6.)).h(px(4.)).w(relative(share)).rounded(px(2.)).bg(Theme::accent()))
            .child(div().absolute().top(px(3.)).left(relative(share)).ml(px(-knob / 2.)).size(px(knob)).rounded(px(knob / 2.)).bg(Theme::accent()))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.held = Some(held);
                if matches!(held, Held::Place(_)) {
                    this.goes_on = this.player.playing();
                    this.player.pause();
                }
                this.drag(f32::from(event.position.x), cx);
            }))
    }

    fn render_controls(&self, cx: &mut Context<Self>) -> Div {
        let playing = self.shown.1;
        let at = if let Some(Held::Place(at)) = self.held { at } else { self.shown.0.min(self.length) };
        let clock = |seconds: f64| div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(media::clock(seconds));
        let speed_at = self.speed_at.clone();
        let quiet = self.muted || self.volume == 0.;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .w_full()
            .h(px(CONTROLS_H))
            .px(px(12.))
            .child(ui::ghost_button("media-play", None, None).size(px(32.)).rounded(px(16.)).child(ui::icon(if playing { "pause" } else { "play" }, 16., Theme::accent())).tooltip(ui::tip(if playing { t("暂停") } else { t("播放") })).on_click(cx.listener(|this, _, _, cx| this.play_pause(cx))))
            .child(clock(at))
            .child(self.render_bar("media-place", (at / self.length).clamp(0., 1.) as f32, &self.place_bar, Held::Place(at), cx).flex_1().min_w_0())
            .child(clock(self.length))
            .child(
                ui::ghost_button("media-speed", None, Some(playback::speed_label(self.speed).into())).relative().min_w(px(40.)).px(px(6.)).text_size(text_px(12.)).tooltip(ui::tip(t("播放速度"))).on_click(cx.listener(|this, _, _, cx| {
                    this.speeds = !this.speeds;
                    cx.notify();
                }))
                .child(canvas(move |bounds, _, _| speed_at.set(Some(bounds)), |_, _, _, _| {}).absolute().top_0().left_0().size_full()),
            )
            .child(ui::ghost_button("media-mute", Some(if quiet { "volume-x" } else { "volume-2" }), None).tooltip(ui::tip(if quiet { t("恢复声音") } else { t("静音") })).on_click(cx.listener(|this, _, _, cx| {
                // Drawn down to nothing, the sound comes back whole.
                if this.volume == 0. { this.set_volume(1., false, cx) } else { this.set_volume(this.volume, !this.muted, cx) }
            })))
            .child(self.render_bar("media-volume", if self.muted { 0. } else { self.volume }, &self.volume_bar, Held::Volume, cx).flex_none().w(px(VOLUME_W)))
    }

    fn render_speeds(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let by = self.speed_at.get().filter(|_| self.speeds)?;
        let rows = playback::SPEEDS.into_iter().enumerate().map(|(at, speed)| ui::menu_row(("media-speed-row", at), playback::speed_label(speed), speed == self.speed, None).on_click(cx.listener(move |this, _, _, cx| this.set_speed(speed, cx))));
        let menu = ui::popover().min_w(px(110.)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).children(rows);
        Some(
            div()
                .id("media-speeds-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.speeds = false;
                    cx.notify();
                }))
                .child(anchored().anchor(Corner::BottomRight).position(point(by.right(), by.top() - px(4.))).snap_to_window_with_margin(px(8.)).child(menu))
                .into_any_element(),
        )
    }
}

impl Render for Media {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        theme::set_accent(&self.accent);
        let view = window.viewport_size();
        let tool = |id: &'static str, icon: &'static str| ui::ghost_button(id, None, None).h(text_px(24.)).min_w(px(24.)).occlude().child(ui::icon(icon, 16., Theme::text_secondary()));
        let strip = ui::title_strip()
            .pl(px(12. + ui::traffic_lights_width()))
            .pr(px(if cfg!(target_os = "windows") { 3. * ui::CONTROL_W + 8. } else { 12. }))
            .gap(px(8.))
            .border_b_1()
            .border_color(Theme::line())
            .text_size(text_px(12.))
            .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(ui::one_line(&self.title)))
            .child(tool("media-elsewhere", "link").tooltip(ui::tip(t("用系统应用打开"))).on_click(cx.listener(|this, _, _, cx| {
                this.hush(cx);
                cx.open_with_system(&this.path);
            })))
            .child(tool("media-reveal", "folder-open").tooltip(ui::tip(ui::reveal_label())).on_click(cx.listener(|this, _, _, cx| cx.reveal_path(&this.path))));
        let room = (f32::from(view.width), f32::from(view.height) - ui::strip_h() - CONTROLS_H - 1.);
        let stage = self.shape.map(|shape| {
            let (w, h) = media::fit(shape, room);
            div()
                .id("media-stage")
                .flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .items_center()
                .justify_center()
                .bg(Theme::bg_sunken())
                .border_b_1()
                .border_color(Theme::line())
                .on_click(cx.listener(|this, _, _, cx| this.play_pause(cx)))
                .child(div().flex_none().w(px(w)).h(px(h)).children(self.picture.as_ref().map(system::drawn)))
        });
        let holding = self.held.is_some().then(|| {
            div()
                .id("media-held")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .cursor_pointer()
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    // Let go of outside the window, which the window did not hear.
                    if event.pressed_button != Some(MouseButton::Left) { return this.release(cx) }
                    this.drag(f32::from(event.position.x), cx)
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.release(cx)))
        });
        div()
            .id("media")
            .key_context("Media")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &PlayPause, _, cx| this.play_pause(cx)))
            .on_action(cx.listener(|this, _: &Back, _, cx| this.step(-1., cx)))
            .on_action(cx.listener(|this, _: &On, _, cx| this.step(1., cx)))
            .on_action(cx.listener(|this, _: &Louder, _, cx| this.set_volume(this.volume + 0.1, false, cx)))
            .on_action(cx.listener(|this, _: &Softer, _, cx| this.set_volume(this.volume - 0.1, false, cx)))
            .on_action(cx.listener(|this, _: &CloseMedia, window, cx| this.close(window, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(Theme::bg_body())
            .font(theme::ui_font())
            .text_size(text_px(13.))
            .line_height(text_px(20.))
            .text_color(Theme::text())
            .child(strip)
            .children(stage)
            .child(self.render_controls(cx))
            .children(self.render_speeds(cx))
            .children(holding)
            .children(ui::window_controls(window))
    }
}

/// The keys of the window (`shortcuts::rebuild`): those every player has.
pub fn bindings() -> Vec<KeyBinding> {
    let context = Some("Media");
    vec![
        KeyBinding::new("space", PlayPause, context),
        KeyBinding::new("left", Back, context),
        KeyBinding::new("right", On, context),
        KeyBinding::new("up", Louder, context),
        KeyBinding::new("down", Softer, context),
        KeyBinding::new(crate::reader::CLOSE_KEY, CloseMedia, context),
    ]
}

/// Whether a file of this format plays in a window here.
pub fn plays(format: &str) -> bool {
    media::plays(format, System::here()).is_some()
}

/// A window something plays in, and of which file.
pub(crate) struct MediaWindow {
    pub library: String,
    pub file: String,
    pub window: WindowHandle<Media>,
}

impl Workspace {
    /// 播放 on an attachment: in its window, which comes to the front when it is there already. What the system cannot
    /// play is opened with the system's application, and that is said.
    pub(crate) fn play_media(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(file) = lib.files.iter().find(|file| file.id == id) else { return };
        let (library, accent, path) = (lib.info.id.clone(), lib.info.color.clone(), lib.store.file_path(file));
        let (id, title) = (file.id.clone(), SharedString::from(file.title.clone()));
        let Some(kind) = media::plays(&file.format, System::here()) else { return cx.open_with_system(&path) };
        if !path.exists() { return self.fail(t("找不到这份文件"), cx) }
        // A scripted debug start must not take the front from whatever the user is doing.
        let front = wisp_core::settings::env("DEV").is_none();
        self.media.retain(|open| open.window.update(cx, |_, _, _| ()).is_ok());
        if let Some(open) = self.media.iter().find(|open| open.library == library && open.file == id) {
            open.window.update(cx, |_, window, _| if front { window.activate_window() }).ok();
            return;
        }
        // Clicked twice while the system is still opening it.
        if !self.media_opening.insert(id.clone()) { return }
        self.keep_glance();
        let away_from = window.display(cx).map(|display| display.id());
        let read = cx.background_executor().spawn({ let path = path.clone(); async move { Source::read(&path) } });
        cx.spawn(async move |this, cx| {
            let from = Instant::now();
            let mut player = read.await.and_then(|source| Player::open(source, kind == Kind::Video)).ok();
            let mut opened = None;
            while let Some(made) = &player {
                match made.opening() {
                    Opening::Ready(what) => {
                        opened = Some(what);
                        break;
                    }
                    Opening::Waiting if from.elapsed() < PATIENCE => cx.background_executor().timer(ASKED).await,
                    _ => player = None,
                }
            }
            this.update(cx, |this, cx| {
                this.media_opening.remove(&id);
                let (Some(player), Some(opened)) = (player, opened) else {
                    // A scripted debug start opens nothing over what the user is doing.
                    if front { cx.open_with_system(&path) }
                    return this.say(t("系统自带的解码器放不了这个文件，已用系统应用打开。"), cx);
                };
                this.open_media(library, id, Loaded { path, title, accent, player, opened }, away_from, cx);
            })
            .ok();
        })
        .detach();
    }

    fn open_media(&mut self, library: String, file: String, loaded: Loaded, away_from: Option<DisplayId>, cx: &mut Context<Self>) {
        let mut taken = vec![];
        for open in &self.media { if let Ok(frame) = open.window.update(cx, |_, window, cx| crate::frames::frame_of(window, cx)) { taken.push(frame) } }
        let (title, sound) = (loaded.title.clone(), loaded.opened.shape.is_none());
        let size = match loaded.opened.shape {
            Some(shape) => { let (w, h) = media::opening_size(shape, LEAST_PICTURE, MOST_PICTURE); (w.round() as i32, (h + ui::strip_h() + CONTROLS_H + 1.).round() as i32) }
            None => SOUND,
        };
        let least = if sound { SOUND } else { LEAST };
        let (bounds, display) = self.player_opening(sound, (size.0.max(least.0), size.1.max(least.1)), least, away_from, &taken, cx);
        let workspace = cx.entity().downgrade();
        let mut options = crate::reader::reader_options(title, bounds, display, true);
        options.window_min_size = Some(gpui::size(px(least.0 as f32), px(least.1 as f32)));
        match cx.open_window(options, move |window, cx| cx.new(|cx| Media::new(workspace, loaded, window, cx))) {
            Ok(window) => {
                self.media.push(MediaWindow { library, file, window });
                self.hush(cx);
            }
            Err(error) => self.fail(tf!("无法打开新窗口：{error:#}", "Cannot open a new window: {error:#}"), cx),
        }
    }

    /// 朗读 or a podcast that is heard waits while something else plays: one sound at a time.
    fn hush(&mut self, cx: &mut Context<Self>) {
        for lib in self.lib.iter_mut().chain(self.parked.iter_mut()) {
            let Some(reading) = lib.aloud.as_ref().filter(|reading| !reading.status().paused) else { continue };
            reading.pause(true);
            lib.aloud_shown = Some(reading.status());
        }
        cx.notify();
    }

    /// The other way round: 朗读 or a podcast begins, or goes on.
    pub(crate) fn hush_media(&mut self, cx: &mut Context<Self>) {
        for open in &self.media { open.window.update(cx, |media, _, cx| media.hush(cx)).ok(); }
    }

    /// The windows of a library's files are closed, or of one file: it is about to be somewhere else.
    pub(crate) fn close_media(&mut self, library: &str, file: Option<&str>, cx: &mut Context<Self>) {
        let (gone, rest) = std::mem::take(&mut self.media).into_iter().partition(|open| open.library == library && file.is_none_or(|file| open.file == file));
        self.media = rest;
        let gone: Vec<MediaWindow> = gone;
        for open in gone { open.window.update(cx, |_, window, _| window.remove_window()).ok(); }
    }

    /// The person closed one.
    fn media_gone(&mut self, gone: AnyWindowHandle, cx: &mut Context<Self>) {
        self.media.retain(|open| AnyWindowHandle::from(open.window) != gone);
        self.reader_gone(gone, cx);
    }
}

#[cfg(debug_assertions)]
impl Media {
    /// For a scripted run: what it is at, as a line.
    pub(crate) fn said(&self) -> String {
        format!("{} at {:.2} of {:.2}, playing {}, picture {}, shape {:?}, speed {}, volume {}{}", self.title, self.player.at(), self.length, self.player.playing(), self.picture.is_some(), self.shape, self.speed, self.volume, if self.muted { ", muted" } else { "" })
    }

    /// A step of a scripted run (`media:` in `dev.rs`).
    pub(crate) fn dev(&mut self, what: &str, value: &str, cx: &mut Context<Self>) {
        let number = value.parse::<f64>().unwrap_or(0.);
        match what {
            "pause" => self.play_pause(cx),
            "seek" => { self.go(number); self.shown.0 = number; cx.notify() }
            "speed" => self.set_speed(number as f32, cx),
            "speeds" => { self.speeds = !self.speeds; cx.notify() }
            "volume" => self.set_volume(number as f32, false, cx),
            "mute" => self.set_volume(self.volume, !self.muted, cx),
            "say" => eprintln!("media: {}", self.said()),
            other => eprintln!("media: unknown step “{other}”"),
        }
    }
}
