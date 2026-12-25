//! 整篇: the manuscript written as one page instead of a section at a time (`Settings::write_whole`, the scroll in
//! the manuscript's bar). Every section stands under its name, drawn as the editor draws it, and a press on any of
//! them puts the caret there: it is the section being written from then on, and the page does not move.
//!
//! What is written is still one section: `Writing::section_id`, `Writing::editor` and everything that reads them (the
//! candidates, the comments, the citations, a snapshot) are as they are with one section on show. The others rest:
//! each has a field of its own (`Whole::rest`), drawn like the editor and given nothing to say, and when one is
//! pressed the two change places, so the caret, a drag begun with that press and each section's Undo are the field's
//! own. Only the sections in or near the view are drawn (rows.rs); the one being written always is, since a field
//! that is not drawn hears no keys.

use crate::app::{Library, Workspace, Writing};
use crate::i18n::label;
use crate::input::{InputEvent, TextInput};
use crate::menus::MenuKind;
use crate::rows::Rows;
use crate::theme::{self, Theme, text_px};
use crate::write::{MARGIN, PLACEHOLDER_REST, PLACEHOLDER_REST_OVER};
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;
use wisp_core::comment;
use wisp_core::manuscript;
use wisp_core::structure::SECTIONS;

/// Frames to wait for a section gone to to be drawn before giving up on bringing it into view.
const REVEAL_FRAMES: u8 = 8;
/// Room left over a section's name brought to the top of the view.
const OVER: f32 = 8.;
/// Room under the last section, so its end is not written at the foot of the window.
const AFTER: f32 = 160.;

/// Where the page is to be scrolled once it is drawn.
#[derive(Clone, Debug, PartialEq)]
enum Reveal {
    /// The section's name at the top of the view.
    Name(String),
    /// The view begins this far into the section's text: where it began when the way of writing was switched.
    Within(String, f32),
}

#[derive(Default)]
pub struct Whole {
    /// The sections not being written, by their ids: a field each, and what hears it.
    rest: HashMap<String, (Entity<TextInput>, Vec<Subscription>)>,
    /// The section `Writing::editor` holds the text of.
    held: String,
    /// The page's rows: a section's name and its text are one each.
    pub(crate) rows: Rows,
    reveal: Option<(Reveal, u8)>,
    /// The page was last drawn so: what is in the editor begins where its row does.
    on: bool,
}

fn name_row(section: &str) -> u64 {
    crate::memo::key(("whole-name", section))
}

fn text_row(section: &str) -> u64 {
    crate::memo::key(("whole-text", section))
}

impl Whole {
    /// The editor holds `held` and nothing else is drawn yet: the page is to begin at that section.
    pub(crate) fn new(held: &str) -> Whole {
        Whole { held: held.to_string(), reveal: Some((Reveal::Name(held.to_string()), REVEAL_FRAMES)), ..Default::default() }
    }

    /// Nothing is to be brought into view any more: something else says where the page goes.
    pub(crate) fn stay(&mut self) {
        self.reveal = None;
    }
}

impl Writing {
    /// How far down the scrolled page the text of the section being written begins: under the sections before it in
    /// 整篇, at the top otherwise. What the editor says of its lines (`TextInput::top_of`) is from there. None until
    /// the page was drawn.
    pub(crate) fn editor_from(&self) -> Option<Pixels> {
        if !self.whole.on { return Some(px(0.)) }
        self.whole.rows.top(text_row(&self.section_id)).map(px)
    }

    /// How far down the scrolled page byte `at` of the section being written was last drawn.
    pub(crate) fn editor_top_of(&self, at: usize, cx: &App) -> Option<Pixels> {
        Some(self.editor.read(cx).top_of(at)? + self.editor_from()?)
    }
}

impl Library {
    /// `writing.editor` comes to hold the section `section`, whose text is `body`. In 整篇 a section that rests gives
    /// its field, with its caret and its Undo, and the one left rests in its place; the same section keeps its own.
    /// False when there is none: the editor's text is then to be set.
    pub(crate) fn whole_take(&mut self, section: &str, body: &str, cx: &mut Context<Workspace>) -> bool {
        let writing = &mut self.writing;
        writing.whole.reveal = Some((Reveal::Name(section.to_string()), REVEAL_FRAMES));
        if writing.whole.held != section {
            let Some((input, heard)) = writing.whole.rest.remove(section) else {
                writing.whole.held = section.to_string();
                return false;
            };
            let left = std::mem::replace(&mut writing.editor, input);
            let heard = std::mem::replace(&mut writing.editor_heard, heard);
            let was = std::mem::replace(&mut writing.whole.held, section.to_string());
            writing.whole.rest.insert(was, (left, heard));
        }
        writing.editor.update(cx, |input, cx| if input.text() == body { input.set_saved(body) } else { input.absorb(body, cx) });
        true
    }
}

