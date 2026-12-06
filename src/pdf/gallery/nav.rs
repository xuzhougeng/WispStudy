//! 图片 as a way through the paper: the left panel of reading mode (`immersed.rs`) shows the file's figures one under
//! another, beside 标题 and 页面, and a click brings the pages to the figure as the column's does. It is the column's
//! figures and pictures (`Gallery`), not a list of its own: what the column says while the file is read and when it
//! has none, it says here too. Nothing is kept from here, and nothing is marked wrong: that is the column's (图片 on
//! the reader's bar), as the panel's headings and pages only go somewhere.
//!
//! The panel is drawn by the window, not the viewer, so the viewer hears it is wanted by `figure_column` being called
//! in the frame (`Nav::asked`). Its own render comes after in the same frame and keeps whether this frame asked
//! (`Nav::shown`, what everything between frames goes by); the pictures go once a frame did not, and no column or
//! 只看图片 shows them (`gallery_wanted`).

use super::*;

/// The room around a figure in the panel, and the height of the line under it.
const GAP: f32 = 14.;
const LABEL_H: f32 = 26.;

/// The panel's state in the viewer: asked for in the frame being drawn, and in the last one; where its list stands.
#[derive(Default)]
pub(in crate::pdf) struct Nav {
    asked: bool,
    shown: bool,
    /// The room a figure has in the panel, across and down, once it was shown.
    room: Option<(f32, f32)>,
    scroll: UniformListScrollHandle,
}

impl PdfView {
    /// Whether anything shows the figures' pictures: a column of them, 只看图片, or reading mode's panel in this frame.
    pub(in crate::pdf) fn gallery_wanted(&self) -> bool {
        self.figures_shown() || self.gallery.only || self.gallery.nav.asked || self.gallery.nav.shown
    }

    /// The room a figure has in the panel while it shows them.
    pub(in crate::pdf) fn figure_nav_room(&self) -> Option<(f32, f32)> {
        self.gallery.nav.room.filter(|_| self.gallery.nav.asked || self.gallery.nav.shown)
    }

    /// The viewer is drawn, after the window: whether this frame showed the panel, which the next one asks anew.
    pub(in crate::pdf) fn figure_nav_drawn(&mut self) {
        self.gallery.nav.shown = std::mem::take(&mut self.gallery.nav.asked);
    }

    /// The figures one under another, `width` wide: a press on one goes to it. The way through the paper at the left of
    /// reading mode, as `page_column` is with the pages.
    pub fn figure_column(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let inner = (width - 2. * GAP - crate::scrollbar::STRIP).max(40.);
        let tall = inner * 0.75;
        self.gallery.nav.asked = true;
        self.gallery.nav.room = Some((inner, tall));
        self.want_gallery(cx);
        let count = self.gallery.found.as_ref().map_or(0, |found| found.len());
        let words = |text: &str| div().px(px(GAP)).py(px(10.)).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text_secondary()).child(text.to_string());
        match self.gallery.found.as_ref() {
            None => return div().flex().items_center().gap(px(8.)).px(px(GAP)).py(px(10.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(ui::spinner("pdf-figure-nav-reading", 12., Theme::text_tertiary())).child(t("正在读这篇 PDF 里的图…")).into_any_element(),
            Some(_) if count == 0 => return words(t("这篇 PDF 里没有找到图。")).into_any_element(),
            Some(_) => {}
        }
        let list = uniform_list("pdf-figure-nav", count, cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            let page = this.current_page();
            range.filter_map(|at| this.figure_nav_row(at, (inner, tall), page, cx)).collect::<Vec<_>>()
        })).track_scroll(self.gallery.nav.scroll.clone()).size_full().pt(px(GAP - 4.));
        div().size_full().relative().child(list).child(crate::scrollbar::scrollbar("pdf-figure-nav-bar", self.gallery.nav.scroll.clone())).into_any_element()
    }

    /// The panel stands at the figures of the page being read, or the next ones after it.
    pub fn show_figure_column(&mut self) {
        let Some(found) = self.gallery.found.as_ref() else { return };
        let page = self.current_page();
        let at = found.iter().position(|keep| keep.page >= page).unwrap_or(found.len().saturating_sub(1));
        self.gallery.nav.scroll.scroll_to_item(at, ScrollStrategy::Center);
    }

    /// A figure of the panel: its picture as large as the room allows, its number and page under it. One on the page
    /// being read is marked as that page's small picture is.
    fn figure_nav_row(&mut self, at: usize, (inner, tall): (f32, f32), page: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let keep = self.gallery.found.as_ref()?.get(at)?.clone();
        let here = keep.page == page;
        let picture = match self.gallery.pictures.get(&at) {
            Some((Some(image), _)) => {
                // The size it is shown at here, as in the column (`shown_size`): its picture was drawn for the larger
                // of the rooms it is shown in, or is stretched until it is.
                let (room_w, room_h) = shown_size(keep.bbox, (inner, tall));
                let (w, h) = (image.size(0).width.0 as f32, image.size(0).height.0 as f32);
                let scale = (room_w / w.max(1.)).min(room_h / h.max(1.));
                div().bg(gpui::white()).border_1().border_color(if here { Theme::accent() } else { Theme::line_strong() }).when(here, |d| d.border_2()).child(img(image.clone()).w(px(w * scale)).h(px(h * scale))).into_any_element()
            }
            Some((None, _)) => ui::icon("image-broken", 20., Theme::text_placeholder()).into_any_element(),
            None => ui::spinner(("pdf-figure-nav-drawing", at), 12., Theme::text_tertiary()).into_any_element(),
        };
        let label = if keep.label.is_empty() { t("没有图号").to_string() } else { keep.label.clone() };
        let figure_page = keep.page;
        Some(
            div()
                .id(("pdf-figure-nav", at))
                .w_full()
                .h(px(tall + LABEL_H + GAP))
                .px(px(GAP))
                .flex()
                .flex_col()
                .items_center()
                .cursor_pointer()
                .tooltip(ui::tip(tf!("前往第 {figure_page} 页的这张图", "Go to this figure on page {figure_page}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.go_to_gallery(at, cx);
                    cx.emit(PdfEvent::Worked);
                }))
                .child(div().flex().flex_none().items_center().justify_center().w(px(inner)).h(px(tall)).child(picture))
                .child(
                    div().flex().flex_none().items_center().justify_center().gap(px(6.)).w(px(inner)).h(px(LABEL_H)).text_size(text_px(12.))
                        .child(div().min_w_0().truncate().when(here, |d| d.font_weight(FontWeight::MEDIUM)).text_color(if here { Theme::accent() } else if keep.label.is_empty() { Theme::text_tertiary() } else { Theme::text_secondary() }).child(label))
                        .child(div().flex_none().text_color(Theme::text_tertiary()).child(figure_page.to_string())),
                )
                .into_any_element(),
        )
    }
}
