//! 筛选记录 in the window: every decision and every confirmation made on
//! 筛选 is written with its record (`wisp_core::screening_record`), so it can
//! be taken back later, not only while the page is open. The last step of
//! this visit to the page goes back with Z or ⌘Z / Ctrl+Z (`screen_undo`);
//! any write, older ones too, from its own dialog, which a row of the
//! record's menu under the goal (`MenuKind::ScreenRecord`) opens. Either way
//! a paper decided otherwise since keeps that decision. The dialog shows the
//! goal the write was made under and how the library stood before and after
//! it, and leads on from there: every paper screened again under that goal
//! (`Workspace::screen_again`), or the library gone back to how it stood
//! then, as a version of it (`return_to_screening`). Going back is a write
//! like any other, so the writes after the one gone back to can be gone to
//! again.

use crate::app::{Cmd, MenuItem, MenuKind, Modal, Page, ScreenMode, Workspace};
use crate::i18n::{label, t};
use crate::screen_confirm::breakdown;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::model::{Paper, SCREENINGS};
use wisp_core::screening::{Before, tally};
use wisp_core::screening_record::{Decision, KINDS, ScreeningMoment, ScreeningWrite};
use wisp_core::time;

/// The writes the record's menu lists, the latest first; it scrolls past sixteen.
const LISTED: usize = 100;

/// A step of this visit to 筛选 that Z and ⌘Z take back, the last one first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A decision, gone into this write: taking it back takes the write's last decision back.
    Decision(i64),
    /// A confirmation, taken back whole.
    Confirmation(i64),
}

impl Step {
    pub fn write(self) -> i64 {
        match self {
            Step::Decision(id) | Step::Confirmation(id) => id,
        }
    }
}

/// A decision on a paper as it is now.
pub(crate) fn decision(paper: &Paper, status: &str, reason: &str) -> Decision {
    Decision { before: Before::of(paper), status: status.to_string(), reason: reason.to_string(), reviewed_at: if status == "pending" { String::new() } else { time::now_iso() } }
}

/// The name of the face of 筛选 a write was made on.
fn kind_name(kind: &str) -> &str {
    label(&KINDS, kind)
}

/// A write as one line: when, on which face, and what it made of its papers; one that went back says to which.
fn described(write: &ScreeningWrite) -> String {
    let what = if write.back_to.is_empty() { breakdown(&write.counts) } else { tf!("回到 {}", "back to {}", time::short_time(&write.back_to)) };
    format!("{} · {} · {what}", time::short_time(&write.made_at), kind_name(&write.kind))
}

/// A write of the record as its dialog shows it, read when the dialog opens.
pub struct Version {
    pub write: ScreeningWrite,
    pub moment: ScreeningMoment,
}

impl Workspace {
    /// Write a decision made on 筛选, with its record: onto the write of this round of 逐篇, or of this visit to the queue.
    pub(crate) fn record_decision(&mut self, decision: Decision, cx: &mut Context<Self>) -> bool {
        let Some(lib) = self.lib.as_ref() else { return false };
        let kind = match lib.screen.mode {
            ScreenMode::Single => "round",
            ScreenMode::Titles => "titles",
            _ => "queue",
        };
        let (open, criteria) = (lib.screen.open, lib.info.criteria.clone());
        let mut written = None;
        if !self.change(cx, |lib| {
            written = Some(lib.store.record_screenings(open, kind, &criteria, &[decision])?);
            Ok(())
        }) { return false }
        if let (Some(lib), Some(id)) = (self.lib.as_mut(), written) {
            lib.screen.open = Some(id);
            lib.screen.steps.push(Step::Decision(id));
        }
        true
    }

    /// Write what 确认 confirms, as a write of its own. The write, or none when nothing was written.
    pub(crate) fn record_confirmation(&mut self, decisions: Vec<Decision>, cx: &mut Context<Self>) -> Option<i64> {
        let criteria = self.lib.as_ref()?.info.criteria.clone();
        let mut written = None;
        if !self.change(cx, |lib| {
            written = Some(lib.store.record_screenings(None, "confirm", &criteria, &decisions)?);
            Ok(())
        }) { return None }
        let id = written?;
        self.lib.as_mut()?.screen.steps.push(Step::Confirmation(id));
        Some(id)
    }

