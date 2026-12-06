//! 整理 in 设置 › 记忆 (`wisp_core::tidy`): the memories on are put to the assistant's model, which proposes which say
//! one thing and which contradict; two of the same words are found with no model. Each proposal is the person's to
//! take or leave, one at a time: a merge taken keeps the one sentence and forgets those it joins (into `removed/`, as
//! 忘掉 does), a contradiction is settled by the memory kept. Nothing is written before a press.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::memory::Fields;
use crate::settings::{group, row};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::memory::{self, Memory, Scope};
use wisp_core::settings::Task;
use wisp_core::tidy::{self, Kind, Proposal};

/// What 整理 can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// 整理: the memories on asked about.
    Start,
    /// The n-th proposal, a merge, taken.
    Take(usize),
    /// The n-th proposal left as it is (不接受, 都留着).
    Leave(usize),
    /// The n-th proposal, a contradiction, settled by keeping its i-th memory.
    KeepOne(usize, usize),
    /// What is left of it put away.
    Close,
}

/// 整理 asked for: waiting for the model, then the proposals not yet answered.
pub(crate) struct Tidying {
    busy: bool,
    error: String,
    proposals: Vec<Proposal>,
    /// The model's proposals refused, each with why (`tidy::read`).
    refused: Vec<String>,
    /// How many were answered: with none left, the page says it is done rather than that nothing was found.
    answered: usize,
    /// Which request the answer is for: one asked again since makes an earlier answer nobody's.
    generation: u64,
}

impl Workspace {
    fn tidying(&mut self) -> Option<&mut Tidying> {
        self.settings_view.as_mut().and_then(|view| view.memory.as_mut()).and_then(|fields| fields.tidy.as_mut())
    }

    pub(crate) fn tidy_do(&mut self, what: Do, cx: &mut Context<Self>) {
        match what {
            Do::Start => self.tidy_start(cx),
            Do::Close => {
                if let Some(fields) = self.settings_view.as_mut().and_then(|view| view.memory.as_mut()) { fields.tidy = None }
            }
            Do::Leave(n) => {
                if let Some(tidying) = self.tidying().filter(|tidying| n < tidying.proposals.len()) {
                    tidying.proposals.remove(n);
                    tidying.answered += 1;
                }
            }
            Do::Take(n) | Do::KeepOne(n, _) => {
                let Some(proposal) = self.tidying().and_then(|tidying| tidying.proposals.get(n).cloned()) else { return };
                let done = match (&proposal.kind, what) {
                    (Kind::Merge(_), Do::Take(_)) => {
                        let (dir, by) = (self.memory_dir(), self.settings.member.clone());
                        let store = self.lib.as_mut().filter(|lib| !lib.info.draft).map(|lib| &mut lib.store);
                        tidy::merge(&proposal, &dir, store, &by).map(|kept| tf!("已合并成一条：{}", "Merged into one: {}", kept.text))
                    }
                    (Kind::Conflict, Do::KeepOne(_, i)) if i < proposal.items.len() => {
                        let gone: Vec<&Memory> = proposal.items.iter().enumerate().filter(|(at, _)| *at != i).map(|(_, memory)| memory).collect();
                        self.tidy_forget(&gone).map(|_| tf!("留下了「{}」，另一条移到了 removed 文件夹。", "Kept “{}”; the other is in the removed folder.", proposal.items[i].text))
                    }
                    _ => return,
                };
                match done {
                    Ok(said) => {
                        if let Some(tidying) = self.tidying() {
                            tidying.proposals.remove(n);
                            tidying.answered += 1;
                        }
                        self.say(said, cx);
                    }
                    Err(err) => self.fail(format!("{err:#}"), cx),
                }
                self.tend_memories(cx);
            }
        }
        cx.notify();
    }

    /// Forget memories the way 忘掉 does, each in its home.
    fn tidy_forget(&mut self, gone: &[&Memory]) -> anyhow::Result<()> {
        let dir = self.memory_dir();
        for memory in gone {
            match memory.scope {
                Scope::Me => memory::forget_mine(&dir, &memory.id).map(|_| ())?,
                Scope::Library => match self.lib.as_mut().filter(|lib| !lib.info.draft) {
                    Some(lib) => lib.store.forget_memory(&memory.id)?,
                    None => anyhow::bail!(t("关于文献库的记忆要在文献库里整理。")),
                },
            }
        }
        Ok(())
    }

