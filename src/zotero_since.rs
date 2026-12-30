//! Zotero 的更新: what changed in Zotero since this library was imported from it (`wisp_core::zotero::since`, #788).
//! The database is looked at in the background when the library is opened; what it finds is one quiet line at the foot
//! of the sidebar, beside where an import from Zotero says how far it is. The line opens a list: the new items and the
//! changed papers, field by field, each with a tick. Nothing is taken in but by the list's button, which runs an import
//! like any other (`ZoteroRun`, its report and its undo). A database that is not there or cannot be read is said only
//! to someone who asked (添加文献 › 查看 Zotero 的更新).

use crate::app::{Cmd, Library, Modal, Workspace};
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::BTreeSet;
use wisp_core::store::Store;
use wisp_core::zotero::since::{self, Changed, Field, Look, MARKS, PDFS, TAGS, Why};

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// 查看 Zotero 的更新: look now, whatever the last look said, and show the list or say why there is none.
    Look,
    /// The sidebar's line: the list as it was found.
    Show,
    New(usize),
    AllNew,
    /// One field of a changed paper, and the paper.
    Field(usize, &'static str),
    Paper(usize),
    AllChanged,
    /// The next rows of the new items (`true`) or of the changed papers.
    More(bool),
    Take,
    Ignore,
    /// Of the import the report shows.
    AskUndo,
    Undo,
}

/// The rows of a part of the list drawn at first, and added by 显示更多: a dialog draws all it holds in every frame.
const ROWS: usize = 100;
/// How much of a long text is shown, from a little before where the two part: of a field nobody changed here, and of one the person did.
const GLIMPSE: usize = 160;
const GLIMPSE_EDITED: usize = 600;

/// What the open library knows of Zotero's changes.
#[derive(Default)]
pub struct Since {
    /// It was imported from Zotero, and what is asked of it is known (`Library::reload`).
    pub followed: bool,
    looking: bool,
    pub found: Look,
    new: Vec<bool>,
    changed: Vec<BTreeSet<&'static str>>,
    shown: (usize, usize),
}

impl Since {
    fn set(&mut self, found: Look) {
        self.new = vec![true; found.new.len()];
        self.changed = found.changed.iter().map(|changed| changed.suggested().into_iter().collect()).collect();
        self.shown = (ROWS, ROWS);
        self.found = found;
    }

    /// How many items and papers a click on the button takes in.
    fn ticked(&self) -> usize {
        self.new.iter().filter(|on| **on).count() + self.changed.iter().filter(|keys| !keys.is_empty()).count()
    }

    /// How many items and papers have something left unticked.
    fn left(&self) -> usize {
        self.new.iter().filter(|on| !**on).count() + self.found.changed.iter().zip(&self.changed).filter(|(changed, on)| on.len() < changed.keys().len()).count()
    }

    fn all_new(&self) -> bool { self.new.iter().all(|on| *on) }

    /// The tick of a changed paper: what is chosen unasked, or nothing. Of a paper where all there is was changed here
    /// too, everything: the person has the one paper before them.
    fn turn(&mut self, i: usize) {
        let Some(changed) = self.found.changed.get(i) else { return };
        let mut on: BTreeSet<_> = if self.changed[i].is_empty() { changed.suggested().into_iter().collect() } else { BTreeSet::new() };
        if self.changed[i].is_empty() && on.is_empty() { on = changed.keys().into_iter().collect() }
        self.changed[i] = on;
    }
}

/// The name of a field, of the tags and of the PDFs.
fn name_of(key: &str) -> &'static str {
    match key {
        TAGS => t("标签"),
        PDFS => t("文件"),
        MARKS => t("PDF 标注"),
        key => since::FIELDS.iter().find(|(field, _)| *field == key).map_or("", |(_, name)| t(name)),
    }
}

/// The names of these, in a line.
pub fn names_of(keys: &[String]) -> String {
    keys.iter().map(|key| name_of(key)).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" })
}

