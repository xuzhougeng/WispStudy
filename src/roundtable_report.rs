//! 圆桌's report in the window: read whole, or as its points (`Seating::points`), each with what it rests on (the
//! speeches, focuses and works it names, each leading to it) and the way to ask for it to be changed; a draft until the
//! person calls it final; and the record written out as a page or as Markdown.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::places::Pick;
use crate::roundtable::{guest_colour, link_chip, Do, Export, Find};
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::roundtable::{self, Aim, Guest, Kind, Ref, State};

impl Workspace {
    /// Who signs the report: every guest, with who it speaks for and the model it spoke with last, and the person.
    pub(crate) fn roundtable_byline(&self) -> Vec<String> {
        let Some(run) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()).map(|rt| &rt.run) else { return vec![] };
        let by = |guest: &Guest| run.rounds.iter().rev().flat_map(|round| round.speeches.iter()).find(|speech| speech.guest == guest.id).map_or_else(|| self.guest_model_title(guest), |speech| speech.by.clone());
        let mut byline = run.byline(&by);
        byline.push(t("你（议题发起人）").to_string());
        byline
    }

    pub(crate) fn roundtable_report(&self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let run = &rt.run;
        let Some(report) = run.report.as_ref() else {
            self.roundtable_doing(rows);
            if rt.doing.is_empty() { rows.push(div().text_size(text_px(12.5)).text_color(Theme::text_tertiary()).child(t("这一轮讲完，主持人就写报告。")).into_any_element()) }
            return;
        };
        let writing = run.steps.iter().any(|step| step.kind == Kind::Report && matches!(step.state, State::Working | State::Waiting));
        let other = if report.aim == Aim::Insight { Aim::Action } else { Aim::Insight };
        let small = |button: Stateful<Div>| button.h(text_px(24.)).text_size(text_px(12.));
        let (state, ink) = if report.confirmed { (t("已定稿"), Theme::success()) } else { (t("草稿"), Theme::warning()) };
        rows.push(div().flex().flex_wrap().items_center().gap(px(8.))
            .child(ui::chip(t(report.aim.label()), Theme::accent(), Theme::accent_soft()).flex_none())
            .child(ui::chip(state, ink, Theme::bg_sunken()).flex_none())
            .child(div().flex_1())
            .child(crate::draft::switch("rt-points", vec![(t("深度报告"), Cmd::Roundtable(Do::Points(false))), (t("仅看要点"), Cmd::Roundtable(Do::Points(true)))], usize::from(rt.by_points), self, cx))
            .into_any_element());
        rows.push(div().flex().flex_wrap().items_center().gap(px(6.))
            .when(!writing && !report.confirmed, |d| d.child(small(ui::ghost_button("rt-rewrite", Some("refresh-cw"), Some(tf!("改写成{}", "Rewrite as {}", t(other.label())).into()))).on_click(self.on(Cmd::Roundtable(Do::Rewrite(other)), cx))))
            .child(small(ui::ghost_button("rt-report-hand", Some("quote"), Some(t("交给对话").into()))).on_click(self.on(Cmd::Roundtable(Do::Hand), cx)))
            .child(div().flex_1())
            .when(!writing, |d| d.child(if report.confirmed {
                small(ui::secondary_button("rt-unfinal", t("改回草稿"))).on_click(self.on(Cmd::Roundtable(Do::Finalize(false)), cx))
            } else {
                small(ui::primary_button("rt-final", t("定稿"))).on_click(self.on(Cmd::Roundtable(Do::Finalize(true)), cx))
            }))
            .into_any_element());
        if writing {
            if !run.amending.is_empty() { rows.push(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(tf!("按你的要求改：{}", "Changing it as you asked: {}", run.amending)).into_any_element()) }
            self.roundtable_doing(rows);
        }
        rows.push(div().pt(px(6.)).text_size(text_px(20.)).line_height(text_px(28.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(run.title.clone()).into_any_element());
        rows.push(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(tf!("联合署名：{}", "By: {}", self.roundtable_byline().join(tf!("、", "; ").as_str()))).into_any_element());
        rows.push(div().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(t("嘉宾是模型扮演的观点，不是真实人物；结论请对照出处再用。")).into_any_element());
        if rt.by_points && !rt.points.is_empty() {
            self.roundtable_points(rows, !writing && !report.confirmed, cx);
        } else {
            rows.push(crate::markdown::render("rt-report", &report.body, None, None).pt(px(6.)).text_size(text_px(13.5)).line_height(text_px(22.)).text_color(Theme::text()).into_any_element());
            if !writing && !report.confirmed {
                rows.push(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("想改哪里，在下面的框里写下改法；切到「仅看要点」可以逐条改，也能看到每条出自哪段发言。")).into_any_element());
            }
        }
        let refs = run.references();
        if !refs.is_empty() {
            rows.push(ui::caption(t("参考文献")).pt(px(14.)).into_any_element());
            for (n, cite) in refs.iter().enumerate() {
                rows.push(div().flex().items_start().gap(px(8.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())
                    .child(div().flex_none().w(px(26.)).text_color(Theme::text_tertiary()).child(format!("[{}]", n + 1)))
                    .child(self.selectable(format!("rt-ref-{n}"), roundtable::cite_words(cite, &run.sources), cx).flex_1().min_w_0())
                    .children(run.link_of(cite).map(|url| link_chip(format!("rt-ref-link-{n}"), t("打开").into(), url, self, cx)))
                    .into_any_element());
            }
        }
    }

    /// The report as its points under their headings, each with the marks of what it rests on, and, while it is a
    /// draft, the way to ask for that point to be changed.
    fn roundtable_points(&self, rows: &mut Vec<AnyElement>, changeable: bool, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let run = &rt.run;
        let refs = run.references();
        for (s, section) in rt.points.iter().enumerate() {
            if !section.heading.is_empty() { rows.push(div().pt(px(12.)).text_size(text_px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(section.heading.clone()).into_any_element()) }
            for (p, point) in section.points.iter().enumerate() {
                let marks = point.refs.iter().enumerate().map(|(r, mark)| {
                    let key = SharedString::from(format!("rt-mark-{s}-{p}-{r}"));
                    let mark_chip = |words: String, colour: Hsla| div().id(key.clone()).flex().flex_none().items_center().h(text_px(20.)).px(px(6.)).rounded(px(5.)).bg(Theme::bg_sunken()).text_size(text_px(11.)).text_color(colour).cursor_pointer().hover(|s| s.bg(Theme::hover())).child(words);
                    match mark {
                        Ref::Speech { round, guest } => mark_chip(format!("R{round}·{}", rt.name(*guest)), guest_colour(rt.look(*guest))).tooltip(ui::tip(t("看原话"))).on_click(self.on(Cmd::Roundtable(Do::Find(Find::Speech(*round, *guest))), cx)).into_any_element(),
                        Ref::Crux(id) => {
                            let crux = rt.crux(id);
                            mark_chip(tf!("焦点 {}", "Focus {}", crux.map_or("?", |crux| crux.letter.as_str())), Theme::accent()).tooltip(ui::tip(crux.map_or(String::new(), |crux| crux.question.clone()))).on_click(self.on(Cmd::Roundtable(Do::Find(Find::Crux(id.clone()))), cx)).into_any_element()
                        }
                        Ref::Work(n) => {
                            let cite = refs.get(n.saturating_sub(1));
                            let chip = mark_chip(format!("[{n}]"), Theme::text_secondary()).tooltip(ui::tip(cite.map_or(String::new(), |cite| roundtable::cite_words(cite, &run.sources))));
                            match cite.and_then(|cite| run.link_of(cite)) {
                                Some(url) => chip.on_click(self.on(Cmd::Roundtable(Do::Open(url)), cx)).into_any_element(),
                                None => chip.cursor_default().into_any_element(),
                            }
                        }
                    }
                }).collect::<Vec<AnyElement>>();
                let short: String = point.text.chars().take(40).collect();
                let amend = tf!("把「{}」这一条改成：", "Change the point “{}” to: ", if short.len() < point.text.len() { format!("{short}…") } else { short });
                rows.push(div().flex().items_start().gap(px(8.)).pt(px(6.))
                    .child(div().flex_none().pt(px(8.)).child(div().size(px(5.)).rounded_full().bg(Theme::text_tertiary())))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                        .child(self.selectable(format!("rt-point-{s}-{p}"), point.text.clone(), cx).text_size(text_px(13.5)).line_height(text_px(22.)).text_color(Theme::text()))
                        .when(!point.refs.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(4.)).children(marks))))
                    .when(changeable, |d| d.child(ui::ghost_button(SharedString::from(format!("rt-amend-{s}-{p}")), Some("pen-line"), Some(t("改").into())).flex_none().h(text_px(22.)).text_size(text_px(11.5)).tooltip(ui::tip(t("写下这一条要怎么改，主持人按你说的改整篇报告"))).on_click(self.on(Cmd::Roundtable(Do::Amend(amend)), cx))))
                    .into_any_element());
            }
        }
    }

    /// The record written out where the person chooses: a page with the report, the focuses, every round and the
    /// references, or the same as Markdown.
    pub(crate) fn roundtable_export(&mut self, kind: Export, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let byline = self.roundtable_byline();
        let (text, extension) = match kind {
            Export::Html => (rt.run.html(&byline), "html"),
            Export::Markdown => (rt.run.markdown(&byline), "md"),
        };
        let title = if rt.run.title.is_empty() { t("圆桌").to_string() } else { rt.run.title.clone() };
        let name = format!("{}.{extension}", crate::manuscripts::file_name(&title));
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = self.pick_new_path(Pick::Export, &directory, &name, cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut path))) = picked.await else { return };
            if path.extension().is_none() { path.set_extension(extension); }
            this.update(cx, |this, cx| match std::fs::write(&path, &text) {
                Ok(()) => this.say_with(tf!("圆桌记录已导出到 {}", "The round table was written to {}", path.display()), crate::ui::reveal_label(), Cmd::RevealPath(path), cx),
                Err(err) => this.fail(tf!("无法写入 {}：{err}", "Cannot write {}: {err}", path.display()), cx),
            }).ok();
        }).detach();
    }
}
