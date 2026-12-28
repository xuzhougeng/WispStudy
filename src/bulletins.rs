//! 简报: the window's side of `wisp_core::bulletin`. The page of a library lays an issue out as a short paper written to its
//! reader: the summary, the curve of what came, what the new papers have to do with what the library holds (the
//! library's side of it in the margin), the one to read first, and the list. Above it stand the levels that come out
//! on their own and whom to listen to on X.
//!
//! The issues due are made after the scheduled searches ran (`searches::watch_searches`), one at a time, in the first
//! window alone. One that comes out is said in a toast, in the bell, to the paired phones, and by the system when no window is in
//! front (`notify.rs`); one with nothing in it is not said at all. One that could not be written is tried again after an hour.

use crate::app::{Cmd, Page, Workspace};
use crate::bell::{Done, Spot};
use crate::i18n::{is_english, t};
use crate::input::{InputEvent, TextInput};
use crate::places::Pick;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;
use wisp_core::bulletin::{self, Ask, AskX, Bulletin, Entry, Level, Piece, Point as Said};
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::settings::Task;
use wisp_core::store::Store;
use wisp_core::{time, xposts};

/// The page's text at its widest, the margin included; the margin, and the width under which it goes below its row.
const WIDTH: f32 = 860.;
const MARGIN: f32 = 210.;
const ROOM: f32 = 640.;
/// How many papers are listed before 「还有 N 篇」, when the words name fewer.
const LISTED: usize = 6;
/// How long after a failure an issue is tried again.
const AGAIN_MS: i64 = 3_600_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// An issue, by its id.
    Show(String),
    /// A level of a library, by its id, comes out on its own, or no longer.
    Level(String, Level),
    /// 现在出一份.
    Make(String, Level),
    /// The strip with the levels and X.
    Setup,
    /// X heard for a library or not.
    X(String),
    /// A paper of the issue on show, in the panel beside it.
    Paper(String),
    /// Every paper of the issue listed.
    All,
    Export,
    Remove(String),
    /// 简报 of every library, on the home page (`bulletin_shelf.rs`).
    Shelf(crate::bulletin_shelf::Do),
}

/// 简报 of an open library.
#[derive(Default)]
pub(crate) struct Desk {
    /// Newest first, read in `Library::reload`.
    pub issues: Vec<Bulletin>,
    /// The issue on show; the newest when empty.
    shown: String,
    setup: bool,
    all: bool,
    pub(crate) scroll: ScrollHandle,
}

impl Desk {
    pub fn unseen(&self) -> usize {
        self.issues.iter().filter(|issue| !issue.seen).count()
    }

    fn issue(&self) -> Option<&Bulletin> {
        self.issues.iter().find(|issue| issue.id == self.shown).or(self.issues.first())
    }
}

/// What the window knows of the issues being made, whatever library they are of.
#[derive(Default)]
pub(crate) struct Press {
    /// The one being written: its library and level.
    making: Option<(String, Level)>,
    /// Those that could not be written: when, and why.
    failed: HashMap<(String, Level), (i64, String)>,
    /// The fields of the strip, made for the library they were filled in for.
    pub(crate) fields: Option<Fields>,
    /// The home page's list of every library, while it is open.
    pub(crate) shelf: Option<crate::bulletin_shelf::Shelf>,
}

impl Press {
    pub(crate) fn making(&self, library: &str) -> Option<Level> {
        self.making.as_ref().filter(|(of, _)| of == library).map(|(_, level)| *level)
    }

    /// The latest failure of a library, while its level is still wanted.
    pub(crate) fn failure(&self, info: &LibraryInfo) -> Option<String> {
        let ((_, level), (_, why)) = self.failed.iter().filter(|((library, level), _)| *library == info.id && info.bulletins.contains(level)).max_by_key(|(_, (at, _))| *at)?;
        Some(tf!("{}没有写成，过一小时再试：{}", "The {} was not written and is tried again in an hour: {}", t(level.label()), why))
    }
}

pub(crate) struct Fields {
    pub library: String,
    key: Entity<TextInput>,
    handles: Entity<TextInput>,
    words: Entity<TextInput>,
    _heard: Vec<Subscription>,
}

/// What an issue is made with, taken from the settings on the window's thread.
struct Means {
    profile: wisp_core::ai::Profile,
    x_key: String,
    language: &'static str,
}

impl Means {
    fn make(&self, info: &LibraryInfo, level: Level) -> Result<Bulletin, String> {
        // Whether a model is set up at all is known before X is paid for.
        wisp_core::ai::plain_request(&self.profile, "", "")?;
        let mut store = Store::open(&info.dir).map_err(|err| format!("{err:#}"))?;
        let model = |system: &str, words: &str| wisp_net::complete(wisp_core::ai::plain_request(&self.profile, system, words)?, self.profile.protocol);
        let x = Some(AskX { key: self.x_key.clone(), post: &wisp_net::ask_json }).filter(|x| !x.key.is_empty());
        bulletin::make(&mut store, info, level, self.language, &time::now_iso(), &Ask { model: &model, name: self.profile.model.trim(), x, fetch: &wisp_net::get_text }).map_err(|err| format!("{err:#}"))
    }
}

