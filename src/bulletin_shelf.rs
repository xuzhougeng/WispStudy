//! 简报 of every library, on the home page: one row a library with the levels that come out on their own and X, set
//! there without going into it, and under them the latest issues of all of them. What a row sets is the library's own
//! setting, the one its page has (`bulletins.rs`); an issue is read in its library.

use crate::app::{Cmd, Page, Workspace};
use crate::i18n::t;
use crate::theme::{Theme, accent_of, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::bulletin::Bulletin;
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::store::Store;

const WIDTH: f32 = 860.;
/// How many issues are listed before the rest is asked for.
const LATEST: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Open,
    Close,
    /// An issue of a library, read there.
    Go(String, String),
    /// A library's own page of 简报.
    Library(String),
    /// Its saved searches, which an issue needs.
    Searches(String),
    /// Its accounts and keywords on X, shown under its row or put away.
    Listen(String),
    /// Every issue listed, or the latest.
    All,
}

/// A library as the page read it.
struct One {
    library: String,
    issues: Vec<Bulletin>,
    /// Whether a saved search of it is on.
    searches: bool,
}

pub(crate) struct Shelf {
    held: Vec<One>,
    failed: Vec<String>,
    loaded: bool,
    run: u64,
    /// The library whose accounts on X are shown under its row.
    pub listen: Option<String>,
    all: bool,
    pub scroll: ScrollHandle,
}

impl Shelf {
    pub fn searches(&self, library: &str) -> bool {
        self.held.iter().find(|one| one.library == library).is_none_or(|one| one.searches)
    }

    /// The latest issue, as (library, issue): for the debug step `bulletin:go`.
    #[cfg(debug_assertions)]
    pub fn first(&self) -> Option<(String, String)> {
        self.latest().first().map(|(library, issue)| (library.to_string(), issue.id.clone()))
    }

    /// The issues of the libraries in sight, the latest first.
    fn latest(&self) -> Vec<(&str, &Bulletin)> {
        let mut all: Vec<(&str, &Bulletin)> = self.held.iter().flat_map(|one| one.issues.iter().map(|issue| (one.library.as_str(), issue))).collect();
        all.sort_by(|a, b| b.1.to.cmp(&a.1.to));
        all
    }
}

fn read(info: &LibraryInfo) -> anyhow::Result<One> {
    let store = Store::open(&info.dir)?;
    Ok(One { library: info.id.clone(), issues: store.bulletins(None)?, searches: store.list_searches()?.iter().any(|search| search.enabled) })
}

