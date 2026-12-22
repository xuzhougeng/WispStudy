//! What became of the citations of a file a manuscript was just made of, said over the manuscript until the person
//! puts it away. The line that says an import is done is gone in seconds, and what it would have to say here
//! changes the library and the text: the fields of EndNote, Zotero or Mendeley became the manuscript's own
//! citations and their works papers of the library (`manuscript::WordCites`), or the file cites by words typed by
//! hand, which stay words an export leaves alone (`manuscript::TypedCites`).
//!
//! For those the note offers to make them the manuscript's citations, and does it itself, with no model: asked once
//! (what will come into the library, what will change), it takes the file's list into the library
//! (`import_docx_references`, looked up on Crossref) and links every citation whose entries are surely papers of it
//! (`compose::link_typed`, `wisp_core::linkcite`). Then it says what was linked and what stays and why, keeps a way
//! back (the snapshots taken, put back at once), and offers the assistant only for what stays (`ai::LINK_CITES`).
//!
//! The note is the window's and lasts as long as the library is open: a manuscript opened again later says
//! nothing, and the command is still there to be typed.

use crate::app::{Cmd, Talk, Workspace};
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::manuscript::{Draft, TypedCites};

/// The fields of a reference manager that became the manuscript's citations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Taken {
    /// `EndNote`, `Zotero` or `Mendeley`.
    pub manager: String,
    pub cites: usize,
    /// The papers they name, and how many of those came into the library with the file.
    pub papers: usize,
    pub new: usize,
    /// Those in the file's tables and notes, which are written anew with the manuscript's own.
    pub beside: usize,
    /// The fields that stay as the file has them.
    pub left: usize,
    /// EndNote's fields the file has broken: typed citations now (`WordCites::broken`).
    pub broken: usize,
}

/// What a `.tex` file's citations and the files it is made of came to (`wisp_core::tex::file`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tex {
    /// The works of its `.bib` it cites, and how many of those came into the library with the file.
    pub works: usize,
    pub new: usize,
    /// The keys no `.bib` has, and the files that were not beside it.
    pub unknown: Vec<String>,
    pub missing: Vec<String>,
}

/// What the note's linking of the typed citations did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Linked {
    pub places: usize,
    pub papers: usize,
    /// Of the list's works, those that came into the library for it.
    pub added: usize,
    /// The entries of the list, and those the manuscript's citations name now.
    pub entries: usize,
    pub cited: usize,
    /// The typed citations that stay, and why, the reasons said once each.
    pub left: usize,
    pub reasons: Vec<String>,
    /// What the changed sections held, as their snapshots; empty once put back.
    pub undo: Vec<i64>,
}

/// Where the linking of the typed citations stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Linking {
    #[default]
    Offered,
    /// Asked: of the list's entries, those not in the library yet that taking the list in adds (`unfound` of them
    /// only if Crossref finds them by their words), those plainly no work that stay out, and the citations that
    /// would change now.
    Asking { entries: usize, unheld: usize, unfound: usize, no_works: usize, citations: usize },
    Running,
    Done(Linked),
    Failed(String),
}

/// What a manuscript's file did with its citations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CiteNote {
    pub taken: Option<Taken>,
    pub health: wisp_core::endnote::Health,
    pub typed: Option<TypedCites>,
    pub tex: Option<Tex>,
    pub linking: Linking,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    /// Put the note of the manuscript on show away.
    Close,
    /// Make the typed citations the manuscript's own: say what that does, and wait.
    Link,
    /// Yes: take the list in and link.
    Go,
    /// No: back to the offer.
    Cancel,
    /// Put the sections back as they were.
    Undo,
    /// Have the assistant look at what stays (`/linkcites`).
    Assist,
}

