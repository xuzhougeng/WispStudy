//! 数出来的习惯 in the window (`wisp_core::habit`): what the person keeps doing on 写作's card of versions, counted
//! with no model, and the one question each count brings, put quietly on that card (no dialog, nothing stops):
//!
//! - which of the three versions of 换个说法 and 译成… is taken: every version taken from a card of three is
//!   counted (`VersionHabit::pick`, in the settings); once a kind is the habit, the next card of three asks whether to
//!   list it first. Taken, the order goes into the settings and every later card lists that kind first
//!   (`versions::ordered`); 设置 › 记忆 shows it and puts the order back.
//! - the requirement for this once typed under the card: each new one typed for a manuscript is counted
//!   (`Store::count_ask`); the third time the same one is typed, the card it brings asks whether to make it a line of
//!   the manuscript's requirement, and shows the requirement as it will read.
//!
//! The question about the order is marked put once it was on a card that was answered (the versions were there to
//! see) and the person did anything with the card; the one about a requirement when it is counted. Neither is put
//! again.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::settings::{group, note, row};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::*;
use wisp_core::versions::Kind;

/// What the questions of the count can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The answer to the question about listing a kind of version first.
    Order(bool),
    /// The answer to the question about making a requirement typed again and again the manuscript's.
    Requirement(bool),
    /// 设置 › 记忆: the versions back in the order the answer has them.
    Unorder,
}

/// A question a count brought, on a card of versions.
#[derive(Clone, Debug, PartialEq)]
pub enum Asking {
    Order(Kind),
    Requirement(String),
}

impl Workspace {
    /// A card of versions was just made (`assist_send`): the order chosen goes with it, and a question it brings.
    /// `typed` is the requirement for this once a count just brought to its question, if any: that one comes first.
    pub(crate) fn habit_attend(&mut self, typed: Option<String>, cx: &mut Context<Self>) {
        let first = self.settings.version_habit.first();
        let due = self.settings.version_habit.due();
        let Some(card) = self.lib.as_mut().and_then(|lib| lib.writing.assist.card.as_mut()).filter(|card| card.assist.versions()) else { return };
        card.first = first;
        // A comparison has a version a model, of no kind: no question about kinds.
        card.asking = match typed {
            Some(typed) => Some(Asking::Requirement(typed)),
            None if card.compare.is_none() => due.map(Asking::Order),
            None => None,
        };
        cx.notify();
    }

    /// A new requirement for this once typed under a card of versions, which is about to be asked again with it:
    /// counted for the manuscript on show. The requirement, when this typing brought it to its question.
    pub(crate) fn habit_typed(&mut self, typed: &str) -> Option<String> {
        let lib = self.lib.as_mut()?;
        let previous = lib.writing.assist.card.as_ref().map(|card| card.once.clone()).unwrap_or_default();
        // The same requirement asked again on the same card is the one typing, not another.
        if typed.trim().is_empty() || typed.trim() == previous.trim() { return None }
        let manuscript = lib.writing.current()?;
        let (id, requirement) = (manuscript.id.clone(), manuscript.requirement.clone());
        lib.store.count_ask(&id, typed, &requirement).ok().flatten()
    }

    /// A version of `kind` taken from a card of three: counted. And the card's question about the order, which was
    /// there to see, is put now whatever the person did.
    pub(crate) fn habit_used(&mut self, kind: Option<Kind>, cx: &mut Context<Self>) {
        let asked = self.lib.as_ref().and_then(|lib| lib.writing.assist.card.as_ref()).is_some_and(|card| !card.busy && matches!(card.asking, Some(Asking::Order(_))));
        if kind.is_none() && !asked { return }
        if let Some(kind) = kind { self.settings.version_habit.pick(kind) }
        if asked { self.settings.version_habit.asked = true }
        self.save_settings(cx);
    }

