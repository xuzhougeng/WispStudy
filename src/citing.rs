//! 被引: the other face of 参考文献 (`references.rs`), switched to in the tab's head: who cites the paper on show and
//! how often, as a citation index has it (`wisp_core::citedby`). Nothing is asked until the person asks, since asking
//! sends the paper's DOI or PMID: OpenAlex first, and Europe PMC and Semantic Scholar after it when it does not
//! answer. What came stays while the paper is on show; later pages are asked of the index that gave the first.
//! Each work ends in the button of an entry of 参考文献: the paper it is, when the library has it, else taken in.

use crate::app::{Cmd, Tab, Workspace};
use crate::i18n::t;
use crate::library_find::Adding;
use crate::references::Do;
use crate::rows::Rows;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::citedby::{self, Citing, Order, Source, Work};
use wisp_core::model::Paper;

/// The widest a work's lines are set, as an entry of 参考文献.
const TEXT_W: f32 = 760.;
const END_W: f32 = 24.;
const GAP: f32 = 10.;

/// The works citing the paper on show.
#[derive(Default)]
pub struct CitedBy {
    /// The paper on show when they were asked for; empty before.
    of: String,
    /// The paper as the index that answered holds it.
    work: Option<Work>,
    citing: Vec<Citing>,
    /// The paper of the library each work is.
    held: Vec<Option<String>>,
    /// How many the index lists in all.
    total: u64,
    /// The pages asked for so far.
    pages: usize,
    order: Order,
    /// Why the indexes asked before the one that answered did not.
    passed: Vec<String>,
    /// Why none answered.
    none: String,
    working: bool,
    /// Counts the requests: an answer to one that is no longer the last (the order changed meanwhile) is let go.
    asked: u64,
    /// The library being made of the works listed.
    making: bool,
    scroll: ScrollHandle,
    rows: Rows,
}

impl CitedBy {
    /// The library was read again: which of the works it holds is looked at anew.
    pub(crate) fn rehold(&mut self, papers: &[Paper]) {
        if !self.citing.is_empty() { self.held = citedby::holding(&self.citing, papers) }
    }

    /// The same paper's works stay; another's are let go.
    pub(crate) fn of(&mut self, paper: &str) {
        if self.of != paper { *self = CitedBy { of: paper.to_string(), order: self.order, ..Default::default() } }
    }
}