impl Tex {
    fn said(&self) -> String {
        let (stop, comma) = if crate::i18n::is_english() { (". ", ", ") } else { ("。", "、") };
        let listed = |names: &[String]| format!("{}{}", names.iter().take(6).cloned().collect::<Vec<_>>().join(comma), if names.len() > 6 { "…" } else { "" });
        let mut parts = vec![];
        if self.works > 0 {
            let mut said = tf!("文件引用的 {} 篇文献已关联到文献库", "The {} works the file cites are tied to papers of the library", self.works);
            if self.new > 0 { said.push_str(&tf!("（其中 {} 篇从 .bib 新收进来）", " ({} of them came in from its .bib)", self.new)) }
            parts.push(said);
        }
        if !self.unknown.is_empty() { parts.push(tf!("{} 个引用键在文件旁边的 .bib 里没有找到，留着原样：{}", "{} citation keys are in no .bib beside the file and stay as they are: {}", self.unknown.len(), listed(&self.unknown))) }
        if !self.missing.is_empty() { parts.push(tf!("{} 个文件不在原来的位置，没有读进来：{}", "{} files were not where the document has them and were not read: {}", self.missing.len(), listed(&self.missing))) }
        format!("{}{}", parts.join(stop), stop.trim_end())
    }
}

impl CiteNote {
    /// The note of a draft about to be a manuscript; `new` of the papers its fields name are not in the library yet.
    /// None for a file that cites nothing a note is about.
    pub fn of(draft: &Draft, new: usize) -> Option<CiteNote> {
        let taken = draft.cites.as_ref().map(|cites| Taken { manager: cites.manager.clone(), cites: cites.cites.len(), papers: cites.works.len(), new, beside: cites.others.iter().filter(|other| other.follows()).count(), left: cites.left, broken: cites.broken });
        let health = draft.endnote_health.clone();
        let tex = draft.tex.as_ref().map(|tex| Tex { works: tex.works.len(), new, unknown: tex.unknown.clone(), missing: tex.missing.clone() }).filter(|tex| tex.works > 0 || !tex.unknown.is_empty() || !tex.missing.is_empty());
        (tex.is_some() || taken.is_some() || draft.typed.is_some() || health != Default::default()).then_some(CiteNote { taken, health, typed: draft.typed, tex, linking: Linking::Offered })
    }