impl Workspace {
    pub(crate) fn bulletin_shelf_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Open => {
                // One page over the home page at a time.
                self.clear_for_tools(window, cx);
                self.toolbox = false;
                self.libraries = libraries::list(&self.root);
                self.press.shelf = Some(Shelf { held: vec![], failed: vec![], loaded: false, run: 0, listen: None, all: false, scroll: ScrollHandle::new() });
                self.bulletin_shelf_read(cx);
                window.focus(&self.focus);
            }
            Do::Close => {
                self.press.shelf = None;
                window.focus(&self.focus);
            }
            Do::Go(library, issue) => {
                self.run(Cmd::OpenLibrary(library.clone()), window, cx);
                if self.lib.as_ref().is_some_and(|lib| lib.info.id == library) { self.run(Cmd::ReadBulletin(issue), window, cx) }
            }
            Do::Library(library) => self.bulletin_go(&library, Page::Bulletins, window, cx),
            Do::Searches(library) => self.bulletin_go(&library, Page::Sources, window, cx),
            Do::Listen(library) => {
                let Some(shelf) = self.press.shelf.as_mut() else { return };
                shelf.listen = Some(library).filter(|library| shelf.listen.as_ref() != Some(library));
                self.bulletin_here(window, cx);
            }
            Do::All => if let Some(shelf) = self.press.shelf.as_mut() { shelf.all = !shelf.all },
        }
        cx.notify();
    }

    fn bulletin_go(&mut self, library: &str, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.run(Cmd::OpenLibrary(library.into()), window, cx);
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == library) { self.run(Cmd::SetPage(page), window, cx) }
    }

    /// Read the libraries in sight, away from the window's thread: when the page is opened, come back to, or an issue came out.
    pub(crate) fn bulletin_shelf_read(&mut self, cx: &mut Context<Self>) {
        let Some(shelf) = self.press.shelf.as_mut() else { return };
        shelf.run += 1;
        let run = shelf.run;
        let infos: Vec<LibraryInfo> = self.settings.shelf(&self.libraries).into_iter().cloned().collect();
        let work = cx.background_executor().spawn(async move {
            let (mut held, mut failed) = (vec![], vec![]);
            for info in &infos { match read(info) { Ok(one) => held.push(one), Err(_) => failed.push(info.name.clone()) } }
            (held, failed)
        });
        cx.spawn(async move |this, cx| {
            let (held, failed) = work.await;
            this.update(cx, |this, cx| {
                let Some(shelf) = this.press.shelf.as_mut().filter(|shelf| shelf.run == run) else { return };
                (shelf.held, shelf.failed, shelf.loaded) = (held, failed, true);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn render_bulletin_shelf(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(shelf) = self.press.shelf.as_ref() else { return div().into_any_element() };
        let width = (f32::from(window.viewport_size().width) - 64.).clamp(260., WIDTH);
        let infos = self.settings.shelf(&self.libraries);
        let heading = |word: &'static str| div().pt(px(26.)).pb(px(6.)).text_size(text_px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_secondary()).child(word);
        let mut page = div().flex().flex_col().w(px(width))
            .child(div().text_size(text_px(24.)).line_height(text_px(32.)).font_weight(FontWeight::SEMIBOLD).child(t("简报")))
            .child(div().pt(px(4.)).text_size(text_px(13.)).line_height(text_px(20.)).text_color(Theme::text_secondary()).child(t("给每个文献库选定期出哪几级。有新文献才会出，长的一级在短的一级基础上写；都不选就不出，也不花模型的钱。")));
        if infos.is_empty() {
            page = page.child(div().pt(px(24.)).text_color(Theme::text_tertiary()).child(t("还没有文献库")));
        } else {
            page = page.child(heading(t("各文献库"))).children(infos.iter().enumerate().map(|(n, info)| self.render_bulletin_row(n, info, shelf, window, cx)).collect::<Vec<_>>());
        }
        if !shelf.failed.is_empty() { page = page.child(div().pt(px(10.)).text_size(text_px(12.)).text_color(Theme::danger()).child(tf!("没有读出来的文献库：{}", "Libraries that could not be read: {}", shelf.failed.join(if crate::i18n::is_english() { ", " } else { "、" })))) }

        let latest = shelf.latest();
        if shelf.loaded && !infos.is_empty() {
            page = page.child(heading(t("最近的简报")));
            if latest.is_empty() { page = page.child(div().py(px(6.)).text_size(text_px(13.)).text_color(Theme::text_tertiary()).child(t("还没有简报"))) }
            let listed = if shelf.all { latest.len() } else { LATEST.min(latest.len()) };
            for (n, (library, issue)) in latest.iter().take(listed).enumerate() {
                let Some(info) = infos.iter().find(|info| info.id == *library) else { continue };
                page = page.child(
                    div()
                        .id(("bulletin-latest", n))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(8.))
                        .mx(px(-8.))
                        .h(text_px(34.))
                        .rounded(px(6.))
                        .text_size(text_px(13.))
                        .cursor_pointer()
                        .hover(|s| s.bg(Theme::hover()))
                        .on_click(self.on(Cmd::Bulletin(crate::bulletins::Do::Shelf(Do::Go(library.to_string(), issue.id.clone()))), cx))
                        .child(div().flex_none().size(px(8.)).rounded(px(2.)).bg(accent_of(&info.color).strong()))
                        .child(div().flex_none().w(px((width * 0.2).min(150.))).truncate().text_color(Theme::text_secondary()).child(ui::one_line(&info.name)))
                        .child(div().flex_none().text_color(Theme::text_secondary()).child(t(issue.level.label())))
                        .child(div().flex_1().min_w_0().truncate().when(!issue.seen, |d| d.font_weight(FontWeight::SEMIBOLD)).child(ui::one_line(&issue.title)))
                        .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(issue.span())),
                );
            }
            let more = latest.len() - listed;
            if more > 0 || shelf.all && latest.len() > LATEST {
                page = page.child(div().flex().pt(px(6.)).child(ui::ghost_button("bulletin-shelf-all", None, Some(if more > 0 { tn!("还有 {n} 期", "{n} more", more, "more").into() } else { t("收起").into() })).on_click(self.on(Cmd::Bulletin(crate::bulletins::Do::Shelf(Do::All)), cx))));
            }
        }
        let back = ui::ghost_button("bulletin-shelf-back", Some("arrow-left"), Some(t("返回").into())).occlude().on_click(self.on(Cmd::Bulletin(crate::bulletins::Do::Shelf(Do::Close)), cx));
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(Theme::bg_body())
            .pt(px(Self::corner_top()))
            .child(div().px(px(10.)).child(ui::title_strip().when(!ui::custom_titlebar(), |d| d.h(text_px(28.))).pl(px(ui::traffic_lights_width())).child(back)))
            .child(div().id("bulletin-shelf").flex_1().min_h_0().overflow_y_scroll().track_scroll(&shelf.scroll).child(div().flex().justify_center().px(px(32.)).pt(px(20.)).pb(px(64.)).child(page)))
            .into_any_element()
    }

    /// A library: its name and what it last said, its levels, X, and an issue now.
    fn render_bulletin_row(&self, n: usize, info: &LibraryInfo, shelf: &Shelf, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let shelf_do = |what: Do| Cmd::Bulletin(crate::bulletins::Do::Shelf(what));
        let one = shelf.held.iter().find(|one| one.library == info.id);
        let unseen = one.map_or(0, |one| one.issues.iter().filter(|issue| !issue.seen).count());
        let making = self.press.making(&info.id);
        let small = || div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary());
        // One line on how it stands, the most pressing first.
        let state = if let Some(level) = making {
            small().flex().items_center().gap(px(6.)).child(ui::spinner(ElementId::Name(format!("bulletin-making-{}", info.id).into()), 11., Theme::accent())).child(tf!("正在写{}…", "Writing the {}…", t(level.label()))).into_any_element()
        } else if let Some(why) = self.press.failure(info) {
            small().text_color(Theme::danger()).child(why).into_any_element()
        } else if one.is_some_and(|one| !one.searches) {
            small().id(("bulletin-no-search", n)).cursor_pointer().hover(|s| s.text_color(Theme::accent())).child(t("还没有启用的检索式，没有新文献可写 · 去检索")).on_click(self.on(shelf_do(Do::Searches(info.id.clone())), cx)).into_any_element()
        } else {
            match one.and_then(|one| one.issues.first()) {
                Some(issue) => small().truncate().child(format!("{} {}", t(issue.level.label()), issue.span())).into_any_element(),
                None if one.is_some() => small().child(t("还没有简报")).into_any_element(),
                None => small().child(" ").into_any_element(),
            }
        };
        let name = div().flex().flex_col().flex_1().min_w(px(180.)).child(
            div().flex().child(
                div().id(("bulletin-library", n)).flex().items_center().gap(px(8.)).min_w_0().cursor_pointer().hover(|s| s.text_color(Theme::accent()))
                    .child(div().flex_none().size(px(9.)).rounded(px(2.)).bg(accent_of(&info.color).strong()))
                    .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(ui::one_line(&info.name)))
                    .when(unseen > 0, |d| d.child(div().flex_none().text_size(text_px(12.)).text_color(Theme::accent()).child(tn!("{n} 期未读", "{n} unread", unseen, "unread"))))
                    .on_click(self.on(shelf_do(Do::Library(info.id.clone())), cx)),
            ),
        ).child(state);
        let listening = shelf.listen.as_deref() == Some(info.id.as_str()) && info.x.on;
        let controls = div().flex().flex_none().flex_wrap().items_center().gap(px(6.))
            .children(self.bulletin_levels(info, cx))
            .child(div().w(px(1.)).h(px(16.)).mx(px(2.)).bg(Theme::line()))
            .child(self.bulletin_x_switch(info, "X", cx).tooltip(ui::tip(t("看关注的人在 X 上推荐了哪些论文。要一个 Grok 的 API Key。"))))
            .when(info.x.on, |d| d.child(ui::ghost_button(("bulletin-listen", n), Some("sliders"), None).when(listening, |d| d.bg(Theme::pressed())).tooltip(ui::tip(t("听谁的"))).on_click(self.on(shelf_do(Do::Listen(info.id.clone())), cx))))
            .child(ui::ghost_button(("bulletin-now", n), Some("play"), None).when(making.is_some(), |d| d.opacity(0.4)).tooltip(ui::tip(t("现在出一份"))).on_click(self.on_menu(crate::menus::MenuKind::Bulletins(info.id.clone()), cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .py(px(12.))
            .when(n > 0, |d| d.border_t_1().border_color(Theme::line()))
            .child(div().flex().flex_wrap().items_center().gap_x(px(16.)).gap_y(px(8.)).child(name).child(controls))
            .children(listening.then(|| self.bulletin_x_fields(&info.id, window, cx)).flatten())
            .into_any_element()
    }
}
