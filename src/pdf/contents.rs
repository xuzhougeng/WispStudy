//! 目录 (#915): the headings of the file as a column at the left of its pages, to go to one by its name, as a book
//! has its own (`book.rs`). They are `wisp_core::pdfnav`'s: the bookmarks the file brings, else the headings its pages
//! show. The library reads them and keeps them by file (`Workspace::headings_of`); a viewer that wants them says so
//! (`PdfEvent::Contents`) and is handed them (`set_headings`).
//!
//! The viewer draws the column itself, so every place a viewer stands in has it: `set_width` is told the whole width,
//! and `PdfView::width` within the viewer is what the column leaves the pages. Where that would be too little the
//! column comes over the pages, and goes once a heading was chosen. The rows alone (`heading_column`) are also the
//! way through the paper at the left of reading mode (`immersed.rs`), which has a panel of its own for them: with the
//! pages alone (`PdfView::clear`) the column is away.

use super::*;
use wisp_core::pdfnav::{self, Heading};

const CONTENTS_W: f32 = 240.;
/// The least the pages keep beside the column: one page across, and two or three.
const ONE_MIN: f32 = 480.;
const MORE_MIN: f32 = crate::facing::FACING_MIN;
/// A row, and the room over the first.
const ROW_H: f32 = 30.;
const ROWS_TOP: f32 = 6.;

#[derive(Default)]
pub(super) struct Contents {
    open: bool,
    /// The column stands beside the pages; else it comes over them.
    beside: bool,
    /// None until the file was read for them, empty when it shows none.
    headings: Option<Arc<Vec<Heading>>>,
    /// The heading last gone to, and the place that was: it is the one read, also where a page of two columns has others above it.
    went: Option<(usize, (usize, f32))>,
    /// The heading the rows were last brought to.
    stood: Option<usize>,
    scroll: UniformListScrollHandle,
}

/// Whether a viewer `width` wide has room for the column beside its pages.
fn fits_beside(width: f32, split: Split) -> bool {
    width - CONTENTS_W >= if matches!(split, Split::Side | Split::Triple) { MORE_MIN } else { ONE_MIN }
}

/// Whether the row `n` is all in a view `tall` high of rows `row` high, scrolled `down`.
fn row_in_view(n: usize, row: f32, down: f32, tall: f32) -> bool {
    let top = ROWS_TOP + n as f32 * row;
    top >= down && top + row <= down + tall
}

impl PdfView {
    /// Whether 目录 is on show.
    pub fn contents_open(&self) -> bool {
        self.contents.open
    }

    /// 目录 is on show over the pages, which it hides a part of.
    pub fn contents_over(&self) -> bool {
        self.contents_shown() && !self.contents.beside
    }

    /// Open, and with a place to stand: not while the pages are alone, on 图库, or before there are any.
    fn contents_shown(&self) -> bool {
        self.contents.open && self.clear.is_none() && !self.figures_only_open() && !self.sizes.is_empty()
    }

    /// 目录 on or off. Opened, it stands at the heading being read.
    pub fn toggle_contents(&mut self, cx: &mut Context<Self>) {
        self.contents.open = !self.contents.open;
        if self.contents.open {
            if self.contents.headings.is_none() { cx.emit(PdfEvent::Contents) }
            self.show_heading_column();
        }
        self.set_width(self.outer);
        cx.notify();
    }

    /// What the column takes of a viewer `outer` wide, decided anew whenever its owner says how wide it is.
    pub(super) fn contents_take(&mut self, outer: f32) -> f32 {
        self.contents.beside = fits_beside(outer, self.split);
        if self.contents_shown() && self.contents.beside { CONTENTS_W } else { 0. }
    }

    /// The headings of the file, from the library that read it for them.
    pub fn set_headings(&mut self, headings: Arc<Vec<Heading>>, cx: &mut Context<Self>) {
        if self.contents.headings.as_ref().is_some_and(|known| Arc::ptr_eq(known, &headings)) { return }
        self.contents.headings = Some(headings);
        self.show_heading_column();
        cx.notify();
    }

    /// The heading read under: the one gone to while the page is still there, else the one over the upper part of the view.
    fn heading_read(&self) -> Option<usize> {
        let (headings, place) = (self.contents.headings.as_ref()?, self.place());
        if let Some((n, at)) = self.contents.went && at == place && n < headings.len() { return Some(n) }
        pdfnav::at(headings, place.0 + 1, place.1 + 90.)
    }

    /// To the n-th heading.
    pub fn go_to_heading(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(heading) = self.contents.headings.as_ref().and_then(|headings| headings.get(n)).cloned() else { return };
        self.overview = false;
        if self.contents_over() { self.contents.open = false }
        self.go_to_place(heading.page, heading.top, cx);
        self.contents.went = Some((n, self.place()));
        cx.emit(PdfEvent::Worked);
    }