impl Workspace {
    /// A field a section is written in, and what hears it. It speaks only while it is the one being written in
    /// (`Writing::editor`): one that rests is only pressed.
    pub(crate) fn section_field(text: &str, window: &mut Window, cx: &mut Context<Self>) -> (Entity<TextInput>, Vec<Subscription>) {
        let editor = cx.new(|cx| {
            let mut input = TextInput::new(crate::write::PLACEHOLDER, cx).multiline(14).markdown().with_text(text);
            // A picture pasted into the manuscript is kept in 资料库 and put in at the caret (write_figures.rs).
            input.accepts_images = true;
            input
        });
        let writes = |this: &Self, input: &Entity<TextInput>| this.lib.as_ref().is_some_and(|lib| lib.writing.editor == *input);
        let heard = vec![
            cx.subscribe(&editor, move |this, input, event: &InputEvent, cx| {
                if !writes(this, &input) { return }
                // Words a comment is about before words that came in 修订模式 (tracking.rs).
                if let InputEvent::MarkClicked(n) = *event { return if !this.comment_mark_clicked(n, cx) { this.track_clicked(cx) } }
                if let InputEvent::GhostClicked(n) = *event { return this.track_ghost_clicked(n, cx) }
                if *event == InputEvent::Images {
                    let pasted = input.update(cx, |input, _| input.take_images());
                    return this.manuscript_pasted(pasted, cx);
                }
                // The list of papers an `@` is offered has the keys while it is on show (write_mention.rs).
                if this.cite_offer_key(*event, cx) || *event != InputEvent::Changed { return }
                let text = input.read(cx).text().to_string();
                this.write_typed(text, cx);
                this.cite_offer_typed(cx);
            }),
            // A citation pointed at says what it rests on; ⌘ or Ctrl with a click opens that sentence in its paper (write_source.rs).
            cx.subscribe_in(&editor, window, move |this, input, event: &InputEvent, window, cx| {
                if !writes(this, input) { return }
                match *event {
                    InputEvent::LinkHovered => cx.notify(),
                    InputEvent::LinkClicked(n, at) => this.citation_follow(n, at, window, cx),
                    InputEvent::Past(forward, x) => this.whole_past(forward, x, window, cx),
                    _ => {}
                }
            }),
        ];
        (editor, heard)
    }

    /// The page on show is the whole manuscript to write on: 整篇, and nothing read in its place.
    pub(crate) fn whole_on(&self) -> bool {
        self.settings.write_whole && !self.tex_shown() && self.lib.as_ref().is_some_and(|lib| !lib.writing.reading)
    }

    /// 整篇 on, or one section at a time again. What is in view stays there, and what is read is what is written: one
    /// section on show is the one the view was on, when the caret's was not in it.
    pub(crate) fn write_whole(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.read_letgo(cx);
        let Some(lib) = self.lib.as_mut() else { return };
        let writing = &mut lib.writing;
        // Asked for over a page read through, it is the page to write on that is meant.
        let read = std::mem::take(&mut writing.reading) || std::mem::take(&mut writing.tex.shown);
        writing.facing = false;
        if self.settings.write_whole == on { return cx.notify() }
        let seen = -f32::from(writing.editor_scroll.offset().y);
        if on {
            writing.whole.reveal = Some((if read { Reveal::Name(writing.section_id.clone()) } else { Reveal::Within(writing.section_id.clone(), seen) }, REVEAL_FRAMES));
        } else {
            let height = f32::from(writing.editor_scroll.bounds().size.height);
            let sections: Vec<String> = writing.current().map(|m| m.sections.iter().map(|s| s.id.clone()).collect()).unwrap_or_default();
            let tops: Vec<f32> = sections.iter().map(|id| writing.whole.rows.top(name_row(id)).unwrap_or(f32::MAX)).collect();
            let at = sections.iter().position(|id| *id == writing.section_id);
            let caret = writing.editor_top_of(writing.editor.read(cx).caret(), cx).map(f32::from);
            let kept = at.filter(|_| read || caret.is_some_and(|caret| caret >= seen - 1. && caret <= seen + height)).or_else(|| tops.iter().rposition(|top| *top <= seen + height / 3.)).or(at);
            let Some(section) = kept.map(|n| sections[n].clone()) else { return };
            let within = seen - writing.whole.rows.top(text_row(&section)).unwrap_or(seen);
            let manuscript = writing.manuscript.clone();
            if section != writing.section_id { self.write_show(manuscript, section, cx) }
            let Some(lib) = self.lib.as_mut() else { return };
            let writing = &mut lib.writing;
            let held = writing.whole.held.clone();
            // The other fields go, and with them the steps back in sections not on show, as they do when a section is left.
            writing.whole = Whole::new(&held);
            writing.editor_scroll.set_offset(point(px(0.), px(-within.max(0.))));
        }
        self.settings.write_whole = on;
        self.save_settings(cx);
        if let Some(lib) = self.lib.as_ref() { lib.writing.editor.read(cx).focus(window) }
        cx.notify();
    }

