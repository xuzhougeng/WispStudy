//! 移到文献库: one paper or several marked ones of the library (or conversation) on show moved into another library,
//! chosen in a dialog (`Modal::MoveTo`, from the right-click menu). The engine's `Store::take_papers` does the moving;
//! the window stays where it is, so that papers can be moved one after another, with 打开 on the toast to go after
//! them (one paper: opened there as it was shown here, read when it was being read). A conversation left with no paper
//! and no question goes the way a removed conversation goes (its folder to `removed/`), and the window with its papers.
//!
//! 复制到文献库 is the same dialog (`copy`) and `Store::copy_papers`: the other library gets what a move brings, this one
//! keeps the papers as they were, and the window stays where it is, with 打开 on the toast.
//!
//! 从其他文献库复制文献 is the other way round (`ask_copy_in`, `copy_in`): a paper of another library, found in the
//! palette (`Workspace::find_to_copy`), copied into the library on show by the same `Store::copy_papers`. The dialog
//! says what the card of the tool `copy_papers` says, and one held here already is joined as that tool joins it
//! (`Held::Append`). The page stays as it is: it is how a paper comes in while a manuscript is written.
//!
//! Papers the library chosen holds already are read as it is chosen (`Store::held_papers`): the dialog names them and
//! asks what becomes of them, 追加 or 覆盖 (`Held`), 覆盖 being its first button. For a PDF read from outside the dialog is
//! 收进文献库 (shelve.rs), and 追加 the first: what is known of it may be its file's name, which is no title to write over one.

use crate::app::{Cmd, Modal, Tab, Talk, Workspace};
use crate::context::Nav;
use crate::i18n::t;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::store::Store;
use wisp_core::tools;
use wisp_core::transfer::Held;

/// The names of fields as a message lists them, each in the quotation marks of the message's language (the message
/// opens the first and closes the last).
fn field_names(names: &[String]) -> String {
    names.join(if crate::i18n::is_english() { "”, “" } else { "」「" })
}

/// What the toast says when the one paper taken was held there already.
pub(crate) fn joined_one(library: &str, held: Held) -> String {
    match held {
        Held::Append => tf!("「{}」里已有这篇：文件和标注并到了那一条上。", "“{}” already had this paper: its files and annotations were added to it.", library),
        Held::Overwrite => tf!("「{}」里已有这篇：已用这一篇覆盖。", "“{}” already had this paper: it was overwritten with this one.", library),
    }
}

/// What the toast says when every paper taken was held there already.
fn joined_all(library: &str, count: usize, held: Held) -> String {
    match held {
        Held::Append => tf!("「{}」里已有这 {} 篇：文件和标注并到了原有的条目上。", "“{}” already had these {} papers: their files and annotations were added to them.", library, count),
        Held::Overwrite => tf!("「{}」里已有这 {} 篇：已用这边的覆盖。", "“{}” already had these {} papers: they were overwritten with these.", library, count),
    }
}

fn brief(title: &str) -> String {
    let line = ui::one_line(title);
    if line.chars().count() <= 36 { return line }
    format!("{}…", line.chars().take(34).collect::<String>().trim_end())
}

impl Workspace {
    /// The libraries a paper of the open library can go to: every other one, not the conversations.
    pub(crate) fn move_targets(&self) -> Vec<LibraryInfo> {
        let here = self.lib.as_ref().map(|lib| lib.info.id.clone()).unwrap_or_default();
        self.settings.shelf(&self.libraries).into_iter().filter(|info| info.id != here).cloned().collect()
    }

    pub(crate) fn ask_move_papers(&mut self, papers: Vec<String>, copy: bool, window: &mut Window, cx: &mut Context<Self>) {
        if papers.is_empty() { return }
        // Copied, they can go to a library made for them (`derive.rs`): with no other library that is the dialog.
        if self.move_targets().is_empty() {
            return match self.lib.as_ref().filter(|lib| copy && !lib.info.draft).map(|lib| lib.info.id.clone()) {
                Some(here) => self.derive_do(crate::derive::Do::Ask(here, papers), window, cx),
                None => self.fail(t(if copy { "还没有别的文献库可以复制过去。" } else { "还没有别的文献库可以移过去。" }), cx),
            };
        }
        self.modal_error.clear();
        self.modal = Some(Modal::MoveTo { papers, to: None, copy, held: vec![] });
        cx.notify();
    }

