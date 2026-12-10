//! A PDF's pages as a phone reads them (`read_layout`): each page cut into the pieces it is read in, in order (a
//! column, then the next; what stands across the columns, a title or a wide figure, between them), the figures and
//! tables with where each is shown, where the text cites its reference list by number, and where it names a figure.
//! The phone only draws what this says: a column fitted to the screen, the next coming when it ends, a card for a
//! citation or a figure tapped. Nothing is stored; the file is read each time, as `figref::file_index` reads it.
//!
//! A page's columns are found from its paragraphs (`pdftext::page_paragraphs`): those of several lines that are
//! narrower than the text is wide stand at a few left edges, and each edge that holds enough lines is a column. A
//! paragraph or a figure as wide as two columns stands across them, and the columns are read in bands between what
//! stands across: a figure set over both columns in the middle of a page cuts it in two, the columns above it read
//! first. A page of one column is one piece.

use crate::citeref::{self, Cited};
use crate::figfind::{self, Frame, Rect};
use crate::figref::{self, Index, Key, Kind, Series};
use crate::pdftext::{self, Mark};
use crate::reflist::Entry;
use serde_json::{Value, json};

/// A piece of a page as it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// A column, or the text of a page of one column.
    Column,
    /// Text that stands across the columns: a title, the authors, an abstract set wide.
    Across,
    /// A figure or table set across the columns, shown whole on the way.
    Figure,
}

impl Piece {
    pub fn key(self) -> &'static str {
        match self {
            Piece::Column => "column",
            Piece::Across => "across",
            Piece::Figure => "figure",
        }
    }
}

/// A page cut into the pieces it is read in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// Its size in points.
    pub size: (f32, f32),
    /// How many columns its text stands in; 1 for a page of one, 0 for a page without text.
    pub columns: usize,
    /// In reading order, each with its box in points from the page's top left.
    pub pieces: Vec<(Piece, Rect)>,
}

/// A paragraph or a figure as the page sets it, for cutting the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub rect: Rect,
    /// Lines of text; 0 for a figure.
    pub lines: usize,
    pub figure: bool,
}

/// How near two left edges are to be one column's.
const EDGE: f32 = 14.;
/// The share of the text's width a paragraph of a column is narrower than.
const NARROW: f32 = 0.62;
/// The least lines an edge holds to be a column's.
const COLUMN_LINES: usize = 8;
/// Room left round a piece, in points.
const ROOM: f32 = 4.;

fn wide(rect: Rect) -> f32 {
    rect[2] - rect[0]
}