    /// Z, ⌘Z / Ctrl+Z and 撤销上一个判断: the last step of this visit to 筛选
    /// taken back. A decision shows its paper again; a confirmation goes back whole.
    pub(crate) fn screen_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(step) = lib.screen.steps.pop() else { return self.say(t("这次在筛选页上还没有可撤销的判断；更早的筛选在「筛选记录」里撤销。"), cx) };
        let id = match step {
            Step::Confirmation(id) => return self.undo_screening(id, cx),
            Step::Decision(id) => id,
        };
        let mut taken = None;
        if !self.change(cx, |lib| {
            taken = lib.store.take_back_screening(id)?;
            Ok(())
        }) { return }
        // Nothing of it left to take back: the step before is the one meant.
        let Some((decision, back)) = taken else { return self.screen_undo(window, cx) };
        let id = decision.paper_id().to_string();
        if back { self.say(tf!("已撤销：回到「{}」。", "Undone: back to “{}”.", label(&SCREENINGS, &decision.before.screening)), cx) } else { self.say(t("这一篇之后又改过判断，保持现在的样子。"), cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        match lib.screen.mode {
            ScreenMode::Single => {
                lib.screen.round.show(&id);
                self.round_moved(window, cx);
            }
            ScreenMode::Batch => self.select(Some(id), window, cx),
            ScreenMode::Titles => {
                if let Some(lib) = self.lib.as_mut() { lib.screen.titles.cursor = Some(id.clone()) }
                if self.lib.as_ref().is_some_and(|lib| lib.selected.is_some()) { self.select(Some(id), window, cx) }
            }
            ScreenMode::Confirm | ScreenMode::Learn => {}
        }
    }

    /// ⌘Z / Ctrl+Z where no text field, PDF or mind map has the keyboard: on 筛选 what Z does; anywhere else it goes on.
    pub(crate) fn undo_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pdf_mode_shown() && self.modal.is_none() { return self.run(crate::app::Cmd::PdfMode(crate::pdf_mode::Do::Undo), window, cx) }
        if self.audit_has_page() && self.modal.is_none() { return self.audit_key("undo", window, cx) }
        if self.lib.as_ref().is_some_and(|lib| lib.page == Page::Screen) { self.screen_key("z", window, cx) } else if !self.step_book_marks(true, cx) { cx.propagate() }
    }