    /// What it says, in one paragraph.
    pub fn said(&self) -> String {
        if let Some(tex) = &self.tex { return tex.said() }
        let mut said = String::new();
        if self.health != Default::default() {
            said.push_str(&tf!("原稿副本已保留。", "A copy of the original is saved. "));
            if !self.health.large_numbers.is_empty() { said.push_str(&tf!("{} 个 EndNote 源编号过大，配套库将重新编号。", "{} oversized EndNote record numbers will be reassigned in the companion library. ", self.health.large_numbers.len())) }
            if self.health.deleted > 0 { said.push_str(&tf!("删除修订中有 {} 组引用。", "{} citation groups occur in tracked deletions. ", self.health.deleted)) }
            if self.health.short_read_risk > 0 { said.push_str(&tf!("{} 组引用有 Word 读取不全的风险，导出时会给可读的域补齐换行。", "{} groups risk incomplete reads in Word. Export adds the missing line endings to readable fields. ", self.health.short_read_risk)) }
            if let Some(issue) = self.health.issues.first() { said.push_str(&tf!("有 {} 处需核对，首处为 {issue}。", "{} items need review, starting at {issue}. ", self.health.issues.len())) }
        }
        if let Some(taken) = &self.taken {
            said.push_str(&tf!("文件里的 {} 处 {} 引用已经换成稿件的引用，关联到文献库的 {} 篇文献", "{} {} citations of the file are the manuscript's own now, tied to {} papers of the library", taken.cites, taken.manager, taken.papers));
            if taken.new > 0 { said.push_str(&tf!("（其中 {} 篇随文件新收进了文献库）", " ({} of them came into the library with the file)", taken.new)) }
            if taken.beside > 0 { said.push_str(&tf!("；表格和脚注里的 {} 处留在 Word 文件里，导出时和正文一起编号、重排", "; the {} in tables and notes stay in the Word file, and an export numbers and styles them with the text's", taken.beside)) }
            if taken.left > 0 { said.push_str(&tf!("；另有 {} 处留着文件里的写法（带页码、前缀，或在文本框里）", "; {} more stay as the file wrote them (with a page or a prefix, or in a text box)", taken.left)) }
            said.push_str(&tf!("。导出时它们按所选的引用格式重排，文件原来的参考文献表由新排出的代替。", ". An export writes them in the citation style chosen, and the list it writes stands in place of the file's own."));
            if taken.broken > 0 && self.linking == Linking::Offered { said.push_str(&tf!("另有 {} 处 EndNote 引用在文件里是坏的（记录被别的程序截断，EndNote 自己也读不出），现在是普通文字，可以按文件的参考文献表换成文献库的引用。", " {} more EndNote citations are broken in the file (their records cut by another program; EndNote cannot read them either) and are plain words now: they can be linked to the library by the file's reference list.", taken.broken)) }
        }
        let Some(typed) = &self.typed else {
            if self.taken.as_ref().is_some_and(|taken| taken.broken > 0) { self.said_linking(&mut said) }
            return said;
        };
        match &self.linking {
            Linking::Offered if typed.citations() == 0 => said.push_str(&tf!("这份稿件带着 {} 条参考文献的列表，正文里没有认出引用。列表是普通文字，导出时不会按引用格式重排。", "This manuscript came with a reference list of {} entries, and no citation was recognised in its text. The list is plain words: an export does not restyle it.", typed.entries)),
            Linking::Offered => {
                let kinds: Vec<&str> = [(typed.bracketed, t("方括号编号")), (typed.raised, t("上标编号")), (typed.named, t("作者-年份"))].into_iter().filter(|(count, _)| *count > 0).map(|(_, kind)| kind).collect();
                said.push_str(&tf!("这份稿件里有 {} 处像是手打的引用（{}）和 {} 条参考文献。它们是普通文字，不是文献库的引用，导出时不会按引用格式重排。", "This manuscript has {} citations that look typed by hand ({}) and a reference list of {} entries. They are plain words, not citations of the library: an export does not restyle them.", typed.citations(), kinds.join(if crate::i18n::is_english() { ", " } else { "、" }), typed.entries));
            }
            _ => self.said_linking(&mut said),
        }
        said
    }