fn union(a: Rect, b: Rect) -> Rect {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The columns a page's text stands in, left to right, each as the span across the page it takes: none when the
/// page has fewer than two. `text` is how wide the page's text is.
pub fn columns(blocks: &[Block], text: f32) -> Vec<(f32, f32)> {
    let mut narrow: Vec<&Block> = blocks.iter().filter(|block| !block.figure && block.lines >= 2 && wide(block.rect) < text * NARROW).collect();
    narrow.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
    // Paragraphs by their left edges: each run of edges close together, with the lines it holds.
    let mut edges: Vec<(f32, f32, usize, Vec<f32>)> = vec![];
    for block in narrow {
        match edges.last_mut().filter(|edge| block.rect[0] - edge.0 <= EDGE) {
            Some(edge) => { edge.2 += block.lines; edge.3.push(block.rect[2]) }
            None => edges.push((block.rect[0], block.rect[0], block.lines, vec![block.rect[2]])),
        }
        if let Some(edge) = edges.last_mut() { edge.1 = edge.1.min(block.rect[0]) }
    }
    let total: usize = edges.iter().map(|edge| edge.2).sum();
    // A column holds enough of the lines; its right edge is where most of its paragraphs end.
    let mut found: Vec<(f32, f32)> = edges.into_iter().filter(|edge| edge.2 >= COLUMN_LINES && edge.2 * 6 >= total).map(|(_, left, _, mut rights)| {
        rights.sort_by(f32::total_cmp);
        (left, rights[rights.len() * 3 / 4])
    }).collect();
    // Two edges that overlap are one column set with indents.
    found.dedup_by(|b, a| if b.0 < a.1 - EDGE { a.1 = a.1.max(b.1); true } else { false });
    if found.len() < 2 { return vec![] }
    // Each column reaches halfway into the gutters beside it.
    let mut spans: Vec<(f32, f32)> = found.clone();
    for at in 1..found.len() {
        let middle = (found[at - 1].1 + found[at].0) / 2.;
        spans[at - 1].1 = spans[at - 1].1.max(middle.min(found[at].0));
        spans[at].0 = spans[at].0.min(middle.max(found[at - 1].1));
    }
    spans
}

/// A page cut into what it is read in. `blocks` are its paragraphs and figures (furniture left out), `size` its size.
pub fn page(blocks: &[Block], size: (f32, f32)) -> Page {
    let Some(all) = blocks.iter().map(|block| block.rect).reduce(union) else { return Page { size, columns: 0, pieces: vec![(Piece::Across, [0., 0., size.0, size.1])] } };
    let spans = columns(blocks, wide(all));
    let padded = |rect: Rect| [(rect[0] - ROOM).max(0.), (rect[1] - ROOM).max(0.), (rect[2] + ROOM).min(size.0), (rect[3] + ROOM).min(size.1)];
    if spans.is_empty() { return Page { size, columns: 1, pieces: vec![(Piece::Column, padded(all))] } }
    // Which column a block is in; none when it stands across two or more.
    let column_of = |rect: Rect| -> Option<usize> {
        let over: Vec<usize> = (0..spans.len()).filter(|at| rect[2].min(spans[*at].1) - rect[0].max(spans[*at].0) > (wide(rect) * 0.15).max(8.)).collect();
        match over.as_slice() {
            [] => { let middle = (rect[0] + rect[2]) / 2.; spans.iter().position(|(left, right)| middle >= *left && middle <= *right).or(Some(if middle < spans[0].0 { 0 } else { spans.len() - 1 })) }
            [one] => Some(*one),
            _ => None,
        }
    };
    let mut across: Vec<&Block> = blocks.iter().filter(|block| column_of(block.rect).is_none()).collect();
    across.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
    // A band is what lies between two blocks across; a block of a column is in the band its middle falls in.
    let band_of = |rect: Rect| across.iter().filter(|block| (block.rect[1] + block.rect[3]) / 2. < (rect[1] + rect[3]) / 2.).count();
    let mut bands: Vec<Vec<Option<Rect>>> = vec![vec![None; spans.len()]; across.len() + 1];
    for block in blocks {
        let Some(column) = column_of(block.rect) else { continue };
        let held = &mut bands[band_of(block.rect)][column];
        *held = Some(held.map_or(block.rect, |had| union(had, block.rect)));
    }
    let mut pieces: Vec<(Piece, Rect)> = vec![];
    for (at, band) in bands.iter().enumerate() {
        for (column, rect) in band.iter().enumerate() {
            let Some(rect) = rect else { continue };
            // A column's pieces are as wide as the column, so that each is shown at one scale.
            pieces.push((Piece::Column, padded([spans[column].0.min(rect[0]), rect[1], spans[column].1.max(rect[2]), rect[3]])));
        }
        let Some(block) = across.get(at) else { continue };
        let kind = if block.figure { Piece::Figure } else { Piece::Across };
        // Text across, one block after another with nothing between, is one piece.
        match pieces.last_mut() {
            Some((Piece::Across, last)) if kind == Piece::Across && band.iter().all(Option::is_none) => *last = padded(union(*last, block.rect)),
            _ => pieces.push((kind, padded(block.rect))),
        }
    }
    Page { size, columns: spans.len(), pieces }
}

/// Whether a box stands wholly outside the frame a file sets its text in: a running head, a page's number.
fn furniture(frame: Option<&Frame>, size: (f32, f32), rect: Rect) -> bool {
    let Some(frame) = frame else { return false };
    (frame.page.0 - size.0).abs() <= 2. && (frame.page.1 - size.1).abs() <= 2. && (rect[3] <= frame.rect[1] - 1. || rect[1] >= frame.rect[3] + 1. || rect[2] <= frame.rect[0] - 1. || rect[0] >= frame.rect[2] + 1.)
}

/// A file as a phone reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    pub pages: Vec<Page>,
    /// Where it shows its figures (settled).
    pub index: Index,
    /// Where its text names a figure: the 0-based page, a box a line, the figures meant.
    pub mentions: Vec<(usize, Vec<Rect>, Vec<Key>)>,
    pub cited: Cited,
}