    /// A library chosen in the dialog, and which of the papers it holds already, so that the dialog asks what becomes
    /// of them before anything is taken. One in its trash is said at once, as taking it would say it.
    pub(crate) fn choose_move_target(&mut self, id: String) {
        let Some(Modal::MoveTo { papers, copy, .. }) = &self.modal else { return };
        let found = match (self.libraries.iter().find(|info| info.id == id), self.lib.as_ref()) {
            (Some(target), Some(lib)) => Store::open(&target.dir).and_then(|store| store.held_papers(&lib.store, papers, *copy)),
            _ => Ok(vec![]),
        };
        self.modal_error.clear();
        let found = found.unwrap_or_else(|err| {
            self.modal_error = crate::i18n::phrase(&format!("{err:#}"));
            vec![]
        });
        if let Some(Modal::MoveTo { to, held, .. }) = self.modal.as_mut() { (*to, *held) = (Some(id), found) }
    }

    /// Enter with no library chosen: the only one offered is chosen (a second Enter moves), else the dialog says what it waits for.
    pub(crate) fn choose_only_move_target(&mut self, cx: &mut Context<Self>) {
        let mut offered = self.move_targets();
        match (offered.pop(), offered.is_empty()) {
            (Some(only), true) => self.choose_move_target(only.id),
            _ => self.modal_error = t("选一个文献库。").into(),
        }
        cx.notify();
    }

    /// Arrow keys and Enter in `Modal::MoveTo` walk the libraries offered.
    pub(crate) fn move_nav(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let targets = self.move_targets();
        let Some(Modal::MoveTo { to, .. }) = self.modal.as_ref() else { return false };
        if targets.is_empty() { return true }
        let at = to.as_deref().and_then(|id| targets.iter().position(|info| info.id == id));
        let last = targets.len() - 1;
        let next = match nav {
            Nav::Down => at.map_or(0, |at| (at + 1).min(last)),
            Nav::Up => at.map_or(last, |at| at.saturating_sub(1)),
            Nav::First => 0,
            Nav::Last => last,
            Nav::Open => {
                self.run(Cmd::SubmitModal, window, cx);
                return true;
            }
            _ => return true,
        };
        if at != Some(next) { self.choose_move_target(targets[next].id.clone()) }
        cx.notify();
        true
    }

