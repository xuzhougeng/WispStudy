//! 圆桌's focuses in 概览: what the last round changed (each line leads to the focus or the speech it is about), the
//! focuses as they stand (`Seating::ledger`) with where each guest is between a focus's two ends and how it moved
//! there, the person's word on a focus (leaning one way, a counter-example) given to the next round, and every
//! citation of the speeches with who made it and whether it was found.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::roundtable::{checked_chip, face, guest_colour, link_chip, Do, Find};
use crate::theme::{self, text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::roundtable::{self, Change, ChangeKind, Crux, Raiser, Status, Took, Wait, YOU};

/// Citations listed before the rest are asked for.
const FIRST_CITES: usize = 6;

/// A focus's state as a chip's colours.
fn status_colours(status: Status) -> (Hsla, Hsla) {
    theme::status_colors(match status {
        Status::Open => "uncertain",
        Status::Converging => "skimmed",
        Status::Settled => "included",
        Status::Dropped => "",
    })
}

impl Workspace {
    /// The focuses, under what the last round summed up changed and the summing up itself; the questions left open,
    /// each a way to make it the next round's.
    pub(crate) fn roundtable_focuses(&self, rows: &mut Vec<AnyElement>, found: &mut Option<usize>, window: &Window, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let run = &rt.run;
        let waiting = run.awaiting() == Some(Wait::Next);
        let body = |d: Div| d.text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text());
        let last = run.rounds.iter().rev().find(|round| round.digest.is_some());
        if let Some(round) = last {
            let changes = roundtable::changes(&rt.ledger, round);
            if !changes.is_empty() { rows.push(self.roundtable_progress(round.n, &changes, cx)) }
            let digest = round.digest.as_ref().unwrap();
            rows.push(ui::caption(tf!("第 {} 轮小结", "Round {} summed up", round.n)).pt(px(10.)).into_any_element());
            rows.push(body(self.selectable(format!("rt-summary-{}", round.n), digest.summary.clone(), cx)).into_any_element());
        }
        let active: Vec<&Crux> = rt.ledger.iter().filter(|crux| crux.status.active()).collect();
        let settled: Vec<&Crux> = rt.ledger.iter().filter(|crux| crux.status == Status::Settled).collect();
        let dropped: Vec<&Crux> = rt.ledger.iter().filter(|crux| crux.status == Status::Dropped).collect();
        for (caption, cruxes) in [(tn!("讨论焦点 {n}", "{n} in focus", active.len(), "focus"), &active), (tn!("已达成共识 {n}", "{n} settled", settled.len(), "focus"), &settled)] {
            if cruxes.is_empty() { continue }
            rows.push(ui::caption(caption).pt(px(10.)).into_any_element());
            for crux in cruxes {
                if rt.find.as_ref() == Some(&Find::Crux(crux.id.clone())) { *found = Some(rows.len()) }
                rows.push(self.roundtable_crux(crux, waiting, window, cx));
            }
        }
        if !dropped.is_empty() {
            let words = dropped.iter().map(|crux| format!("{} {}", crux.letter, crux.question)).collect::<Vec<_>>().join(tf!("；", "; ").as_str());
            rows.push(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(tf!("已搁置：{}", "Set aside: {}", words)).into_any_element());
        }
        let open = last.and_then(|round| round.digest.as_ref()).map_or(&[][..], |digest| digest.open.as_slice());
        if !open.is_empty() {
            rows.push(ui::caption(t("还没展开的问题")).pt(px(8.)).into_any_element());
            for (n, question) in open.iter().enumerate() {
                rows.push(div().flex().items_start().gap(px(8.))
                    .child(div().flex_none().pt(px(4.)).child(ui::icon("info", 12., Theme::text_tertiary())))
                    .child(body(self.selectable(format!("rt-open-{n}"), question.clone(), cx)).flex_1().min_w_0())
                    .when(waiting, |d| d.child(ui::ghost_button(("rt-open-next", n), Some("chevron-right"), Some(t("列为下一轮问题").into())).flex_none().h(text_px(24.)).text_size(text_px(12.))
                        .on_click(self.on(Cmd::Roundtable(Do::Next(Some(question.clone()), true)), cx))))
                    .into_any_element());
            }
        }
    }

    /// 「第 N 轮讨论进展」: what the round changed, the weightiest first, each line leading to what it is about.
    fn roundtable_progress(&self, n: usize, changes: &[Change], cx: &mut Context<Self>) -> AnyElement {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return div().into_any_element() };
        let lines = changes.iter().enumerate().map(|(at, change)| {
            let (icon, colour) = match change.kind {
                ChangeKind::Settled => ("check", Theme::success()),
                ChangeKind::Converging => ("move-horizontal", Theme::accent()),
                ChangeKind::Moved => ("refresh-cw", Theme::warning()),
                ChangeKind::Raised => ("plus", Theme::text_secondary()),
                ChangeKind::Verified => ("search-check", Theme::success()),
            };
            let crux = change.crux.as_ref().and_then(|id| rt.crux(id));
            let words = match (change.kind, change.guest) {
                (ChangeKind::Verified, _) => tn!("{n} 条引用查到了出处", "{n} found where they come from", change.text.parse().unwrap_or(0), "citation"),
                (ChangeKind::Moved, Some(guest)) => format!("{}{}{}", rt.name(guest), tf!("：", ": "), change.text),
                _ => change.text.clone(),
            };
            // A guest's move leads to the speech it moved in; the rest to their focus.
            let to = match (change.kind, change.guest, &change.crux) {
                (ChangeKind::Moved, Some(guest), _) if guest != YOU => Some(Find::Speech(n, guest)),
                (_, _, Some(id)) => Some(Find::Crux(id.clone())),
                _ => None,
            };
            let tip = match &to {
                Some(Find::Speech(..)) => t("看原话"),
                _ => t("看这个焦点"),
            };
            div().id(("rt-change", at)).flex().items_start().gap(px(8.)).px(px(6.)).py(px(3.)).rounded(px(6.)).text_size(text_px(12.5)).line_height(text_px(19.))
                .child(div().flex_none().pt(px(3.)).child(ui::icon(icon, 12., colour)))
                .child(div().flex_none().text_color(colour).child(t(change.kind.label())))
                .children(crux.map(|crux| div().flex_none().text_color(Theme::text_tertiary()).child(tf!("焦点 {}", "Focus {}", crux.letter))))
                .child(div().flex_1().min_w_0().text_color(Theme::text()).child(words))
                .when_some(to, |d, to| d.cursor_pointer().hover(|s| s.bg(Theme::hover())).tooltip(ui::tip(tip)).on_click(self.on(Cmd::Roundtable(Do::Find(to)), cx)))
        });
        div().flex().flex_col().gap(px(2.)).mt(px(6.)).px(px(8.)).py(px(10.)).rounded(px(10.)).border_1().border_color(Theme::line())
            .child(div().px(px(6.)).pb(px(4.)).text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(tf!("第 {} 轮讨论进展", "What round {} changed", n)))
            .children(lines)
            .into_any_element()
    }

    /// A focus as a card: its letter, question and state; who raised it and how it would be settled; where the guests
    /// stand between its two ends; each one's position, leading to the speech it was said in; and the person's ways
    /// to have a word on it.
    fn roundtable_crux(&self, crux: &Crux, waiting: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return div().into_any_element() };
        let run = &rt.run;
        let id = crux.id.clone();
        let lit = rt.find.as_ref() == Some(&Find::Crux(id.clone()));
        let (ink, fill) = status_colours(crux.status);
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words);
        let raised = match crux.raised_by {
            Raiser::Host => tf!("主持人在第 {} 轮提出", "Raised by the host in round {}", crux.raised_in),
            Raiser::You => tf!("由你的插话引出 · 第 {} 轮", "Raised by what you said · round {}", crux.raised_in),
            Raiser::Guest(guest) => tf!("{}在第 {} 轮提出", "Raised by {} in round {}", rt.name(guest), crux.raised_in),
        };
        let head = div().flex().items_start().gap(px(8.))
            .child(div().flex_none().flex().items_center().justify_center().min_w(px(22.)).h(text_px(22.)).px(px(4.)).rounded(px(6.)).bg(Theme::bg_sunken()).text_size(text_px(12.)).font_weight(FontWeight::BOLD).text_color(ink).child(crux.letter.clone()))
            .child(self.selectable(format!("rt-crux-{}", crux.letter), crux.question.clone(), cx).flex_1().min_w_0().text_size(text_px(13.)).line_height(text_px(21.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()))
            .child(ui::chip(t(crux.status.label()), ink, fill));
        let mut card = div().flex().flex_col().gap(px(6.)).p(px(12.)).rounded(px(10.)).border_1().border_color(if lit { Theme::accent() } else { Theme::line() }).when(lit, |d| d.bg(Theme::accent_soft()))
            .child(head)
            .child(quiet(raised));
        if !crux.resolution.is_empty() {
            card = card.child(div().flex().items_start().gap(px(6.)).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text())
                .child(div().flex_none().pt(px(3.)).child(ui::icon("check", 12., Theme::success())))
                .child(div().flex_1().min_w_0().child(crux.resolution.clone())));
        }
        if !crux.settle_by.is_empty() && crux.status != Status::Settled {
            card = card.child(div().flex().items_start().gap(px(6.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())
                .child(div().flex_none().pt(px(2.)).child(ui::icon("flask-conical", 12., Theme::text_tertiary())))
                .child(div().flex_1().min_w_0().child(tf!("关键验证方法：{}", "What would settle it: {}", crux.settle_by))));
        }
        if crux.axis.is_some() && crux.positions.iter().any(|position| position.at.is_some()) { card = card.child(self.roundtable_spectrum(crux, cx)) }
        // Each one's position as it stands, the person's among them.
        for position in crux.standing() {
            let you = position.guest == YOU;
            let look = rt.look(position.guest);
            let moved = matches!(position.took, Took::Shifted | Took::Conceded);
            let row = div().id(SharedString::from(format!("rt-pos-{}-{}", crux.letter, position.guest))).flex().items_start().gap(px(6.)).px(px(4.)).py(px(2.)).rounded(px(6.)).text_size(text_px(12.5)).line_height(text_px(19.))
                .child(if you { div().flex_none().w(px(24.)).flex().justify_center().pt(px(2.)).child(ui::icon("hand", 13., Theme::accent())).into_any_element() } else { face(look, false) })
                .child(div().flex_none().max_w(px(140.)).truncate().font_weight(FontWeight::MEDIUM).text_color(if you { Theme::accent() } else { guest_colour(look) }).child(rt.name(position.guest)))
                .child(div().flex_1().min_w_0().text_color(Theme::text_secondary()).child(position.text.clone()))
                .when(moved, |d| d.child(ui::chip(t(position.took.label()), Theme::warning(), Theme::bg_sunken())))
                .child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(format!("R{}", position.round)));
            card = card.child(if you { row } else {
                row.cursor_pointer().hover(|s| s.bg(Theme::hover())).tooltip(ui::tip(t("看原话"))).on_click(self.on(Cmd::Roundtable(Do::Find(Find::Speech(position.round, position.guest))), cx))
            });
        }
        // The person's word on it goes to the next round; once the table closes there is none.
        let open = run.confirmed && !run.closing && run.report.is_none() && crux.status.active();
        if open {
            let mut acts = div().flex().flex_wrap().items_center().gap(px(6.)).pt(px(2.));
            let lean = |n: usize, label: String, words: String, this: &Self, cx: &mut Context<Self>| ui::ghost_button(SharedString::from(format!("rt-lean-{}-{n}", crux.letter)), None, Some(label.into())).h(text_px(24.)).text_size(text_px(12.)).on_click(this.on(Cmd::Roundtable(Do::Lean(Some((crux.id.clone(), words)))), cx));
            if let Some(axis) = &crux.axis {
                acts = acts.child(lean(0, tf!("倾向「{}」", "Lean to “{}”", axis.left), tf!("我倾向「{}」，因为", "I lean to “{}”, because ", axis.left), self, cx))
                    .child(lean(1, tf!("倾向「{}」", "Lean to “{}”", axis.right), tf!("我倾向「{}」，因为", "I lean to “{}”, because ", axis.right), self, cx));
            } else {
                acts = acts.child(lean(0, t("我的看法").into(), String::new(), self, cx));
            }
            acts = acts.child(lean(2, t("我有反例").into(), t("我有一个反例：").into(), self, cx));
            if waiting {
                let topic = tf!("围绕焦点 {}「{}」深入讨论：各自拿出最有力的证据，说清楚什么情况下会改变立场", "Focus {}, “{}”, in depth: bring your strongest evidence and say what would change your mind", crux.letter, crux.question);
                acts = acts.child(div().flex_1()).child(ui::secondary_button(SharedString::from(format!("rt-crux-next-{}", crux.letter)), t("下一轮重点讨论")).h(text_px(26.)).text_size(text_px(12.)).on_click(self.on(Cmd::Roundtable(Do::Next(Some(topic), true)), cx)));
            }
            card = card.child(acts);
        }
        if open && rt.lean.as_deref() == Some(id.as_str()) {
            card = card.child(div().flex().items_center().gap(px(6.))
                .child(div().flex_1().min_w_0().child(ui::field(&rt.lean_input, window, cx)))
                .child(ui::icon_action("rt-lean-say", "send", Theme::accent(), t("交给下一轮")).on_click(self.on(Cmd::Roundtable(Do::LeanSay), cx)))
                .child(ui::icon_action("rt-lean-close", "x", Theme::text_tertiary(), t("不说了")).on_click(self.on(Cmd::Roundtable(Do::Lean(None)), cx))));
        }
        card.into_any_element()
    }

    /// Where the guests stand between a focus's two ends: a dot each where it is now, a faint one where it was first
    /// when it moved, and in words which way each that moved went.
    fn roundtable_spectrum(&self, crux: &Crux, cx: &mut Context<Self>) -> Div {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return div() };
        let Some(axis) = &crux.axis else { return div() };
        const DOT: f32 = 14.;
        let mut guests: Vec<usize> = vec![];
        for position in &crux.positions { if position.at.is_some() && !guests.contains(&position.guest) { guests.push(position.guest) } }
        let mut bar = div().relative().h(px(28.)).mx(px(DOT / 2.))
            .child(div().absolute().left_0().right_0().top(px(13.)).h(px(2.)).rounded(px(1.)).bg(Theme::line_strong()))
            .child(div().absolute().left(relative(0.5)).top(px(9.)).w(px(1.)).h(px(10.)).bg(Theme::line_strong()));
        let mut went = vec![];
        for guest in guests {
            let placed: Vec<&roundtable::Position> = crux.of(guest).into_iter().filter(|position| position.at.is_some()).collect();
            let (Some(first), Some(now)) = (placed.first(), placed.last()) else { continue };
            let (from, to) = (first.at.unwrap_or(50), now.at.unwrap_or(50));
            let you = guest == YOU;
            let colour = if you { Theme::accent() } else { guest_colour(rt.look(guest)) };
            if from.abs_diff(to) >= 10 {
                bar = bar.child(div().absolute().left(relative(f32::from(from) / 100.)).top(px(10.)).ml(px(-4.)).size(px(8.)).rounded_full().bg(colour).opacity(0.35));
                let end = if to < from { &axis.left } else { &axis.right };
                went.push(tf!("{} 向「{}」靠拢", "{} moved towards “{}”", rt.name(guest), end));
            }
            let tip = format!("{}{}{}（{}）", rt.name(guest), tf!("：", ": "), now.text, to);
            let dot = div().id(SharedString::from(format!("rt-dot-{}-{guest}", crux.letter))).absolute().left(relative(f32::from(to) / 100.)).top(px(7.)).ml(px(-DOT / 2.)).size(px(DOT)).rounded_full().border_2().border_color(Theme::bg_body()).tooltip(ui::tip(tip));
            bar = bar.child(if you { dot.bg(Theme::bg_body()).border_color(colour) } else {
                dot.bg(colour).cursor_pointer().on_click(self.on(Cmd::Roundtable(Do::Find(Find::Speech(now.round, guest))), cx))
            });
        }
        let ends = div().flex().items_start().justify_between().gap(px(12.)).text_size(text_px(11.5)).line_height(text_px(16.)).text_color(Theme::text_tertiary())
            .child(div().flex_1().min_w_0().child(axis.left.clone()))
            .child(div().flex_1().min_w_0().flex().justify_end().text_right().child(axis.right.clone()));
        div().flex().flex_col().gap(px(2.)).py(px(4.)).px(px(4.)).rounded(px(8.)).bg(Theme::bg_sunken())
            .child(bar)
            .child(ends)
            .children((!went.is_empty()).then(|| div().pt(px(2.)).text_size(text_px(11.5)).line_height(text_px(16.)).text_color(Theme::text_secondary()).child(went.join(tf!("；", "; ").as_str()))))
    }

    /// Every citation of the speeches, those not found first, each with who made it (leading to the speech) and
    /// its page when it has one.
    pub(crate) fn roundtable_evidence(&self, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let run = &rt.run;
        if rt.evidence.is_empty() { return }
        let (verified, checked) = run.checked();
        rows.push(ui::caption(tn!("引用与出处 {n}", "{n} cited", rt.evidence.len(), "work")).pt(px(10.)).into_any_element());
        if checked > 0 {
            rows.push(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(tf!("核对了 {} 条引用，{} 条已核实（查到网页、DOI 或文献记录），其余标「待核实」，排在前面", "{} citations checked, {} verified (a page, a DOI or a record was found); the rest are marked unverified and listed first", checked, verified)).into_any_element());
        }
        let shown = if rt.all_evidence { rt.evidence.len() } else { FIRST_CITES.min(rt.evidence.len()) };
        for (n, evidence) in rt.evidence.iter().take(shown).enumerate() {
            let cite = &evidence.cite;
            let title = if cite.title.is_empty() { cite.record.clone() } else { cite.title.clone() };
            let source = cite.source.map(|n| format!("S{n}"));
            let place = [source.unwrap_or_default(), cite.year.clone()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
            let by = evidence.said.iter().map(|(round, guest)| {
                let look = rt.look(*guest);
                div().id(SharedString::from(format!("rt-ev-{n}-{round}-{guest}"))).flex_none().text_color(guest_colour(look)).cursor_pointer().hover(|s| s.underline())
                    .tooltip(ui::tip(t("看原话")))
                    .child(format!("R{round}·{}", rt.name(*guest)))
                    .on_click(self.on(Cmd::Roundtable(Do::Find(Find::Speech(*round, *guest))), cx))
            }).collect::<Vec<_>>();
            rows.push(div().flex().items_start().gap(px(8.)).text_size(text_px(12.)).line_height(text_px(18.))
                .child(checked_chip(cite.checked))
                .child(div().flex_1().min_w_0().flex().flex_col()
                    .child(self.selectable(format!("rt-ev-{n}"), title, cx).text_color(Theme::text()))
                    .child(div().flex().flex_wrap().items_center().gap(px(6.)).text_color(Theme::text_tertiary())
                        .when(!place.is_empty(), |d| d.child(place))
                        .children(run.link_of(cite).map(|url| link_chip(format!("rt-ev-link-{n}"), t("打开").into(), url, self, cx)))
                        .child(t("引用者："))
                        .children(by)))
                .into_any_element());
        }
        if rt.evidence.len() > FIRST_CITES {
            let label = if rt.all_evidence { t("收起").to_string() } else { tf!("显示全部 {} 条", "Show all {}", rt.evidence.len()) };
            rows.push(div().child(ui::ghost_button("rt-ev-all", None, Some(label.into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::Roundtable(Do::AllEvidence(!rt.all_evidence)), cx))).into_any_element());
        }
    }
}
