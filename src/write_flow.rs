//! 创作流程: four steps a manuscript goes through, as a band under the manuscript's bar (定方向, 补资料, 成稿,
//! 发布准备). The band is one line of progress (design rule 6: it says where things stand, a step done has its
//! tick) and under it the one step looked at, the next to do unless the person chose another.
//!
//! Only 定方向 keeps something of its own: the manuscript's `Direction` (`wisp_core::manuscript`), written in four
//! fields here and given to the conversation that writes the manuscript with every question (`compose::note`). The
//! other steps are read off what the library and the manuscript already hold, and lead to the pages that do them.
//! What hands work to the assistant (a request put in its box, never sent unasked) is there only while it writes:
//! in the mode where the person writes nothing is passed to an assistant (design.md, the closing list).

use crate::app::{Cmd, Page, Talk, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::menus::MenuKind;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::manuscript::{self, DIRECTION_PARTS, Direction, Manuscript};

/// The steps: their names, and what each is for (said on hover over its name).
const STEPS: [(&str, &str); 4] = [
    ("定方向", "动笔前先想清楚：这篇要让读者记住什么，从哪里切入，写给谁，不写什么。助手写作时照着它来。"),
    ("补资料", "按方向检索文献，在筛选里决定纳入哪些。"),
    ("成稿", "按大纲一节一节写，论断都配上文献里的原句。"),
    ("发布准备", "定题目、写摘要，查一遍空着的节和找不到文献的引用，再导出。"),
];

/// What each field of 定方向 asks for, by the key of `DIRECTION_PARTS`.
const PLACEHOLDERS: [&str; 4] = [
    "读者读完要记住的一个判断，例如：土壤紧实通过乙烯抑制根毛伸长",
    "从哪里切入，和已有研究比新在哪里",
    "投稿期刊和读者，例如：Plant Cell 的发育生物学读者",
    "不展开的相关话题，例如：不讨论侧根",
];

/// The ids of the four fields, which must be static.
const FIELD_IDS: [&str; 4] = ["flow-claim", "flow-angle", "flow-readers", "flow-bounds"];

/// From how wide a column the fields of 定方向 stand two a row.
const TWO_A_ROW: f32 = 620.;
/// How tall a field of 定方向 grows before it scrolls in itself.
const FIELD_HEIGHT: f32 = 84.;

/// What the band can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Show the band, or put it away.
    Open(bool),
    /// Look at a step (an index of `STEPS`).
    Step(usize),
    /// Put a request in the box of the conversation that writes (only while it does).
    Ask(Request),
}

/// What the band asks the assistant to do, said in the request's words when it is put in the box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    /// Help settle the direction: offer a few ways to put each part, write nothing in the manuscript.
    Direction,
    /// Hold the library against the direction: what each claim has to stand on, what is missing and how to search for it.
    Sources,
    /// Write the next section that has nothing yet.
    Next,
    /// Titles, an abstract, highlights, keywords and a letter to the editor, in the conversation only.
    Publish,
}

/// The band's state in `Writing`.
#[derive(Default)]
pub struct Flow {
    pub open: bool,
    /// The step the person chose to look at; none follows the next to do.
    chosen: Option<usize>,
    /// The fields of 定方向, for the manuscript they were made for.
    fields: Option<Fields>,
}

struct Fields {
    of: String,
    inputs: [Entity<TextInput>; 4],
    _subscriptions: Vec<Subscription>,
}

/// Where a manuscript stands, read off what is there: what every line of the band says.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Standing {
    pub settled: bool,
    pub papers: usize,
    pub waiting: usize,
    pub cited: usize,
    /// Of the sections to be written (not the abstract, and not one whose text is in its subsections): how many
    /// have words, and the first few that have none (id, number, name).
    pub written: usize,
    pub to_write: usize,
    pub empty: Vec<(String, String, String)>,
    pub titled: bool,
    /// Whether the manuscript has an abstract to write, and whether it has words.
    pub abstract_kind: bool,
    pub abstract_written: bool,
    pub unresolved: bool,
}