/// The most pages read, as the window reads a file's figures.
pub const PAGES: usize = 400;

/// A whole file read for its pieces, figures and citations; `None` when it cannot be parsed.
pub fn read(data: Vec<u8>, most: usize) -> Option<Map> {
    let (mut boxes, mut cites) = (vec![], citeref::Reader::default());
    pdftext::pages_marks(data.clone(), most, &mut |marks, size| {
        boxes.push((size, figfind::text_box(marks)));
        cites.page(marks);
    })?;
    let frame = Frame::of(&boxes);
    let mut map = Map { cited: cites.cited(), ..Map::default() };
    // Each page's paragraphs, kept until the figures of the pages beside it are known.
    let mut paragraphs: Vec<Vec<Block>> = vec![];
    let mut mentions: Vec<(usize, (f32, f32), Vec<Rect>, figref::Mention)> = vec![];
    let sizes = pdftext::pages_drawn(data, most, &mut |page, marks, drawings, size| {
        let (shown, loose) = figref::seen(marks, drawings, size, frame.as_ref());
        map.index.add(page, shown, loose, size.1);
        paragraphs.push(pdftext::page_paragraphs(marks).into_iter().filter(|paragraph| !furniture(frame.as_ref(), size, paragraph.rect)).map(|paragraph| Block { rect: paragraph.rect, lines: paragraph.lines, figure: false }).collect());
        for mention in figref::mentions(marks) {
            let Some(glyphs) = marks.get(mention.from..=mention.to) else { continue };
            let first: &Mark = &glyphs[0];
            mentions.push((page, ((first.x0 + first.x1) / 2., first.y - first.size * 0.3), pdftext::mark_boxes(glyphs), mention));
        }
    })?;
    map.index.settle();
    // What each page shows as a figure: the figure itself, or a table, with its caption when they stand together.
    let mut shown: Vec<Vec<Rect>> = vec![vec![]; paragraphs.len()];
    for place in map.index.places() {
        if let Some((page, piece)) = place.apart && page < shown.len() { shown[page].push(piece) }
        if let Some(figure) = place.shown.figure && place.page < shown.len() { shown[place.page].push(union(figure, place.shown.caption)) }
    }
    for &(page, piece) in map.index.loose() { if page < shown.len() && !shown[page].iter().any(|had| contains(*had, piece)) { shown[page].push(piece) } }
    for (at, (blocks, figures)) in paragraphs.into_iter().zip(shown).enumerate() {
        let size = sizes.get(at).copied().unwrap_or_default();
        // A paragraph inside a figure is its label or its caption, read with it.
        let mut all: Vec<Block> = blocks.into_iter().filter(|block| !figures.iter().any(|figure| inside(block.rect, *figure))).collect();
        all.extend(figures.into_iter().map(|rect| Block { rect, lines: 0, figure: true }));
        map.pages.push(page(&all, size));
    }
    for &size in &sizes[map.pages.len().min(sizes.len())..] { map.pages.push(Page { size, columns: 0, pieces: vec![] }) }
    // A figure's caption names its own figure: not a way to it.
    let files = [figref::File { index: &map.index, main: true }];
    map.mentions = mentions.into_iter().filter_map(|(page, at, boxes, mention)| {
        let keys: Vec<Key> = mention.keys().filter(|key| figref::places(*key, &files, 0).iter().any(|(_, place)| !figref::own_at(at, page, place))).collect();
        (!keys.is_empty()).then_some((page, boxes, keys))
    }).collect();
    Some(map)
}

/// Whether most of `a` lies within `b`.
fn inside(a: Rect, b: Rect) -> bool {
    let shared = (a[2].min(b[2]) - a[0].max(b[0])).max(0.) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.);
    shared >= (wide(a) * (a[3] - a[1])).max(0.01) * 0.6
}

fn contains(outer: Rect, inner: Rect) -> bool {
    inside(inner, outer)
}

/// A box to a tenth of a point, as f64: an f32 written as it is says `35.20000076`.
fn rounded(rect: Rect) -> Value {
    json!(rect.map(|v| (f64::from(v) * 10.).round() / 10.))
}