impl Workspace {
    /// Asks for the first page of the works citing the paper on show, or the next, in the background.
    pub(crate) fn ask_citing(&mut self, more: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(paper) = lib.selected_paper().cloned() else { return };
        let cited = &mut lib.references.cited_by;
        cited.of(&paper.id);
        if cited.working && more { return }
        let (order, page) = (cited.order, if more { cited.pages + 1 } else { 1 });
        // The index that answered first is asked for every later page, and in another order.
        let work = cited.work.clone();
        if more && work.is_none() { return }
        cited.working = true;
        cited.asked += 1;
        let asked_as = cited.asked;
        if !more { cited.none.clear() }
        let (library, papers) = (lib.info.id.clone(), lib.papers.clone());
        let asked = cx.background_executor().spawn(async move {
            let fetch = &wisp_net::get_text;
            let found = match work {
                Some(work) => work.source.citing(&work, order, page, citedby::PAGE, fetch).map(|page| citedby::Found { work, page: Some(page), passed: vec![] }),
                None => citedby::cited_by(&paper, &Source::ALL, order, page, citedby::PAGE, fetch),
            }?;
            let held = found.page.as_ref().map_or_else(Vec::new, |page| citedby::holding(&page.citing, &papers));
            Ok::<_, String>((found, held))
        });
        let paper = lib.references.cited_by.of.clone();
        cx.spawn(async move |this, cx| {
            let came = asked.await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library) else { return };
                let cited = &mut lib.references.cited_by;
                if cited.of != paper || cited.asked != asked_as { return }
                cited.working = false;
                match came {
                    Ok((found, held)) => {
                        let listed = found.page.unwrap_or_default();
                        if !more { (cited.citing, cited.held, cited.passed) = (vec![], vec![], found.passed) }
                        cited.citing.extend(listed.citing);
                        cited.held.extend(held);
                        (cited.total, cited.pages, cited.work) = (listed.total, page, Some(found.work));
                    }
                    Err(error) if more => this.fail(error, cx),
                    Err(error) => cited.none = error,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn run_citing(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let cited = &mut lib.references.cited_by;
        match what {
            Do::Citing => self.ask_citing(false, cx),
            Do::CitingMore => self.ask_citing(true, cx),
            Do::CitingOrder(order) => {
                if cited.order == order { return }
                // The works are asked anew in the other order; the count and the index stay.
                (cited.order, cited.citing, cited.held, cited.pages) = (order, vec![], vec![], 0);
                if cited.work.is_some() { self.ask_citing(false, cx) }
            }
            Do::CitingLibrary => self.make_citing_library(cx),
            Do::CitingAdd(at) => {
                if let Some(id) = cited.held.get(at).cloned().flatten() { return self.run(Cmd::OpenPaper(id, Tab::Info), window, cx) }
                let Some(work) = cited.citing.get(at) else { return };
                let (text, doi) = (work.text(), work.doi.clone());
                self.add_reference(text, doi, window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// The works listed, and the paper they cite, made a library of their own in the background (`citing_library`);
    /// a note says when it stands, with the way to it.
    fn make_citing_library(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(paper) = lib.selected_paper().cloned() else { return };
        let cited = &mut lib.references.cited_by;
        let Some(source) = cited.work.as_ref().map(|work| work.source).filter(|_| cited.of == paper.id && !cited.citing.is_empty() && !cited.making) else { return };
        cited.making = true;
        let (works, root, library) = (cited.citing.clone(), self.root.clone(), lib.info.id.clone());
        let made = cx.background_executor().spawn(async move { wisp_core::tools::citing_library(&root, &paper, &works, source, "").map_err(|e| format!("{e:#}")) });
        cx.spawn(async move |this, cx| {
            let made = made.await;
            this.update(cx, |this, cx| {
                if let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library) { lib.references.cited_by.making = false }
                this.libraries = wisp_core::libraries::list(&this.root);
                match made {
                    Ok(made) => {
                        let (id, name, papers) = (made["id"].as_str().unwrap_or("").to_string(), made["name"].as_str().unwrap_or("").to_string(), made["papers"].as_u64().unwrap_or(0));
                        this.say_with(tf!("已建成文献库「{name}」，{papers} 篇（含这篇本身）。在那里查找全文后，引文图会列出每篇引用它的原句。", "Made the library “{name}”, {papers} papers with this one. Once their full texts are found there, the citation graph lists the sentences that cite it."), t("打开"), Cmd::OpenLibrary(id), cx);
                    }
                    Err(error) => this.fail(error, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn render_citing(&mut self, width: f32, head: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let Some(lib) = self.lib.as_ref() else { return div().into_any_element() };
        let paper = lib.selected_paper();
        let cited = &lib.references.cited_by;
        let mine = paper.is_some_and(|paper| paper.id == cited.of);
        let page = div().flex().flex_col().size_full().child(head);
        if !mine || cited.work.is_none() {
            if mine && cited.working {
                return page.child(div().flex().flex_1().items_center().justify_center().child(ui::spinner("citing-asking", 16., Theme::text_tertiary()))).into_any_element();
            }
            let known = paper.is_some_and(|paper| !paper.doi.trim().is_empty() || !paper.pmid.trim().is_empty());
            let hint = match () {
                _ if !known => t("这篇文献没有 DOI 或 PMID，没法查被引。可以在「信息」里补上 DOI。").to_string(),
                _ if mine && !cited.none.is_empty() => tf!("{}可以稍后再试。", "{} Try again later.", crate::i18n::reasons(&cited.none)),
                _ => t("查询时会把这篇文献的 DOI 或 PMID 发给 OpenAlex；它答不上时，依次问 Europe PMC 和 Semantic Scholar。").to_string(),
            };
            let empty = ui::empty_state("quote", t("引用这篇文献的文献"), &hint)
                .when(known, |d| d.child(ui::secondary_button("citing-ask", t("查询被引")).on_click(self.on(Cmd::References(Do::Citing), cx))))
                .flex_1();
            return page.child(empty).into_any_element();
        }
        let aside = 32. + END_W + GAP;
        let text_w = (width - aside).clamp(120., TEXT_W);
        let edge = 16. + ((width - aside - text_w) / 2.).max(0.);
        let look = crate::rows::look();
        cited.rows.frame();
        let rows: Vec<AnyElement> = cited.citing.iter().enumerate().map(|(at, work)| {
            let text = work.text();
            let held = cited.held.get(at).cloned().flatten();
            let state = held.map(Adding::Done);
            let state = state.as_ref().or_else(|| lib.adding.get(&text));
            let shown = match state { None => 0, Some(Adding::Working) => 1, Some(Adding::Done(_)) => 2 };
            let print = crate::memo::key((look, text_w.to_bits(), edge.to_bits(), &text, work.cited, shown));
            cited.rows.row(&cited.scroll, at as u64, print, shown == 1, None, || {
                let mut said: Vec<String> = vec![];
                if !work.authors.is_empty() { said.push(work.authors_short()) }
                if !work.journal.is_empty() { said.push(work.journal.clone()) }
                if let Some(year) = work.year { said.push(year.to_string()) }
                said.push(tn!("被引 {n}", "cited by {n}", work.cited as usize, "work"));
                let title = if work.title.is_empty() { t("（没有题目）").to_string() } else { work.title.clone() };
                div()
                    .id(("citing", at))
                    .flex()
                    .items_start()
                    .gap(px(GAP))
                    .px(px(edge))
                    .py(px(6.))
                    .hover(|s| s.bg(Theme::hover()))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(text_w))
                            .child(self.selectable(format!("citing-{at}"), title, cx).text_size(text_px(13.)).line_height(theme::body_line(20.)).text_color(Theme::text()))
                            .child(div().text_size(text_px(12.)).line_height(theme::body_line(18.)).text_color(Theme::text_tertiary()).child(said.join(" · "))),
                    )
                    .child(self.render_add(at, &text, state, Cmd::References(Do::CitingAdd(at)), cx))
                    .into_any_element()
            })
        }).collect();
        let more = (cited.citing.len() as u64) < cited.total && !cited.citing.is_empty();
        let here = cited.held.iter().flatten().count();
        let mut listed = vec![tf!("已列 {} / {} 篇", "{} of {} listed", cited.citing.len(), grouped(cited.total))];
        if here > 0 { listed.push(tf!("文献库里有 {here} 篇", "{here} in this library")) }
        let make = if cited.making { t("正在建文献库…").to_string() } else { tf!("把这 {} 篇建成文献库", "Make a library of these {}", cited.citing.len()) };
        let foot = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .py(px(12.))
            .when(cited.working, |d| d.child(ui::spinner("citing-more-asking", 14., Theme::text_tertiary())))
            .when(!cited.working && !cited.citing.is_empty(), |d| {
                d.child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(listed.join(" · ")))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .when(more, |d| d.child(ui::secondary_button("citing-more", tf!("再列 {} 篇", "List {} more", citedby::PAGE)).on_click(self.on(Cmd::References(Do::CitingMore), cx))))
                            .child(ui::secondary_button("citing-library", make).when(!cited.making, |d| d.on_click(self.on(Cmd::References(Do::CitingLibrary), cx))).tooltip(ui::tip(t("新建一个文献库，放进这篇文献和上面列出的引用它的文献（只有题录）。在新库里查找全文后，引文图会画出谁引用了它，点一条线看引用它的原句。原来的文献库不变。")))),
                    )
            });
        page.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(div().id("citing").flex().flex_col().size_full().overflow_y_scroll().track_scroll(&cited.scroll).py(px(6.)).children(rows).child(foot))
                .child(crate::scrollbar::scrollbar("citing-bar", cited.scroll.clone())),
        )
        .into_any_element()
    }

    /// What the head of 被引 says once an index answered: the count and whose it is, how many are listed and how many
    /// of them the library has, which indexes did not answer, and the order where the index sorts.
    pub(crate) fn render_citing_said(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lib = self.lib.as_ref()?;
        let cited = &lib.references.cited_by;
        let work = cited.work.as_ref().filter(|_| lib.selected.as_deref() == Some(cited.of.as_str()))?;
        let said = [tf!("被引 {}", "Cited by {}", grouped(work.cited)), work.source.name().to_string()];
        let passed = cited.passed.join("");
        let sorts = work.source.sorts() && cited.total > 1;
        let chosen = match cited.order { Order::Cited => 0, Order::Newest => 1 };
        Some(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .child(div().min_w_0().truncate().child(said.join(" · ")))
                .when(!passed.is_empty(), |d| d.child(div().id("citing-passed").flex_none().text_color(Theme::warning()).child(tf!("{} 没答上", "{} did not answer", Source::ALL.iter().take_while(|source| **source != work.source).map(|source| source.name()).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" }))).tooltip(ui::tip(tf!("没有答上的：{}几家收录的范围不同，次数也不同。", "Did not answer: {} The indexes cover different journals, so their counts differ.", crate::i18n::reasons(&passed))))))
                .child(div().flex_1())
                .when(sorts, |d| d.child(crate::settings::segmented("citing-order", vec![(t("被引最多"), Cmd::References(Do::CitingOrder(Order::Cited))), (t("最新"), Cmd::References(Do::CitingOrder(Order::Newest)))], chosen, self, cx).text_size(text_px(12.))))
                .into_any_element(),
        )
    }
}

/// A count with its thousands set apart: 36,655.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) { out.push(',') }
        out.push(digit);
    }
    out
}