    /// What the linking says once it was asked for.
    fn said_linking(&self, said: &mut String) {
        match &self.linking {
            Linking::Offered => {}
            Linking::Asking { entries, unheld, unfound, no_works, citations } => {
                if *unheld > 0 || *no_works > 0 { said.push_str(&tf!("参考文献表 {} 条里，", "Of the list's {} entries, ", entries)) }
                if *unheld > 0 {
                    said.push_str(&tf!("文献库还没有的 {} 条会先收进文献库（联网到 Crossref 核对", "the {} the library does not hold yet come into it first (checked on Crossref", unheld));
                    if *unfound > 0 { said.push_str(&tf!("，其中 {} 条要在 Crossref 按文字查到才收得进来", "; {} of them only if Crossref finds them by their words", unfound)) }
                    said.push_str(if crate::i18n::is_english() { ")" } else { "）" });
                    if *no_works > 0 { said.push_str(if crate::i18n::is_english() { "; " } else { "；" }) }
                }
                if *no_works == 1 {
                    said.push_str(&tf!("{} 条是未发表的资料、私人通信之类，不是能查到的文献，不会收进来，正文里引到的地方保持原样", "{} is unpublished data, a personal communication or the like, no work to look up: it does not come in, and where the text cites it stays as typed", no_works));
                } else if *no_works > 1 {
                    said.push_str(&tf!("{} 条是未发表的资料、私人通信之类，不是能查到的文献，不会收进来，正文里引到的地方保持原样", "{} are unpublished data, a personal communication or the like, no work to look up: they do not come in, and where the text cites them stays as typed", no_works));
                }
                if *unheld > 0 || *no_works > 0 { said.push_str(if crate::i18n::is_english() { ". " } else { "。" }) }
                said.push_str(&tf!("然后正文里所引文献都在文献库里的手打引用就地换成文献库的引用（现在能换的有 {} 处），其余文字不动；拿不准的保持原样，换完告诉你。每节改动前的文字留作版本，可以撤销。", "Then every typed citation whose works are all in the library becomes a citation of the library where it stands ({} can be now), with no other word changed; any it is unsure of stays as it is, and you are told which. Each section's text before is kept as a version, to undo.", citations));
            }
            Linking::Running => said.push_str(t("正在把参考文献表收进文献库，再替换手打的引用……")),
            Linking::Done(done) => {
                said.push_str(&tf!("换了 {} 处引用，关联到文献库的 {} 篇文献", "{} citations were linked, to {} papers of the library", done.places, done.papers));
                if done.added > 0 { said.push_str(&tf!("（其中 {} 篇刚收进文献库）", " ({} of them just came into the library)", done.added)) }
                said.push_str(&tf!("。参考文献表 {} 条，正文引用的 {} 条已经是文献库的引用", ". Of the list's {} entries, {} are cited by citations of the library now", done.entries, done.cited));
                if done.left > 0 { said.push_str(&tf!("；{} 处保持原样：{}", "; {} stay as typed: {}", done.left, done.reasons.join(if crate::i18n::is_english() { "; " } else { "；" }))) }
                // A file of fields left its list out of the manuscript; a typed one's list is a section still.
                said.push_str(if done.undo.is_empty() && done.places > 0 { t("。已撤销，各节回到替换前的文字。") } else if self.typed.is_some() { t("。手打的参考文献表那一节没有动，导出时文末会另有一份按引用格式排出的，确认无误后可以在大纲里删掉。") } else if crate::i18n::is_english() { "." } else { "。" });
            }
            Linking::Failed(error) => said.push_str(&tf!("没能替换：{}", "Could not link them: {}", error)),
        }
    }
}

/// The reasons a citation stays, each said once with how often: a reason that names an entry is said by its kind.
fn reasons(left: &[wisp_core::linkcite::Left]) -> Vec<String> {
    let mut kinds: Vec<(String, usize)> = vec![];
    for one in left {
        let kind = if one.why.contains("还不是文献库里的文献") { t("所引的文献还不在文献库里").to_string() } else if one.why.contains("对不上") { t("所引的条目和文献库里的文献作者或年份对不上").to_string() } else { one.why.clone() };
        match kinds.iter_mut().find(|(known, _)| *known == kind) {
            Some((_, count)) => *count += 1,
            None => kinds.push((kind, 1)),
        }
    }
    let shown: Vec<String> = kinds.iter().take(3).map(|(kind, count)| tf!("{} 处{}", "{} {}", count, kind)).collect();
    if kinds.len() > 3 { [shown, vec![t("等").to_string()]].concat() } else { shown }
}