/// The two texts of a field, each from a little before the first letter they differ in, and no longer than `most`.
fn glimpse(here: &str, there: &str, most: usize) -> (String, String) {
    let same = here.chars().zip(there.chars()).take_while(|(a, b)| a == b).count();
    let from = if here.chars().count().max(there.chars().count()) <= most { 0 } else { same.saturating_sub(20) };
    let cut = |text: &str| {
        let part: String = text.chars().skip(from).take(most).collect();
        let more = text.chars().count() > from + most;
        format!("{}{}{}", if from > 0 { "…" } else { "" }, ui::one_line(&part), if more { "…" } else { "" })
    };
    (cut(here), cut(there))
}

impl Workspace {
    pub(crate) fn run_zotero_since(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Look => return self.look_zotero(true, cx),
            Do::Show => {
                if self.lib.as_ref().is_some_and(|lib| !lib.zotero_since.found.is_empty()) {
                    self.modal_error.clear();
                    self.modal = Some(Modal::ZoteroSince);
                }
            }
            Do::Take => return self.take_zotero_since(cx),
            Do::Ignore => return self.ignore_zotero_since(window, cx),
            Do::AskUndo => return self.ask_undo_zotero(cx),
            Do::Undo => return self.undo_zotero(window, cx),
            what => {
                let Some(since) = self.lib.as_mut().map(|lib| &mut lib.zotero_since) else { return };
                match what {
                    Do::New(i) => if let Some(on) = since.new.get_mut(i) { *on = !*on },
                    Do::AllNew => { let on = !since.all_new(); since.new.fill(on) }
                    Do::Field(i, key) => if let Some(on) = since.changed.get_mut(i) && !on.remove(key) { on.insert(key); },
                    Do::Paper(i) => since.turn(i),
                    // All that is chosen unasked, or nothing: a field changed here is ticked one at a time, by who has read it.
                    Do::AllChanged => {
                        let none = since.changed.iter().all(BTreeSet::is_empty);
                        for (on, changed) in since.changed.iter_mut().zip(&since.found.changed) { *on = if none { changed.suggested().into_iter().collect() } else { BTreeSet::new() } }
                    }
                    Do::More(new) => if new { since.shown.0 += ROWS } else { since.shown.1 += ROWS },
                    _ => {}
                }
            }
        }
        cx.notify();
    }

    /// Hold the library against Zotero in the background. `asked`: the person wants an answer, whatever it is; else only
    /// something new is said, by the sidebar's line.
    pub(crate) fn look_zotero(&mut self, asked: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let running = lib.zotero.as_ref().is_some_and(|run| run.running);
        if !lib.zotero_since.followed || lib.zotero_since.looking || running { return }
        lib.zotero_since.looking = true;
        let (library, root) = (lib.info.id.clone(), lib.store.root().to_path_buf());
        cx.spawn(async move |this, cx| {
            let looked = cx.background_executor().spawn(async move { Store::open(&root).and_then(|mut store| since::look(&mut store, asked)) }).await;
            this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lib) = this.lib.as_mut() else { return };
                lib.zotero_since.looking = false;
                // An import begun meanwhile makes what was found old: it looks again when it is over.
                if lib.zotero.as_ref().is_some_and(|run| run.running) { return }
                match looked {
                    Ok(found) => {
                        let (nothing, gone) = (found.is_empty(), found.gone.len());
                        let unread = found.unread.first().cloned();
                        // The list being read is not changed under the person's hand.
                        if asked || this.away || !matches!(this.modal, Some(Modal::ZoteroSince)) { lib.zotero_since.set(found) }
                        // Off screen it is the sidebar's line that says it, once the library is back: a list opened now would be over another one.
                        if asked && !this.away { this.say_zotero(nothing, gone, unread, cx) }
                    }
                    Err(err) if asked => this.fail(format!("{err:#}"), cx),
                    Err(_) => {}
                }
                cx.notify();
            })).ok();
        }).detach();
    }

    fn say_zotero(&mut self, nothing: bool, gone: usize, unread: Option<(std::path::PathBuf, Why)>, cx: &mut Context<Self>) {
        if !nothing {
            self.modal_error.clear();
            self.modal = Some(Modal::ZoteroSince);
            return
        }
        match unread {
            Some((path, Why::Missing)) if path.as_os_str().is_empty() => self.fail(t("还不知道 Zotero 数据库在这台电脑上的哪里。用「从 Zotero 导入…」选一次，之后就能看到更新。"), cx),
            Some((path, Why::Missing)) => { let path = path.display(); self.fail(tf!("Zotero 数据库不在原来的位置了：{path}。用「从 Zotero 导入…」选它现在的位置，之后就从那里看更新。", "The Zotero database is no longer at {path}. Choose where it is now with Import from Zotero…, and updates are read from there."), cx) }
            Some((_, Why::Busy)) => self.fail(t("Zotero 正在写入数据库，等它同步完再看一次。"), cx),
            Some((_, Why::Held)) => self.fail(t("Zotero 正在运行，占着数据库不让读。退出 Zotero（只关窗口不够）再看一次。"), cx),
            Some((_, Why::Unreadable(error))) => self.fail(tf!("读不了 Zotero 数据库：{error}", "The Zotero database could not be read: {error}"), cx),
            None if gone > 0 => self.say(tn!("Zotero 里没有新增或改动；有 {n} 篇在 Zotero 里已经删除，这里的保留。", "Nothing new or changed in Zotero. Deleted there and kept here: {n}.", gone, "paper"), cx),
            None => self.say(t("Zotero 里没有新增或改动。"), cx),
        }
    }

    /// The ticked rows, through the import from Zotero: the changed papers first, then the new items.
    fn take_zotero_since(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let since = &lib.zotero_since;
        if since.ticked() == 0 { return self.say(t("没有勾选要收进来的条目。"), cx) }
        let changed: Vec<(Changed, Vec<&'static str>)> = since.found.changed.iter().zip(&since.changed).filter(|(_, on)| !on.is_empty()).map(|(changed, on)| (changed.clone(), on.iter().copied().collect())).collect();
        let new = since.found.new.iter().zip(&since.new).filter(|(_, on)| **on).map(|(fresh, _)| fresh.clone()).collect();
        self.import_zotero_since(changed, new, cx);
    }

    /// 不再提示没勾选的: they leave the list; the ticked ones stay in it.
    fn ignore_zotero_since(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let since = &mut lib.zotero_since;
        let left = since.left();
        if left == 0 { return }
        let new: Vec<_> = since.found.new.iter().zip(&since.new).filter(|(_, on)| !**on).map(|(fresh, _)| fresh.clone()).collect();
        let changed: Vec<_> = since.found.changed.iter().zip(&since.changed).map(|(changed, on)| (changed.clone(), changed.keys().into_iter().filter(|key| !on.contains(key)).collect::<Vec<_>>())).filter(|(_, keys)| !keys.is_empty()).collect();
        if let Err(err) = since::ignore(&mut lib.store, &new, &changed) { return self.fail(format!("{err:#}"), cx) }
        let mut on = since.new.iter();
        since.found.new.retain(|_| on.next().copied().unwrap_or_default());
        since.new.retain(|on| *on);
        // What is left of a changed paper is what is ticked.
        for (changed, on) in since.found.changed.iter_mut().zip(&since.changed) {
            changed.fields.retain(|field| on.contains(field.key));
            if !on.contains(TAGS) { changed.tags_added.clear(); changed.tags_removed.clear() }
            if !on.contains(PDFS) { changed.pdfs.clear(); changed.replaced.clear() }
            if !on.contains(MARKS) { changed.marks.clear() }
        }
        since.found.changed.retain(|changed| !changed.keys().is_empty());
        since.changed.retain(|on| !on.is_empty());
        if since.found.is_empty() { self.run(Cmd::CloseModal, window, cx) }
        self.say(tn!("{n} 条不再提示。", "No longer shown: {n}.", left, "item"), cx);
        cx.notify();
    }

    fn ask_undo_zotero(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.lib.as_ref().and_then(|lib| lib.zotero.as_ref()).filter(|run| run.undoable()) else { return };
        let (added, updated) = (run.added(), run.done.iter().filter(|done| !done.is_empty()).count());
        let mut said = vec![];
        if added > 0 { said.push(tn!("新增的 {n} 篇文献里，还没有处理过的会移出文献库，记录另存在文献库文件夹的 removed 里，PDF 也移到那里；已经做过收录判断、读过、收藏、改过笔记或标签、加过附件或批注、提过问、被稿件引用的会保留。", "Of {n} added, untouched ones leave the library: their records and PDFs are set aside in the library folder under removed. Papers already screened, read, starred, annotated, retagged, given files, asked about or cited in a manuscript are kept.", added, "paper")) }
        if updated > 0 { said.push(tn!("按 Zotero 改动过的 {n} 篇文献回到改动之前；在那之后又改过的字段保留现在的内容。", "Restored to what they were before: {n} updated from Zotero. Fields changed since then keep what they hold now.", updated, "paper")) }
        if run.marked_here() { said.push(t("放到原有文献的 PDF 上的 Zotero 批注会去掉；在那之后改过的保留。").to_string()) }
        self.modal_error.clear();
        self.modal = Some(Modal::Confirm { title: t("撤销这次导入？").into(), message: said.join("\n\n"), action: t("撤销导入").into(), cmd: Cmd::ZoteroSince(Do::Undo) });
        cx.notify();
    }

    fn undo_zotero(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.lib.as_ref().and_then(|lib| lib.zotero.as_ref()).filter(|run| run.undoable()) else { return };
        let (batch, taken, done) = (run.batch.clone(), run.added() > 0 || run.marked_here(), run.done.clone());
        let (mut back, mut undone) = (0, wisp_core::store::Undone::default());
        let well = self.change(cx, |lib| {
            back = since::undo(&mut lib.store, &done)?;
            if taken { undone = lib.store.undo_batch(&batch)? }
            Ok(())
        });
        self.run(Cmd::CloseModal, window, cx);
        if !well { return }
        self.marks_anew(cx);
        if let Some(lib) = self.lib.as_mut() { lib.zotero = None }
        let mut said = vec![];
        if undone.removed > 0 { said.push(tn!("移出了 {n} 篇", "{n} removed", undone.removed, "paper")) }
        if !undone.kept.is_empty() { said.push(tn!("保留了处理过的 {n} 篇", "{n} kept as worked on", undone.kept.len(), "paper")) }
        if back > 0 { said.push(tn!("{n} 篇回到改动之前", "{n} restored", back, "paper")) }
        if undone.marks > 0 { said.push(tn!("去掉了 {n} 处标注", "{n} taken off", undone.marks, "annotation")) }
        self.say(format!("{}{}", t("已撤销："), said.join(if crate::i18n::is_english() { ", " } else { "；" })), cx);
        self.look_zotero(false, cx);
    }

    /// The sidebar's line: how much is new and changed, and the way to it.
    pub(crate) fn render_zotero_since(&self, lib: &Library, cx: &mut Context<Self>) -> Option<AnyElement> {
        let found = &lib.zotero_since.found;
        if found.is_empty() || lib.zotero.as_ref().is_some_and(|run| run.running) { return None }
        let (new, changed) = (found.new.len(), found.changed.len());
        let said = match (new, changed) {
            (new, 0) => tf!("Zotero 新增 {new} 条", "Zotero: {new} new"),
            (0, changed) => tf!("Zotero 改动 {changed} 条", "Zotero: {changed} changed"),
            _ => tf!("Zotero 新增 {new} 条，改动 {changed} 条", "Zotero: {new} new, {changed} changed"),
        };
        Some(div().id("zotero-since").flex().flex_none().items_center().gap(px(6.)).px(px(8.)).py(px(7.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::hover()))
            .text_size(text_px(12.)).line_height(text_px(17.)).text_color(Theme::text_secondary())
            .child(div().flex_1().min_w_0().child(said))
            .child(ui::icon("chevron-right", 12., Theme::text_tertiary()))
            .on_click(self.on(Cmd::ZoteroSince(Do::Show), cx)).into_any_element())
    }

    pub(crate) fn render_zotero_since_dialog(&self, cx: &mut Context<Self>) -> Option<Div> {
        let lib = self.lib.as_ref()?;
        let since = &lib.zotero_since;
        let small = |text: String, color: Hsla| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(color).child(text);
        let tick = |id: SharedString, on: bool, what: Do, cx: &mut Context<Self>| div().id(id).flex_none().pt(px(2.)).cursor_pointer().child(crate::extract::tick_box(on, true)).on_click(self.on(Cmd::ZoteroSince(what), cx));
        let head = |name: String, on: bool, what: Do, id: &'static str, cx: &mut Context<Self>| div().flex().flex_none().items_center().gap(px(12.)).px(px(10.)).pt(px(14.)).pb(px(6.)).border_b_1().border_color(Theme::line())
            .child(tick(id.into(), on, what, cx).pt(px(0.)))
            .child(ui::caption(name))
            .into_any_element();
        let more = |id: &'static str, rest: usize, new: bool, cx: &mut Context<Self>| ui::ghost_button(id, None, Some(tf!("显示更多（还有 {rest} 条）", "Show more ({rest} left)").into())).on_click(self.on(Cmd::ZoteroSince(Do::More(new)), cx)).into_any_element();
        let mut listed: Vec<AnyElement> = vec![];
        if !since.found.new.is_empty() {
            listed.push(head(tf!("新增 · {}", "New · {}", since.found.new.len()), since.all_new(), Do::AllNew, "zotero-since-all-new", cx));
            for (i, fresh) in since.found.new.iter().enumerate().take(since.shown.0) {
                let paper = &fresh.entry.paper;
                let mut line = vec![];
                if !paper.authors.is_empty() { line.push(crate::i18n::short_authors(paper)) }
                if let Some(year) = paper.year { line.push(year.to_string()) }
                if !paper.journal.is_empty() { line.push(paper.journal.clone()) }
                let pdfs = fresh.entry.pdfs.iter().filter(|pdf| pdf.file.is_ok()).count();
                if pdfs > 0 { line.push(tn!("{n} 个文件", "{n}", pdfs, "file")) }
                listed.push(div().flex().flex_none().items_start().gap(px(12.)).px(px(10.)).py(px(8.)).border_b_1().border_color(Theme::line())
                    .child(tick(SharedString::from(format!("zotero-since-new-{i}")), since.new[i], Do::New(i), cx))
                    .child(div().flex().flex_col().flex_1().min_w_0().gap(px(2.))
                        .child(div().font_weight(FontWeight::MEDIUM).line_height(text_px(19.)).child(if paper.title.is_empty() { t("（无题目）").to_string() } else { paper.title.clone() }))
                        .when(!line.is_empty(), |d| d.child(small(line.join(" · "), Theme::text_secondary()))))
                    .into_any_element());
            }
            if since.found.new.len() > since.shown.0 { listed.push(more("zotero-since-more-new", since.found.new.len() - since.shown.0, true, cx)) }
        }
        if !since.found.changed.is_empty() {
            listed.push(head(tf!("改动 · {}", "Changed · {}", since.found.changed.len()), since.changed.iter().any(|on| !on.is_empty()), Do::AllChanged, "zotero-since-all-changed", cx));
            for (i, changed) in since.found.changed.iter().enumerate().take(since.shown.1) {
                let rows = changed.keys().into_iter().map(|key| {
                    let on = since.changed[i].contains(key);
                    let what = match (key, changed.fields.iter().find(|field| field.key == key)) {
                        (_, Some(field)) => self.field_change(field),
                        (TAGS, _) => {
                            let list = |tags: &[String]| tags.join(if crate::i18n::is_english() { ", " } else { "、" });
                            div().flex().flex_col().min_w_0()
                                .when(!changed.tags_added.is_empty(), |d| d.child(small(tf!("加上 {}", "Add {}", list(&changed.tags_added)), Theme::text())))
                                .when(!changed.tags_removed.is_empty(), |d| d.child(small(tf!("去掉 {}", "Remove {}", list(&changed.tags_removed)), Theme::text_secondary())))
                        }
                        (MARKS, _) => {
                            let (new, other) = (changed.marks.iter().map(|news| news.new.len()).sum::<usize>(), changed.marks.iter().map(|news| news.changed.len()).sum::<usize>());
                            let mut count = vec![];
                            if new > 0 { count.push(tf!("新增 {new} 处", "{new} new")) }
                            if other > 0 { count.push(tf!("改过 {other} 处", "{other} changed")) }
                            let said: Vec<String> = changed.marks.iter().flat_map(|news| news.said()).take(3).map(|said| { let (said, _) = glimpse(said, said, 60); tf!("「{said}」", "“{said}”") }).collect();
                            div().flex().flex_col().min_w_0()
                                .child(small(count.join(if crate::i18n::is_english() { ", " } else { "，" }), Theme::text()))
                                .when(!said.is_empty(), |d| d.child(small(said.join(if crate::i18n::is_english() { " " } else { "" }), Theme::text_secondary())))
                        }
                        _ => {
                            let names = |pdfs: &mut dyn Iterator<Item = &wisp_core::zotero::Pdf>| pdfs.filter_map(|pdf| pdf.file.as_ref().ok()?.file_name().map(|name| name.to_string_lossy().to_string())).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" });
                            let new = names(&mut changed.pdfs.iter());
                            // One the person marked stays as it is, with the new one beside it; any other gives up its place.
                            let swapped = names(&mut changed.replaced.iter().filter(|one| !one.marked).map(|one| &one.pdf));
                            let beside = names(&mut changed.replaced.iter().filter(|one| one.marked).map(|one| &one.pdf));
                            div().flex().flex_col().min_w_0()
                                .when(!new.is_empty(), |d| d.child(small(tf!("新附的 {new}", "Newly attached: {new}"), Theme::text())))
                                .when(!swapped.is_empty(), |d| d.child(small(tf!("{swapped} 在 Zotero 里换了内容：勾选后换成新的，旧文件移到 removed 文件夹。", "{swapped} is another file in Zotero now: when ticked, it takes the old one’s place, which goes to the removed folder."), Theme::text())))
                                .when(!beside.is_empty(), |d| d.child(small(tf!("{beside} 在 Zotero 里换了内容：你在这里的文件上做过标注或剪过图，它会保留，新的附在旁边。", "{beside} is another file in Zotero now: the one here has your marks or figures cut from it, so it stays and the new one is added beside it."), Theme::text())))
                        }
                    };
                    div().flex().items_start().gap(px(10.))
                        .child(tick(SharedString::from(format!("zotero-since-{i}-{key}")), on, Do::Field(i, key), cx).pt(px(1.)))
                        .child(div().flex_none().w(text_px(72.)).child(small(name_of(key).to_string(), Theme::text_tertiary())))
                        .child(div().flex_1().min_w_0().child(what))
                }).collect::<Vec<_>>();
                listed.push(div().flex().flex_none().items_start().gap(px(12.)).px(px(10.)).py(px(10.)).border_b_1().border_color(Theme::line())
                    .child(tick(SharedString::from(format!("zotero-since-paper-{i}")), !since.changed[i].is_empty(), Do::Paper(i), cx))
                    .child(div().flex().flex_col().flex_1().min_w_0().gap(px(7.))
                        .child(div().font_weight(FontWeight::MEDIUM).line_height(text_px(19.)).child(changed.title.clone()))
                        .children(rows))
                    .into_any_element());
            }
            if since.found.changed.len() > since.shown.1 { listed.push(more("zotero-since-more-changed", since.found.changed.len() - since.shown.1, false, cx)) }
        }
        let mut notes = vec![];
        let gone = &since.found.gone;
        if !gone.is_empty() {
            let mut named = gone.iter().take(3).map(|(_, title)| tf!("《{}》", "“{}”", ui::one_line(title))).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "" });
            if gone.len() > 3 { named.push_str(t(" 等")) }
            notes.push(tn!("另有 {n} 篇在 Zotero 里已经删除，这里的保留：{named}", "Deleted in Zotero and kept here: {n}. {named}", gone.len(), "paper"));
        }
        for (path, _) in &since.found.unread { if !path.as_os_str().is_empty() { notes.push(tf!("这个数据库没有读到：{}", "This database was not read: {}", path.display())) } }
        let (ticked, left) = (since.ticked(), since.left());
        Some(ui::dialog(760.).max_w(relative(0.94)).max_h(relative(0.9))
            .child(div().flex().flex_none().items_center()
                .child(ui::dialog_title(t("Zotero 的更新")).flex_1())
                .child(ui::ghost_button("zotero-since-close", Some("x"), None).mt(px(10.)).mr(px(16.)).on_click(self.on(Cmd::CloseModal, cx))))
            .child(div().id("zotero-since-body").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().px(px(20.)).pb(px(12.))
                .children(listed)
                .children(notes.into_iter().map(|note| small(note, Theme::text_tertiary()).flex_none().px(px(10.)).pt(px(10.)))))
            .child(div().flex().flex_none().items_center().gap(px(8.)).px(px(20.)).py(px(14.)).border_t_1().border_color(Theme::line())
                .when(left > 0, |d| d.child(ui::ghost_button("zotero-since-ignore", None, Some(t("不再提示没勾选的").into())).tooltip(ui::tip(t("新条目以后仍可以用「从 Zotero 导入…」收进来；改动过的，等 Zotero 里再改时才会再提示。"))).on_click(self.on(Cmd::ZoteroSince(Do::Ignore), cx))))
                .child(div().flex_1())
                .child(ui::primary_button("zotero-since-take", if ticked == 0 { t("收进来").to_string() } else { tf!("收进勾选的 {ticked} 条", "Take in {ticked} ticked") }).when(ticked == 0, |d| d.opacity(0.5)).on_click(self.on(Cmd::ZoteroSince(Do::Take), cx)))))
    }

    /// A field as it is here and as it would be, one under the other, with a word when the person's own is at stake.
    fn field_change(&self, field: &Field) -> Div {
        let small = |text: String, color: Hsla| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(color).child(text);
        let said = |text: &str| if field.key == "status" { t(wisp_core::model::label(&wisp_core::model::PUBLICATION_STATUSES, text)).to_string() } else { text.to_string() };
        let (here, there) = glimpse(&said(&field.here), &said(&field.there), if field.edited { GLIMPSE_EDITED } else { GLIMPSE });
        let or_empty = |text: String| if text.is_empty() { t("（空）").to_string() } else { text };
        let line = |name: &'static str, text: String, color: Hsla| div().flex().gap(px(8.))
            .child(div().flex_none().w(text_px(54.)).child(small(name.to_string(), Theme::text_tertiary())))
            .child(div().flex_1().min_w_0().child(small(or_empty(text), color)));
        let warning = if field.joined { Some(t("两边都写过：勾选后，把 Zotero 里多出来的段落接在这里的笔记后面。")) } else if field.edited && !field.here.is_empty() { Some(t("这里的内容和导入时不一样：勾选后换成 Zotero 的。")) } else { None };
        div().flex().flex_col().min_w_0().gap(px(1.))
            .child(line(t("现在"), here, Theme::text_secondary()))
            .child(line(if field.joined { t("合并后") } else { "Zotero" }, there, Theme::text()))
            .when_some(warning, |d, warning| d.child(small(warning.to_string(), Theme::warning())))
    }

    /// The `zoterosince:` debug steps (`dev.rs`).
    #[cfg(debug_assertions)]
    pub(crate) fn dev_zotero_since(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        let words: Vec<&str> = arg.split(';').collect();
        let n = |at: usize| words.get(at).and_then(|word| word.parse::<usize>().ok()).unwrap_or(0);
        let what = match words[0] {
            "show" => Do::Show,
            "new" => Do::New(n(1)),
            "paper" => Do::Paper(n(1)),
            "field" => match self.lib.as_ref().and_then(|lib| lib.zotero_since.found.changed.get(n(1))).and_then(|changed| changed.keys().into_iter().find(|key| words.get(2) == Some(key))) { Some(key) => Do::Field(n(1), key), None => return },
            "take" => Do::Take,
            "ignore" => Do::Ignore,
            "askundo" => Do::AskUndo,
            "undo" => Do::Undo,
            _ => Do::Look,
        };
        self.run(Cmd::ZoteroSince(what), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::glimpse;

    #[test]
    fn a_long_text_is_shown_from_where_the_two_part() {
        assert_eq!(glimpse("Root atlas", "Root  atlas 2", 160), ("Root atlas".into(), "Root atlas 2".into()));
        let same = "a".repeat(300);
        let (here, there) = glimpse(&format!("{same}bc"), &format!("{same}{}", "d".repeat(400)), 160);
        assert_eq!(here, format!("…{}bc", "a".repeat(20)));
        assert_eq!(there, format!("…{}{}…", "a".repeat(20), "d".repeat(140)));
        // One end of the other: what is missing shows as nothing more.
        assert_eq!(glimpse(&same, &format!("{same} more"), 160).1, format!("…{} more", "a".repeat(20)));
        assert_eq!(glimpse("", "中文", 160), (String::new(), "中文".into()));
    }
}