impl Standing {
    pub fn read(manuscript: &Manuscript, papers: usize, waiting: usize, cited: usize, unresolved: bool) -> Standing {
        let numbers = manuscript::numbers(&manuscript.sections);
        let (mut written, mut to_write, mut empty) = (0, 0, vec![]);
        let (mut abstract_kind, mut abstract_written) = (false, false);
        for (at, section) in manuscript.sections.iter().enumerate() {
            let has_words = !section.body.trim().is_empty();
            if section.kind == "abstract" {
                abstract_kind = true;
                abstract_written |= has_words;
                continue;
            }
            // A section with subsections may say nothing of its own: what is under it is its text.
            if manuscript::under(&manuscript.sections, at).len() > 1 && !has_words { continue }
            to_write += 1;
            if has_words { written += 1 } else { empty.push((section.id.clone(), numbers.get(at).cloned().unwrap_or_default(), section.name.clone())) }
        }
        Standing { settled: manuscript.direction.settled(), papers, waiting, cited, written, to_write, empty, titled: !manuscript.title.trim().is_empty(), abstract_kind, abstract_written, unresolved }
    }

    /// Whether each step is done: a direction with its claim; papers to write from; every section written; and a
    /// title, an abstract where there is one, nothing left empty and every citation found.
    pub fn done(&self) -> [bool; 4] {
        let drafted = self.to_write > 0 && self.empty.is_empty();
        [self.settled, self.papers > 0, drafted, drafted && self.titled && (!self.abstract_kind || self.abstract_written) && !self.unresolved]
    }

    /// The step to do next: the first not done, the last when all are.
    pub fn next(&self) -> usize {
        self.done().iter().position(|done| !done).unwrap_or(STEPS.len() - 1)
    }
}

/// The request put in the box for each `Request`, in the language the window speaks.
fn request_words(request: Request, next: Option<&str>) -> String {
    match request {
        Request::Direction => t("帮我理清这份稿件的方向：根据文献库里的文献和稿件已写的内容，就核心观点、角度与新意、写给谁、不写什么，各给两三种说法，说明各自的依据和取舍。先不要动笔，也不要改稿件，我选定后自己填进「定方向」。").to_string(),
        Request::Sources => t("按这份稿件的方向，看文献库里的文献够不够撑起要说的话：逐条列出要立的论断，各自已有哪几篇文献可依据（带原句），哪些还没有依据；没有的给出可以拿去检索的英文检索式。先不要改稿件。").to_string(),
        Request::Next => match next {
            Some(name) => tf!("按方向写「{}」：先看文献库里同一部分是怎么写的，论断都配上文献里的原句。", "Following the direction, write \u{201c}{}\u{201d}: first look at how the library's papers write the same part, and give every claim a sentence from a paper.", name),
            None => t("按方向把还空着的节写出来，一次一节，论断都配上文献里的原句。").to_string(),
        },
        Request::Publish => t("这份稿件要投出去了。按方向和全文，在对话里给出：五个题目（各说一句取舍）、一版摘要、三到五条要点（highlights）、五个关键词，和一封给编辑的投稿信草稿。只写在对话里，不要改稿件，我挑好了再说。").to_string(),
    }
}

impl Workspace {
    pub(crate) fn run_flow(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let flow = &mut lib.writing.flow;
        match what {
            Do::Open(open) => {
                flow.open = open;
                flow.chosen = None;
            }
            // The step that is next is looked at by following it: chosen, it would stay when the next moves on.
            Do::Step(step) => flow.chosen = Some(step),
            Do::Ask(request) => self.flow_ask(request, window, cx),
        }
        cx.notify();
    }

    /// The request in the box of the conversation that writes, after what was typed there, with the keyboard in it.
    fn flow_ask(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings.agent_writing { return }
        self.agent_attend(cx);
        let Some(lib) = self.lib.as_ref() else { return };
        let next = lib.writing.current().and_then(|manuscript| self.flow_standing(manuscript).empty.first().map(|(_, _, name)| name.clone()));
        let words = request_words(request, next.as_deref());
        let input = lib.chat(Talk::Write).input.clone();
        input.update(cx, |input, cx| {
            let typed = input.text().trim_end().to_string();
            input.set_text(&if typed.is_empty() { words } else { format!("{typed}\n{words}") }, cx);
        });
        input.read(cx).focus(window);
    }

