//! 页面颜色 in the viewer (`wisp_core::page_color` is what it does to a page): the worker colours each page as it draws
//! it, so what the viewer holds is the page as it is looked at. A picture says the tone it was drawn in, and one of
//! another tone is asked for anew while it stands in. What leaves the viewer, a piece cut out for a question or for
//! 图片库, is cut from the page drawn without a colour (`cut_out`); 图片 beside the pages draws its own, uncoloured too.

use super::*;
use wisp_core::page_color::{self, PageColor};

/// What the pages are to be drawn in, as the worker is told it.
#[derive(Clone, Default)]
pub(crate) struct Tone {
    pub shade: Shade,
    /// The figures of each page, once the file is read through for them: until then the pictures it lays down.
    figures: Arc<HashMap<usize, Vec<[f32; 4]>>>,
}

/// What tells one tone from another, kept with every picture: the colour, and whether the file's figures were known by then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Shade {
    pub color: PageColor,
    pub figures: bool,
}

/// The pixels to the point a page is drawn at, at least, to tell which of its figures keep their colours.
const TOLD_AT: f32 = 1.;

impl Tone {
    /// What of a page keeps its own colours at night, in its points. `drawn` is the page upright and uncoloured where
    /// it was just drawn large enough to tell by (its pixels, their width and the scale); else `draw` draws it.
    pub(super) fn kept<'a>(&self, index: usize, page: &hayro::hayro_syntax::page::Page<'a>, cache: &hayro::hayro_interpret::InterpreterCache<'a>, drawn: Option<(&[u8], u32, f32)>, draw: impl FnOnce(f32) -> Option<(u32, u32, Vec<u8>)>) -> Vec<[f32; 4]> {
        if self.shade.color != PageColor::Night { return vec![] }
        let (_, drawings) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pdftext::page_drawn(page, cache))).unwrap_or_default();
        let mut found = self.figures.get(&index).cloned().unwrap_or_default();
        found.extend(page_color::pictures(&drawings, page.render_dimensions()));
        if found.is_empty() { return found }
        if let Some((pixels, width, scale)) = drawn.filter(|(.., scale)| *scale >= TOLD_AT) { return page_color::kept(pixels, width, scale, &found) }
        let Some((width, _, pixels)) = draw(TOLD_AT) else { return vec![] };
        page_color::kept(&pixels, width, TOLD_AT, &found)
    }

    /// Colour what was drawn of a page `size` points large at `scale`, turned `turn` quarter turns: all of it, or the
    /// part whose first pixel is `corner`.
    pub(super) fn colour(&self, bytes: &mut [u8], (width, height): (u32, u32), kept: &[[f32; 4]], size: (f32, f32), scale: f32, turn: u8, corner: (u32, u32)) {
        if self.shade.color == PageColor::Plain { return }
        let kept: Vec<[u32; 4]> = kept.iter().map(|rect| turned_rect(turn, size, *rect)).map(|[x0, y0, x1, y1]| {
            let at = |v: f32, from: u32, most: u32| ((v * scale).round() - from as f32).clamp(0., most as f32) as u32;
            [at(x0, corner.0, width), at(y0, corner.1, height), at(x1, corner.0, width), at(y1, corner.1, height)]
        }).collect();
        page_color::tint(bytes, width, self.shade.color, Theme::page_inks(self.shade.color), &kept);
    }
}

/// A page of a file no viewer has open, drawn as `page_picture` draws it and coloured, its `figures` as they are.
pub(super) fn coloured_page(path: &Path, index: usize, scale: f32, color: PageColor, figures: &[[f32; 4]]) -> Option<(u32, u32, Vec<u8>)> {
    let (width, height, mut bytes) = page_picture(path, index, scale)?;
    let tone = Tone { shade: Shade { color, figures: true }, figures: Arc::default() };
    let kept = if color == PageColor::Night { page_color::kept(&bytes, width, scale, figures) } else { vec![] };
    tone.colour(&mut bytes, (width, height), &kept, (0., 0.), scale, 0, (0, 0));
    Some((width, height, bytes))
}

impl PdfView {
    /// What the pages are read in.
    pub fn color(&self) -> PageColor { self.color }