    pub(crate) fn habit_do(&mut self, what: Do, cx: &mut Context<Self>) {
        let asking = self.lib.as_mut().and_then(|lib| lib.writing.assist.card.as_mut()).and_then(|card| card.asking.take());
        match (what, asking) {
            (Do::Order(yes), Some(Asking::Order(kind))) => {
                self.settings.version_habit.answer(kind, yes);
                self.save_settings(cx);
                if yes { self.say(tf!("以后「{}」排在第一个；在 设置 › 记忆 里可以改回来", "“{}” is listed first from now on; Settings › Memory puts it back", t(kind.label(self.assist_translating()))), cx) }
            }
            (Do::Requirement(yes), Some(Asking::Requirement(typed))) => {
                if yes { self.requirement_add(&typed, cx); }
            }
            (Do::Unorder, _) => {
                self.settings.version_habit.first.clear();
                self.save_settings(cx);
            }
            // The card's question is gone (another card came): nothing to answer.
            _ => {}
        }
        cx.notify();
    }

    /// Whether the card of versions on show is a translation's: its kinds have the translation's names.
    fn assist_translating(&self) -> bool {
        self.lib.as_ref().and_then(|lib| lib.writing.assist.card.as_ref()).is_some_and(|card| card.assist == wisp_core::ai::Assist::Translate)
    }

    /// Under a card of versions that has answered: its question, in a line, with its two answers.
    pub(crate) fn render_habit_ask(&self, asking: &Asking, translating: bool, cx: &mut Context<Self>) -> AnyElement {
        let small = |id: &'static str, name: &'static str| ui::ghost_button(id, None, Some(name.into())).flex_none().h(text_px(24.)).px(px(7.)).text_size(text_px(12.));
        let (said, preview, yes, answer): (String, Option<AnyElement>, &'static str, fn(bool) -> Do) = match asking {
            Asking::Order(kind) => (tf!("最近几次你多半选「{}」。以后把它排在第一个？", "Lately you have mostly taken “{}”. List it first from now on?", t(kind.label(translating))), None, t("排在第一个"), Do::Order),
            Asking::Requirement(typed) => {
                let before = self.lib.as_ref().and_then(|lib| lib.writing.current()).map(|manuscript| manuscript.requirement.clone()).unwrap_or_default();
                (tf!("「{typed}」你在这份稿件里提了 {} 次。记成这份稿件的要求，以后每次都照它？", "You have asked “{typed}” {} times for this manuscript. Make it the manuscript's requirement, for every time?", wisp_core::habit::TIMES), Some(crate::memory::added("write-habit-preview".into(), t("加完之后，这份稿件的要求是："), &before, typed)), t("记成稿件要求"), Do::Requirement)
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pt(px(6.))
            .border_t_1()
            .border_color(Theme::line())
            .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(said))
            .children(preview)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .ml(px(-7.))
                    .child(small("write-habit-yes", yes).text_color(Theme::accent()).on_click(self.on(Cmd::Habit(answer(true)), cx)))
                    .child(small("write-habit-no", t("不用")).on_click(self.on(Cmd::Habit(answer(false)), cx))),
            )
            .into_any_element()
    }

    /// 设置 › 记忆: what was counted of the person and taken, each with the way back; nothing while nothing was.
    pub(crate) fn habit_rows(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let first = self.settings.version_habit.first()?;
        let order = row(
            tf!("换个说法、译成…先列「{}」", "换个说法 and 译成… list “{}” first", t(first.label(true))),
            Some(t("你多次选这一种，按你的同意排在了第一个。").into()),
            crate::settings::button("habit-unorder", t("恢复原来的顺序")).on_click(self.on(Cmd::Habit(Do::Unorder), cx)),
        );
        Some(group(Some(t("数出来的习惯")), vec![order.into_any_element()]).child(note(t("从你自己的选择里数出来、经你同意才用上的；助手不会自己猜。"))).into_any_element())
    }

    /// What the debug step `habit` stands for (`dev.rs`): `order;yes|no` and `requirement;yes|no` answer the question
    /// on the card of versions, `unorder` is 设置 › 记忆's way back.
    #[cfg(debug_assertions)]
    pub(crate) fn habit_step(&mut self, arg: &str) -> Option<Cmd> {
        let (what, answer) = arg.split_once(';').unwrap_or((arg, ""));
        let yes = answer == "yes";
        match what {
            "order" => Some(Cmd::Habit(Do::Order(yes))),
            "requirement" => Some(Cmd::Habit(Do::Requirement(yes))),
            "unorder" => Some(Cmd::Habit(Do::Unorder)),
            _ => None,
        }
    }
}