    fn flow_standing(&self, manuscript: &Manuscript) -> Standing {
        let Some(lib) = self.lib.as_ref() else { return Standing::default() };
        let (cited, unresolved, _) = self.references_row();
        Standing::read(manuscript, lib.papers.len(), lib.inbox.len(), cited, unresolved)
    }

    /// Before the band is drawn: the fields of 定方向 for the manuscript on show, made anew when it is another.
    pub(crate) fn flow_tend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let writing = &lib.writing;
        if !writing.flow.open { return }
        let Some(manuscript) = writing.current() else { return };
        if writing.flow.fields.as_ref().is_some_and(|fields| fields.of == manuscript.id) { return }
        let of = manuscript.id.clone();
        let parts = manuscript.direction.parts().map(str::to_string);
        let inputs: [Entity<TextInput>; 4] = std::array::from_fn(|n| {
            let (placeholder, text) = (PLACEHOLDERS[n], parts[n].clone());
            cx.new(|cx| {
                let mut input = TextInput::new(placeholder, cx).multiline(1).with_text(&text);
                input.follow = Some(ScrollHandle::new());
                input
            })
        });
        let subscriptions = inputs.iter().enumerate().map(|(n, input)| {
            cx.subscribe_in(input, window, move |this, input, event: &InputEvent, _, cx| {
                if *event != InputEvent::Changed { return }
                let typed = input.read(cx).text().to_string();
                this.flow_typed(n, typed, cx);
            })
        }).collect();
        if let Some(lib) = self.lib.as_mut() { lib.writing.flow.fields = Some(Fields { of, inputs, _subscriptions: subscriptions }) }
    }

    /// A part of the direction typed: kept at once, as the requirement is, for the manuscript the fields were made for.
    fn flow_typed(&mut self, part: usize, text: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(of) = lib.writing.flow.fields.as_ref().map(|fields| fields.of.clone()) else { return };
        let Some(manuscript) = lib.writing.manuscripts.iter_mut().find(|manuscript| manuscript.id == of) else { return };
        let mut direction: Direction = manuscript.direction.clone();
        let Some(slot) = direction.part_mut(DIRECTION_PARTS[part].0) else { return };
        if *slot == text { return }
        *slot = text;
        if let Err(err) = lib.store.set_manuscript_direction(&of, &direction) { return self.fail(tf!("稿件的方向没有保存：{err:#}", "The manuscript's direction was not saved: {err:#}"), cx) }
        manuscript.direction = direction;
        cx.notify();
    }

    /// The band under the manuscript's bar while 创作流程 is on: a line of progress, then the step looked at.
    pub(crate) fn render_write_flow(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lib = self.lib.as_ref()?;
        let writing = &lib.writing;
        if !writing.flow.open || writing.reading { return None }
        let manuscript = writing.current()?;
        let standing = self.flow_standing(manuscript);
        let done = standing.done();
        let next = standing.next();
        let shown = writing.flow.chosen.unwrap_or(next);
        let agent = self.settings.agent_writing;

        // The line of progress: a tick for a step done, the number of the others, the one looked at in the accent.
        let steps = STEPS.iter().enumerate().map(|(n, (name, about))| {
            let looked = n == shown;
            let color = if looked { Theme::accent() } else if done[n] { Theme::text_secondary() } else { Theme::text_tertiary() };
            let mark = if done[n] {
                ui::icon("check", 12., if looked { Theme::accent() } else { Theme::success() }).into_any_element()
            } else {
                div().text_size(text_px(11.)).child(format!("{}", n + 1)).into_any_element()
            };
            // 成稿 says how far it got.
            let count = (n == 2 && standing.to_write > 0 && !done[n]).then(|| format!("{}/{}", standing.written, standing.to_write));
            div()
                .id(("write-flow-step", n))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(5.))
                .h(text_px(24.))
                .px(px(7.))
                .rounded(px(6.))
                .text_size(text_px(12.5))
                .text_color(color)
                .when(looked, |d| d.bg(Theme::accent_soft()).font_weight(FontWeight::MEDIUM))
                .when(!looked, |d| d.cursor_pointer().hover(|d| d.bg(Theme::hover())))
                .child(mark)
                .child(t(name).to_string())
                .when_some(count, |d, count| d.child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(count)))
                .tooltip(ui::tip(t(about)))
                .on_click(self.on(Cmd::Flow(Do::Step(n)), cx))
                .into_any_element()
        });
        let mut line = div().flex().flex_none().items_center().gap(px(2.)).min_w_0();
        for (n, step) in steps.enumerate() {
            if n > 0 { line = line.child(div().flex_none().w(px(10.)).h(px(1.)).bg(Theme::line_strong())) }
            line = line.child(step);
        }
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(ui::icon("waypoints", 14., Theme::text_secondary()))
            .when(width >= 560., |d| d.child(div().flex_none().text_size(text_px(12.5)).font_weight(FontWeight::MEDIUM).text_color(Theme::text_secondary()).child(t("创作流程").to_string())))
            .child(div().flex_1().min_w_0().flex().child(line))
            .child(ui::ghost_button("write-flow-close", Some("x"), None).size(text_px(24.)).tooltip(ui::tip(t("收起创作流程"))).on_click(self.on(Cmd::Flow(Do::Open(false)), cx)));

        let body = match shown {
            0 => self.render_flow_direction(width, agent, window, cx),
            1 => self.render_flow_sources(&standing, agent, cx),
            2 => self.render_flow_draft(&standing, agent, cx),
            _ => self.render_flow_publish(&standing, agent, cx),
        };
        Some(
            div()
                .id("write-flow")
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(8.))
                .px(px(16.))
                .py(px(8.))
                .border_b_1()
                .border_color(Theme::line())
                .child(head)
                .child(body)
                .into_any_element(),
        )
    }

    /// 定方向: the four parts in fields, two a row where the column has room.
    fn render_flow_direction(&self, width: f32, agent: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(fields) = self.lib.as_ref().and_then(|lib| lib.writing.flow.fields.as_ref()) else { return div().into_any_element() };
        let two = width >= TWO_A_ROW;
        // A pixel width each, so a wrapping field is measured as it is drawn (CLAUDE.md, the text input).
        let inner = (width - 32.).max(200.);
        let each = if two { (inner - 12.) / 2. } else { inner };
        let field = |n: usize| {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(3.))
                .w(px(each))
                .child(div().text_size(text_px(11.5)).text_color(Theme::text_secondary()).child(t(DIRECTION_PARTS[n].1).to_string()))
                .child(ui::field_up_to(FIELD_IDS[n], FIELD_HEIGHT, &fields.inputs[n], window, cx))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().flex_wrap().gap(px(12.)).children((0..4).map(field)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(agent, |d| d.child(flow_button("write-flow-ask-direction", t("请助手帮我理清"), true).on_click(self.on(Cmd::Flow(Do::Ask(Request::Direction)), cx))))
                    .child(flow_button("write-flow-explore", t("还没想清楚：去探索"), false).tooltip(ui::tip(t("从一个关键词出发，让助手展开成想法和文献，在画布上挑出要写的方向"))).on_click(self.on(Cmd::Explore(crate::explore::Do::Start(vec![])), cx))),
            )
            .into_any_element()
    }

    /// 补资料: what the library holds for the manuscript, and the pages where more comes in.
    fn render_flow_sources(&self, standing: &Standing, agent: bool, cx: &mut Context<Self>) -> AnyElement {
        let said = if standing.papers == 0 {
            t("文献库里还没有文献：先检索，或把手头的文献拖进来。").to_string()
        } else {
            tn!("文献库里有 {n} 篇文献，稿件引用了其中 {} 篇。", "The library holds {n}; the manuscript cites {} of them.", standing.papers, "paper", standing.cited)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(flow_said(said))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .when(agent && standing.papers > 0, |d| d.child(flow_button("write-flow-ask-sources", t("请助手按方向查缺"), true).on_click(self.on(Cmd::Flow(Do::Ask(Request::Sources)), cx))))
                    .child(flow_button("write-flow-search", t("检索文献"), !agent || standing.papers == 0).on_click(self.on(Cmd::SetPage(Page::Sources), cx)))
                    .when(standing.waiting > 0, |d| d.child(flow_button("write-flow-screen", tn!("筛选（{n} 篇待定）", "Screen ({n} waiting)", standing.waiting, "paper").as_str(), false).on_click(self.on(Cmd::SetPage(Page::Screen), cx)))),
            )
            .into_any_element()
    }

    /// 成稿: how much is written, and the sections still empty, a click away.
    fn render_flow_draft(&self, standing: &Standing, agent: bool, cx: &mut Context<Self>) -> AnyElement {
        let said = if standing.to_write == 0 {
            t("大纲里还没有要写的节。").to_string()
        } else if standing.empty.is_empty() {
            tn!("{n} 节都写了。", "All {n} have text.", standing.to_write, "section")
        } else {
            tn!("写了 {} 节，还有 {n} 节空着：", "{} written, {n} still empty:", standing.empty.len(), "section", standing.written)
        };
        let chips = standing.empty.iter().take(8).map(|(id, number, name)| {
            let label = if number.is_empty() { name.clone() } else { format!("{number} {name}") };
            div()
                .id(SharedString::from(format!("write-flow-section-{id}")))
                .flex_none()
                .h(text_px(24.))
                .px(px(8.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .border_1()
                .border_color(Theme::line_strong())
                .text_size(text_px(12.))
                .text_color(Theme::text())
                .cursor_pointer()
                .hover(|d| d.bg(Theme::hover()))
                .child(ui::one_line(&label))
                .on_click(self.on(Cmd::PickSection(id.clone()), cx))
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(flow_said(said))
            .children(chips)
            .when(standing.empty.len() > 8, |d| d.child(flow_said(tf!("等 {} 节", "and {} more", standing.empty.len() - 8))))
            .when(agent && !standing.empty.is_empty(), |d| d.child(flow_button("write-flow-ask-next", t("请助手写下一节"), true).on_click(self.on(Cmd::Flow(Do::Ask(Request::Next)), cx))))
            .into_any_element()
    }

    /// 发布准备: what a reader of the export would find missing, then the export.
    fn render_flow_publish(&self, standing: &Standing, agent: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut checks: Vec<(bool, String)> = vec![(standing.titled, if standing.titled { t("题目已定").into() } else { t("还没有题目").into() })];
        if standing.abstract_kind { checks.push((standing.abstract_written, if standing.abstract_written { t("摘要已写").into() } else { t("摘要还空着").into() })) }
        checks.push((standing.empty.is_empty(), if standing.empty.is_empty() { t("没有空着的节").into() } else { tn!("{n} 节还空着", "{n} still empty", standing.empty.len(), "section") }));
        checks.push((!standing.unresolved, if standing.unresolved { t("有引用找不到文献").into() } else { t("引用都找得到文献").into() }));
        let check = |n: usize, (ok, said): (bool, String)| {
            div()
                .id(("write-flow-check", n))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(5.))
                .text_size(text_px(12.))
                .text_color(if ok { Theme::text_secondary() } else { Theme::text() })
                .child(if ok { ui::icon("check", 12., Theme::success()).into_any_element() } else { div().flex_none().size(px(6.)).mx(px(3.)).rounded(px(3.)).bg(Theme::warning()).into_any_element() })
                .child(said)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().flex_wrap().gap_x(px(16.)).gap_y(px(6.)).children(checks.into_iter().enumerate().map(|(n, one)| check(n, one))))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .when(agent, |d| d.child(flow_button("write-flow-ask-publish", t("请助手拟题目和摘要"), true).tooltip(ui::tip(t("五个题目、一版摘要、要点、关键词和投稿信草稿，只写在对话里"))).on_click(self.on(Cmd::Flow(Do::Ask(Request::Publish)), cx))))
                    .child(flow_button("write-flow-export", t("导出…"), !agent).on_click(self.on(Cmd::OpenMenu(MenuKind::ManuscriptExport), cx))),
            )
            .into_any_element()
    }
}

impl Workspace {
    /// `flow` shows the band, `flow:close` puts it away, `flow:<n>` looks at the n-th step (from 0), `flow:type;<n>;<text>`
    /// types into the n-th field of 定方向 (the band open on it and drawn once), `flow:ask;<n>` is the n-th request
    /// to the assistant (direction, sources, next, publish) (`WISP_STUDY_DEV`).
    #[cfg(debug_assertions)]
    pub(crate) fn flow_step(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut parts = arg.splitn(3, ';');
        let (what, n, rest) = (parts.next().unwrap_or(""), parts.next().and_then(|n| n.parse::<usize>().ok()), parts.next().unwrap_or(""));
        match (what, n) {
            ("", _) => self.run(Cmd::Flow(Do::Open(true)), window, cx),
            ("close", _) => self.run(Cmd::Flow(Do::Open(false)), window, cx),
            ("type", Some(n)) => {
                let field = self.lib.as_ref().and_then(|lib| lib.writing.flow.fields.as_ref()).and_then(|fields| fields.inputs.get(n).cloned());
                // As typed: the field says it changed.
                if let Some(field) = field { field.update(cx, |input, cx| { let all = 0..input.text().len(); input.replace_range(all, rest, cx) }) }
            }
            ("ask", Some(n)) => {
                let request = [Request::Direction, Request::Sources, Request::Next, Request::Publish];
                if let Some(request) = request.get(n) { self.run(Cmd::Flow(Do::Ask(*request)), window, cx) }
            }
            (step, _) => if let Ok(step) = step.parse::<usize>() { self.run(Cmd::Flow(Do::Step(step.min(STEPS.len() - 1))), window, cx) },
        }
    }
}

/// A line of the band that says how things stand.
fn flow_said(said: String) -> Div {
    div().flex_none().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(said)
}

/// A button of the band: the one that does the step stands out in the accent's colour, the others are quiet.
fn flow_button(id: &'static str, label: &str, main: bool) -> Stateful<Div> {
    ui::secondary_button(id, label.to_string()).h(text_px(26.)).px(px(9.)).text_size(text_px(12.)).when(main, |d| d.text_color(Theme::accent()))
}

#[cfg(test)]
mod tests {
    use super::{Request, Standing, request_words};
    use wisp_core::manuscript::{Direction, Manuscript, Section};

    fn section(id: &str, kind: &str, level: u8, body: &str) -> Section {
        Section { id: id.into(), name: id.into(), kind: kind.into(), level, body: body.into(), ..Default::default() }
    }

    #[test]
    fn steps_are_read_off_the_manuscript() {
        let mut manuscript = Manuscript { sections: vec![section("摘要", "abstract", 1, ""), section("导言", "introduction", 1, "Roots grow."), section("结果", "results", 1, ""), section("结果一", "results", 2, "A."), section("结果二", "results", 2, ""), section("讨论", "discussion", 1, "")], ..Default::default() };
        let standing = Standing::read(&manuscript, 3, 0, 1, false);
        // 结果 says nothing of its own and has subsections: not a section to write.
        assert_eq!((standing.written, standing.to_write), (2, 4));
        assert_eq!(standing.empty.iter().map(|(_, number, name)| format!("{number} {name}")).collect::<Vec<_>>(), ["3.2 结果二", "4 讨论"]);
        assert_eq!((standing.done(), standing.next()), ([false, true, false, false], 0));
        manuscript.direction = Direction { claim: "紧实土壤抑制根毛".into(), ..Default::default() };
        assert_eq!(Standing::read(&manuscript, 3, 0, 1, false).next(), 2);
        for at in [0, 4, 5] { manuscript.sections[at].body = "Text.".into() }
        // All written, no title yet: 发布准备 is next, and stays the step looked at once it is done too.
        assert_eq!(Standing::read(&manuscript, 3, 0, 1, false).done(), [true, true, true, false]);
        manuscript.title = "Compaction and root hairs".into();
        assert_eq!(Standing::read(&manuscript, 3, 0, 1, true).done(), [true, true, true, false]);
        let all = Standing::read(&manuscript, 3, 0, 1, false);
        assert_eq!((all.done(), all.next()), ([true, true, true, true], 3));
    }

    #[test]
    fn the_next_section_is_named_in_its_request() {
        assert!(request_words(Request::Next, Some("讨论")).contains("「讨论」"));
        assert!(!request_words(Request::Next, None).contains("「"));
    }
}