    /// The pages in another colour. Those on show are drawn again behind the pictures they have, which stand until the
    /// new ones come; whatever else was drawn is let go of, so that no page scrolled to comes in the colour it had.
    pub fn set_color(&mut self, color: PageColor, cx: &mut Context<Self>) {
        if self.color == color { return }
        self.color = color;
        self.tell_tone();
        let seen = self.frame;
        let gone: Vec<usize> = self.images.iter().filter(|(_, image)| image.frame < seen).map(|(page, _)| *page).collect();
        self.recent.retain(|page| !gone.contains(page));
        let pages: Vec<Arc<RenderImage>> = gone.iter().filter_map(|page| self.images.remove(page)).map(|image| image.picture).collect();
        crate::ui::let_go(pages.into_iter().chain(self.patches.drain(..).map(|(_, image, ..)| image)).chain(self.thumbs.drain().map(|(_, image)| image)).chain(self.foreign.drain(..).map(|(_, image)| image)), cx);
        self.thumbs_recent.clear();
        self.foreign_pending.clear();
        self.ink_text(cx);
        cx.notify();
    }

    /// The text box being written in, if one is, has the ink its page now wants.
    fn ink_text(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &self.text_edit else { return };
        let kept = edit.id.as_ref().and_then(|id| self.annotations.iter().find(|a| &a.id == id));
        let style = kept.and_then(|a| a.style.as_ref()).unwrap_or(&self.text_style);
        let ink = Theme::page_text_ink(&style.ink, &style.fill, self.color);
        self.text_input.update(cx, |input, _| input.set_paper_ink(ink));
    }

    /// The worker is told what to draw in from here on.
    fn tell_tone(&mut self) {
        let shade = Shade { color: self.color, figures: self.figures_settled };
        let figures = if self.color == PageColor::Night && self.figures_settled { (0..self.sizes.len()).map(|page| (page, self.figure_places.pictures(page))).filter(|(_, rects)| !rects.is_empty()).collect() } else { HashMap::new() };
        let _ = self.requests.send(Request::Tone(Tone { shade, figures: Arc::new(figures) }));
    }

    /// The file is read through for its figures: at night the pages that show some are drawn with these in their colours.
    pub(super) fn figures_told(&mut self, cx: &mut Context<Self>) {
        if self.color != PageColor::Night { return }
        self.tell_tone();
        let pages: Vec<usize> = self.thumbs.keys().copied().filter(|page| !self.figure_places.pictures(*page).is_empty()).collect();
        self.thumbs_recent.retain(|page| !pages.contains(page));
        crate::ui::let_go(pages.iter().filter_map(|page| self.thumbs.remove(page)).collect::<Vec<_>>(), cx);
    }

    /// Whether what was drawn of a 0-based page in this tone is what the page is to look like now.
    pub(super) fn in_tone(&self, index: usize, shade: Shade) -> bool {
        shade.color == self.color && (self.color != PageColor::Night || shade.figures || !self.figures_settled || self.figure_places.pictures(index).is_empty())
    }

    /// Whether a cut has something of every page it covers to give: the pages are drawn, and it is more than a line on each.
    pub(super) fn can_cut(&self, cut: Cut) -> bool {
        self.cut_pieces(cut).iter().all(|(page, [x0, y0, x1, y1])| self.images.get(page).is_some_and(|image| (x1 - x0).abs() * image.scale >= 1. && (y1 - y0).abs() * image.scale >= 1.))
    }

    /// The boxes `pieces` of 0-based pages, in the pages' own points, as one PNG, one under the other, handed to `then`:
    /// taken from the pictures the pages are drawn with, turned as they are. On coloured pages they are drawn again
    /// for it as they are printed, off the main thread, and `then` is called when they are; not at all when one could not be.
    pub(super) fn cut_out(&mut self, pieces: Vec<(usize, [f32; 4])>, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, Vec<u8>, &mut Context<Self>) + 'static) {
        if self.color == PageColor::Plain && pieces.iter().all(|(page, _)| self.images.get(page).is_none_or(|image| image.shade.color == PageColor::Plain)) {
            let cut = pieces.into_iter().map(|(page, rect)| self.piece_of(page, rect)).collect::<Option<Vec<_>>>();
            if let Some(png) = cut.and_then(stacked).and_then(png_of) { then(self, png, cx) }
            return;
        }
        // At the scale the page is seen at, as a piece of its picture would be.
        let Some(wanted) = pieces.into_iter().map(|(page, rect)| Some((page, self.images.get(&page)?.scale, self.turn_of(page), turned_rect(self.turn_of(page), self.page_size(page), rect)))).collect::<Option<Vec<_>>>() else { return };
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let png = cx.background_executor().spawn(async move {
                let cut = wanted.into_iter().map(|(page, scale, turn, rect)| {
                    let (width, height, bytes) = page_picture(&path, page, scale)?;
                    cut_from(&turn_pixels(turn, width, height, bytes), scale, rect).map(|piece| (piece, scale))
                }).collect::<Option<Vec<_>>>()?;
                png_of(stacked(cut)?)
            }).await;
            let Some(png) = png else { return };
            let _ = this.update(cx, |this, cx| then(this, png, cx));
        })
        .detach();
    }
}