    /// 整理 asked for: the memories on as the page has them, put to the assistant's model in the background; what can be
    /// counted is found whatever the model answers, or if it cannot be asked.
    fn tidy_start(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = self.settings_view.as_ref().and_then(|view| view.memory.as_ref()) else { return };
        if fields.tidy.as_ref().is_some_and(|tidying| tidying.busy) { return }
        let looked = tidy::looked_at(&fields.mine, &fields.library);
        if looked.len() < 2 { return self.say(t("开着的记忆不到两条，没有可整理的。"), cx) }
        let profile = self.settings.profile_for_or_default(Task::Chat);
        let (system, message) = tidy::prompt(&looked);
        let request = match profile.missing() {
            Some(missing) => Err(missing.to_string()),
            None => wisp_core::ai::plain_request(&profile, &system, &message),
        };
        let generation = fields.tidy.as_ref().map_or(1, |tidying| tidying.generation + 1);
        let protocol = profile.protocol;
        let Some(fields) = self.settings_view.as_mut().and_then(|view| view.memory.as_mut()) else { return };
        let request = match request {
            Ok(request) => request,
            Err(error) => {
                // The model cannot be asked: what a program finds is still put.
                fields.tidy = Some(Tidying { busy: false, error, proposals: tidy::duplicates(&looked), refused: vec![], answered: 0, generation });
                return cx.notify();
            }
        };
        fields.tidy = Some(Tidying { busy: true, error: String::new(), proposals: vec![], refused: vec![], answered: 0, generation });
        cx.notify();
        let work = cx.background_executor().spawn(async move { wisp_net::complete(request, protocol) });
        cx.spawn(async move |this, cx| {
            let reply = work.await;
            this.update(cx, |this, cx| {
                // The page closed, or asked again since: the answer is nobody's.
                let Some(tidying) = this.tidying().filter(|tidying| tidying.generation == generation && tidying.busy) else { return };
                tidying.busy = false;
                match reply {
                    Ok(reply) => {
                        let found = tidy::read(&reply, &looked);
                        (tidying.proposals, tidying.refused) = (found.proposals, found.refused);
                    }
                    Err(error) => (tidying.proposals, tidying.error) = (tidy::duplicates(&looked), error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The row of 整理 under the page's switch, while memory is on and two at least are on to look at.
    pub(crate) fn tidy_row(&self, fields: &Fields, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.settings.memory_off || tidy::looked_at(&fields.mine, &fields.library).len() < 2 { return None }
        let busy = fields.tidy.as_ref().is_some_and(|tidying| tidying.busy);
        let control: AnyElement = if busy {
            div().flex().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(ui::spinner("memory-tidy-busy", 11., Theme::accent())).child(t("正在整理…")).into_any_element()
        } else {
            crate::settings::button("memory-tidy", t("整理")).on_click(self.on(Cmd::Memory(crate::memory::Do::Tidy(Do::Start)), cx)).into_any_element()
        };
        Some(row(t("整理记忆"), Some(t("让助手看一遍开着的记忆，找出说同一件事的和互相矛盾的。每条提议由你接受或不接受；接受之前什么都不改，合掉的移到 removed 文件夹。").into()), control).into_any_element())
    }

    /// The proposals of 整理 not yet answered, each with what it would do, under the switch; or that there were none.
    pub(crate) fn tidy_proposals(&self, fields: &Fields, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tidying = fields.tidy.as_ref().filter(|tidying| !tidying.busy)?;
        let small = |id: SharedString, name: &'static str| ui::ghost_button(id, None, Some(name.into())).flex_none().h(text_px(24.)).px(px(7.)).text_size(text_px(12.));
        let mut rows: Vec<AnyElement> = tidying.proposals.iter().enumerate().map(|(n, proposal)| {
            let scope_of = |memory: &Memory| div().flex_none().text_color(Theme::text_tertiary()).child(if memory.scope == Scope::Me { t("关于我") } else { t("文献库") });
            let (caption, body, answers): (String, AnyElement, Vec<AnyElement>) = match &proposal.kind {
                Kind::Merge(text) => {
                    let caption = if proposal.counted { tf!("这 {} 条只差标点或空格，留一条：", "These {} differ only in punctuation or spaces; keep one:", proposal.items.len()) } else { tf!("这 {} 条说的是一回事，合成一句：", "These {} say one thing; merged into one sentence:", proposal.items.len()) };
                    let body = div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(Theme::line())
                        .bg(Theme::bg_body())
                        .text_size(text_px(12.))
                        .line_height(text_px(18.))
                        .children(proposal.items.iter().map(|memory| div().flex().gap(px(8.)).child(scope_of(memory)).child(div().flex_1().min_w_0().text_color(Theme::text_secondary()).child(memory.text.clone()))))
                        .child(div().flex().gap(px(8.)).pt(px(3.)).border_t_1().border_color(Theme::line()).child(div().flex_none().text_color(Theme::accent()).child("→")).child(div().flex_1().min_w_0().text_color(Theme::text()).font_weight(FontWeight::MEDIUM).child(text.clone())))
                        .into_any_element();
                    let answers = vec![
                        ui::primary_button(SharedString::from(format!("memory-tidy-take-{n}")), t("接受")).h(text_px(24.)).px(px(10.)).text_size(text_px(12.)).on_click(self.on(Cmd::Memory(crate::memory::Do::Tidy(Do::Take(n))), cx)).into_any_element(),
                        small(SharedString::from(format!("memory-tidy-leave-{n}")), t("不接受")).on_click(self.on(Cmd::Memory(crate::memory::Do::Tidy(Do::Leave(n))), cx)).into_any_element(),
                    ];
                    (caption, body, answers)
                }
                Kind::Conflict => {
                    let body = div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .text_size(text_px(12.))
                        .line_height(text_px(18.))
                        .children(proposal.items.iter().enumerate().map(|(i, memory)| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .px(px(10.))
                                .py(px(4.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(Theme::line())
                                .bg(Theme::bg_body())
                                .child(scope_of(memory))
                                .child(div().flex_1().min_w_0().text_color(Theme::text()).child(memory.text.clone()))
                                .child(small(SharedString::from(format!("memory-tidy-keep-{n}-{i}")), t("留这条")).text_color(Theme::accent()).on_click(self.on(Cmd::Memory(crate::memory::Do::Tidy(Do::KeepOne(n, i))), cx)))
                        }))
                        .into_any_element();
                    (tf!("这 {} 条互相矛盾，留哪一条？", "These {} contradict each other. Which to keep?", proposal.items.len()), body, vec![small(SharedString::from(format!("memory-tidy-leave-{n}")), t("都留着")).on_click(self.on(Cmd::Memory(crate::memory::Do::Tidy(Do::Leave(n))), cx)).into_any_element()])
                }
            };
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(16.))
                .py(px(10.))
                .child(div().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(caption))
                .child(body)
                // What the program can tell the merged sentence leaves out of its own: for the person to read before taking it.
                .when(!proposal.lost.is_empty(), |d| d.child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::warning()).child(tf!("合成的一句里没有原句的：{}", "The merged sentence leaves out: {}", proposal.lost.join(if crate::i18n::is_english() { ", " } else { "、" })))))
                .child(div().flex().items_center().gap(px(6.)).ml(px(-2.)).children(answers))
                .into_any_element()
        }).collect();
        if rows.is_empty() {
            let said = if tidying.answered > 0 { t("提议都处理完了。") } else if tidying.error.is_empty() { t("没有找到说同一件事或互相矛盾的记忆。") } else { t("没有找到只差标点或空格的记忆。") };
            rows.push(div().flex().items_center().gap(px(8.)).px(px(16.)).py(px(10.)).child(div().flex_1().text_color(Theme::text_secondary()).child(said)).child(small("memory-tidy-close".into(), t("收起")).on_click(self.on(Cmd::Memory(crate::memory::Do::Tidy(Do::Close)), cx))).into_any_element());
        }
        let refused = tidying.refused.len();
        Some(
            group(Some(t("整理的提议")), rows)
                .when(!tidying.error.is_empty(), |d| d.child(ui::error_line(&tidying.error)))
                .when(refused > 0, |d| d.child(div().id("memory-tidy-refused").px(px(4.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).tooltip(ui::tip(tidying.refused.join("\n"))).child(tn!("另有 {n} 条提议没有列出：合成的一句多出了原句里没有的内容，或不合整理的规矩。", "{n} more were not listed: the merged sentence said more than its sentences did, or broke the rules of tidying.", refused, "proposal"))))
                .into_any_element(),
        )
    }
}
