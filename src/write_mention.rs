//! @ in a manuscript's own text: typing `@` and a few letters of an author, a title or a year offers the library's
//! papers under the line being written, and the one taken is cited there (`wisp_core::citetype`), as 引用 cites it. In
//! the question boxes `@` names many things (`mention.rs`); in a manuscript only a paper can be cited, so the list has
//! nothing else: those the manuscript cites already first, then the order the question boxes have. Under them stand
//! the papers of 常用软件 the letters name (`wisp_core::software`), whether the library holds them or not: one it does
//! not hold is looked up when it is taken, comes into the library, and is cited then (`cite_software`).
//!
//! What is offered is worked out when the text changes (`cite_offer_typed`) and kept (`Offered`); before each frame the
//! field is told whether the list is on show (`cite_offer_tell`), so that the arrows, Enter and Tab are the list's
//! only while it is. Moving the caret away closes it, Escape closes it until another `@` is typed.

use crate::app::{Cmd, Place, Talk, Workspace};
use crate::input::{InputEvent, TextInput};
use crate::i18n::t;
use crate::mention::offer_row;
use crate::ui;
use gpui::*;
use wisp_core::citetype::{self, Typing};
use wisp_core::manuscript::Format;
use wisp_core::lookup::Identifier;
use wisp_core::mention::{self, Candidate, OFFERED};
use wisp_core::model::Paper;
use wisp_core::software::{self, Found};

/// How many of the rows 常用软件 has when the library's papers would fill them all.
const SOFTWARE: usize = 3;

/// The papers offered for the `@` being typed in the manuscript.
#[derive(Default)]
pub struct Offered {
    rows: Vec<Row>,
    /// How many more answer than there are rows.
    more: usize,
    /// The section and the `@` the rows were found for.
    section: String,
    typing: Option<Typing>,
    /// The row Enter or Tab takes.
    picked: usize,
    /// The `@` (its byte) that is not offered again: closed with Escape, or cited already.
    closed: Option<usize>,
}

#[derive(Clone, PartialEq)]
enum Row {
    Paper { id: String, title: String, byline: String },
    Software(Found),
}

impl Workspace {
    /// The `@` the list on show is for; none while there is no list.
    fn cite_offer_open(&self, cx: &App) -> Option<Typing> {
        let writing = &self.lib.as_ref()?.writing;
        let offered = &writing.offered;
        if offered.rows.is_empty() || offered.section != writing.section_id { return None }
        let (editor, format) = (writing.editor.read(cx), writing.current()?.format);
        if !editor.selection().is_empty() { return None }
        citetype::typing(editor.text(), editor.caret(), format).filter(|typing| offered.typing.as_ref() == Some(typing))
    }

    /// The text of the section being written changed: the papers its `@` is offered now, if one is being typed.
    pub(crate) fn cite_offer_typed(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let writing = &lib.writing;
        let format = writing.current().map(|m| m.format).unwrap_or_default();
        let (typing, query) = {
            let editor = writing.editor.read(cx);
            let typing = citetype::typing(editor.text(), editor.caret(), format);
            let query = typing.as_ref().map(|typing| editor.text()[typing.at.start + 1..typing.at.end].to_string()).unwrap_or_default();
            (typing, query)
        };
        // The `@` that was closed stays closed; another one, or none, lets it go.
        let closed = writing.offered.closed.filter(|closed| writing.offered.section == writing.section_id && typing.as_ref().is_some_and(|typing| typing.at.start == *closed));
        let typing = typing.filter(|_| closed.is_none());
        let (rows, more) = if typing.is_some() { self.cite_offer_rows(&query) } else { (vec![], 0) };
        let Some(writing) = self.lib.as_mut().map(|lib| &mut lib.writing) else { return };
        let other = rows != writing.offered.rows;
        let picked = if other { 0 } else { writing.offered.picked };
        writing.offered = Offered { rows, more, section: writing.section_id.clone(), typing, picked, closed };
        if other { self.offer.rest() }
        // The next key may come before the next frame.
        self.cite_offer_tell(cx);
    }

    /// The rows for a query, `OFFERED` at most, and how many more answer it. The library's papers first, by title,
    /// family names, year and key, those whose name begins with the query before the others; `@` alone gives the first
    /// of them. Of the same rank those this manuscript cites come first. Then the software the query names; a paper of
    /// the library that is a software's is in its row there, so that it is cited in one way (its name kept).
    fn cite_offer_rows(&self, query: &str) -> (Vec<Row>, usize) {
        let Some(lib) = self.lib.as_ref() else { return (vec![], 0) };
        let cited: std::collections::HashSet<&str> = lib.citing.listed.whole.iter().map(|entry| entry.reference.paper_id.as_str()).collect();
        let mut papers = self.candidates(Place::Chat(Talk::Write));
        papers.sort_by_key(|paper| !cited.contains(paper.id.as_str()));
        let software = software::matching(query, usize::MAX);
        let mut found: Vec<&Paper> = if query.is_empty() { papers } else { mention::matching(query, papers.into_iter().map(|paper| Candidate { paper, key: lib.keys.key(&paper.id).unwrap_or(""), label: "" }), usize::MAX) };
        found.retain(|paper| paper.doi.is_empty() || !software.iter().any(|one| one.software.doi.eq_ignore_ascii_case(&paper.doi)));
        let (papers, named) = shares(found.len(), software.len());
        let more = found.len() + software.len() - papers - named;
        let rows = found.into_iter().take(papers).map(|paper| Row::Paper { id: paper.id.clone(), title: ui::one_line(&paper.title), byline: mention::byline(paper) });
        (rows.chain(software.into_iter().take(named).map(Row::Software)).collect(), more)
    }