    pub(crate) fn move_papers(&mut self, papers: Vec<String>, to: String, held: Held, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.libraries.iter().find(|info| info.id == to).cloned() else { return };
        // The one PDF read in a conversation of its own goes with the whole of it, and is read on there (shelve.rs).
        if self.shelving(&papers, false) && let Some(from) = self.lib.as_ref().map(|lib| lib.info.id.clone()) {
            if let Err(why) = self.shelve(&from, &to, held, window, cx) { self.modal_error = why }
            return;
        }
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.answering() { return self.modal_error = t("这次回答结束后再移。").into() }
        // Where their PDFs were read to is written first, so that it goes along.
        lib.keep_places(cx);
        let single = (papers.len() == 1).then(|| papers[0].as_str());
        let (reading, tab) = (single.is_some_and(|paper| lib.reading && lib.selected.as_deref() == Some(paper)), lib.tab);
        let taken = Store::open(&target.dir).and_then(|mut store| store.take_papers(&mut lib.store, &papers, held));
        let taken = match taken {
            Ok(taken) if !taken.is_empty() => taken,
            Ok(_) => return,
            Err(err) => return self.modal_error = crate::i18n::phrase(&format!("{err:#}")),
        };
        self.modal = None;
        let mut fields_left: Vec<String> = vec![];
        for field in taken.iter().flat_map(|t| &t.fields_left) {
            if !fields_left.contains(field) { fields_left.push(field.clone()) }
        }
        let from = lib.info.clone();
        // A conversation that held only these papers, where nothing was asked, has nothing left to go back to.
        let empty = from.draft && lib.store.list_papers().is_ok_and(|papers| papers.is_empty()) && lib.chat(Talk::Library).messages.is_empty() && lib.store.list_conversations("").is_ok_and(|kept| kept.iter().all(|c| c.questions == 0));
        // The window stays where it is, so that papers can be moved one after another, and 打开 on the toast goes after
        // them: to the one paper as it was shown here, or to the library. A conversation the move emptied is gone, and
        // the window goes with its papers.
        let open = match taken.as_slice() {
            [only] => Cmd::OpenMoved(to.clone(), only.paper.clone(), tab, reading),
            _ => Cmd::OpenLibrary(to.clone()),
        };
        // Read in the reading window as well, they are no longer this library's there (`reading.rs`).
        for paper in &papers { self.close_tab(&from.id, paper, cx) }
        if empty {
            self.close_library(cx);
            if let Err(err) = libraries::remove(&self.root, &from) { self.fail(format!("{err:#}"), cx) }
            self.libraries = libraries::list(&self.root);
            self.run(open.clone(), window, cx);
        } else {
            self.came_into(&to, cx);
            self.change(cx, |_| Ok(()));
            // The paper read has left: the list is shown, and the next paper opened is not read for it.
            if reading && let Some(lib) = self.lib.as_mut() { lib.reading = false }
            self.libraries = libraries::list(&self.root);
            window.focus(&self.focus);
        }
        let count = taken.len();
        let joined = taken.iter().filter(|t| t.joined).count();
        let mut said = if count == 1 {
            if joined == 1 { joined_one(&target.name, held) } else { tf!("已移到「{}」。", "Moved to “{}”.", target.name) }
        } else if joined == 0 {
            tn!("已把 {n} 篇文献移到「{}」。", "Moved {n} to “{}”.", count, "paper", target.name)
        } else if joined == count {
            joined_all(&target.name, count, held)
        } else if held == Held::Overwrite {
            tf!("已把 {} 篇文献移到「{}」，其中 {} 篇覆盖了已有的条目。", "Moved {} papers to “{}” ({} overwrote existing entries).", count, target.name, joined)
        } else {
            tf!("已把 {} 篇文献移到「{}」，其中 {} 篇并到了已有的条目上。", "Moved {} papers to “{}” ({} merged with existing entries).", count, target.name, joined)
        };
        if !empty {
            said += &if count == 1 { tf!("原来的那条在本库的回收站里。", " The original is in this library's trash.") } else { tf!("原来的条目在本库的回收站里。", " The originals are in this library's trash.") };
        }
        if !fields_left.is_empty() {
            said += &tf!("「{}」没有词条「{}」，内容没有带过来。", " “{}” has no field “{}”; its values were not brought.", target.name, field_names(&fields_left));
        }
        if empty { self.say(said, cx) } else { self.say_with(said, t("打开"), open, cx) }
    }