impl Workspace {
    pub(crate) fn run_cite_note(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let manuscript = lib.writing.manuscript.clone();
        if !lib.writing.cite_notes.contains_key(&manuscript) { return }
        match what {
            // Answered, it is not said again.
            Do::Close => {
                lib.writing.cite_notes.remove(&manuscript);
            }
            Do::Link => {
                // What it would do now, read off the file and the library: nothing written.
                let linking = match wisp_core::compose::planned(&lib.store, &manuscript) {
                    Ok(plan) => Linking::Asking { entries: plan.inspected.entries.len(), unheld: plan.linking.unheld, unfound: plan.linking.unfound, no_works: plan.linking.no_works, citations: plan.linking.places },
                    Err(error) => Linking::Failed(format!("{error:#}")),
                };
                if let Some(note) = lib.writing.cite_notes.get_mut(&manuscript) { note.linking = linking }
            }
            Do::Cancel => {
                if let Some(note) = lib.writing.cite_notes.get_mut(&manuscript) { note.linking = Linking::Offered }
            }
            Do::Go => {
                let Some(note) = lib.writing.cite_notes.get_mut(&manuscript) else { return };
                let Linking::Asking { unheld, .. } = note.linking else { return };
                note.linking = Linking::Running;
                self.link_typed(manuscript, unheld > 0, cx);
            }
            Do::Undo => {
                let undo = match lib.writing.cite_notes.get_mut(&manuscript).map(|note| &mut note.linking) {
                    Some(Linking::Done(done)) => std::mem::take(&mut done.undo),
                    _ => return,
                };
                let failed: Vec<String> = undo.into_iter().filter_map(|snapshot| lib.store.restore_snapshot(snapshot).err()).map(|error| format!("{error:#}")).collect();
                for error in failed { self.fail(error, cx) }
                self.write_reload(None, cx);
            }
            Do::Assist => {
                lib.writing.cite_notes.remove(&manuscript);
                // The assistant writes, on this manuscript, and is asked as the command asks.
                self.run_agent(crate::write_agent::Do::Mode(true), window, cx);
                self.agent_attend(cx);
                if let Some(lib) = self.lib.as_ref() { lib.write_chat.input.update(cx, |input, cx| input.set_text(&format!("/{}", wisp_core::ai::LINK_CITES), cx)) }
                self.ask(Talk::Write, cx);
            }
        }
        cx.notify();
    }

    /// Take the list of `manuscript`'s file into the library when `import` (the network, in the background), link the
    /// typed citations, and say what became of them in the note.
    fn link_typed(&mut self, manuscript: String, import: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let info = lib.info.clone();
        let library = info.id.clone();
        let work = cx.background_executor().spawn(async move {
            let mut store = wisp_core::store::Store::open(&info.dir).map_err(|e| format!("{e:#}"))?;
            let mut added = 0;
            if import {
                let file = wisp_core::compose::planned(&store, &manuscript).map_err(|e| format!("{e:#}"))?.file;
                let taken = wisp_core::tools::call_in_with(&mut store, &info, "import_docx_references", &serde_json::json!({"path": file}), &wisp_net::get_text, &wisp_net::download, wisp_net::reach())?;
                added = taken["added"].as_u64().unwrap_or(0) as usize;
            }
            let done = wisp_core::compose::link_typed(&mut store, &manuscript).map_err(|e| format!("{e:#}"))?;
            let linking = &done.linking;
            Ok::<_, String>((manuscript, Linked { places: linking.places, papers: linking.papers.len(), added, entries: linking.tally.entries, cited: linking.tally.linked.len(), left: linking.left.len(), reasons: reasons(&linking.left), undo: done.undo.clone() }))
        });
        cx.spawn(async move |this, cx| {
            let came = work.await;
            this.update(cx, |this, cx| {
                this.in_library(&library, cx, |this, cx| {
                    // Papers may have come in, and sections have changed.
                    if let Some(Err(error)) = this.lib.as_mut().map(|lib| lib.reload()) { this.fail(format!("{error:#}"), cx) }
                    let Some(lib) = this.lib.as_mut() else { return };
                    match came {
                        Ok((manuscript, linked)) => {
                            if let Some(note) = lib.writing.cite_notes.get_mut(&manuscript) { note.linking = Linking::Done(linked) }
                            this.write_reload(None, cx);
                        }
                        Err(error) => {
                            for note in lib.writing.cite_notes.values_mut().filter(|note| note.linking == Linking::Running) { note.linking = Linking::Failed(error.clone()) }
                        }
                    }
                    cx.notify();
                });
            })
            .ok();
        })
        .detach();
    }