    /// Before the page is drawn: whether the list is on show, told to the field. The caret may have moved off the `@`,
    /// or another section have come, without a change of the text.
    pub(crate) fn cite_offer_tell(&self, cx: &mut Context<Self>) {
        let open = self.cite_offer_open(cx).map(|typing| typing.at.start);
        let Some(lib) = self.lib.as_ref() else { return };
        lib.writing.editor.update(cx, |input, _| {
            input.choosing = open.is_some();
            input.offer_at = open;
        });
    }

    /// A key heard by the manuscript while the list may be on show. True when the list took it.
    pub(crate) fn cite_offer_key(&mut self, event: InputEvent, cx: &mut Context<Self>) -> bool {
        let Some(typing) = self.cite_offer_open(cx) else { return false };
        let Some(offered) = self.lib.as_mut().map(|lib| &mut lib.writing.offered) else { return false };
        let rows = offered.rows.len();
        match event {
            InputEvent::Submit | InputEvent::Tab => {
                let at = offered.picked;
                self.cite_offer_pick(at, cx);
            }
            InputEvent::Up => offered.picked = (offered.picked + rows - 1) % rows,
            InputEvent::Down => offered.picked = (offered.picked + 1) % rows,
            InputEvent::Cancel => {
                offered.closed = Some(typing.at.start);
                offered.rows.clear();
                self.cite_offer_tell(cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Cite the n-th paper on offer where its `@` stands, one step of Undo.
    pub(crate) fn cite_offer_pick(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(typing) = self.cite_offer_open(cx) else { return };
        match self.lib.as_ref().and_then(|lib| lib.writing.offered.rows.get(n)).cloned() {
            Some(Row::Paper { id, .. }) => self.cite_typed(&typing, &id, None, cx),
            Some(Row::Software(found)) => self.cite_software(typing, found, cx),
            None => {}
        }
    }

    /// The `@` at `typing` is answered: its list goes, and it is not offered again while it stands there.
    fn cite_offer_done(&mut self, typing: &Typing, cx: &mut Context<Self>) {
        let Some(offered) = self.lib.as_mut().map(|lib| &mut lib.writing.offered) else { return };
        offered.rows.clear();
        offered.closed = Some(typing.at.start);
        self.cite_offer_tell(cx);
        cx.notify();
    }

    /// A paper of the library cited where its `@` was typed; a software's with the software's name before it.
    fn cite_typed(&mut self, typing: &Typing, paper: &str, name: Option<&str>, cx: &mut Context<Self>) {
        let Some(key) = self.cite_key_kept(paper, cx) else { return };
        // In a citation's brackets the `@` is still there, with the key after it: it is not looked for again.
        self.cite_offer_done(typing, cx);
        let Some(writing) = self.lib.as_ref().map(|lib| &lib.writing) else { return };
        let format: Format = writing.current().map(|m| m.format).unwrap_or_default();
        writing.editor.update(cx, |input, cx| {
            let put = match name {
                Some(name) => citetype::put_named(input.text(), typing, name, &key, format),
                None => citetype::put(input.text(), typing, &key, format),
            };
            // Written on while the paper was looked up: the caret stays with the words it is at.
            if input.caret() != typing.at.end { return input.replace_apart(put.range, &put.text, cx) }
            input.replace_range(put.range, &put.text, cx);
            input.select_range(put.caret..put.caret, cx);
        });
    }

    /// Cite the paper of a software. One the library holds is cited at once; another is looked up by its DOI, comes
    /// into the library and is cited where its `@` stands by then. What was typed is left as it is until the record is
    /// there, and for good when there is none.
    fn cite_software(&mut self, typing: Typing, found: Found, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let doi = found.software.doi;
        if let Some(id) = lib.papers.iter().find(|paper| paper.doi.eq_ignore_ascii_case(doi)).map(|paper| paper.id.clone()) {
            return self.cite_typed(&typing, &id, Some(found.name), cx);
        }
        let (library, section) = (lib.info.id.clone(), lib.writing.section_id.clone());
        let typed = lib.writing.editor.read(cx).text()[typing.at.clone()].to_string();
        self.cite_offer_done(&typing, cx);
        let name = found.name;
        self.say(tf!("正在取 {name} 的文献记录…", "Looking up the paper of {name}…"), cx);
        cx.spawn(async move |this, cx| {
            let record = cx.background_executor().spawn(async move { wisp_net::lookup_paper(&Identifier::Doi(doi.to_string())) }).await;
            this.update(cx, |this, cx| {
                let here = this.lib.as_ref().is_some_and(|lib| lib.info.id == library && lib.writing.section_id == section);
                this.in_library(&library, cx, |this, cx| this.cite_software_found(typing, &typed, name, record, here, cx));
            })
            .ok();
        })
        .detach();
    }

    /// The record of a software's paper came, or why not. `here`: the section its `@` was typed in is still the one
    /// being written; in another the paper comes into the library and the text is left alone, which is said.
    fn cite_software_found(&mut self, typing: Typing, typed: &str, name: &str, record: Result<Paper, String>, here: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let taken = match record.and_then(|paper| lib.take_in(paper, &[]).map_err(|err| format!("{err:#}"))) {
            Ok(taken) => taken,
            Err(err) => return self.fail(tf!("没有取到 {name} 的文献记录，稿件没有改动：{err}", "The paper of {name} could not be looked up; the manuscript is unchanged: {err}"), cx),
        };
        let id = match (taken.added.first(), taken.skipped.first()) {
            (Some(paper), _) => paper.id.clone(),
            (None, Some(held)) if held.in_trash => return self.fail(tf!("{name} 的文献在回收站里，先恢复它再引用。", "The paper of {name} is in the trash: restore it, then cite it."), cx),
            (None, Some(held)) => held.existing_id.clone(),
            (None, None) => return,
        };
        cx.notify();
        let at = if here { citetype::still(lib.writing.editor.read(cx).text(), typed, typing.at.start) } else { None };
        let Some(at) = at else {
            return self.say(tf!("{name} 的文献已收进文献库。原来的 {typed} 不在眼前这一节里了，没有插入引用。", "The paper of {name} is in the library now. {typed} is no longer in the section on show, so nothing was cited."), cx);
        };
        self.cite_typed(&Typing { at, ..typing }, &id, Some(name), cx);
        self.say(tf!("{name} 的文献已收进文献库并引用。", "The paper of {name} was added to the library and cited."), cx);
    }

    /// The list under the line the `@` stands in (`input::with_selection_toolbar` places it), while there is one. A
    /// row is one line whatever the library holds; what is not listed is counted under the rows.
    pub(crate) fn render_typed_offer(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.cite_offer_open(cx)?;
        let writing = &self.lib.as_ref()?.writing;
        let editor: &Entity<TextInput> = &writing.editor;
        if !editor.focus_handle(cx).is_focused(window) { return None }
        let offered = &writing.offered;
        let (mut rows, mut picked, mut named): (Vec<AnyElement>, usize, bool) = (vec![], 0, false);
        for (n, row) in offered.rows.iter().enumerate() {
            let (icon, title, byline) = match row {
                Row::Paper { title, byline, .. } => ("file-text", title.clone(), byline.clone()),
                Row::Software(found) => {
                    let one = found.software;
                    if !std::mem::replace(&mut named, true) {
                        rows.push(ui::caption(t("常用软件 · 选中后收进文献库并引用")).flex_none().px(px(8.)).pt(px(if n == 0 { 2. } else { 6. })).pb(px(2.)).into_any_element());
                    }
                    ("app-window", if one.which.is_empty() { found.name.to_string() } else if one.which.to_lowercase().starts_with(&found.name.to_lowercase()) { t(one.which).to_string() } else { format!("{} · {}", found.name, t(one.which)) }, format!("{} {} · {}", one.author, one.year, one.journal))
                }
            };
            if n == offered.picked { picked = rows.len() }
            rows.push(offer_row(SharedString::from(format!("write-offer-{n}")), n == offered.picked, icon, title, byline).on_click(self.on(Cmd::WriteCiteOffered(n), cx)).into_any_element());
        }
        let more = offered.more;
        if more > 0 { rows.push(ui::caption(tf!("还有 {more} 篇，继续输入缩小范围", "{more} more: keep typing to narrow the list")).flex_none().px(px(8.)).pt(px(6.)).pb(px(2.)).into_any_element()) }
        Some(crate::offer::list(&self.offer, 0., picked, rows))
    }
}

/// How many of `OFFERED` rows go to the library's papers and how many to 常用软件, when `papers` and `software` answer.
fn shares(papers: usize, software: usize) -> (usize, usize) {
    let named = software.min(SOFTWARE.max(OFFERED.saturating_sub(papers)));
    (papers.min(OFFERED - named), named)
}

#[cfg(test)]
mod tests {
    use super::shares;

    #[test]
    fn the_list_is_never_longer_than_eight_rows() {
        assert_eq!(shares(400, 0), (8, 0));
        assert_eq!(shares(400, 20), (5, 3));
        assert_eq!(shares(400, 1), (7, 1));
        assert_eq!(shares(2, 20), (2, 6));
        assert_eq!(shares(0, 20), (0, 8));
    }
}