    /// The library a paper was moved to, opened on that paper at the tab it was shown at, read when it was being read
    /// (`Cmd::OpenMoved`). One that has left that library since leaves the library opened at its list.
    pub(crate) fn open_moved(&mut self, library: &str, paper: &str, tab: Tab, reading: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open_library(library, window, cx);
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != library || lib.paper(paper).is_none()) { return }
        self.select(Some(paper.to_string()), window, cx);
        self.run(Cmd::SetTab(tab), window, cx);
        if let Some(lib) = self.lib.as_mut() { lib.reading = reading }
    }

    /// 复制到文献库: the papers copied into `to`. Nothing here changes, so the window stays where it is, and the toast
    /// opens the other library.
    pub(crate) fn copy_papers(&mut self, papers: Vec<String>, to: String, held: Held, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.libraries.iter().find(|info| info.id == to).cloned() else { return };
        let Some(lib) = self.lib.as_mut() else { return };
        // Where their PDFs were read to is written first, so that it goes along.
        lib.keep_places(cx);
        let taken = Store::open(&target.dir).and_then(|mut store| store.copy_papers(&lib.store, &papers, held));
        let taken = match taken {
            Ok(taken) if !taken.is_empty() => taken,
            Ok(_) => return,
            Err(err) => return self.modal_error = crate::i18n::phrase(&format!("{err:#}")),
        };
        self.modal = None;
        // Where the library is held it reads what came in, as for a move.
        self.came_into(&to, cx);
        self.libraries = libraries::list(&self.root);
        window.focus(&self.focus);
        let mut fields_left: Vec<String> = vec![];
        for field in taken.iter().flat_map(|t| &t.fields_left) {
            if !fields_left.contains(field) { fields_left.push(field.clone()) }
        }
        let count = taken.len();
        let joined = taken.iter().filter(|t| t.joined).count();
        let mut said = if joined == count {
            if count == 1 { joined_one(&target.name, held) } else { joined_all(&target.name, count, held) }
        } else if joined == 0 {
            if count == 1 { tf!("已复制到「{}」。", "Copied to “{}”.", target.name) } else { tn!("已把 {n} 篇文献复制到「{}」。", "Copied {n} to “{}”.", count, "paper", target.name) }
        } else if held == Held::Overwrite {
            tf!("已把 {} 篇文献复制到「{}」，其中 {} 篇覆盖了已有的条目。", "Copied {} papers to “{}” ({} overwrote existing entries).", count, target.name, joined)
        } else {
            tf!("已把 {} 篇文献复制到「{}」，其中 {} 篇并到了已有的条目上。", "Copied {} papers to “{}” ({} merged with existing entries).", count, target.name, joined)
        };
        if !fields_left.is_empty() {
            said += &tf!("「{}」没有词条「{}」，内容没有带过来。", " “{}” has no field “{}”; its values were not brought.", target.name, field_names(&fields_left));
        }
        self.say_with(said, t("打开"), Cmd::OpenLibrary(to), cx);
    }

    /// 从其他文献库复制文献: the paper `paper` of the library `from`, asked about before it comes. What is asked is
    /// what the card of the tool `copy_papers` asks (`tools::preview_call`): from where, with what, the paper by who,
    /// when and its title, and whether it is here already. One in this library's trash is said instead.
    pub(crate) fn ask_copy_in(&mut self, from: String, paper: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref().filter(|lib| !lib.info.draft) else { return };
        let lines = match tools::preview_call(&lib.store, tools::COPY, &serde_json::json!({"from": from, "papers": [paper]})) {
            Ok(lines) => lines,
            Err(why) => return self.fail(crate::i18n::phrase(&why), cx),
        };
        let message = lines.iter().map(|line| crate::i18n::phrase(line)).collect::<Vec<_>>().join("\n");
        self.modal_error.clear();
        self.modal = Some(Modal::Confirm { title: t("从其他文献库复制").into(), message, action: t("复制过来").into(), cmd: Cmd::CopyIn(from, paper) });
        cx.notify();
    }

    /// The paper copied into the library on show: its record with PDF, attachments, annotations and notes, the other
    /// library only read (another window may have it: nothing of it changes). The library reads what came
    /// (`Workspace::change`), so the paper is in its list and 写作 cites it at once; the page stays, and the toast
    /// opens the paper beside it.
    pub(crate) fn copy_in(&mut self, from: String, paper: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.libraries.iter().find(|info| info.id == from).cloned() else { return };
        let Some(lib) = self.lib.as_mut().filter(|lib| !lib.info.draft) else { return };
        let taken = Store::open(&source.dir).and_then(|there| lib.store.copy_papers(&there, &[paper], Held::Append));
        let taken = match taken.map(|mut taken| taken.pop()) {
            Ok(Some(taken)) => taken,
            Ok(None) => return,
            Err(err) => return self.modal_error = crate::i18n::phrase(&format!("{err:#}")),
        };
        self.modal = None;
        if !self.change(cx, |_| Ok(())) { return }
        self.libraries = libraries::list(&self.root);
        window.focus(&self.focus);
        let title = self.lib.as_ref().and_then(|lib| lib.paper(&taken.paper)).map(|paper| brief(&paper.title)).unwrap_or_default();
        let mut said = if taken.joined {
            tf!("这里已有「{}」：「{}」里那一篇的文件、标注和笔记并到了它上面。", "“{}” was here already: the files, annotations and notes of the one in “{}” were added to it.", title, source.name)
        } else {
            tf!("已从「{}」复制过来：「{}」。", "Copied from “{}”: “{}”.", source.name, title)
        };
        if !taken.fields_left.is_empty() {
            said += &tf!("这个文献库没有词条「{}」，内容没有带过来。", " This library has no field “{}”; its values were not brought.", field_names(&taken.fields_left));
        }
        self.say_with(said, t("打开"), Cmd::OpenImported(taken.paper), cx);
    }

    pub(crate) fn render_move_dialog(&self, cx: &mut Context<Self>) -> Option<Div> {
        let Some(Modal::MoveTo { papers, to, copy, held }) = &self.modal else { return None };
        let titles: Vec<&str> = papers.iter().filter_map(|id| self.lib.as_ref()?.paper(id)).map(|p| p.title.as_str()).collect();
        let what = match titles.as_slice() {
            [one] => one.to_string(),
            [first, ..] => tn!("「{}」等 {n} 篇文献", "“{}” ({n} in all)", titles.len(), "paper", brief(first)),
            [] => String::new(),
        };
        let draft = self.lib.as_ref().is_some_and(|lib| lib.info.draft);
        let rows: Vec<Stateful<Div>> = self.move_targets().into_iter().enumerate().map(|(i, info)| {
            let chosen = to.as_deref() == Some(info.id.as_str());
            let accent = theme::accent_of(&info.color);
            div()
                .id(("move-to", i))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(8.))
                .cursor_pointer()
                .when(chosen, |d| d.bg(accent.soft()))
                .when(!chosen, |d| d.hover(|s| s.bg(Theme::hover())))
                .child(div().flex_none().size(px(10.)).rounded_full().bg(accent.strong()))
                .child(div().flex_1().min_w_0().font_weight(if chosen { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).child(ui::one_line(&info.name)))
                .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tn!("{n} 篇", "{n}", info.paper_count, "paper")))
                .on_click(self.on(Cmd::ChooseMoveTarget(info.id.clone()), cx))
        }).collect();
        let shelving = self.shelving(papers, *copy);
        // 复制到文献库 has one more place to go: a library made for these papers out of this one (`derive.rs`).
        let new_library = self.lib.as_ref().filter(|lib| *copy && !shelving && !lib.info.draft).map(|lib| {
            div().id("move-to-new").flex().flex_none().items_center().gap(px(10.)).px(px(10.)).py(px(7.)).rounded(px(8.)).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .child(div().flex().flex_none().items_center().justify_center().size(px(10.)).child(ui::icon("plus", 12., Theme::text_secondary())))
                .child(div().flex_1().min_w_0().text_color(Theme::text_secondary()).child(t("新建文献库…")))
                .on_click(self.on(Cmd::Derive(crate::derive::Do::Ask(lib.info.id.clone(), papers.clone())), cx))
        });
        let note = match (papers.len() > 1, draft, *copy) {
            _ if shelving => t("PDF、标注、读到的位置和提问都一起过去，收好后接着读。"),
            (false, true, false) => t("PDF、标注、读到的位置和关于它的对话都一起过去；这段对话里不再有它。"),
            (false, false, false) => t("PDF、标注、读到的位置和关于它的对话都一起过去，在那边直接算作纳入；原来的那条留在本库的回收站里。"),
            (true, true, false) => t("PDF、标注、读到的位置和各自的对话都一起过去；这段对话里不再有它们。"),
            (true, false, false) => t("PDF、标注、读到的位置和各自的对话都一起过去，在那边直接算作纳入；原来的条目留在本库的回收站里。"),
            (false, true, true) => t("PDF、标注、读到的位置和关于它的对话都复制一份过去；这段对话里仍然有它。"),
            (false, false, true) => t("PDF、标注、读到的位置和关于它的对话都复制一份过去，在那边直接算作纳入；这里的这条不变。"),
            (true, true, true) => t("PDF、标注、读到的位置和各自的对话都复制一份过去；这段对话里仍然有它们。"),
            (true, false, true) => t("PDF、标注、读到的位置和各自的对话都复制一份过去，在那边直接算作纳入；这里的条目不变。"),
        };
        // Papers the library chosen holds already: named, and what 追加 and 覆盖 do with them.
        let target = to.as_deref().and_then(|id| self.libraries.iter().find(|info| info.id == id));
        let held_note = target.filter(|_| !held.is_empty()).map(|target| {
            let english = crate::i18n::is_english();
            let named: Vec<String> = held.iter().filter_map(|id| self.lib.as_ref()?.paper(id)).map(|p| if english { format!("“{}”", brief(&p.title)) } else { format!("「{}」", brief(&p.title)) }).collect();
            let and = if english { ", " } else { "、" };
            let which = if papers.len() == 1 {
                tf!("「{}」里已有这篇。", "“{}” already has this paper.", target.name)
            } else if named.len() <= 3 {
                tf!("「{}」里已有其中 {} 篇：{}。", "“{}” already has {} of them: {}.", target.name, held.len(), named.join(and))
            } else {
                tf!("「{}」里已有其中 {} 篇：{}等。", "“{}” already has {} of them: {} and others.", target.name, held.len(), named[..3].join(and))
            };
            div().flex().flex_col().gap(px(4.)).text_size(text_px(12.)).line_height(text_px(18.))
                .child(div().text_color(Theme::warning()).font_weight(FontWeight::MEDIUM).child(which))
                .child(div().text_color(Theme::text_secondary()).child(t("追加：那边已有的都保留，这边的标签、笔记、PDF 和标注加上去，空着的信息补上。")))
                .child(div().text_color(Theme::text_secondary()).child(t("覆盖：两边都有的以这边为准，包括题目等信息、笔记、标签、阅读状态和标注；那边独有的保留，收录状态不变。")))
        });
        // The other way than the first button's.
        let way = if shelving { Held::Overwrite } else { Held::Append };
        let second = to.clone().filter(|_| !held.is_empty()).map(|to| if *copy { Cmd::CopyPapers(papers.clone(), to, way) } else { Cmd::MovePapers(papers.clone(), to, way) });
        let first = match (held.is_empty(), shelving) {
            (true, true) => "收进去",
            (true, false) if *copy => "复制过去",
            (true, false) => "移过去",
            (false, true) => "追加",
            (false, false) => "覆盖",
        };
        Some(
            ui::dialog(460.)
                .child(ui::dialog_title(t(if *copy { "复制到文献库" } else if shelving { "收进文献库" } else { "移到文献库" })))
                .child(
                    div().id("modal-body").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(10.)).px(px(20.)).py(px(8.))
                        .child(div().font_weight(FontWeight::MEDIUM).line_height(text_px(21.)).child(what))
                        .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(note))
                        .child(div().flex().flex_col().gap(px(2.)).children(rows).children(new_library))
                        .when_some(held_note, |d, note| d.child(note))
                        .child(ui::error_line(&self.modal_error)),
                )
                .child(
                    div().flex().flex_none().justify_end().gap(px(8.)).px(px(20.)).py(px(14.))
                        .child(ui::secondary_button("modal-cancel", t("取消")).on_click(self.on(Cmd::CloseModal, cx)))
                        .when_some(second, |d, cmd| d.child(ui::secondary_button("modal-second", t(if shelving { "覆盖" } else { "追加" })).on_click(self.on(cmd, cx))))
                        .child(ui::primary_button("modal-ok", t(first).to_string()).when(to.is_none(), |d| d.opacity(0.4)).when(to.is_some(), |d| d.on_click(self.on(Cmd::SubmitModal, cx)))),
                ),
        )
    }
}