    /// The note over the manuscript on show, `width` wide: what its file's citations became, what can be done about
    /// typed ones, and a button to put it away.
    pub(crate) fn render_cite_note(&self, width: f32, cx: &mut Context<Self>) -> Option<Div> {
        let lib = self.lib.as_ref()?;
        let note = lib.writing.cite_notes.get(&lib.writing.manuscript)?;
        // The conversation of a file handed in to be read has no one writing it: nothing is offered there.
        let typed = (note.typed.is_some_and(|typed| typed.citations() > 0) || note.taken.as_ref().is_some_and(|taken| taken.broken > 0)) && !lib.info.draft;
        let small = |button: Stateful<Div>| button.flex_none().h(text_px(22.)).px(px(9.)).text_size(text_px(12.));
        let mut buttons: Vec<AnyElement> = vec![];
        match &note.linking {
            Linking::Offered if typed => buttons.push(small(ui::primary_button("cite-note-link", t("换成文献库的引用"))).tooltip(ui::tip(t("按文件的参考文献表把手打的引用换成文献库的引用：换之前先告诉你会做什么"))).on_click(self.on(Cmd::CiteNote(Do::Link), cx)).into_any_element()),
            Linking::Asking { .. } => {
                buttons.push(small(ui::secondary_button("cite-note-cancel", t("取消"))).on_click(self.on(Cmd::CiteNote(Do::Cancel), cx)).into_any_element());
                buttons.push(small(ui::primary_button("cite-note-go", t("替换"))).on_click(self.on(Cmd::CiteNote(Do::Go), cx)).into_any_element());
            }
            Linking::Running => buttons.push(ui::spinner("cite-note-running", 14., Theme::text_tertiary()).into_any_element()),
            Linking::Done(done) => {
                if !done.undo.is_empty() { buttons.push(small(ui::secondary_button("cite-note-undo", t("撤销"))).tooltip(ui::tip(t("各节回到替换前的文字；收进文献库的文献留着"))).on_click(self.on(Cmd::CiteNote(Do::Undo), cx)).into_any_element()) }
                if done.left > 0 && !done.undo.is_empty() { buttons.push(small(ui::primary_button("cite-note-assist", t("让助手看剩下的"))).tooltip(ui::tip(t("让助手对照上下文处理保持原样的引用：改稿件之前会先问你"))).on_click(self.on(Cmd::CiteNote(Do::Assist), cx)).into_any_element()) }
            }
            _ => {}
        }
        // The words in a width of their own, in pixels: what is beside them is not theirs to wrap under.
        let words = (width - 32. - 22. - 34.).max(160.);
        Some(
            div()
                .flex()
                .flex_none()
                .items_start()
                .gap(px(8.))
                .mx(px(16.))
                .mt(px(10.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(10.))
                .border_1()
                .border_color(Theme::line())
                .bg(Theme::bg_body())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .w(px(words))
                        .child(div().text_size(text_px(12.)).line_height(crate::theme::body_line(19.)).text_color(Theme::text_secondary()).child(note.said()))
                        .when(!buttons.is_empty(), |d| d.child(div().flex().items_center().justify_end().gap(px(6.)).children(buttons))),
                )
                .child(div().flex_1())
                .child(ui::ghost_button("cite-note-close", Some("x"), None).flex_none().size(px(22.)).min_w(px(22.)).tooltip(ui::tip(t("知道了"))).on_click(self.on(Cmd::CiteNote(Do::Close), cx))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{CiteNote, Linked, Linking, Taken};
    use wisp_core::manuscript::{Draft, TypedCites};

    #[test]
    fn a_note_says_what_became_of_the_citations() {
        // A file that cites nothing says nothing.
        assert_eq!(CiteNote::of(&Draft::default(), 0), None);
        let typed = |typed: TypedCites| CiteNote::of(&Draft { typed: Some(typed), ..Default::default() }, 0).unwrap().said();
        let said = typed(TypedCites { bracketed: 12, raised: 30, named: 0, entries: 63 });
        assert!(said.contains("42 处像是手打的引用（方括号编号、上标编号）和 63 条参考文献"), "{said}");
        assert!(typed(TypedCites { entries: 63, ..Default::default() }).contains("63 条参考文献的列表，正文里没有认出引用"));
        let taken = CiteNote { taken: Some(Taken { manager: "EndNote".into(), cites: 46, papers: 38, new: 12, beside: 2, left: 3, broken: 0 }), ..Default::default() }.said();
        assert_eq!(taken, "文件里的 46 处 EndNote 引用已经换成稿件的引用，关联到文献库的 38 篇文献（其中 12 篇随文件新收进了文献库）；表格和脚注里的 2 处留在 Word 文件里，导出时和正文一起编号、重排；另有 3 处留着文件里的写法（带页码、前缀，或在文本框里）。导出时它们按所选的引用格式重排，文件原来的参考文献表由新排出的代替。");
        // EndNote's fields the file broke are typed citations, offered to be linked, and said done as a typed file's are, without a list section.
        let broken = Taken { manager: "EndNote".into(), cites: 160, papers: 139, new: 139, beside: 0, left: 0, broken: 40 };
        let offered = CiteNote { taken: Some(broken.clone()), ..Default::default() }.said();
        assert!(offered.ends_with("另有 40 处 EndNote 引用在文件里是坏的（记录被别的程序截断，EndNote 自己也读不出），现在是普通文字，可以按文件的参考文献表换成文献库的引用。"), "{offered}");
        let done = CiteNote { taken: Some(broken), linking: Linking::Done(Linked { places: 61, papers: 98, added: 47, entries: 187, cited: 187, undo: vec![1], ..Default::default() }), ..Default::default() }.said();
        assert!(done.ends_with("由新排出的代替。换了 61 处引用，关联到文献库的 98 篇文献（其中 47 篇刚收进文献库）。参考文献表 187 条，正文引用的 187 条已经是文献库的引用。"), "{done}");
    }

    #[test]
    fn a_note_says_what_linking_did() {
        let typed = Some(TypedCites { bracketed: 140, entries: 114, ..Default::default() });
        let asking = CiteNote { typed, linking: Linking::Asking { entries: 114, unheld: 60, unfound: 0, no_works: 0, citations: 70 }, ..Default::default() }.said();
        assert!(asking.starts_with("参考文献表 114 条里，文献库还没有的 60 条会先收进文献库（联网到 Crossref 核对）。然后") && asking.contains("现在能换的有 70 处"), "{asking}");
        // Entries plainly no work are not counted as coming in, and those only a search may find are said to be so.
        let asking = CiteNote { typed, linking: Linking::Asking { entries: 10, unheld: 2, unfound: 1, no_works: 1, citations: 7 }, ..Default::default() }.said();
        assert!(asking.starts_with("参考文献表 10 条里，文献库还没有的 2 条会先收进文献库（联网到 Crossref 核对，其中 1 条要在 Crossref 按文字查到才收得进来）；1 条是未发表的资料、私人通信之类，不是能查到的文献，不会收进来，正文里引到的地方保持原样。然后"), "{asking}");
        let asking = CiteNote { typed, linking: Linking::Asking { entries: 10, unheld: 0, unfound: 0, no_works: 1, citations: 7 }, ..Default::default() }.said();
        assert!(asking.starts_with("参考文献表 10 条里，1 条是未发表的资料"), "{asking}");
        let done = Linked { places: 138, papers: 110, added: 60, entries: 114, cited: 110, left: 2, reasons: vec!["2 处所引的文献还不在文献库里".into()], undo: vec![1, 2] };
        let said = CiteNote { typed, linking: Linking::Done(done.clone()), ..Default::default() }.said();
        assert_eq!(said, "换了 138 处引用，关联到文献库的 110 篇文献（其中 60 篇刚收进文献库）。参考文献表 114 条，正文引用的 110 条已经是文献库的引用；2 处保持原样：2 处所引的文献还不在文献库里。手打的参考文献表那一节没有动，导出时文末会另有一份按引用格式排出的，确认无误后可以在大纲里删掉。");
        let undone = CiteNote { typed, linking: Linking::Done(Linked { undo: vec![], ..done }), ..Default::default() }.said();
        assert!(undone.ends_with("已撤销，各节回到替换前的文字。"), "{undone}");
    }
}