    /// Whether 撤销上一个判断 has a decision to take back: the last step of this visit is one.
    pub(crate) fn screen_can_undo(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| matches!(lib.screen.steps.last(), Some(Step::Decision(_))))
    }

    /// A write of the record taken back, all of it: from its menu after asking, or the confirmation just written.
    pub(crate) fn undo_screening(&mut self, id: i64, cx: &mut Context<Self>) {
        let mut counted = (0, 0);
        let mut goal = None;
        if !self.change(cx, |lib| {
            // One that went back to an earlier write took that one's goal: the goal comes back with the papers, unless it was changed since.
            goal = lib.store.screening_writes()?.into_iter().find(|write| write.id == id && !write.back_to.is_empty() && write.criteria == lib.info.criteria.trim()).map(|write| write.was_criteria);
            counted = lib.store.undo_screening_write(id)?;
            Ok(())
        }) { return }
        if let Some(goal) = goal { self.criteria_set(&goal, cx); }
        if let Some(lib) = self.lib.as_mut() {
            let screen = &mut lib.screen;
            screen.steps.retain(|step| step.write() != id);
            if screen.open == Some(id) { screen.open = None }
            if screen.confirmed.as_ref().is_some_and(|confirmed| confirmed.write == id) { screen.confirmed = None }
        }
        let (back, stayed) = counted;
        self.say(if stayed == 0 { tf!("已撤销：{back} 篇回到这次之前的判断。", "Undone: {back} papers are back to their decisions before it.") } else { tf!("已撤销：{back} 篇回到这次之前的判断；{stayed} 篇之后又改过，保持现在的样子。", "Undone: {back} papers are back to their decisions before it; {stayed} decided again since stay as they are.") }, cx);
    }

    /// A write of the record in a dialog of its own: its goal, what became of the library, and where to go from it.
    pub(crate) fn show_screening(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let read = lib.store.screening_writes().and_then(|writes| match writes.into_iter().find(|write| write.id == id) {
            Some(write) => Ok(Some(Version { write, moment: lib.store.screening_moment(id)? })),
            None => Ok(None),
        });
        match read {
            Ok(Some(version)) => {
                self.modal_error.clear();
                self.modal = Some(Modal::Screening(Box::new(version)));
                cx.notify();
            }
            Ok(None) => self.say(t("筛选记录里没有这一次。"), cx),
            Err(err) => self.fail(format!("{err:#}"), cx),
        }
    }

    /// 恢复到这次的结果: the papers decided otherwise since as they were after this write, and its goal with them, so
    /// screening goes on from there. One step of this visit, which Z takes back whole.
    pub(crate) fn return_to_screening(&mut self, id: i64, cx: &mut Context<Self>) {
        let mut done = None;
        if !self.change(cx, |lib| {
            let goal = lib.info.criteria.clone();
            if let Some((write, papers)) = lib.store.return_to_screening(id, &goal)? {
                done = lib.store.screening_writes()?.into_iter().find(|w| w.id == write).map(|w| (w, papers));
            }
            Ok(())
        }) { return }
        let Some((write, papers)) = done else { return self.say(t("现在就是这次的结果，没有要恢复的。"), cx) };
        if let Some(lib) = self.lib.as_mut() {
            lib.screen.steps.push(Step::Confirmation(write.id));
            // What is decided from here on is another write, and what 确认 last wrote is no longer how things stand.
            (lib.screen.open, lib.screen.confirmed) = (None, None);
        }
        if !self.criteria_set(&write.criteria, cx) { return }
        self.say(tn!("已回到 {} 的结果：{n} 篇改了收录状态。按 Z 撤销。", "Back to the results of {}: {n} changed. Press Z to undo.", papers, "paper", time::short_time(&write.back_to)), cx);
    }

    /// 筛选记录 as a menu: the latest writes, each with what became of it. The last that stands is where the library
    /// is, while nothing was decided past it.
    pub(crate) fn screen_record_menu(&self) -> Vec<MenuItem> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let writes = lib.store.screening_writes().unwrap_or_default();
        let here = writes.iter().find(|write| !write.undone()).map(|write| write.id).filter(|id| lib.store.screening_moment(*id).is_ok_and(|moment| moment.changes.is_empty()));
        writes.iter().take(LISTED).map(|write| {
            let note = if write.undone() { Some(t("已撤销")) } else if here == Some(write.id) { Some(t("现在在这里")) } else { None };
            MenuItem { label: described(write).into(), checked: here == Some(write.id), note: note.map(Into::into), cmd: Cmd::ShowScreening(write.id) }
        }).collect()
    }

    /// The dialog of a write (`Modal::Screening`).
    pub(crate) fn render_screening_dialog(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (Some(Modal::Screening(version)), Some(lib)) = (self.modal.as_ref(), self.lib.as_ref()) else { return None };
        let Version { write, moment } = version.as_ref();
        let faint = |text: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(text);

        // The goal in full, to read and to copy.
        let current = write.criteria.trim() == lib.info.criteria.trim();
        let goal = div().flex().flex_col().flex_none().gap(px(6.))
            .child(div().flex().items_center().gap(px(8.)).child(ui::caption(t("筛选目标")))
                .child(div().flex_1().min_w_0().truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(if current { t("和现在的目标相同") } else { t("和现在的目标不同") }))
                .when(!write.criteria.is_empty(), |d| d.child(ui::icon_action("screening-goal-copy", "copy", Theme::text_tertiary(), t("复制筛选目标")).on_click(self.on(Cmd::CopyText(write.criteria.clone()), cx)))))
            .child(div().id("screening-goal").max_h(px(190.)).overflow_y_scroll().px(px(12.)).py(px(10.)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken())
                .child(if write.criteria.is_empty() { faint(t("当时没有写筛选目标，按文献库的主题判断。").into()) } else { self.selectable("screening-goal-text", write.criteria.clone(), cx).text_size(text_px(13.)).line_height(text_px(21.)) }));

        // The library before and after it, and now: the statuses it moved stand out.
        let now = tally(lib.screenable().map(|p| p.screening.as_str()));
        let cell = |text: String| div().flex_none().w(text_px(84.)).text_right().child(text);
        let head = div().flex().items_center().py(px(4.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(div().flex_1().min_w_0()).child(cell(t("这次之前").into())).child(cell(t("这次之后").into())).child(cell(t("现在").into()));
        let rows = SCREENINGS.iter().enumerate().map(|(n, (_, name))| {
            let (before, after) = (moment.before[n], moment.after[n]);
            div().flex().items_center().py(px(5.)).border_t_1().border_color(Theme::line()).text_size(text_px(13.))
                .child(div().flex_1().min_w_0().child(t(name)))
                .child(cell(before.to_string()).text_color(Theme::text_secondary()))
                .child(cell(after.to_string()).when(before != after, |d| d.font_weight(FontWeight::SEMIBOLD)))
                .child(cell(now[n].to_string()).text_color(Theme::text_secondary()))
        });
        let what = if write.back_to.is_empty() { tn!("这一次判断了 {n} 篇：{}。", "{n} decided: {}.", write.papers(), "paper", breakdown(&write.counts)) } else { tn!("回到 {} 的结果，{n} 篇改了收录状态：{}。", "Went back to the results of {}; {n} changed: {}.", write.papers(), "paper", time::short_time(&write.back_to), breakdown(&write.counts)) };
        let numbers = div().flex().flex_col().flex_none().gap(px(4.)).child(ui::caption(t("数量变化"))).child(div().text_size(text_px(13.)).line_height(text_px(20.)).text_color(Theme::text_secondary()).child(what)).child(div().flex().flex_col().child(head).children(rows));

        // Where to go from here: each with what it does, and why not where it cannot be done.
        let step = |title: &str, text: String, button: Option<Stateful<Div>>| {
            div().flex().items_center().gap(px(14.)).py(px(9.)).border_t_1().border_color(Theme::line())
                .child(div().flex().flex_col().flex_1().min_w_0().gap(px(2.)).child(div().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).child(title.to_string())).child(faint(text)))
                .children(button)
        };
        let changes = moment.changes.len();
        let back = if changes == 0 { step(t("恢复到这次的结果"), t("现在就是这次的结果。").into(), None) } else {
            step(
                t("恢复到这次的结果"),
                tn!("{n} 篇的收录状态回到这次之后的样子，筛选目标也换回这一段，从这里接着筛。之后的记录都留着，随时可以再恢复到它们。", "{n} back to the status after this screening, with its criteria, to go on from there. Later entries stay, and you can return to any of them.", changes, "paper"),
                Some(ui::primary_button("screening-return", t("恢复")).on_click(self.on(Cmd::ReturnToScreening(write.id), cx))),
            )
        };
        let all = lib.screenable().count();
        let again = if lib.screen.running() { step(t("用这个目标重新筛选"), t("助手正在阅读，等它读完或停止之后再重新筛选。").into(), None) } else {
            step(
                t("用这个目标重新筛选"),
                t("助手按这个目标把全部文献重新读一遍，判断过的也读，用量按篇数计。你的判断不会被改动；它看法不同的回到队列，由你确认。").into(),
                Some(if !self.screen_configured() { self.screen_setup_button(cx) } else { ui::secondary_button("screening-again", tn!("重新筛选 {n} 篇", "Screen {n}", all, "paper")).on_click(self.on(Cmd::ScreenAgain(write.criteria.clone()), cx)) }),
            )
        };
        let undo = if write.undone() { step(t("撤销这一次"), tf!("{} 已经撤销过了。", "Undone at {}.", time::short_time(&write.undone_at)), None) } else if write.standing == 0 { step(t("撤销这一次"), t("这一次判断的文献之后都又改过，撤销它不会改变什么。").into(), None) } else {
            let stayed = write.papers() - write.standing;
            let mut text = tn!("只把这次判断的 {n} 篇放回之前的判断，别的不动。", "Only the {n} it decided go back to what they were before; nothing else changes.", write.standing, "paper");
            // One that went back took another goal along, which comes back too.
            if !write.back_to.is_empty() && current && write.was_criteria != write.criteria { text = tn!("这次恢复的 {n} 篇放回之前的判断，筛选目标也换回之前的。", "{n} it restored go back to what they were before, and so do the criteria.", write.standing, "paper") }
            if stayed > 0 { text.push_str(&tf!("另有 {stayed} 篇之后又改过，保持现在的样子。", " {stayed} decided again since stay as they are.")) }
            step(t("撤销这一次"), text, Some(ui::secondary_button("screening-undo", t("撤销")).on_click(self.on(Cmd::UndoScreening(write.id), cx))))
        };

        Some(
            ui::dialog(600.)
                .child(ui::dialog_title(format!("{} · {}", time::short_time(&write.made_at), kind_name(&write.kind))))
                .child(div().id("screening-body").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(14.)).px(px(20.)).py(px(8.)).child(goal).child(numbers).child(div().flex().flex_col().flex_none().child(back).child(again).child(undo)))
                .child(div().flex().flex_none().justify_end().px(px(20.)).py(px(14.)).child(ui::secondary_button("screening-close", crate::i18n::tc("dialog.close", "关闭")).on_click(self.on(Cmd::CloseModal, cx)))),
        )
    }

    /// The button that opens 筛选记录, once there is a record.
    pub(crate) fn render_record_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.lib.as_ref().filter(|lib| lib.screen_record)?;
        Some(ui::ghost_button("screen-record", Some("history"), Some(t("筛选记录").into())).h(text_px(22.)).text_size(text_px(12.)).on_click(self.on_menu(MenuKind::ScreenRecord, cx)))
    }
}