    /// The rows stand at the heading being read.
    pub fn show_heading_column(&mut self) {
        self.contents.stood = self.heading_read();
        if let Some(n) = self.contents.stood { self.contents.scroll.scroll_to_item(n, ScrollStrategy::Center) }
    }

    /// The headings one under another in a column `width` wide, the one being read lit: a press on one goes there. The
    /// rows follow the reading: another heading come to is brought into view, and what the person scrolled to stays until then.
    pub fn heading_column(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let said = |d: Div| d.px(px(14.)).py(px(10.)).text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_tertiary());
        let Some(headings) = self.contents.headings.clone() else {
            return said(div().flex().items_center().gap(px(8.))).child(ui::spinner("pdf-contents-reading", 12., Theme::text_tertiary())).child(t("正在读这篇 PDF 的目录…")).into_any_element();
        };
        if headings.is_empty() { return said(div()).child(t("这份 PDF 没有自带目录，页面上也没有认出标题。可以用「页面总览」找到要看的页。")).into_any_element() }
        let here = self.heading_read();
        if here != self.contents.stood {
            self.contents.stood = here;
            let (down, tall) = { let state = self.contents.scroll.0.borrow(); (-f32::from(state.base_handle.offset().y), f32::from(state.base_handle.bounds().size.height)) };
            if let Some(n) = here && !row_in_view(n, f32::from(text_px(ROW_H)), down, tall) { self.contents.scroll.scroll_to_item(n, ScrollStrategy::Center) }
        }
        let rows = uniform_list("pdf-headings", headings.len(), cx.processor(move |_, range: std::ops::Range<usize>, window, cx| {
            range.map(|n| {
                let heading = &headings[n];
                let here = here == Some(n);
                let inset = 12. + 14. * (heading.level.clamp(1, 4) - 1) as f32;
                let title = ui::one_line(&heading.title);
                let room = width - inset - 8. - 12. - 30.;
                let cut = ui::text_width(&title, text_px(13.), window) > room;
                div().id(("pdf-heading", n)).w_full().h(text_px(ROW_H)).flex().items_center().gap(px(8.)).pl(px(inset)).pr(px(12.)).cursor_pointer().text_size(text_px(13.))
                    .text_color(if here { Theme::accent() } else if heading.level <= 1 { Theme::text() } else { Theme::text_secondary() })
                    .when(heading.level <= 1 || here, |d| d.font_weight(FontWeight::MEDIUM))
                    .hover(|s| s.bg(Theme::hover()))
                    .when(cut, |d| d.tooltip(ui::tip(title.clone())))
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to_heading(n, cx)))
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(heading.page.to_string()))
                    .into_any_element()
            }).collect::<Vec<_>>()
        })).track_scroll(self.contents.scroll.clone()).size_full().py(px(ROWS_TOP));
        div().size_full().relative().child(rows).child(crate::scrollbar::scrollbar("pdf-headings-bar", self.contents.scroll.clone())).into_any_element()
    }

    /// The viewer with 目录 at its left while that is on show, beside the pages or over them.
    pub(super) fn with_contents(&mut self, viewer: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        if !self.contents_shown() { return viewer }
        let beside = self.contents.beside;
        let width = if beside { CONTENTS_W } else { CONTENTS_W.min(self.outer * 0.85) };
        let column = div().w(px(width)).h_full().bg(Theme::bg_sunken()).border_r_1().text_color(Theme::text()).child(self.heading_column(width, cx));
        if beside {
            return div().size_full().flex().child(column.flex_none().border_color(Theme::line())).child(div().relative().flex_1().min_w_0().h_full().child(viewer)).into_any_element();
        }
        div().size_full().relative().child(viewer).child(column.absolute().top_0().left_0().occlude().border_color(Theme::line_strong()).shadow(crate::theme::shadow_card())).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{CONTENTS_W, MORE_MIN, ONE_MIN, ROWS_TOP, fits_beside, row_in_view};
    use crate::pdf::Split;

    #[test]
    fn the_column_stands_beside_the_pages_only_where_they_keep_their_room() {
        let one = CONTENTS_W + ONE_MIN;
        assert_eq!([(one, Split::Off), (one - 1., Split::Off), (one, Split::Stacked)].map(|(width, split)| fits_beside(width, split)), [true, false, true]);
        // Pages side by side need more: 对照译文 is not put under the pages for the column's sake.
        let more = CONTENTS_W + MORE_MIN;
        assert_eq!([(one, Split::Side), (more - 1., Split::Triple), (more, Split::Side)].map(|(width, split)| fits_beside(width, split)), [false, false, true]);
    }

    #[test]
    fn a_row_is_in_view_when_all_of_it_is() {
        assert!(row_in_view(0, 30., 0., 300.) && row_in_view(9, 30., ROWS_TOP, 300.));
        assert!(!row_in_view(10, 30., ROWS_TOP, 300.) && !row_in_view(0, 30., 20., 300.));
        // Not laid out yet: nothing is in view.
        assert!(!row_in_view(0, 30., 0., 0.));
    }
}