    /// Before 整篇 is drawn: a field for every section that is not being written, holding what the section holds (a
    /// change that came from elsewhere is taken in where it stands), and the page where it is to be.
    pub(crate) fn whole_tend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.settings.write_whole;
        let Some(lib) = self.lib.as_mut() else { return };
        // Another window turned it off, or the section on show has the page.
        lib.writing.whole.on = on;
        if !on {
            if !lib.writing.whole.rest.is_empty() { lib.writing.whole = Whole::new(&lib.writing.whole.held.clone()) }
            let editor = lib.writing.editor.clone();
            return editor.update(cx, |input, _| (input.more, input.follow) = (false, None));
        }
        // Read through, or set by TeX: the page to write on is not on show.
        if lib.writing.reading { return }
        let tex = lib.writing.current().is_some_and(|m| m.format == manuscript::Format::Tex);
        let texts: Vec<(String, String)> = lib.writing.current().map(|m| m.sections.iter().filter(|s| s.id != lib.writing.whole.held && lib.writing.whole.rest.get(&s.id).is_none_or(|(input, _)| input.read(cx).text() != s.body)).map(|s| (s.id.clone(), s.body.clone())).collect()).unwrap_or_default();
        let made: Vec<(String, (Entity<TextInput>, Vec<Subscription>))> = texts.into_iter().filter_map(|(id, body)| {
            if let Some((input, _)) = lib.writing.whole.rest.get(&id) {
                input.update(cx, |input, cx| input.absorb(&body, cx));
                return None;
            }
            let field = Self::section_field(&body, window, cx);
            // Come to without a press, a section is written from its beginning, which is what is in view.
            field.0.update(cx, |input, cx| input.select_range(0..0, cx));
            Some((id, field))
        }).collect();
        let writing = &mut lib.writing;
        writing.whole.rest.extend(made);
        let sections: std::collections::HashSet<&str> = writing.manuscripts.iter().find(|m| m.id == writing.manuscript).map(|m| m.sections.iter().map(|s| s.id.as_str()).collect()).unwrap_or_default();
        writing.whole.rest.retain(|id, _| sections.contains(id.as_str()));
        // The keyboard is the section's being written: what brought another section on show left it where it was.
        if writing.whole.rest.values().any(|(input, _)| input.focus_handle(cx).is_focused(window)) { writing.editor.read(cx).focus(window) }
        let scroll = writing.editor_scroll.clone();
        writing.editor.update(cx, |input, _| (input.more, input.follow) = (true, Some(scroll)));
        for (input, _) in writing.whole.rest.values() { input.update(cx, |input, cx| { input.follow = None; input.set_tex(tex, cx) }) }
        // A place in the text is gone to: it says where the page goes (`seek_reveal`).
        if writing.seek.going() { writing.whole.reveal = None }
        let Some((reveal, frames)) = writing.whole.reveal.clone() else { return };
        let to = match &reveal {
            Reveal::Name(section) => writing.whole.rows.top(name_row(section)).map(|top| top - OVER),
            Reveal::Within(section, within) => writing.whole.rows.top(text_row(section)).map(|top| top + within),
        };
        match to {
            Some(top) => {
                writing.whole.reveal = None;
                writing.editor_scroll.set_offset(point(px(0.), px(-top.max(0.))));
            }
            None => {
                writing.whole.reveal = frames.checked_sub(1).map(|left| (reveal, left));
                window.request_animation_frame();
            }
        }
    }

    /// A press on a section that rests, which its field has already taken (the caret is where it was pressed): it is
    /// the one being written now, the page where it is.
    fn whole_press(&mut self, section: String, shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some((input, _)) = lib.writing.whole.rest.get(&section) else { return };
        // Shift reaches on from a caret; this section had none that could be seen.
        if shift { input.update(cx, |input, cx| input.select_range(input.caret()..input.caret(), cx)) }
        input.read(cx).focus(window);
        let manuscript = lib.writing.manuscript.clone();
        self.write_show(manuscript, section, cx);
        if let Some(lib) = self.lib.as_mut() { lib.writing.whole.stay() }
        cx.notify();
    }

    /// The caret went past the end of the section being written (`forward`) or its beginning: into the one after it
    /// or before it, at `x` when it went by a line.
    fn whole_past(&mut self, forward: bool, x: Option<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref().filter(|_| self.settings.write_whole) else { return };
        let writing = &lib.writing;
        let Some(sections) = writing.current().map(|m| &m.sections) else { return };
        let Some(at) = sections.iter().position(|s| s.id == writing.section_id) else { return };
        let Some(to) = (if forward { Some(at + 1).filter(|to| *to < sections.len()) } else { at.checked_sub(1) }) else { return };
        let (section, manuscript) = (sections[to].id.clone(), writing.manuscript.clone());
        self.write_show(manuscript, section, cx);
        let Some(lib) = self.lib.as_mut() else { return };
        lib.writing.whole.stay();
        lib.writing.editor.update(cx, |input, cx| input.come_in(forward, x, cx));
        lib.writing.editor.read(cx).focus(window);
        cx.notify();
    }

    /// Whether a section has comments that wait, so its text leaves the margin their markers stand in.
    pub(crate) fn whole_margin(&self, section: &str) -> f32 {
        if self.lib.as_ref().is_some_and(|lib| lib.writing.comments.list.iter().any(|c| c.section_id == section && c.state != comment::DONE)) { MARGIN } else { 18. }
    }

    /// The manuscript as one page `width` wide. `written` is the text of the section being written, its editor and
    /// what stands in its margins, made as it is when it has the page alone.
    pub(crate) fn render_manuscript_whole(&self, width: f32, written: AnyElement, pictures: &[(String, std::sync::Arc<RenderImage>)], cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib.as_ref().unwrap();
        let writing = &lib.writing;
        let Some(manuscript) = writing.current() else { return div().into_any_element() };
        let sections = &manuscript.sections;
        let (rows, scroll) = (&writing.whole.rows, &writing.editor_scroll);
        rows.frame();
        let look = crate::memo::key((crate::rows::look(), width.to_bits()));
        let mut written = Some(written);
        let mut page: Vec<AnyElement> = Vec::with_capacity(sections.len() * 2);
        for (n, section) in sections.iter().enumerate() {
            let over = manuscript::parent(sections, n).map(|p| sections[p].kind.as_str());
            let print = crate::memo::key((look, &section.name, &section.kind, section.level, over, n == 0));
            page.push(rows.row(scroll, name_row(&section.id), print, false, None, || self.render_whole_name(n, section, over, cx)));
            if section.id == writing.section_id {
                if let Some(written) = written.take() { page.push(rows.row(scroll, text_row(&section.id), 0, true, None, || written)) }
                continue;
            }
            let labels = lib.citing.read.whole.get(n).map(Vec::as_slice).unwrap_or(&[]);
            let margin = self.whole_margin(&section.id);
            // A picture has its height once it is read: which of the section's are is part of what it is made of.
            let mut shown: Vec<(String, std::sync::Arc<RenderImage>)> = vec![];
            for picture in section.pictures() {
                if let Some(read) = pictures.iter().find(|(address, _)| *address == picture.address) { shown.push(read.clone()) }
            }
            let there: Vec<&str> = shown.iter().map(|(address, _)| address.as_str()).collect();
            let bare = manuscript::under(sections, n).len() == 1;
            let print = crate::memo::key(((look, &section.body, labels), (margin.to_bits(), there, bare), self.track_print(&section.id)));
            page.push(rows.row(scroll, text_row(&section.id), print, false, None, || self.render_whole_rest(section, labels, shown, bare, margin, width, cx)));
        }
        div()
            .id("write-editor")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .border_b_1()
            .border_color(Theme::line())
            // The column has its width in pixels, as the page of one section has.
            .child(div().flex().flex_col().w(px(width)).mx_auto().pb(px(AFTER)).children(page))
            .into_any_element()
    }

    /// A section's name over its text, set as 预览 sets it. A click puts the caret at the beginning of the section, a
    /// right click has the menu its row in the outline has.
    fn render_whole_name(&self, n: usize, section: &manuscript::Section, over: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        let size = match section.level {
            1 => 20.,
            2 => 17.,
            _ => 15.5,
        };
        let id = section.id.clone();
        div()
            .id(("write-whole-name", n))
            .flex()
            .items_baseline()
            .gap(px(8.))
            .px(px(18.))
            // A new section stands apart from the one before more than a subsection from its section.
            .pt(px(if n == 0 { 14. } else if section.level == 1 { 22. } else { 8. }))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.whole_press(id.clone(), false, window, cx);
                let Some(lib) = this.lib.as_ref().filter(|lib| lib.writing.section_id == id) else { return };
                lib.writing.editor.update(cx, |input, cx| input.select_range(0..0, cx));
                lib.writing.editor.read(cx).focus(window);
            }))
            .on_mouse_down(MouseButton::Right, self.on_context(MenuKind::Section(section.id.clone()), cx))
            .child(div().min_w_0().text_size(text_px(size)).line_height(text_px(size * 1.4)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).hover(|s| s.text_color(Theme::accent())).child(section.name.clone()))
            .when(section.kind != "other" && over != Some(section.kind.as_str()) && label(&SECTIONS, &section.kind) != section.name, |d| d.child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(label(&SECTIONS, &section.kind).to_string())))
            .into_any_element()
    }

    /// The text of a section that rests, as the editor would draw it: its citations as a reader reads them, its
    /// comments and what the search found on their tints, its changes in 修订模式.
    #[allow(clippy::too_many_arguments)]
    fn render_whole_rest(&self, section: &manuscript::Section, labels: &[(std::ops::Range<usize>, String)], pictures: Vec<(String, std::sync::Arc<RenderImage>)>, bare: bool, margin: f32, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some((input, _)) = self.lib.as_ref().and_then(|lib| lib.writing.whole.rest.get(&section.id)) else { return div().into_any_element() };
        let noted = self.comment_marks_in(&section.id, &section.body).into_iter().map(|(range, tint, _)| (range, tint));
        let (tracked, ghosts) = self.track_marks_in(section);
        let marks = noted.chain(tracked).chain(self.seek_marks_in(&section.id, &section.body, cx)).collect();
        input.update(cx, |input, _| {
            input.set_marks(marks);
            input.set_ghosts(ghosts);
            input.set_links(vec![]);
            input.set_folds(labels.to_vec());
            input.set_pictures(pictures);
            input.set_placeholder(if bare { PLACEHOLDER_REST } else { PLACEHOLDER_REST_OVER });
            input.min_lines = 1;
        });
        let id = section.id.clone();
        section_page(width, margin)
            // The field has taken the press before this hears it.
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| this.whole_press(id.clone(), event.modifiers.shift, window, cx)))
            .child(input.clone())
            .into_any_element()
    }

    /// The length of the whole manuscript, for the line under it: the section being written as the editor has it.
    pub(crate) fn whole_length(&self, text: &str) -> String {
        let Some(manuscript) = self.lib.as_ref().and_then(|lib| lib.writing.current()) else { return String::new() };
        let here = &self.lib.as_ref().unwrap().writing.section_id;
        let lengths: Vec<(usize, bool)> = manuscript.sections.iter().map(|s| crate::write::length_in(manuscript.format, if s.id == *here { text } else { &s.body })).filter(|(n, _)| *n > 0).collect();
        crate::write::count_label(lengths.iter().map(|(n, _)| n).sum(), lengths.iter().any(|(_, letters)| *letters))
    }
}

/// The page a section's text stands on, `width` wide, with room for the comments' markers in its right margin.
pub(crate) fn section_page(width: f32, margin: f32) -> Div {
    div().relative().w(px(width)).pl(px(18.)).pr(px(margin)).py(px(14.)).text_size(text_px(15.)).line_height(theme::body_line(26.)).text_color(Theme::text())
}