/// How a figure's key is written for the phone: `figure`, `table`, `scheme`, with `S` or `ED` before the number of
/// the supplement's or Extended Data's.
fn key_text(key: Key) -> String {
    let kind = match key.kind { Kind::Figure => "figure", Kind::Table => "table", Kind::Scheme => "scheme" };
    let series = match key.series { Series::Main => "", Series::Supplementary => "S", Series::Extended => "ED" };
    format!("{kind} {series}{}", key.number)
}

impl Map {
    /// The answer of `read_layout`: pages (1-based where a page is named), each with its pieces; the figures with
    /// what to look at for each; the mentions and citations by page, each pointing into those lists; the reference
    /// list with the paper each entry is in the library (`held`, as `reflist::holding` gives it).
    pub fn json(&self, held: &[Option<String>]) -> Value {
        let pages: Vec<Value> = self.pages.iter().map(|page| json!({
            "size": [(f64::from(page.size.0) * 10.).round() / 10., (f64::from(page.size.1) * 10.).round() / 10.],
            "columns": page.columns,
            "pieces": page.pieces.iter().map(|(kind, rect)| json!({"kind": kind.key(), "box": rounded(*rect)})).collect::<Vec<_>>(),
        })).collect();
        let size = |page: usize| self.pages.get(page).map_or((0., 0.), |page| page.size);
        // Each number once, the surest caption of it (`Index::find`), and only one whose picture was found: a
        // supplementary figure listed at the end, or a sentence that begins with "Fig. S2", is a caption alone.
        let mut keys: Vec<Key> = vec![];
        for place in self.index.places() { if !keys.contains(&place.shown.key) { keys.push(place.shown.key) } }
        let places: Vec<(Key, &figref::Place)> = keys.into_iter().filter_map(|key| self.index.find(key).filter(|place| place.pictured()).map(|place| (key, place))).collect();
        let keys: Vec<Key> = places.iter().map(|(key, _)| *key).collect();
        let figures: Vec<Value> = places.iter().map(|(_, place)| json!({
            "key": key_text(place.shown.key),
            "label": place.shown.label,
            "legend": place.shown.legend,
            "page": place.apart.map_or(place.page, |(page, _)| page) + 1,
            "pieces": place.pieces(size).into_iter().map(|(page, rect)| json!({"page": page + 1, "box": rounded(rect)})).collect::<Vec<_>>(),
            // The picture alone, without its caption: what a dark page keeps in its own colours.
            "picture": place.apart.or(place.shown.figure.map(|rect| (place.page, rect))).map(|(page, rect)| json!({"page": page + 1, "box": rounded(rect)})),
        })).collect();
        let mentions: Vec<Value> = self.mentions.iter().filter_map(|(page, boxes, said)| {
            let to: Vec<usize> = said.iter().filter_map(|key| keys.iter().position(|had| had == key)).collect();
            (!to.is_empty()).then(|| json!({"page": page + 1, "boxes": boxes.iter().map(|rect| rounded(*rect)).collect::<Vec<_>>(), "figures": to}))
        }).collect();
        let cites: Vec<Value> = self.cited.places.iter().map(|place| json!({
            "page": place.page + 1,
            "numbers": place.numbers,
            "written": place.written.iter().map(|(number, rect)| json!({"number": number, "box": rounded(*rect)})).collect::<Vec<_>>(),
        })).collect();
        let references: Vec<Value> = self.cited.entries.iter().enumerate().map(|(at, entry): (usize, &Entry)| {
            let mut row = json!({"text": entry.text});
            if let Some(number) = entry.number { row["number"] = json!(number) }
            if !entry.doi.is_empty() { row["doi"] = json!(entry.doi) }
            if let Some(Some(id)) = held.get(at) { row["paperId"] = json!(id) }
            row
        }).collect();
        json!({
            "columns": self.pages.iter().map(|page| page.columns).max().unwrap_or(0),
            "pages": pages, "figures": figures, "mentions": mentions, "cites": cites, "references": references,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn text(x0: f32, y0: f32, x1: f32, lines: usize) -> Block {
        Block { rect: [x0, y0, x1, y0 + lines as f32 * 12.], lines, figure: false }
    }

    fn kinds(page: &Page) -> Vec<Piece> {
        page.pieces.iter().map(|(kind, _)| *kind).collect()
    }

    /// A page of two columns under a title set across them: the title, the left column, the right.
    #[test]
    fn two_columns_under_a_title() {
        let blocks = [
            text(60., 60., 550., 2),
            text(60., 120., 295., 12), text(60., 270., 295., 10), text(60., 400., 295., 14),
            text(315., 120., 550., 16), text(315., 320., 550., 18),
        ];
        let page = page(&blocks, (612., 792.));
        assert_eq!(page.columns, 2);
        assert_eq!(kinds(&page), [Piece::Across, Piece::Column, Piece::Column]);
        let [_, left, right] = [page.pieces[0].1, page.pieces[1].1, page.pieces[2].1];
        assert!(left[2] < right[0] + 2. * ROOM + 1. && left[0] < 60. && right[2] > 550.);
        // The columns reach halfway into the gutter, so the two are as wide.
        assert!((wide(left) - wide(right)).abs() < 2., "{left:?} {right:?}");
        assert!(left[1] < 121. && left[3] > 567.);
    }

    /// A figure set over both columns in the middle of the page: the columns above it, the figure, the columns under.
    #[test]
    fn a_wide_figure_cuts_the_columns() {
        let blocks = [
            text(60., 60., 295., 10), text(315., 60., 550., 10),
            Block { rect: [60., 200., 550., 450.], lines: 0, figure: true },
            text(60., 470., 295., 20), text(315., 470., 550., 20),
        ];
        let page = page(&blocks, (612., 792.));
        assert_eq!(kinds(&page), [Piece::Column, Piece::Column, Piece::Figure, Piece::Column, Piece::Column]);
        let order: Vec<(f32, f32)> = page.pieces.iter().map(|(_, rect)| (rect[0], rect[1])).collect();
        assert!(order[0].0 < order[1].0 && order[0].1 == order[1].1 && order[3].1 > order[2].1 && order[3].0 < order[4].0);
    }

    /// A figure as wide as one column is read with the column.
    #[test]
    fn a_figure_in_a_column_is_the_columns() {
        let blocks = [
            text(60., 60., 295., 12), Block { rect: [62., 220., 293., 400.], lines: 0, figure: true }, text(60., 420., 295., 12),
            text(315., 60., 550., 30),
        ];
        let page = page(&blocks, (612., 792.));
        assert_eq!(kinds(&page), [Piece::Column, Piece::Column]);
        assert!(page.pieces[0].1[3] > 560.);
    }

    /// A page of one column is one piece; a page without text, the page.
    #[test]
    fn one_column_and_none() {
        let blocks = [text(72., 72., 540., 20), text(72., 340., 540., 25), text(90., 680., 300., 2)];
        let page = page(&blocks, (612., 792.));
        assert_eq!((page.columns, kinds(&page)), (1, vec![Piece::Column]));
        let empty = super::page(&[], (612., 792.));
        assert_eq!((empty.columns, empty.pieces), (0, vec![(Piece::Across, [0., 0., 612., 792.])]));
    }

    /// Indented paragraphs of one column are one column, not two.
    #[test]
    fn indents_are_one_column() {
        let blocks = [text(72., 72., 540., 12), text(90., 230., 540., 12), text(72., 390., 300., 12), text(84., 550., 540., 12)];
        assert_eq!(page(&blocks, (612., 792.)).columns, 1);
    }

    /// A PDF made by hand: pages of lines of Helvetica, each at a place (x, y from the page's foot, size), and boxes
    /// filled in blue (x, y, width, height).
    pub(crate) fn laid_pdf(pages: &[(Vec<(f32, f32, f32, String)>, Vec<[f32; 4]>)]) -> Vec<u8> {
        let mut objects: Vec<String> = vec!["<< /Type /Catalog /Pages 2 0 R >>".into(), String::new(), "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into()];
        let mut kids = vec![];
        for (lines, fills) in pages {
            let mut content: String = fills.iter().map(|[x, y, w, h]| format!("q 0.2 0.4 0.8 rg {x} {y} {w} {h} re f Q ")).collect();
            for (x, y, size, line) in lines {
                content.push_str(&format!("BT /F1 {size} Tf {x} {y} Td ({}) Tj ET ", line.replace('(', "\\(").replace(')', "\\)")));
            }
            let page = objects.len() + 1;
            kids.push(format!("{page} 0 R"));
            objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>", page + 1));
            objects.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()));
        }
        objects[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len());
        let mut out = String::from("%PDF-1.4\n");
        let mut offsets = vec![];
        for (n, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", n + 1));
        }
        let xref = out.len();
        out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
        for offset in offsets { out.push_str(&format!("{offset:010} 00000 n \n")) }
        out.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1));
        out.into_bytes()
    }