fn toggle(id: String, name: &'static str, on: bool) -> Stateful<Div> {
    div()
        .id(ElementId::Name(id.into()))
        .flex()
        .flex_none()
        .items_center()
        .h(text_px(26.))
        .px(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(if on { Theme::accent() } else { Theme::line() })
        .when(on, |d| d.bg(Theme::accent_soft()).text_color(Theme::accent()))
        .text_size(text_px(12.))
        .cursor_pointer()
        .child(name)
}

fn label(text: &'static str) -> Div {
    div().flex_none().w(text_px(72.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(text)
}

fn note(text: impl Into<SharedString>) -> Div {
    div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(text.into())
}

/// The face of the titles: a serif this machine has, its Chinese after it.
fn serif(cx: &App) -> Font {
    static FACES: OnceLock<(String, Vec<String>)> = OnceLock::new();
    let (family, chinese) = FACES.get_or_init(|| {
        let names = cx.text_system().all_font_names();
        let has = |wanted: &[&str]| wanted.iter().filter(|name| names.iter().any(|have| have == *name)).map(|name| name.to_string()).collect::<Vec<_>>();
        let latin = has(&["Iowan Old Style", "Palatino", "Palatino Linotype", "Georgia", "Noto Serif", "DejaVu Serif"]);
        let chinese = has(&["Songti SC", "Noto Serif CJK SC", "Source Han Serif SC", "Noto Serif SC", "STSong", "SimSun"]);
        (latin.first().or(chinese.first()).cloned().unwrap_or_default(), chinese)
    });
    if family.is_empty() { return crate::theme::ui_font() }
    let mut face = font(family.clone());
    if !chinese.is_empty() { face.fallbacks = Some(FontFallbacks::from_fonts(chinese.clone())) }
    face
}

/// 「读了摘要」: what of a paper the issue rests on.
fn basis(entry: &Entry) -> &'static str {
    match entry.basis.as_str() {
        "full" => t("读了摘要和全文的讨论"),
        "abstract" => t("读了摘要"),
        _ => t("只看了题目"),
    }
}

impl Workspace {
    pub(crate) fn bulletin_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Level(library, level) => return self.bulletin_level(&library, level, window, cx),
            Do::Make(library, level) => return self.bulletin_make(&library, level, cx),
            Do::X(library) => return self.bulletin_x(&library, window, cx),
            Do::Shelf(what) => return self.bulletin_shelf_do(what, window, cx),
            _ => {}
        }
        let Some(lib) = self.lib.as_mut() else { return };
        match what {
            Do::Show(id) => {
                lib.bulletins.shown = id;
                lib.bulletins.all = false;
                lib.bulletins.scroll = ScrollHandle::new();
                self.bulletin_seen();
            }
            Do::Setup => lib.bulletins.setup = !lib.bulletins.setup,
            Do::All => lib.bulletins.all = !lib.bulletins.all,
            Do::Paper(id) => {
                if lib.paper(&id).is_none() { return self.fail(t("这篇文献已经不在文献库里了。"), cx) }
                self.select(Some(id), window, cx);
            }
            Do::Export => self.bulletin_export(cx),
            Do::Remove(id) => {
                self.change(cx, |lib| lib.store.remove_bulletin(&id));
                self.bulletin_seen();
            }
            Do::Level(..) | Do::Make(..) | Do::X(_) | Do::Shelf(_) => {}
        }
        self.bulletin_here(window, cx);
        cx.notify();
    }

    /// Change what a library has set, from its own page or from the home page: written to its folder, and to what this
    /// window holds of it, on show or kept at work, which would otherwise write the old setting back. One that another
    /// window has is changed there.
    fn bulletin_set(&mut self, library: &str, set: impl FnOnce(&mut LibraryInfo), cx: &mut Context<Self>) -> Option<LibraryInfo> {
        if self.elsewhere(library, cx) { return None }
        let held = self.lib.iter_mut().chain(self.parked.iter_mut()).find(|lib| lib.info.id == library);
        let info = match held {
            Some(lib) => { set(&mut lib.info); lib.info.clone() }
            None => {
                let mut info = libraries::list(&self.root).into_iter().find(|info| info.id == library)?;
                set(&mut info);
                info
            }
        };
        if let Err(err) = libraries::save(&info) { self.fail(format!("{err:#}"), cx); return None }
        self.libraries = libraries::list(&self.root);
        cx.notify();
        Some(info)
    }

    fn bulletin_level(&mut self, library: &str, level: Level, window: &mut Window, cx: &mut Context<Self>) {
        let (mut on, mut update) = (false, false);
        let set = |info: &mut LibraryInfo| {
            on = !info.bulletins.contains(&level);
            if on { info.bulletins.push(level) } else { info.bulletins.retain(|other| *other != level) }
            info.bulletins.sort();
            // An issue is made of what the searches bring: with none running there would be nothing in it.
            update = on && info.auto_sync_hours == 0;
            if update { info.auto_sync_hours = 24 }
        };
        let Some(info) = self.bulletin_set(library, set, cx) else { return };
        self.press.failed.retain(|(of, _), _| of != library);
        if on { crate::notify::ask() }
        let here = self.lib.as_mut().filter(|lib| lib.info.id == library);
        let searches = match &here {
            Some(lib) => lib.searches.iter().any(|search| search.enabled),
            None => self.press.shelf.as_ref().is_none_or(|shelf| shelf.searches(library)),
        };
        // The strip stays while it is being filled in: the last level turned off must not take it away, nor the first one on.
        let open = here.map(|lib| lib.bulletins.setup = true).is_some();
        if on && !searches {
            let go = if open { Cmd::SetPage(Page::Sources) } else { Cmd::Bulletin(Do::Shelf(crate::bulletin_shelf::Do::Searches(library.into()))) };
            self.say_with(tf!("「{}」还没有启用的检索式：简报写的是检索式找来的新文献。", "“{}” has no enabled search yet: reports are written about what searches bring in.", info.name), t("去检索"), go, cx)
        } else if update {
            self.say(t("简报要用新到的文献：「检索」的自动更新已设为每天"), cx)
        }
        self.bulletin_here(window, cx);
    }

    fn bulletin_x(&mut self, library: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(info) = self.bulletin_set(library, |info| info.x.on = !info.x.on, cx) else { return };
        if let Some(lib) = self.lib.as_mut().filter(|lib| lib.info.id == library) { lib.bulletins.setup = true }
        else if let Some(shelf) = self.press.shelf.as_mut() { shelf.listen = info.x.on.then(|| library.to_string()) }
        self.bulletin_here(window, cx);
    }

    /// The fields of X are those of the library being set up.
    pub(crate) fn bulletin_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let library = match &self.lib { Some(lib) => Some(lib.info.id.clone()), None => self.press.shelf.as_ref().and_then(|shelf| shelf.listen.clone()) };
        if let Some(library) = library { self.bulletin_fields(&library, window, cx) }
    }

    /// The page is on show: its fields are there, and the issue on it is read.
    pub(crate) fn bulletin_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lib.as_ref().is_none_or(|lib| lib.page != Page::Bulletins) { return }
        self.bulletin_here(window, cx);
        self.bulletin_seen();
    }

    fn bulletin_seen(&mut self) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(id) = lib.bulletins.issue().filter(|issue| !issue.seen).map(|issue| issue.id.clone()) else { return };
        if lib.store.see_bulletin(&id).is_err() { return }
        for issue in lib.bulletins.issues.iter_mut().filter(|issue| issue.id == id) { issue.seen = true }
        for done in self.bell.done.iter_mut().filter(|done| matches!(&done.spot, Spot::Bulletin { id: other } if *other == id)) { done.seen = true }
    }

    fn bulletin_fields(&mut self, library: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.press.fields.as_ref().is_some_and(|fields| fields.library == library) { return }
        let Some(x) = self.libraries.iter().find(|info| info.id == library).map(|info| info.x.clone()) else { return };
        let library = library.to_string();
        let key = cx.new(|cx| TextInput::new("API Key", cx).with_text(&self.settings.x_key));
        key.update(cx, |input, _| input.masked = true);
        let handles = cx.new(|cx| TextInput::new(t("例如：@name1 @name2，最多 20 个"), cx).with_text(&x.handles.iter().map(|name| format!("@{name}")).collect::<Vec<_>>().join(" ")));
        let words = cx.new(|cx| TextInput::new(t("可以不填；账号和关键词都空着时，按文献库的主题找"), cx).with_text(&x.words));
        let heard = vec![
            cx.subscribe_in(&key, window, |this, input, event: &InputEvent, _, cx| {
                if *event != InputEvent::Changed { return }
                this.settings.x_key = input.read(cx).text().trim().to_string();
                this.save_settings(cx);
                cx.notify();
            }),
            cx.subscribe_in(&handles, window, |this, input, event: &InputEvent, _, cx| if *event == InputEvent::Changed { let handles = xposts::handles(input.read(cx).text()); this.bulletin_listen(|x| x.handles = handles, cx) }),
            cx.subscribe_in(&words, window, |this, input, event: &InputEvent, _, cx| if *event == InputEvent::Changed { let words = input.read(cx).text().trim().to_string(); this.bulletin_listen(|x| x.words = words, cx) }),
        ];
        self.press.fields = Some(Fields { library, key, handles, words, _heard: heard });
    }

    fn bulletin_listen(&mut self, set: impl FnOnce(&mut xposts::Watch), cx: &mut Context<Self>) {
        let Some(library) = self.press.fields.as_ref().map(|fields| fields.library.clone()) else { return };
        self.bulletin_set(&library, |info| set(&mut info.x), cx);
    }

    fn bulletin_means(&self) -> Means {
        Means { profile: self.settings.profile_for_or_default(Task::Chat), x_key: xposts::key(&self.settings.x_key), language: if is_english() { "en" } else { "zh" } }
    }

    /// 现在出一份: what came since the last issue of the level, now. The next one is due with the next day, week, … as before.
    fn bulletin_make(&mut self, library: &str, level: Level, cx: &mut Context<Self>) {
        if self.press.making.is_some() { return self.say(t("有一份简报正在写，等它写完再出下一份"), cx) }
        let Some(info) = libraries::list(&self.root).into_iter().find(|info| info.id == library) else { return };
        let means = self.bulletin_means();
        self.press.making = Some((info.id.clone(), level));
        self.press.failed.remove(&(info.id.clone(), level));
        cx.notify();
        let work = cx.background_executor().spawn(async move { (means.make(&info, level), info) });
        cx.spawn(async move |this, cx| {
            let (made, info) = work.await;
            this.update(cx, |this, cx| this.bulletin_made(info, level, made, true, cx)).ok();
        })
        .detach();
    }

    /// The levels due in every library, one issue after another. Called by the loop that runs the scheduled searches, after them.
    pub(crate) async fn bulletins_due(this: &WeakEntity<Self>, cx: &mut AsyncApp) {
        // From their folders: another window may have set one up since this one last looked.
        let Ok(root) = this.update(cx, |this, _| this.root.clone()) else { return };
        let looked = root.clone();
        let infos: Vec<LibraryInfo> = cx.background_executor().spawn(async move { libraries::list(&looked) }).await.into_iter().filter(|info| !info.draft && !info.bulletins.is_empty()).collect();
        for info in infos {
            let asked = info.clone();
            let due = cx.background_executor().spawn(async move { Store::open(&asked.dir).and_then(|store| bulletin::due_levels(&store, &asked, &time::now_iso())) }).await.unwrap_or_default();
            for level in due {
                // Turned off meanwhile, being written by hand, or failed a moment ago.
                let means = this.update(cx, |this, cx| {
                    let key = (info.id.clone(), level);
                    let wanted = libraries::list(&this.root).iter().any(|now| now.id == info.id && now.bulletins.contains(&level));
                    if !wanted || this.press.making.is_some() || this.press.failed.get(&key).is_some_and(|(at, _)| time::now_millis() - at < AGAIN_MS) { return None }
                    this.press.making = Some(key);
                    cx.notify();
                    Some(this.bulletin_means())
                });
                let Ok(Some(means)) = means else { continue };
                let asked = info.clone();
                let made = cx.background_executor().spawn(async move { means.make(&asked, level) }).await;
                if this.update(cx, |this, cx| this.bulletin_made(info.clone(), level, made, false, cx)).is_err() { return }
            }
        }
    }

    fn bulletin_made(&mut self, info: LibraryInfo, level: Level, made: Result<Bulletin, String>, asked: bool, cx: &mut Context<Self>) {
        self.press.making = None;
        cx.notify();
        let here = self.lib.as_ref().is_some_and(|lib| lib.info.id == info.id);
        let issue = match made {
            Ok(issue) => issue,
            Err(why) => {
                if asked { self.fail(tf!("{}没有写成：{}", "The {} was not written: {}", t(level.label()), why), cx) }
                self.press.failed.insert((info.id, level), (time::now_millis(), why));
                return;
            }
        };
        self.press.failed.remove(&(info.id.clone(), level));
        // Papers named on X may have come in with it.
        if here { self.change(cx, |_| Ok(())); }
        self.bulletin_shelf_read(cx);
        if issue.quiet {
            if asked { self.say(t("上一期之后没有新到的文献，这次不出"), cx) }
            return;
        }
        if here && self.lib.as_ref().is_some_and(|lib| lib.page == Page::Bulletins) {
            // Asked for, it is what the person waits to see; one that came by itself does not take the one being read away.
            if asked && let Some(lib) = self.lib.as_mut() { (lib.bulletins.shown, lib.bulletins.all, lib.bulletins.scroll) = (issue.id.clone(), false, ScrollHandle::new()) }
            self.bulletin_seen();
            if asked { return }
        }
        if self.settings.hides(&info.id) { return }
        let shelf = self.lib.is_none() && self.press.shelf.is_some();
        let said = tf!("{}出了：{}", "{} is out: {}", t(level.label()), issue.title);
        let row = Done { id: 0, library: info.id.clone(), name: info.name.clone(), spot: Spot::Bulletin { id: issue.id.clone() }, said: said.clone(), error: false, whole: true, waits: None, at: time::now_iso(), seen: false };
        // Asked for on the home page's list, it is there to be seen.
        if asked && shelf { return self.say_with(tf!("「{}」的{}", "“{}”: {}", info.name, said), t("去看"), Cmd::Bulletin(Do::Shelf(crate::bulletin_shelf::Do::Go(info.id, issue.id))), cx) }
        if self.reminding(cx) { self.remind_phones(std::slice::from_ref(&row)) }
        self.bell.push(row);
        if cx.active_window().is_none() { crate::notify::say(&tf!("{} · {}", "{} · {}", info.name, t(level.label())), &issue.title) }
        if here { self.say_with(said, t("去看"), Cmd::ReadBulletin(issue.id), cx) } else if self.lib.is_none() { self.say(tf!("「{}」的{}", "“{}”: {}", info.name, said), cx) }
    }

    fn bulletin_export(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(issue) = lib.bulletins.issue() else { return };
        let html = issue.html(&lib.info.name, &color_hex(Theme::accent()));
        let name = format!("{} {}.html", lib.info.name, issue.heading().replace(" · ", " ")).replace(['/', ':', '\\'], "-");
        let directory = dirs::download_dir().or_else(dirs::document_dir).or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = self.pick_new_path(Pick::Note, &directory, &name, cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut path))) = picked.await else { return };
            if path.extension().is_none() { path.set_extension("html"); }
            let written = std::fs::write(&path, html);
            this.update(cx, |this, cx| match written {
                Ok(()) => this.say(tf!("已保存到 {}", "Saved to {}", path.display()), cx),
                Err(error) => this.fail(tf!("无法写入 {}：{}", "Cannot write {}: {}", path.display(), error), cx),
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn render_bulletins(&mut self, main_width: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib.as_ref().unwrap();
        let desk = &lib.bulletins;
        let issue = desk.issue();
        let making = self.press.making(&lib.info.id);
        // With nothing coming out and nothing to read, how to have it is what the page is about.
        let bare = lib.info.bulletins.is_empty() && desk.issues.is_empty();
        let setup = desk.setup || bare;
        let at = issue.and_then(|issue| desk.issues.iter().position(|other| other.id == issue.id)).unwrap_or(0);
        let step = |id: &'static str, icon: &'static str, tip: &'static str, to: Option<&Bulletin>, this: &Self, cx: &mut Context<Self>| {
            let button = ui::ghost_button(id, Some(icon), None).tooltip(ui::tip(t(tip)));
            match to { Some(to) => button.on_click(this.on(Cmd::Bulletin(Do::Show(to.id.clone())), cx)), None => button.opacity(0.35) }
        };
        let head = ui::column_head()
            .gap(px(8.))
            .child(div().flex_none().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(t("简报")))
            .child(ui::hint("bulletins-hint", t("按日、周、月、季、年，把检索式找来的新文献和这个文献库原有的放在一起看：哪些印证了已有的，哪些和它不一致，先读哪一篇。由「AI › 任务」里对话的模型写成，引文和数字都和原文核对过。")))
            .when(desk.issues.len() > 1, |d| d.child(step("bulletin-older", "chevron-left", "上一期", desk.issues.get(at + 1), self, cx)).child(step("bulletin-newer", "chevron-right", "下一期", at.checked_sub(1).and_then(|at| desk.issues.get(at)), self, cx)))
            .child(div().flex_1())
            .when(issue.is_some(), |d| d.child(ui::ghost_button("bulletin-export", Some("export"), None).tooltip(ui::tip(t("存为网页"))).on_click(self.on(Cmd::Bulletin(Do::Export), cx))))
            .when(!bare, |d| d.child(ui::ghost_button("bulletin-setup", Some("sliders"), None).when(setup, |d| d.bg(Theme::pressed())).tooltip(ui::tip(t("出哪几级，听谁的"))).on_click(self.on(Cmd::Bulletin(Do::Setup), cx))))
            .child(ui::secondary_button("bulletin-now", t("现在出一份")).when(making.is_some(), |d| d.opacity(0.5)).on_click(self.on_menu(crate::menus::MenuKind::Bulletins(lib.info.id.clone()), cx)));
        let working = making.map(|level| {
            div().flex().flex_none().items_center().gap(px(8.)).px(px(16.)).py(px(8.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(ui::spinner("bulletin-making", 12., Theme::accent())).child(tf!("正在写{}…", "Writing the {}…", t(level.label())))
        });
        let failed = self.press.failure(&lib.info).map(|why| div().flex_none().px(px(16.)).py(px(8.)).text_size(text_px(12.)).text_color(Theme::danger()).child(why));
        let reading = issue.is_some();
        let width = (main_width - 64.).clamp(260., WIDTH);
        let body = match issue {
            Some(issue) => self.render_issue(issue, width, cx),
            None => ui::empty_state("scroll-text", t("还没有简报"), if lib.info.bulletins.is_empty() { t("在上面选要出的级别。到了新的一天、一周、一月……第一次打开应用时，上一段时间的简报就会写好。") } else { t("到了新的一天、一周、一月……，有新文献就会出一期；没有新到的就不打扰。") }).into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(head)
            .when(setup, |d| d.child(self.render_bulletin_setup(window, cx)))
            .children(working)
            .children(failed)
            .child(div().id("bulletin").when(reading, |d| d.bg(Theme::bg_sunken())).flex().flex_col().flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.lib.as_ref().unwrap().bulletins.scroll).child(body))
            .into_any_element()
    }

    /// The levels that come out on their own, and X.
    fn render_bulletin_setup(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let info = &self.lib.as_ref().unwrap().info;
        let levels = div().flex().flex_wrap().items_center().gap(px(6.)).child(label(t("定期出"))).children(self.bulletin_levels(info, cx));
        let words = match info.bulletins.len() { 0 => t("都没有选：不会自己出，也不花模型的钱。"), 1 => t("只在有新文献时出；电脑关着时错过的几期合成一期。"), _ => t("长的一级在短的一级基础上写：周报用这一周的日报，月报用周报。只在有新文献时出，错过的合成一期。") };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .border_b_1()
            .border_color(Theme::line())
            .child(levels)
            .child(note(words))
            .child(div().flex().flex_wrap().items_center().gap(px(6.)).child(label("X")).child(self.bulletin_x_switch(info, if info.x.on { t("在听") } else { t("不听") }, cx)).child(note(t("看关注的人在 X 上推荐了哪些论文。要一个 Grok 的 API Key。"))))
            .children(info.x.on.then(|| self.bulletin_x_fields(&info.id, window, cx)).flatten())
            .into_any_element()
    }

    /// A switch for each level of a library: on, it comes out on its own.
    pub(crate) fn bulletin_levels(&self, info: &LibraryInfo, cx: &mut Context<Self>) -> Vec<AnyElement> {
        Level::ALL.into_iter().map(|level| toggle(format!("bulletin-{}-{}", level.key(), info.id), t(level.label()), info.bulletins.contains(&level)).on_click(self.on(Cmd::Bulletin(Do::Level(info.id.clone(), level)), cx)).into_any_element()).collect()
    }

    pub(crate) fn bulletin_x_switch(&self, info: &LibraryInfo, name: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        toggle(format!("bulletin-x-{}", info.id), name, info.x.on).on_click(self.on(Cmd::Bulletin(Do::X(info.id.clone())), cx))
    }

    /// Whom to listen to on X, and with what key.
    pub(crate) fn bulletin_x_fields(&self, library: &str, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let fields = self.press.fields.as_ref().filter(|fields| fields.library == library)?;
        let has_key = !xposts::key(&self.settings.x_key).is_empty();
        let [key, handles, words] = [(t("Grok Key"), &fields.key), (t("账号"), &fields.handles), (t("关键词"), &fields.words)].map(|(name, input)| div().flex().items_center().gap(px(6.)).child(label(name)).child(div().flex_1().min_w_0().max_w(px(460.)).child(ui::field(input, window, cx))));
        Some(
            div().flex().flex_col().gap(px(8.))
                .child(key.child(ui::ghost_button("bulletin-x-key", Some("globe"), Some(t("申请").into())).on_click(self.on(Cmd::OpenUrl(xposts::SITE.into()), cx))))
                .child(handles)
                .child(words)
                .child(note(tf!("{}账号、关键词和文献库的主题会发给 xAI，按读到的帖子计费（每千条 5 美元），每个文献库 30 天最多读 {} 条。只留下是谁提到的和帖子的链接，不存帖子原文。Key 各文献库共用。", "{}The accounts, keywords and the library's topic are sent to xAI, billed by posts read ($5 per thousand); a library reads at most {} in 30 days. Only who mentioned a paper and the post's link are kept, never the post itself. The key is shared by all libraries.", if has_key { "" } else { t("还没有 Key，简报照常出，只是没有 X 这一部分。") }, xposts::MOST))),
        )
    }

    /// Words of an issue with its `[3]` leading to the papers.
    fn bulletin_words(&self, key: String, text: &str, issue: &Bulletin, cx: &mut Context<Self>) -> Div {
        let (mut plain, mut marks): (String, Vec<(Range<usize>, Option<Cmd>)>) = (String::new(), vec![]);
        for piece in bulletin::pieces(text) {
            match piece {
                Piece::Words(words) => plain.push_str(words),
                Piece::Mark(n) => {
                    let from = plain.len();
                    plain.push_str(&format!("[{n}]"));
                    if let Some(entry) = issue.papers.get(n.wrapping_sub(1)) { marks.push((from..plain.len(), Some(Cmd::Bulletin(Do::Paper(entry.id.clone()))))) }
                }
            }
        }
        self.selectable_marked(key, plain, marks, cx)
    }

    /// A sentence of a paper, word for word, under the marker.
    fn bulletin_quote(&self, key: String, quote: &str, cx: &mut Context<Self>) -> Option<Div> {
        if quote.is_empty() { return None }
        let text = format!("“{quote}”");
        let style = HighlightStyle { background_color: Some(Theme::note_strong()), ..Default::default() };
        Some(self.selectable_styled(key, text.clone(), &[(0..text.len(), style)], vec![], cx))
    }

    fn render_issue(&self, issue: &Bulletin, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib.as_ref().unwrap();
        let face = serif(cx);
        let id = issue.id.clone();
        let beside = width >= ROOM;
        let text_width = if beside { width - MARGIN - 32. } else { width };
        let lead = |word: &str| div().flex_none().font(face.clone()).font_weight(FontWeight::BOLD).text_size(text_px(15.)).child(word.to_string());
        let heading = |word: &str| div().pt(px(30.)).pb(px(4.)).font(face.clone()).font_weight(FontWeight::BOLD).text_size(text_px(19.)).line_height(text_px(28.)).child(word.to_string());
        let en = issue.english();
        let w = |zh: &'static str, english: &'static str| if en { english } else { zh };
        let mut page = div().flex().flex_col().w(px(width)).text_size(text_px(14.5)).line_height(text_px(26.));

        page = page
            .child(div().flex().items_center().gap(px(8.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(div().text_color(Theme::accent()).font_weight(FontWeight::SEMIBOLD).child(ui::one_line(&lib.info.name))).child(issue.heading()))
            .child(div().pt(px(8.)).pb(px(18.)).font(face.clone()).font_weight(FontWeight::BOLD).text_size(text_px(27.)).line_height(text_px(39.)).child(self.selectable(format!("{id}-title"), if issue.title.is_empty() { issue.came_words() } else { issue.title.clone() }, cx)));

        // The program says how many came; the words after it are the model's.
        let summary = format!("{}{}{}", issue.came_words(), if en { " " } else { "" }, issue.summary);
        page = page.child(
            div().flex().gap(px(18.)).py(px(14.)).border_t_2().border_color(Theme::text())
                .child(lead(w("摘要", "Abstract")))
                .child(div().flex_1().min_w_0().child(self.bulletin_words(format!("{id}-summary"), &summary, issue, cx))),
        ).child(div().h(px(1.)).bg(Theme::line_strong()));

        if !issue.counts.is_empty() {
            page = page.child(div().pt(px(20.)).child(curve(&issue.counts, width))).child(div().flex().gap(px(12.)).pt(px(4.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(lead(w("图 1", "Figure 1")).text_size(text_px(12.))).child(issue.curve_words()));
        }

        if !issue.trends.is_empty() {
            page = page.child(heading(w("走向", "Where it is going")));
            for (n, trend) in issue.trends.iter().enumerate() {
                page = page.child(div().pt(px(8.)).font_weight(FontWeight::SEMIBOLD).child(self.selectable(format!("{id}-trend-{n}"), trend.head.clone(), cx))).child(div().child(self.bulletin_words(format!("{id}-trend-text-{n}"), &trend.text, issue, cx)));
            }
        }

        if issue.level.shows_points() {
            page = page.child(heading(w("和你的文献库放在一起看", "Beside your library")));
            if issue.points().next().is_none() { page = page.child(div().text_color(Theme::text_secondary()).child(w("这一期没有。", "Nothing this time."))) }
            for (n, (part, point)) in issue.points().enumerate() {
                let words = div().w(px(text_width)).flex_none()
                    .child(div().flex().gap(px(14.)).child(lead(issue.word(part))).child(
                        div().flex().flex_col().flex_1().min_w_0().gap(px(6.))
                            .child(self.bulletin_words(format!("{id}-point-{n}"), &point.text, issue, cx))
                            .children(self.bulletin_quote(format!("{id}-quote-{n}"), &point.quote, cx)),
                    ));
                let margin = self.render_margin(&format!("{id}-held-{n}"), issue, point, cx).w(px(if beside { MARGIN } else { text_width }));
                page = page.child(div().flex().when(!beside, |d| d.flex_col().gap(px(10.))).when(beside, |d| d.gap(px(32.))).py(px(14.)).when(n > 0, |d| d.border_t_1().border_color(Theme::line_strong())).child(words).child(margin));
            }
        }

        if let Some((first, entry)) = issue.first.as_ref().and_then(|first| Some((first, issue.papers.get(first.paper.wrapping_sub(1))?))) {
            page = page.child(
                div().flex().flex_col().gap(px(4.)).mt(px(28.)).pt(px(14.)).border_t_2().border_color(Theme::text())
                    .child(lead(w("先读这一篇", "Read this one first")).text_color(Theme::accent()).text_size(text_px(13.)))
                    .child(self.render_entry_title(("bulletin-first", 0), entry, cx).font(face.clone()).font_weight(FontWeight::BOLD).text_size(text_px(17.)))
                    .child(self.render_entry_line(entry, issue, first.paper, cx))
                    .when(!first.why.is_empty(), |d| d.child(div().pt(px(4.)).child(self.bulletin_words(format!("{id}-first"), &first.why, issue, cx))))
                    .child(div().flex().items_center().gap(px(8.)).pt(px(8.)).child(ui::primary_button("bulletin-read-first", t("打开")).on_click(self.on(Cmd::Bulletin(Do::Paper(entry.id.clone())), cx))).children(self.render_decide(100_000, entry, cx))),
            );
        }

        if !issue.papers.is_empty() {
            page = page.child(heading(w("本期文献", "Papers")));
            let listed = if lib.bulletins.all { issue.papers.len() } else { issue.named().max(LISTED).min(issue.papers.len()) };
            for (n, entry) in issue.papers.iter().take(listed).enumerate() {
                page = page.child(
                    div().id(("bulletin-paper", n)).group("bulletin-paper").flex().gap(px(12.)).py(px(9.)).when(n > 0, |d| d.border_t_1().border_color(Theme::line()))
                        .child(div().flex_none().w(text_px(26.)).text_size(text_px(12.)).text_color(Theme::accent()).child(format!("[{}]", n + 1)))
                        .child(div().flex().flex_col().flex_1().min_w_0().child(self.render_entry_title(("bulletin-title", n), entry, cx)).child(self.render_entry_line(entry, issue, n + 1, cx)))
                        .child(div().flex().flex_none().items_center().gap(px(4.)).children(self.render_decide(n, entry, cx))),
                );
            }
            let more = issue.papers.len() - listed;
            if more > 0 || lib.bulletins.all && issue.papers.len() > issue.named().max(LISTED) {
                page = page.child(div().flex().pt(px(6.)).child(ui::ghost_button("bulletin-all", None, Some(if more > 0 { tf!("还有 {more} 篇", "{more} more").into() } else { t("收起").into() })).on_click(self.on(Cmd::Bulletin(Do::All), cx))));
            }
        }

        if !issue.talk.is_empty() {
            page = page.child(heading(w("X 上在聊什么", "Talk on X")));
            for (n, post) in issue.talk.iter().enumerate() {
                page = page.child(div().flex().gap(px(12.)).py(px(6.)).child(div().flex_1().min_w_0().child(self.selectable(format!("{id}-talk-{n}"), post.said.clone(), cx))).child(div().flex_none().child(self.selectable_link(format!("{id}-post-{n}"), format!("@{}", post.handle), post.url.clone(), cx))));
            }
        }

        page = page.child(
            div().flex().gap(px(12.)).mt(px(30.)).pt(px(12.)).border_t_1().border_color(Theme::line_strong()).text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_secondary())
                .child(lead(w("方法", "Methods")).text_size(text_px(12.)))
                .child(div().flex_1().min_w_0().child(self.selectable(format!("{id}-method"), issue.method(), cx))),
        );

        // 往期: every issue, the one on show among them, so a row does not move when another is read.
        let past: Vec<AnyElement> = lib.bulletins.issues.iter().enumerate().map(|(n, other)| {
            let on = other.id == issue.id;
            div()
                .id(("bulletin-issue", n))
                .group("bulletin-issue")
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(8.))
                .mx(px(-8.))
                .h(text_px(32.))
                .rounded(px(6.))
                .text_size(text_px(13.))
                .cursor_pointer()
                .hover(|s| s.bg(Theme::hover()))
                .when(on, |d| d.bg(Theme::accent_soft()))
                .on_click(self.on(Cmd::Bulletin(Do::Show(other.id.clone())), cx))
                .child(div().flex_none().w(text_px(34.)).text_color(Theme::text_secondary()).child(t(other.level.label())))
                .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(other.span()))
                .child(div().flex_1().min_w_0().truncate().when(!other.seen, |d| d.font_weight(FontWeight::SEMIBOLD)).child(ui::one_line(&other.title)))
                .child(div().flex_none().invisible().group_hover("bulletin-issue", |s| s.visible()).child(ui::icon_action(("bulletin-remove", n), "bin", Theme::text_tertiary(), t("删除这一期")).on_click(self.on(Cmd::Bulletin(Do::Remove(other.id.clone())), cx))))
                .into_any_element()
        }).collect();
        page = page.child(heading(t("各期"))).children(past);
        div().flex().justify_center().px(px(32.)).pt(px(24.)).pb(px(64.)).child(page).into_any_element()
    }

    /// The library's side of a point: the papers it is set beside, how far they were read and whether a manuscript cites them.
    fn render_margin(&self, key: &str, issue: &Bulletin, point: &Said, cx: &mut Context<Self>) -> Div {
        let margin = div().flex().flex_col().flex_none().gap(px(6.)).pl(px(12.)).border_l_2().border_color(Theme::accent()).text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_secondary());
        let held: Vec<&Entry> = point.held.iter().filter_map(|place| issue.held.get(place.wrapping_sub(1))).collect();
        if held.is_empty() { return margin.child(if issue.english() { "Nothing like it in the library yet" } else { "库里还没有相近的文献" }) }
        let rows: Vec<Div> = held.iter().enumerate().map(|(n, entry)| {
            let mut about = vec![short(entry)];
            if !entry.reading.is_empty() { about.push(crate::i18n::label(&wisp_core::model::READINGS, &entry.reading).to_string()) }
            if entry.cited { about.push(t("稿件引用过").into()) }
            div().flex().flex_col()
                .child(self.selectable_marked(format!("{key}-{n}"), entry.title.clone(), vec![(0..entry.title.len(), Some(Cmd::Bulletin(Do::Paper(entry.id.clone()))))], cx))
                .child(div().text_color(Theme::text_tertiary()).child(about.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")))
        }).collect();
        margin.children(rows).children(self.bulletin_quote(format!("{key}-quote"), &point.held_quote, cx))
    }

    fn render_entry_title(&self, id: (&'static str, usize), entry: &Entry, cx: &mut Context<Self>) -> Stateful<Div> {
        div().id(id).cursor_pointer().hover(|s| s.text_color(Theme::accent())).child(if entry.title.trim().is_empty() { t("未命名文献").to_string() } else { entry.title.clone() }).on_click(self.on(Cmd::Bulletin(Do::Paper(entry.id.clone())), cx))
    }

    /// Who, where and when, what the issue rests on, and who spoke of it.
    fn render_entry_line(&self, entry: &Entry, issue: &Bulletin, place: usize, _cx: &mut Context<Self>) -> Div {
        let mut said = vec![short(entry), entry.journal.clone(), basis(entry).into()];
        if let Some(part) = issue.part_of(place).filter(|_| issue.level.shows_points()) { said.push(issue.word(part).into()) }
        if !entry.by.is_empty() { said.push(tf!("X 上 {} 提到", "mentioned on X by {}", entry.by.iter().map(|by| format!("@{by}")).collect::<Vec<_>>().join(" "))) }
        div().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_tertiary()).child(said.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · "))
    }

    /// 纳入 / 排除 of a paper that waits, or what it was decided as.
    fn render_decide(&self, n: usize, entry: &Entry, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(paper) = self.lib.as_ref().and_then(|lib| lib.paper(&entry.id)) else { return vec![] };
        if paper.screening != "pending" { return vec![ui::status_chip(&paper.screening, t(wisp_core::model::label(&wisp_core::model::SCREENINGS, &paper.screening))).into_any_element()] }
        [("included", "纳入"), ("irrelevant", "排除")].into_iter().enumerate().map(|(at, (value, name))| ui::ghost_button(("bulletin-decide", n * 2 + at), None, Some(t(name).into())).h(text_px(26.)).text_size(text_px(12.)).on_click(self.on(Cmd::SetScreening(entry.id.clone(), value.into()), cx)).into_any_element()).collect()
    }
}

/// `Zhang 等，2026`.
fn short(entry: &Entry) -> String {
    let paper = wisp_core::model::Paper { authors: entry.authors.clone(), ..Default::default() };
    [crate::i18n::short_names(&paper.short_authors()), entry.year.map(|year| year.to_string()).unwrap_or_default()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(if is_english() { ", " } else { "，" })
}

fn color_hex(color: Hsla) -> String {
    let rgb = color.to_rgb();
    let byte = |v: f32| (v * 255.).round().clamp(0., 255.) as u8;
    format!("#{:02X}{:02X}{:02X}", byte(rgb.r), byte(rgb.g), byte(rgb.b))
}

/// 图 1: how many came in each span, one thick line as the logo's, the last count at its end.
fn curve(counts: &[usize], width: f32) -> Div {
    const HEIGHT: f32 = 84.;
    let last = counts.last().copied().unwrap_or(0);
    let room = width - 52.;
    let at: Vec<(f32, f32)> = bulletin::curve(counts).into_iter().map(|(x, y)| (6. + x * (room - 12.), 8. + y * (HEIGHT - 16.))).collect();
    let end = at.last().copied().unwrap_or_default();
    let color = Theme::accent();
    let line = canvas(|_, _, _| {}, move |bounds, _, window, _| {
        let place = |(x, y): (f32, f32)| bounds.origin + point(px(x), px(y));
        window.paint_quad(fill(Bounds::new(place((0., HEIGHT - 1.)), size(px(width), px(1.))), Theme::line_strong()));
        let mut path = PathBuilder::stroke(px(5.));
        path.move_to(place(at[0]));
        for pair in at.windows(2) {
            let half = (pair[0].0 + pair[1].0) / 2.;
            path.cubic_bezier_to(place(pair[1]), place((half, pair[0].1)), place((half, pair[1].1)));
        }
        if let Ok(path) = path.build() { window.paint_path(path, color) }
    });
    div().relative().w(px(width)).h(px(HEIGHT)).child(line.absolute().size_full()).child(div().absolute().left(px(end.0 + 12.)).top(px(end.1 - 11.)).text_size(text_px(16.)).line_height(px(22.)).font_weight(FontWeight::BOLD).child(last.to_string()))
}
