//! 延伸出新库: a library made out of another one (`wisp_core::derive`). A topic narrows, or a side question becomes a
//! question of its own: that is one more library, begun from part of the one at hand. The dialog asks for its name and
//! topic, which papers go with it (the marked ones, the ones the list shows when it is narrowed, all, none) and what of the other library's setting-out it starts
//! with (criteria, saved searches, custom fields); the copying runs in the background and a note says when it stands.
//!
//! What stays of it is one line: the new library's card says 「延伸自 …」 and the other's says how many were made out of
//! it (`LibraryInfo::origin`, `libraries::offshoots`). A record, not a tie: nothing is kept in step between the two.
//! A library hidden now is named on no card. The new library stands in the group the other is in (`groups.rs`).

use crate::app::{Cmd, Modal, Workspace};
use crate::i18n::t;
use crate::input::TextInput;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::derive::{Carry, Derived};
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::store::Store;

/// Which papers go with the new library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The ones marked when the dialog was asked for.
    Marked,
    /// What the library's list showed then, narrowed by its search, tags or filters.
    Shown,
    /// The library's list, without what was judged irrelevant there.
    All,
    None,
}

/// A part of the other library's setting-out, ticked or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Criteria,
    Searches,
    Fields,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The dialog: a library made out of the library of this id, these of its papers marked (none: none were).
    Ask(String, Vec<String>),
    Papers(Which),
    Carry(Part),
    /// The sparkle by the name: the model puts into words what the papers to be taken are about, as the name and topic.
    Propose,
}

/// The dialog as it stands.
pub struct Form {
    /// The library it is made out of, by id.
    pub from: String,
    pub name: Entity<TextInput>,
    pub topic: Entity<TextInput>,
    pub marked: Vec<String>,
    /// The papers the library's list shows, when it is narrowed (a search, tags, a filter, a view) and the dialog was
    /// asked for there: what the person picked out by filtering, without marking each. Empty otherwise.
    pub shown: Vec<String>,
    /// How many papers 全部 would take.
    pub all: usize,
    pub which: Which,
    pub carry: Carry,
    /// What the other library has to carry: whether it has criteria, how many saved searches and custom fields.
    pub has: (bool, usize, usize),
    /// While the new library is being made.
    pub running: bool,
    /// While the model proposes the name and topic.
    pub proposing: bool,
}