    /// Lines of prose about `chars` long, from words that say something, with `extra` put in where asked: (line, text).
    fn prose(lines: usize, chars: usize, extra: &[(usize, &str)]) -> Vec<String> {
        let words = "roots grow down into the soil where water and salts are found and the cells of the tip divide while those behind them stretch and the root hairs reach out into the ground around".split(' ').collect::<Vec<_>>();
        let mut at = 0;
        (0..lines).map(|n| {
            let mut line = extra.iter().find(|(on, _)| *on == n).map_or(String::new(), |(_, said)| format!("{said} "));
            while line.len() < chars { line.push_str(words[at % words.len()]); line.push(' '); at += 1 }
            line.trim_end().to_string()
        }).collect()
    }

    /// A column of lines at `x`, from `top` (points from the page's foot) down.
    fn column(x: f32, top: f32, lines: Vec<String>) -> Vec<(f32, f32, f32, String)> {
        lines.into_iter().enumerate().map(|(n, line)| (x, top - n as f32 * 11., 9., line)).collect()
    }

    /// A paper of three pages: a title over two columns that cite [1] to [6] and name Fig. 1; a figure set across both
    /// columns with its caption under it, the columns going on under it; the list of references.
    pub(crate) fn two_column_paper() -> Vec<u8> {
        let mut first = vec![(60., 740., 16., "Roots in two columns of soil and what the water does to them".to_string())];
        first.extend(column(60., 700., prose(40, 46, &[(3, "as shown before [1],"), (10, "and later [2, 3]"), (20, "as Fig. 1 shows")])));
        first.extend(column(320., 700., prose(40, 46, &[(5, "seen again [4]"), (25, "and in sand [5], [6]")])));
        let mut second = column(60., 740., prose(12, 46, &[(2, "here [1]")]));
        second.extend(column(320., 740., prose(12, 46, &[])));
        second.push((60., 405., 9., "Fig. 1. Roots grow in two columns of soil, as the text says of them.".to_string()));
        second.extend(column(60., 380., prose(25, 46, &[(4, "Fig. 1 again")])));
        second.extend(column(320., 380., prose(25, 46, &[])));
        let mut third = vec![(60., 740., 11., "References".to_string())];
        let titles = ["Roots and the water they find", "The hairs of roots in dry sand", "Salt at the tip of the root", "How a root cap turns", "Cells that stretch behind the tip", "The quiet centre of a root"];
        third.extend(titles.iter().enumerate().map(|(n, title)| (60., 706. - n as f32 * 14., 9., format!("{}. Name{}, A. B. {title}. Plant J. {}1, 10-2{} (2011).", n + 1, char::from(b'b' + n as u8), n + 1, n + 1))));
        laid_pdf(&[(first, vec![]), (second, vec![[60., 420., 490., 180.]]), (third, vec![])])
    }