impl Workspace {
    pub(crate) fn derive_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Ask(from, marked) => self.derive_dialog(from, marked, window, cx),
            Do::Papers(which) => {
                if let Some(Modal::Derive(form)) = self.modal.as_mut().filter(|modal| !matches!(modal, Modal::Derive(form) if form.running)) { form.which = which }
            }
            Do::Carry(part) => {
                let Some(Modal::Derive(form)) = self.modal.as_mut() else { return };
                if form.running { return }
                let tick = match part {
                    Part::Criteria => &mut form.carry.criteria,
                    Part::Searches => &mut form.carry.searches,
                    Part::Fields => &mut form.carry.fields,
                };
                *tick = !*tick;
            }
            Do::Propose => self.derive_propose(cx),
        }
        cx.notify();
    }

    fn derive_dialog(&mut self, from: String, marked: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        // The open library's own record is the newer one (its criteria are typed on 筛选).
        let Some(info) = self.lib.as_ref().filter(|lib| lib.info.id == from).map(|lib| lib.info.clone()).or_else(|| self.libraries.iter().find(|info| info.id == from).cloned()).filter(|info| !info.draft) else { return };
        let read = Store::open(&info.dir).and_then(|store| Ok((store.kept_ids()?.len(), store.list_searches()?.len(), store.list_fields()?.len())));
        let (all, searches, fields) = match read {
            Ok(read) => read,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let name = self.modal_input("例如：根毛的起始", "", false, window, cx);
        // The other library's topic, to be narrowed: the new one is about a part of it.
        let topic = self.modal_input("这个文献库收集什么？关注哪些问题？（会作为 AI 提问的背景）", &info.topic, true, window, cx);
        name.read(cx).focus(window);
        // What the list shows, when the person narrowed it: the papers picked out by filtering are the ones meant.
        let shown: Vec<String> = self.lib.as_ref().filter(|lib| lib.info.id == from && lib.page == crate::app::Page::Papers && (lib.filters.active() > 0 || !lib.filters.search.trim().is_empty() || lib.filters.view != wisp_core::filter::View::All)).map(|lib| lib.shown.iter().filter_map(|&at| lib.papers.get(at)).map(|paper| paper.id.clone()).collect()).unwrap_or_default();
        let which = if !marked.is_empty() { Which::Marked } else if !shown.is_empty() { Which::Shown } else if all > 0 { Which::All } else { Which::None };
        let has = (!info.criteria.trim().is_empty(), searches, fields);
        let carry = Carry { criteria: has.0, searches: has.1 > 0, fields: has.2 > 0 };
        self.modal = Some(Modal::Derive(Box::new(Form { from, name, topic, marked, shown, all, which, carry, has, running: false, proposing: false })));
    }

    /// The sparkle: `Task::Chat`'s model reads the papers that are to go (their titles, abstracts and tags) and says what
    /// they have in common, as the new library's name and topic. Asked for, never by itself: it sends those to the model.
    fn derive_propose(&mut self, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(wisp_core::settings::Task::Chat);
        let Some(Modal::Derive(form)) = self.modal.as_mut() else { return };
        if form.running || form.proposing { return }
        let (which, id) = (form.which, form.from.clone());
        let marked = if which == Which::Shown { form.shown.clone() } else { form.marked.clone() };
        if which == Which::None { return self.modal_error = t("先选要带去的文献：名称和主题是从它们归纳的。").into() }
        let Some(from) = self.lib.as_ref().filter(|lib| lib.info.id == id).map(|lib| lib.info.clone()).or_else(|| self.libraries.iter().find(|info| info.id == id).cloned()) else { return };
        // Whether a model is set up at all is known before anything is read.
        if let Err(err) = wisp_core::ai::plain_request(&profile, "", "") { return self.modal_error = err }
        if let Some(Modal::Derive(form)) = self.modal.as_mut() { form.proposing = true }
        self.modal_error.clear();
        let protocol = profile.protocol;
        let work = cx.background_executor().spawn(async move {
            let ids = if which != Which::All { marked } else { Store::open(&from.dir).and_then(|store| store.kept_ids()).map_err(|err| format!("{err:#}"))? };
            let papers = wisp_core::derive::proposal_papers(&from, &ids).map_err(|err| format!("{err:#}"))?;
            let (system, prompt) = wisp_core::derive::proposal_prompt(&from, &papers);
            let request = wisp_core::ai::plain_request(&profile, &system, &prompt)?;
            wisp_net::complete(request, protocol).and_then(|reply| libraries::parse_proposal(&reply))
        });
        cx.spawn(async move |this, cx| {
            let proposed = work.await;
            this.update(cx, |this, cx| {
                // The dialog closed meanwhile, or another opened: the proposal is for nobody.
                let Some(Modal::Derive(form)) = this.modal.as_mut().filter(|modal| matches!(modal, Modal::Derive(form) if form.from == id && form.proposing)) else { return };
                form.proposing = false;
                match proposed {
                    Ok((proposed_name, proposed_topic)) => {
                        let (name, topic) = (form.name.clone(), form.topic.clone());
                        name.update(cx, |input, cx| input.replace_range(0..input.text().len(), &proposed_name, cx));
                        topic.update(cx, |input, cx| input.replace_range(0..input.text().len(), &proposed_topic, cx));
                    }
                    Err(err) => this.modal_error = err,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The dialog's button: the new library is made in the background, the dialog waiting on it.
    pub(crate) fn derive_submit(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::Derive(form)) = self.modal.as_ref() else { return };
        if form.running { return }
        let (name, topic) = (form.name.read(cx).text().trim().to_string(), form.topic.read(cx).text().trim().to_string());
        let (which, carry, id) = (form.which, form.carry, form.from.clone());
        let marked = if which == Which::Shown { form.shown.clone() } else { form.marked.clone() };
        let Some(from) = self.lib.as_ref().filter(|lib| lib.info.id == id).map(|lib| lib.info.clone()).or_else(|| self.libraries.iter().find(|info| info.id == id).cloned()) else { return };
        if name.is_empty() {
            self.modal_error = t("请填写文献库名称。").into();
            return cx.notify();
        }
        // The next colour of the shelf, as a new library takes it.
        let color = libraries::COLORS[self.libraries.iter().filter(|info| !info.draft).count() % libraries::COLORS.len()].to_string();
        let root = self.root.clone();
        if let Some(Modal::Derive(form)) = self.modal.as_mut() { form.running = true }
        self.modal_error.clear();
        cx.notify();
        let made = cx.background_executor().spawn(async move {
            let papers = match which {
                Which::Marked | Which::Shown => Ok(marked),
                Which::All => Store::open(&from.dir).and_then(|store| store.kept_ids()),
                Which::None => Ok(vec![]),
            };
            papers.and_then(|papers| wisp_core::derive::derive(&root, &from, &name, &topic, &color, carry, &papers)).map_err(|err| format!("{err:#}"))
        });
        cx.spawn(async move |this, cx| {
            let made = made.await;
            this.update(cx, |this, cx| this.derived(&id, made, cx)).ok();
        })
        .detach();
    }

    fn derived(&mut self, from: &str, made: Result<Derived, String>, cx: &mut Context<Self>) {
        // The dialog may have been put away meanwhile: what was made stands all the same, and is said.
        let waiting = matches!(&self.modal, Some(Modal::Derive(form)) if form.from == from && form.running);
        self.libraries = libraries::list(&self.root);
        match made {
            Ok(made) => {
                if waiting {
                    self.modal = None;
                    self.modal_subscriptions.clear();
                }
                // It stands where the library it came from stands: in that one's group.
                if let Some(group) = libraries::group_of(&self.settings.library_groups, from).map(|group| group.id.clone()) {
                    libraries::put_in_group(&mut self.settings.library_groups, &made.info.id, Some(&group));
                    self.save_settings(cx);
                }
                let parent = self.libraries.iter().find(|info| info.id == from).map(|info| info.name.clone()).unwrap_or_default();
                let said = if made.papers == 0 {
                    tf!("已从「{}」延伸出「{}」。", "“{1}” was made out of “{0}”.", parent, made.info.name)
                } else {
                    tn!("已从「{}」延伸出「{}」：带去 {n} 篇文献，在新库里等待判断。", "“{1}” was made out of “{0}” with {n}, waiting there to be judged.", made.papers, "paper", parent, made.info.name)
                };
                self.say_with(said, t("打开"), Cmd::OpenLibrary(made.info.id), cx);
            }
            Err(error) if waiting => {
                if let Some(Modal::Derive(form)) = self.modal.as_mut() { form.running = false }
                self.modal_error = error;
            }
            Err(error) => self.fail(error, cx),
        }
        cx.notify();
    }

    pub(crate) fn render_derive_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let Some(Modal::Derive(form)) = &self.modal else { return None };
        let from = self.libraries.iter().find(|info| info.id == form.from).map(|info| info.name.clone()).unwrap_or_default();
        let running = form.running;
        // A choice of one among a few (`round`) or a tick: the mark, what it is, and a quiet word after it.
        let choice = |id: &'static str, round: bool, on: bool, label: String, note: Option<SharedString>, cmd: Cmd, cx: &mut Context<Self>| {
            let mark = div().flex().flex_none().items_center().justify_center().size(px(16.)).border_1().when(round, |d| d.rounded_full()).when(!round, |d| d.rounded(px(4.)));
            let mark = match (on, round) {
                (true, true) => mark.border_color(Theme::accent()).child(div().size(px(8.)).rounded_full().bg(Theme::accent())),
                (true, false) => mark.bg(Theme::accent()).border_color(Theme::accent()).child(ui::icon("check", 12., Theme::on_accent())),
                (false, _) => mark.border_color(Theme::line_strong()),
            };
            div().id(id).flex().items_center().gap(px(8.)).py(px(4.)).cursor_pointer().when(running, |d| d.opacity(0.5)).child(mark).child(div().child(label)).children(note.map(|note| div().flex_1().min_w_0().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(note))).on_click(self.on(cmd, cx))
        };
        let mut papers = vec![];
        if !form.marked.is_empty() { papers.push(choice("derive-marked", true, form.which == Which::Marked, tn!("选中的 {n} 篇", "The {n} marked", form.marked.len(), "paper"), None, Cmd::Derive(Do::Papers(Which::Marked)), cx)) }
        if !form.shown.is_empty() { papers.push(choice("derive-shown", true, form.which == Which::Shown, tn!("列表里筛出的 {n} 篇", "The {n} the list shows", form.shown.len(), "paper"), Some(t("按现在的搜索和筛选").into()), Cmd::Derive(Do::Papers(Which::Shown)), cx)) }
        if form.all > 0 { papers.push(choice("derive-all", true, form.which == Which::All, tn!("全部 {n} 篇", "All {n}", form.all, "paper"), Some(t("已排除的不带").into()), Cmd::Derive(Do::Papers(Which::All)), cx)) }
        papers.push(choice("derive-none", true, form.which == Which::None, t("不带文献").to_string(), None, Cmd::Derive(Do::Papers(Which::None)), cx));
        let mut carried = vec![];
        if form.has.0 { carried.push(choice("derive-criteria", false, form.carry.criteria, t("收录标准").to_string(), None, Cmd::Derive(Do::Carry(Part::Criteria)), cx)) }
        if form.has.1 > 0 { carried.push(choice("derive-searches", false, form.carry.searches, tf!("检索式（{} 条）", "Saved searches ({})", form.has.1), Some(t("不带运行记录和定时").into()), Cmd::Derive(Do::Carry(Part::Searches)), cx)) }
        if form.has.2 > 0 { carried.push(choice("derive-fields", false, form.carry.fields, tf!("自定义词条（{} 个）", "Custom fields ({})", form.has.2), Some(t("连同带去的文献已填的值").into()), Cmd::Derive(Do::Carry(Part::Fields)), cx)) }
        // By the name, as in 建成文献库: the model puts what the papers to be taken are about into a name and a topic.
        let sparkle = div()
            .id("derive-propose")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(22.))
            .rounded(px(6.))
            .when(form.proposing, |d| d.child(ui::spinner("derive-proposing", 13., Theme::accent())))
            .when(!form.proposing && !running, |d| d.cursor_pointer().hover(|s| s.bg(Theme::accent_soft())).active(|s| s.bg(Theme::pressed())).child(ui::icon("sparkle", 14., Theme::accent())).on_click(self.on(Cmd::Derive(Do::Propose), cx)))
            .tooltip(ui::tip(t("让模型从带去的文献归纳名称和主题（会发送它们的题目、摘要和标签）")));
        let quiet = |text: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(text);
        Some(
            ui::dialog(500.)
                .child(ui::dialog_title(t("延伸出新库")))
                .child(
                    div().id("modal-body").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(12.)).px(px(20.)).py(px(8.))
                        .child(div().text_color(Theme::text_secondary()).line_height(text_px(21.)).child(tf!("从「{}」里分出一个新的文献库。之后两个库各走各的：各有各的文献、标准和检索式，互不同步。", "A new library out of “{}”. From then on the two are apart: each has its own papers, criteria and searches, and nothing is kept in step.", from)))
                        .child(div().flex().flex_col().gap(px(5.)).child(div().flex().items_center().justify_between().h(text_px(22.)).mb(px(-5.)).child(div().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(t("名称"))).child(sparkle)).child(ui::field(&form.name, window, cx)))
                        .child(ui::form_row(t("主题"), ui::field(&form.topic, window, cx)))
                        .child(ui::form_row(t("带去的文献"), div().flex().flex_col().children(papers).when(form.which != Which::None, |d| d.child(quiet(t("PDF、标注、笔记和各自的对话都复制一份过去；在新库里直接算作纳入，要照新主题收窄再到「筛选」里继续筛。").to_string())))))
                        .when(!carried.is_empty(), |d| d.child(ui::form_row(t("一起带上"), div().flex().flex_col().children(carried))))
                        .child(ui::error_line(&self.modal_error)),
                )
                .child(
                    div().flex().flex_none().items_center().justify_end().gap(px(8.)).px(px(20.)).py(px(14.))
                        .when(running, |d| d.child(div().flex().flex_1().items_center().gap(px(8.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(ui::spinner("derive-running", 14., Theme::text_tertiary())).child(t("正在复制文献…"))))
                        .child(ui::secondary_button("modal-cancel", t(if running { "关闭" } else { "取消" })).on_click(self.on(Cmd::CloseModal, cx)))
                        .child(ui::primary_button("modal-ok", t("延伸")).when(running, |d| d.opacity(0.4)).when(!running, |d| d.on_click(self.on(Cmd::SubmitModal, cx)))),
                ),
        )
    }

    /// Under a library's name on its card and in its row: the library it was made out of, unless that one is hidden now.
    pub(crate) fn origin_of(&self, info: &LibraryInfo) -> Option<(String, String)> {
        let origin = info.origin.as_ref().filter(|origin| !self.settings.hides(&origin.library))?;
        let name = origin.name_now(&self.libraries).to_string();
        let day = wisp_core::time::date_text(&origin.at);
        let tip = if origin.how == libraries::CITING { tf!("由引用「{}」里一篇文献的文献建成，{}", "Made of the works citing a paper of “{}”, {}", name, day) } else { tf!("{} 从「{}」延伸出来。之后两个库各自独立，互不同步。", "Made out of “{1}” on {0}. The two are apart since; nothing is kept in step.", day, name) };
        Some((name, tip))
    }

    /// Beside a library's count of papers: how many libraries on show were made out of it, and which.
    pub(crate) fn offshoots_of(&self, info: &LibraryInfo) -> Option<(usize, String)> {
        let made: Vec<&str> = libraries::offshoots(&self.libraries, &info.id).into_iter().filter(|one| !self.settings.hides(&one.id)).map(|one| one.name.as_str()).collect();
        if made.is_empty() { return None }
        let and = if crate::i18n::is_english() { ", " } else { "、" };
        Some((made.len(), tf!("延伸出：{}", "Made out of it: {}", made.join(and))))
    }

    /// 「延伸自 …」 as the home page says it, no wider than `width`.
    pub(crate) fn origin_mark(&self, info: &LibraryInfo, width: f32) -> Option<AnyElement> {
        let (name, tip) = self.origin_of(info)?;
        Some(div().id(SharedString::from(format!("origin-{}", info.id))).flex().flex_none().items_center().gap(px(4.)).max_w(px(width)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).tooltip(ui::tip(tip)).child(div().flex_none().child(ui::icon("git-branch", 12., Theme::text_tertiary()))).child(div().min_w_0().truncate().child(tf!("延伸自 {}", "From {}", ui::one_line(&name)))).into_any_element())
    }

    /// How many were made out of a library, as the home page says it: the mark and the number, the names on hover.
    pub(crate) fn offshoots_mark(&self, info: &LibraryInfo) -> Option<AnyElement> {
        let (count, tip) = self.offshoots_of(info)?;
        Some(div().id(SharedString::from(format!("offshoots-{}", info.id))).flex().flex_none().items_center().gap(px(2.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).tooltip(ui::tip(tip)).child(ui::icon("git-branch", 12., Theme::text_tertiary())).child(count.to_string()).into_any_element())
    }
}