    #[test]
    fn a_caption_without_its_picture_is_no_figure() {
        // Fig. 2 is named and has a caption line, as a supplementary figure listed at the end has, but nothing drawn.
        let mut first = column(60., 740., prose(30, 46, &[(3, "as Fig. 1 shows"), (12, "and Fig. 2 too")]));
        first.extend(column(320., 740., prose(30, 46, &[])));
        let mut second = column(60., 740., prose(12, 46, &[]));
        second.extend(column(320., 740., prose(12, 46, &[])));
        second.push((60., 405., 9., "Fig. 1. Roots grow in two columns of soil, as the text says of them.".to_string()));
        second.extend(column(60., 380., prose(20, 46, &[])));
        second.push((320., 380., 9., "Fig. 2. Roots of a dry year, kept with the paper.".to_string()));
        second.extend(column(320., 366., prose(18, 46, &[])));
        let map = read(laid_pdf(&[(first, vec![]), (second, vec![[60., 420., 490., 180.]])]), PAGES).unwrap();
        let answer = map.json(&[]);
        let keys: Vec<&str> = answer["figures"].as_array().unwrap().iter().map(|f| f["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["figure 1"]);
        // The mention of Fig. 2 goes nowhere, so it is not sent; the one of Fig. 1 points at the first figure.
        assert_eq!(answer["mentions"].as_array().unwrap().iter().map(|m| m["figures"].clone()).collect::<Vec<_>>(), [json!([0])]);
    }

    #[test]
    fn a_paper_is_read_in_its_columns_with_its_figure_and_citations() {
        let map = read(two_column_paper(), PAGES).unwrap();
        assert_eq!(map.pages.len(), 3);
        let [first, second, _] = [&map.pages[0], &map.pages[1], &map.pages[2]];
        assert_eq!((first.columns, kinds(first)), (2, vec![Piece::Across, Piece::Column, Piece::Column]), "{first:?}");
        assert_eq!(kinds(second), [Piece::Column, Piece::Column, Piece::Figure, Piece::Column, Piece::Column], "{second:?}");
        // The figure is shown whole, with its caption.
        let figure = second.pieces[2].1;
        assert!(figure[0] <= 60. && figure[2] >= 550. && figure[1] <= 792. - 600. && figure[3] >= 792. - 405., "{figure:?}");
        let answer = map.json(&[None, Some("p2".into()), None, None, None, None]);
        assert_eq!(answer["references"][1]["text"], "Namec, A. B. The hairs of roots in dry sand. Plant J. 21, 10-22 (2011).");
        assert_eq!(answer["columns"], 2);
        assert_eq!(answer["figures"][0]["key"], "figure 1");
        assert_eq!(answer["figures"][0]["page"], 2);
        // The picture without its caption, which is under it (the fill's foot is 372 points from the top).
        let picture: Vec<f64> = answer["figures"][0]["picture"]["box"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        assert!(picture[3] <= 380. && picture[1] <= 200., "{picture:?}");
        // Fig. 1 on the first page and again under the figure; its caption is no way to it.
        let mentions: Vec<i64> = answer["mentions"].as_array().unwrap().iter().map(|m| m["page"].as_i64().unwrap()).collect();
        assert_eq!(mentions, [1, 2]);
        assert_eq!(answer["mentions"][0]["figures"], json!([0]));
        let cites: Vec<Value> = answer["cites"].as_array().unwrap().iter().map(|c| c["numbers"].clone()).collect();
        assert_eq!(cites, [json!([1]), json!([2, 3]), json!([4]), json!([5]), json!([6]), json!([1])]);
        assert_eq!(answer["references"].as_array().unwrap().len(), 6);
        assert_eq!((answer["references"][1]["number"].clone(), answer["references"][1]["paperId"].clone()), (json!(2), json!("p2")));
        assert!(answer["references"][0].get("paperId").is_none());
    }

    /// The answer both phones' tests read (`crates/core/data/layout_sample.json`) is what the desk sends for the paper of
    /// `two_column_paper`, its second reference held. `WISP_WRITE_SAMPLES=1` writes it anew.
    #[test]
    fn the_sample_the_phones_read_is_what_is_sent() {
        let map = read(two_column_paper(), PAGES).unwrap();
        let answer = map.json(&[None, Some("p2".into()), None, None, None, None]);
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/layout_sample.json");
        let text = serde_json::to_string_pretty(&answer).unwrap() + "\n";
        if std::env::var_os("WISP_WRITE_SAMPLES").is_some() { std::fs::write(path, &text).unwrap() }
        assert_eq!(std::fs::read_to_string(path).unwrap_or_default(), text, "written anew with WISP_WRITE_SAMPLES=1");
    }

    /// Three columns, as some journals set their back matter.
    #[test]
    fn three_columns() {
        let blocks = [text(40., 60., 200., 40), text(210., 60., 370., 40), text(380., 60., 540., 40)];
        let page = page(&blocks, (580., 792.));
        assert_eq!((page.columns, page.pieces.len()), (3, 3));
    }
}
