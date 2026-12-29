//! A PDF translated where it stands. The paragraphs are read off the page (`pdftext::paragraphs_of`), the glyphs they
//! are made of are taken out of its content (`content`), and the translation is set in their boxes with fonts put into
//! the file (`fonts`), a formula among the words with its own glyphs. Pictures, tables' rules, formulas on lines of
//! their own, page numbers, the words in figures and the list of references stay what they are.
//!
//! Whether the glyphs could be taken out is not taken on trust: the file is read again, and a page where one that
//! should have stayed is gone or stands elsewhere keeps its content, with the words covered instead (`cover`).

pub(super) mod kept;

use super::content::{self, Content, Drawn};
use super::fonts::{Fonts, Letter, Style};
use super::tags::{Atom, Line, Node};
use super::{Ground, Unit, Written, reference_heading, tags};
use crate::annotpdf::{self, cm, n};
use crate::pdfpages::inherited;
use crate::pdftext::{self, Drawing, Mark};
use crate::{figref, structure, translation};
use anyhow::{Context as _, Result, bail};
use hayro_interpret::font::{Glyph as Shape, GlyphRun};
use hayro_interpret::hayro_syntax::object::{ObjectIdentifier, Stream as HayroStream};
use hayro_interpret::hayro_syntax::page::Page as HayroPage;
use hayro_interpret::hayro_syntax::{LoadPdfError, Pdf};
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect};
use hayro_interpret::{BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, Paint, SoftMask, TransformExt, interpret_page};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const BOLD: usize = 1;
const ITALIC: usize = 2;

/// A gap of so many sizes on one line parts two texts: the cells of a table, a bullet and its text.
const CELLS: f32 = 1.4;

/// The smallest a translation is set, and what is told of as small.
const SMALLEST: f32 = 4.;
const SMALL: f32 = 5.5;

/// A glyph as the interpreter draws it, in points from the page's top left.
#[derive(Clone, Debug)]
struct Glyph {
    /// None: its font does not say what it reads as.
    text: Option<String>,
    code: u32,
    place: Affine,
    width: f32,
    x0: f32,
    x1: f32,
    y: f32,
    size: f32,
    upright: bool,
    /// Drawn in no ink: the words behind a scanned page.
    hidden: bool,
    look: usize,
    serif: bool,
    /// Of a font all of whose letters are as wide: code.
    even: bool,
    ink: [u8; 3],
}

#[derive(Default)]
struct Glyphs { all: Vec<Glyph>, runs: Vec<Range<usize>> }

fn look(bold: bool, italic: bool) -> usize { usize::from(bold) * BOLD + usize::from(italic) * ITALIC }

fn italic_name(name: &str) -> bool {
    // `MyriadPro-CondIt`, `Minion-SemiboldIt`.
    if name.ends_with("It") { return true }
    let name = name.to_lowercase();
    ["italic", "oblique", "slanted", "cmti", "cmmi", "cmsl", "cmbxti"].iter().any(|word| name.contains(word)) || name.ends_with("ital")
}

fn even_name(name: &str) -> bool {
    let name = name.to_lowercase();
    ["courier", "mono", "consol", "menlo", "cmtt", "typewriter"].iter().any(|word| name.contains(word)) && !name.contains("monotype")
}

/// What a font's name says of its having serifs.
fn serif_name(name: &str) -> Option<bool> {
    let name = name.to_lowercase();
    if ["sans", "arial", "helv", "calibri", "hei", "gothic", "frutiger", "myriad", "univers", "verdana", "tahoma", "segoe", "roboto", "lato", "opensans", "futura", "cmss", "gill", "dengxian", "yahei", "formata"].iter().any(|word| name.contains(word)) { return Some(false) }
    ["times", "serif", "roman", "cmr", "cmb", "cmti", "sfrm", "garamond", "minion", "song", "ming", "cambria", "georgia", "palat", "stix", "charter", "century", "baskerville", "sabon", "caslon", "utopia", "nimbusrom", "libertine", "warnock"].iter().any(|word| name.contains(word)).then_some(true)
}

impl<'a> Device<'a> for Glyphs {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        let font = run.glyphs().iter().find_map(|glyph| match &**glyph { Shape::Outline(outline) => outline.font_data(), Shape::Type3(_) => None });
        let name = font.as_ref().and_then(|font| font.postscript_name.clone()).unwrap_or_default();
        let bold = font.as_ref().is_some_and(|font| font.weight.is_some_and(|w| w >= 600)) || pdftext::bold_name(&name);
        let italic = font.as_ref().is_some_and(|font| font.is_italic) || italic_name(&name);
        let serif = serif_name(&name).unwrap_or(font.as_ref().is_none_or(|font| font.is_serif));
        let even = font.as_ref().is_some_and(|font| font.is_monospace) || even_name(&name);
        let ink = match &props.paint {
            Paint::Color(colour) => { let [r, g, b, _] = colour.to_rgba().to_rgba8(); [r, g, b] }
            Paint::Pattern(_) => [0; 3],
        };
        let from = self.all.len();
        for glyph in run.glyphs() {
            let place = props.transform * glyph.transform();
            let width = pdftext::glyph_width(glyph);
            let (origin, right, up) = pdftext::glyph_stands(place, width);
            let size = (up - origin).hypot() as f32;
            self.all.push(Glyph {
                text: pdftext::glyph_text(glyph), code: glyph.char_code(), place, width: width.unwrap_or(500.),
                x0: origin.x as f32, x1: right.x as f32, y: origin.y as f32, size, upright: pdftext::upright(origin, right, size),
                hidden: matches!(mode, DrawMode::Invisible), look: look(bold, italic), serif, even, ink,
            });
        }
        self.runs.push(from..self.all.len());
    }
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

fn glyphs<'a>(page: &HayroPage<'a>, cache: &InterpreterCache<'a>) -> Glyphs {
    let (width, height) = page.render_dimensions();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut out = Glyphs::default();
        // What the page itself draws, without what stands on it as a mark: only that can be written anew.
        let settings = InterpreterSettings { render_content: hayro_interpret::RenderContent::PAGE, ..InterpreterSettings::default() };
        let mut context = Context::new(page.initial_transform(true).to_kurbo(), Rect::new(0., 0., width as f64, height as f64), cache, page.xref(), settings);
        interpret_page(page, &mut context, &mut out);
        out
    }))
    .unwrap_or_default()
}

struct Page {
    id: ObjectId,
    size: (f32, f32),
    to_pdf: Affine,
    glyphs: Vec<Glyph>,
    /// None: what the page draws could not be told by its operators, and nothing can be taken out of it.
    content: Option<Content>,
    bytes: Vec<u8>,
    drawings: Vec<Drawing>,
    /// The glyphs as the reader's paragraphs are made of them (`kept`).
    marks: Vec<Mark>,
}

/// A formula among words, or a letter that cannot be told: glyphs that are set again as they are.
#[derive(Clone, Debug)]
struct Thing { page: usize, glyphs: Vec<usize>, x0: f32, x1: f32, y: f32, size: f32 }

/// The box a paragraph, or the part of it one column holds, stands in.
#[derive(Clone, Debug)]
struct Part {
    page: usize,
    rect: [f32; 4],
    /// How far its first line starts from the others.
    indent: f32,
    lines: usize,
    glyphs: Vec<usize>,
}

struct Passage {
    parts: Vec<Part>,
    /// As it reads, to be put together with the part in the next column.
    text: String,
    line: Line,
    things: Vec<Thing>,
    size: f32,
    centred: bool,
    serif: bool,
    ink: [u8; 3],
    hidden: bool,
    heading: bool,
    skip: bool,
}

/// What is set in a passage's place: as it was said, and as it is set (`run`).
struct Put { passage: usize, said: String, text: String }

pub(super) struct File {
    doc: Document,
    pages: Vec<Page>,
    passages: Vec<Passage>,
}

/// What a run and a thing are written as for `tags`: a mark, then its number.
fn run(look: usize, text: &str) -> String { format!("\u{1}{}{text}", char::from(b'0' + look as u8)) }

const RAISED: [(char, char); 39] = [('0', '⁰'), ('1', '¹'), ('2', '²'), ('3', '³'), ('4', '⁴'), ('5', '⁵'), ('6', '⁶'), ('7', '⁷'), ('8', '⁸'), ('9', '⁹'), ('+', '⁺'), ('-', '⁻'), ('−', '⁻'), ('–', '⁻'), ('=', '⁼'), ('(', '⁽'), (')', '⁾'), ('a', 'ᵃ'), ('b', 'ᵇ'), ('c', 'ᶜ'), ('d', 'ᵈ'), ('e', 'ᵉ'), ('f', 'ᶠ'), ('g', 'ᵍ'), ('h', 'ʰ'), ('i', 'ⁱ'), ('j', 'ʲ'), ('k', 'ᵏ'), ('l', 'ˡ'), ('m', 'ᵐ'), ('n', 'ⁿ'), ('o', 'ᵒ'), ('p', 'ᵖ'), ('r', 'ʳ'), ('s', 'ˢ'), ('t', 'ᵗ'), ('u', 'ᵘ'), ('v', 'ᵛ'), ('x', 'ˣ')];
const LOWERED: [(char, char); 32] = [('0', '₀'), ('1', '₁'), ('2', '₂'), ('3', '₃'), ('4', '₄'), ('5', '₅'), ('6', '₆'), ('7', '₇'), ('8', '₈'), ('9', '₉'), ('+', '₊'), ('-', '₋'), ('−', '₋'), ('=', '₌'), ('(', '₍'), (')', '₎'), ('a', 'ₐ'), ('e', 'ₑ'), ('h', 'ₕ'), ('i', 'ᵢ'), ('j', 'ⱼ'), ('k', 'ₖ'), ('l', 'ₗ'), ('m', 'ₘ'), ('n', 'ₙ'), ('o', 'ₒ'), ('p', 'ₚ'), ('r', 'ᵣ'), ('s', 'ₛ'), ('t', 'ₜ'), ('u', 'ᵤ'), ('x', 'ₓ')];

/// A letter written small and raised (1) or lowered (-1), and which letter it is.
fn script(c: char) -> Option<(char, f32)> {
    RAISED.iter().find(|(_, small)| *small == c).map(|(c, _)| (*c, 1.)).or_else(|| LOWERED.iter().find(|(_, small)| *small == c).map(|(c, _)| (*c, -1.)))
}

/// `text` in small letters, raised or lowered: none where there is no such letter for one of its own. Commas and
/// spaces between numbers stay.
pub(super) fn small(text: &str, raised: bool) -> Option<String> {
    let table: &[(char, char)] = if raised { &RAISED } else { &LOWERED };
    text.chars().map(|c| if matches!(c, ',' | ' ') { Some(c) } else { table.iter().find(|(large, _)| *large == c).map(|(_, small)| *small) }).collect()
}

pub(super) fn read(data: Vec<u8>) -> Result<File> {
    let (doc, pages) = opened(data)?;
    let passages = passages(&pages);
    Ok(File { doc, pages, passages })
}

/// A file with its pages read, its paragraphs not looked for yet.
fn opened(data: Vec<u8>) -> Result<(Document, Vec<Page>)> {
    let (doc, pages) = parsed(data, true)?;
    let (told, untold) = pages.iter().flat_map(|page| &page.glyphs).fold((0, 0), |(told, untold), glyph| if glyph.text.is_some() { (told + 1, untold) } else { (told, untold + 1) });
    if told + untold == 0 { bail!("这个 PDF 里没有文字，像是扫描件。先对它做「文字识别」，识别出的文字可以在论文的「对照译文」里翻译。") }
    if untold > told { bail!(crate::fulltext::NO_ENCODING) }
    Ok((doc, pages))
}

/// Conversion shares the glyph/operator match. It also takes scans and does not need paragraph detection.
fn parsed(data: Vec<u8>, translating: bool) -> Result<(Document, Vec<Page>)> {
    let locked = if translating { "这个 PDF 带有密码或权限保护，译文另存一份会去掉它的保护。" } else { "这个 PDF 带有密码或权限保护，另存一份会去掉它的保护。" };
    let pdf = std::panic::catch_unwind(|| Pdf::new(data.clone())).unwrap_or(Err(LoadPdfError::Invalid)).map_err(|err| match err {
        LoadPdfError::Decryption(_) => anyhow::anyhow!(locked),
        LoadPdfError::Invalid => anyhow::anyhow!("无法解析这个 PDF 的结构。"),
    })?;
    let doc = Document::load_mem(&data).context("无法解析这个 PDF 的结构")?;
    if crate::shrink::guarded(&doc) { bail!(locked) }
    let ids: Vec<ObjectId> = doc.page_iter().collect();
    let places = annotpdf::places(&pdf);
    if ids.len() != places.len() || ids.is_empty() { bail!("这个 PDF 的页面结构不完整，两种读法得到的页数不一样（{} 和 {}）。", ids.len(), places.len()) }
    let cache = InterpreterCache::new();
    let decode = |id: ObjectId| pdf.xref().get::<HayroStream<'_>>(ObjectIdentifier::new(id.0, id.1.into()))?.decoded_data().ok().map(|data| data.into_owned());
    let pages: Vec<Page> = pdf.pages().iter().zip(ids).zip(places).map(|((page, id), place)| {
        let read = glyphs(page, &cache);
        let (marks, drawings) = if translating { pdftext::page_drawn(page, &cache) } else { Default::default() };
        let bytes = page.page_stream().unwrap_or_default().to_vec();
        let resources = inherited(&doc, id, b"Resources").and_then(|own| content::direct(&doc, &own)).unwrap_or_default();
        let content = content::read(&doc, &decode, bytes.clone(), resources).and_then(|mut content| content.matched(&drawn(&read.all), &read.runs).then_some(content));
        let mut glyphs = read.all;
        // One of the fonts every reader has says nothing of itself: its name does.
        if let Some(content) = &content {
            content.each(&mut |show| for (glyph, _) in &show.glyphs {
                let glyph = &mut glyphs[*glyph];
                glyph.look |= look(pdftext::bold_name(&show.face), italic_name(&show.face));
                glyph.even |= even_name(&show.face);
                if let Some(serif) = serif_name(&show.face) { glyph.serif = serif }
            });
        }
        Page { id, size: page.render_dimensions(), to_pdf: place.to_pdf, glyphs, content, bytes, drawings, marks }
    }).collect();
    Ok((doc, pages))
}

/// Take out only the letters that will actually be typeset again. If the proof read fails, keep that whole
/// page as a picture. In particular no duplicate or invisible text is laid over a scan.
pub(crate) fn layers(data: Vec<u8>) -> Result<(Vec<u8>, Vec<crate::convert::Page>)> {
    use crate::convert::{Letter, Page as Layer};
    let (mut doc, pages) = parsed(data, false)?;
    let mut layers = vec![];
    let mut gone = vec![];
    let mut bare = vec![];
    for page in &pages {
        let mut letters = vec![];
        if page.content.is_some() {
            for (index, g) in page.glyphs.iter().enumerate() {
                let Some(text) = g.text.as_deref() else { continue };
                let [a, b, _, d, ..] = g.place.as_coeffs();
                if g.hidden || !g.upright || b.abs() > a.abs() * 0.02 || d >= 0. || g.size < 5.5
                    || g.x0 < -0.5 || g.x1 > page.size.0 + 0.5 || !(0. ..page.size.1).contains(&g.y)
                    || text.is_empty() || text.contains(['\u{fffd}', '\u{ffff}', '\u{fffe}']) || text.chars().any(char::is_control) { continue }
                letters.push(Letter { index, text: text.into(), x: g.x0.max(0.), end: g.x1, y: g.y, size: g.size, bold: g.look & BOLD != 0, italic: g.look & ITALIC != 0, serif: g.serif, ink: g.ink });
            }
        }
        let (layer, remove) = Layer::read(page.size, letters);
        let stripped = page.content.as_ref().filter(|_| !remove.is_empty()).and_then(|c| c.without(&mut doc, &drawn(&page.glyphs), &|i| remove.contains(&i)));
        layers.push(layer);
        gone.push(remove);
        bare.push(stripped);
    }
    File::held(&pages, &doc, &mut bare, &gone)?;
    for ((page, layer), stripped) in pages.iter().zip(&mut layers).zip(bare) {
        let Some((bytes, resources)) = stripped else { layer.rows.clear(); continue };
        let content = doc.add_object(Stream::new(Dictionary::new(), bytes));
        let dict = doc.get_dictionary_mut(page.id)?;
        dict.set("Contents", content);
        dict.set("Resources", resources);
    }
    let mut background = vec![];
    doc.save_to(&mut background)?;
    Ok((background, layers))
}

fn drawn(glyphs: &[Glyph]) -> Vec<Drawn> { glyphs.iter().map(|glyph| Drawn { code: glyph.code, width: glyph.width }).collect() }

/// Whether a translation says what stands there already, letter for letter: a name, an address. It stays as it is set.
fn same(said: &str, sent: &str) -> bool {
    said.chars().filter(|c| !c.is_whitespace()).eq(sent.chars().filter(|c| !c.is_whitespace()))
}

/// A paragraph as it was found on a page: the glyphs of its marks, line by line.
struct Found { page: usize, paragraph: pdftext::Paragraph, lines: Vec<Vec<usize>> }

fn mark(glyph: &Glyph) -> Mark {
    Mark { text: glyph.text.clone().unwrap_or_else(|| "\u{fffd}".into()), x0: glyph.x0, x1: glyph.x1, y: glyph.y, size: glyph.size, bold: glyph.look & BOLD != 0 }
}

/// The marks of a page that are text, and which glyph each is: no blanks, which some programs set instead of gaps, nor
/// a manuscript's line numbers.
fn marks(page: &Page) -> (Vec<Mark>, Vec<usize>) {
    let own: Vec<usize> = (0..page.glyphs.len()).filter(|at| page.glyphs[*at].upright && page.glyphs[*at].text.as_ref().is_none_or(|text| !text.trim().is_empty())).collect();
    let marks: Vec<Mark> = own.iter().map(|at| mark(&page.glyphs[*at])).collect();
    let numbers = pdftext::line_numbers(&marks);
    marks.into_iter().zip(own).zip(numbers).filter(|(_, number)| !number).map(|(pair, _)| pair).unzip()
}

/// The upright lines and edges of boxes a page draws, each where it stands and from where to where: what parts the
/// cells of a table set close together.
fn walls(page: &Page) -> Vec<(f32, f32, f32)> {
    page.drawings.iter().filter(|drawing| drawing.square && !matches!(drawing.ink, pdftext::Ink::Picture | pdftext::Ink::Sideways)).flat_map(|drawing| {
        let [x0, y0, x1, y1] = drawing.rect;
        [(x0, y0, y1), (x1, y0, y1)]
    }).collect()
}

/// Whether two neighbours on one line are two texts.
fn parted(walls: &[(f32, f32, f32)], last: &Mark, next: &Mark) -> bool {
    let size = last.size.max(next.size);
    next.x0 - last.x1 > size * CELLS || walls.iter().any(|(x, top, bottom)| *x > last.x1 - size * 0.1 && *x < next.x0 + size * 0.1 && *top < next.y - size * 0.3 && *bottom > next.y)
}

/// Where the figures of a page are.
fn figures(page: &Page, marks: &[Mark]) -> Vec<[f32; 4]> {
    let (shown, alone) = figref::seen(marks, &page.drawings, page.size, None);
    shown.into_iter().filter(|shown| shown.key.kind != figref::Kind::Table).filter_map(|shown| shown.figure).chain(alone).collect()
}

/// Whether the middle of a box is in one of these.
fn inside(boxes: &[[f32; 4]], [x0, y0, x1, y1]: [f32; 4]) -> bool {
    let (x, y) = ((x0 + x1) / 2., (y0 + y1) / 2.);
    boxes.iter().any(|[a, b, c, d]| x > *a && x < *c && y > *b && y < *d)
}

fn passages(pages: &[Page]) -> Vec<Passage> {
    let mut found: Vec<Found> = vec![];
    let mut figures: Vec<Vec<[f32; 4]>> = vec![];
    for (at, page) in pages.iter().enumerate() {
        let (marks, own) = marks(page);
        let walls = walls(page);
        let parted = |last: &Mark, next: &Mark| parted(&walls, last, next);
        found.extend(pdftext::paragraphs_of(&marks, Some(&parted)).into_iter().map(|(paragraph, lines)| Found { page: at, paragraph, lines: lines.into_iter().map(|line| own[line].to_vec()).collect() }));
        run_in(pages, &mut found, at);
        figures.push(self::figures(page, &marks));
    }
    // What stands at one height on page after page: running heads, page numbers.
    let shape = |found: &Found| (found.paragraph.text.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect::<String>().to_lowercase(), (found.paragraph.rect[1] / 6.).round() as i32);
    let mut seen: HashMap<(String, i32), HashSet<usize>> = HashMap::new();
    for one in &found { seen.entry(shape(one)).or_default().insert(one.page); }
    let mut sizes: HashMap<i32, usize> = HashMap::new();
    for one in &found { *sizes.entry((one.paragraph.size * 2.).round() as i32).or_default() += one.paragraph.text.len() }
    let body = sizes.into_iter().max_by_key(|(_, bytes)| *bytes).map_or(10., |(size, _)| size as f32 / 2.);
    // Code in a text is left alone; in a file typed all in such letters they say nothing.
    let even = |one: &Found| one.lines.iter().flatten().filter(|at| pages[one.page].glyphs[**at].even).count() * 5 > one.lines.iter().map(Vec::len).sum::<usize>() * 4;
    let typed = found.iter().filter(|one| even(one)).count() * 2 > found.len();
    let mut listing = false;
    let mut out: Vec<Passage> = vec![];
    for one in &found {
        let text = one.paragraph.text.trim();
        let short = one.paragraph.lines <= 2 && text.chars().count() <= 120;
        let heading = short && (one.paragraph.bold || one.paragraph.size > body * 1.12);
        let furniture = seen[&shape(one)].len() >= 3;
        let within = inside(&figures[one.page], one.paragraph.rect);
        // A running head is large too, and is no end of a list that goes on over the page; and a figure may have a
        // label 「Reference」 in it.
        if short && !within && let Some(opens) = reference_heading(text, heading && one.paragraph.size >= body - 0.3).filter(|opens| *opens || !furniture) {
            listing = opens;
            // The heading of the list is a heading like the others.
            if opens { out.push(passage(pages, one, true, false)); continue }
        }
        if furniture || !says(text) || (!typed && even(one)) { continue }
        if within && !(one.paragraph.lines >= 2 && translation::wordy(text)) { continue }
        out.push(passage(pages, one, heading, listing));
    }
    unheaded(&mut out);
    joined(pages, out)
}

/// The lists of references that have no heading, as Nature and PNAS set them: passages one after another most of which
/// close an entry, 「303–309 (2017)」. In a sentence the year in brackets follows a name, not a page.
fn unheaded(passages: &mut [Passage]) {
    const NEAR: usize = 5;
    let texts: Vec<String> = passages.iter().map(|passage| tags::plain(&passage.line.sent)).collect();
    let entry: Vec<bool> = texts.iter().zip(&*passages).map(|(text, passage)| !passage.heading && closes_entry(text)).collect();
    let mut listed = vec![false; passages.len()];
    for at in 0..passages.len().saturating_sub(NEAR - 1) {
        let near = at..at + NEAR;
        if passages[near.clone()].iter().any(|passage| passage.heading) || entry[near.clone()].iter().filter(|entry| **entry).count() < 3 { continue }
        let (Some(first), Some(last)) = (near.clone().find(|at| entry[*at]), near.rev().find(|at| entry[*at])) else { continue };
        listed[first..=last].fill(true);
    }
    // The first entry's own first lines, when it is in two passages.
    for at in 1..listed.len() {
        if listed[at] && !listed[at - 1] && !passages[at - 1].heading && texts[at - 1].split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit())) { listed[at - 1] = true }
    }
    for (passage, listed) in passages.iter_mut().zip(listed) { passage.skip |= listed }
}

/// Whether an entry of a list of references closes in a text: a year in brackets behind a number.
fn closes_entry(text: &str) -> bool {
    text.match_indices('(').any(|(at, _)| {
        let year = text.as_bytes().get(at + 1..at + 6).is_some_and(|year| matches!(year, [b'1', b'9', ..] | [b'2', b'0', ..]) && year[2..4].iter().all(u8::is_ascii_digit) && year[4] == b')');
        year && text[..at].trim_end().ends_with(|c: char| c.is_ascii_digit())
    })
}

/// A title set in the first line of its paragraph, in letters of another size: the line is one with those under it,
/// though its size says otherwise.
fn run_in(pages: &[Page], found: &mut Vec<Found>, page: usize) {
    let mut at = found.iter().position(|one| one.page == page).unwrap_or(found.len());
    while at + 1 < found.len() {
        let (one, next) = (&found[at], &found[at + 1]);
        let (a, b, size) = (one.paragraph.rect, next.paragraph.rect, next.paragraph.size);
        let tail = one.lines.last().and_then(|line| line.last()).map(|last| &pages[page].glyphs[*last]);
        let same = one.paragraph.lines == 1 && (one.paragraph.size - size).abs() > 0.3
            && tail.is_some_and(|tail| (tail.size - size).abs() < 0.3 && tail.look & BOLD == 0)
            && (b[1] - a[3]).abs() < size && (a[0] - b[0]).abs() < size * 3. && a[2] > b[2] - size * 4. && next.paragraph.lines >= 2;
        if same {
            let next = found.remove(at + 1);
            let one = &mut found[at];
            one.lines.extend(next.lines);
            let rect = [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), b[3]];
            one.paragraph = pdftext::Paragraph { text: format!("{} {}", one.paragraph.text, next.paragraph.text), rect, lines: next.paragraph.lines + 1, bold: false, size };
        }
        at += 1;
    }
}

/// Whether a text is one to translate at all: a word, and not a formula with one in it (`sin x = exp(y)`).
fn says(text: &str) -> bool {
    if text.chars().any(structure::is_cjk) { return true }
    let longest = text.split(|c: char| !c.is_alphabetic()).map(|word| word.chars().count()).max().unwrap_or(0);
    let signs = text.chars().any(|c| matches!(c, '=' | '∑' | '∫' | '√' | '∂' | '≈' | '∏'));
    longest >= if signs { 5 } else { 3 }
}

/// A paragraph with what goes on of it in the next column or on the next page.
fn joined(pages: &[Page], passages: Vec<Passage>) -> Vec<Passage> {
    let mut out: Vec<Passage> = vec![];
    for next in passages {
        // Notes and captions set in another size may stand between the two halves.
        let before = out.iter().rposition(|one| (one.size - next.size).abs() < 0.6).filter(|at| out.len() - at <= 4);
        let goes_on = before.is_some_and(|at| {
            let one = &out[at];
            let (last, first) = (&one.parts[one.parts.len() - 1], &next.parts[0]);
            let apart = first.page > last.page || first.rect[1] < last.rect[1];
            let wide = |part: &Part| part.rect[2] - part.rect[0];
            let ends = one.text.trim_end().ends_with(['.', '!', '?', ':', ';', '。', '！', '？', '：', '；', ')', '）', '”', '"']);
            let begins = next.text.trim_start().chars().next().is_some_and(|c| c.is_lowercase() || (structure::is_cjk(c) && one.text.ends_with(structure::is_cjk)));
            !one.heading && !next.heading && one.skip == next.skip && apart && first.page - last.page <= 1 && last.lines >= 2 && !ends && begins && (wide(last) - wide(first)).abs() < wide(last) * 0.2
        });
        match before.filter(|_| goes_on) {
            Some(at) => {
                let one = &mut out[at];
                one.parts.extend(next.parts);
                one.things.clear();
                let nodes = nodes(pages, &one.parts, &mut one.things);
                one.text = text_of(&nodes);
                one.line = Line::new(nodes, &run);
            }
            None => out.push(next),
        }
    }
    out
}

fn text_of(nodes: &[Node]) -> String {
    nodes.iter().map(|node| match node { Node::Text(_, text) => text.as_str(), _ => "x" }).collect()
}

fn passage(pages: &[Page], found: &Found, heading: bool, skip: bool) -> Passage {
    let page = &pages[found.page];
    let rect = found.paragraph.rect;
    let spans: Vec<(f32, f32)> = found.lines.iter().map(|line| line.iter().fold((f32::MAX, f32::MIN), |(x0, x1), at| (x0.min(page.glyphs[*at].x0), x1.max(page.glyphs[*at].x1)))).collect();
    let size = found.paragraph.size;
    let rest = spans.iter().skip(1).map(|(x0, _)| *x0).fold(f32::MAX, f32::min);
    let indent = if spans.len() > 1 && (spans[0].0 - rest).abs() > size * 0.4 && (spans[0].0 - rest).abs() < size * 5. { spans[0].0 - rest } else { 0. };
    let middle = |(x0, x1): &(f32, f32)| (x0 + x1) / 2.;
    let centred = if spans.len() > 1 {
        spans.windows(2).all(|two| (middle(&two[0]) - middle(&two[1])).abs() < size * 0.25) && spans.windows(2).any(|two| (two[0].0 - two[1].0).abs() > size * 0.8)
    } else {
        (middle(&spans[0]) - page.size.0 / 2.).abs() < size * 0.4 && spans[0].0 > page.size.0 * 0.15
    };
    // The spaces set between the words go with them.
    let blanks = (0..page.glyphs.len()).filter(|at| {
        let glyph = &page.glyphs[*at];
        glyph.upright && glyph.text.as_ref().is_some_and(|text| text.trim().is_empty()) && glyph.y > rect[1] && glyph.y < rect[3] && glyph.x0 >= rect[0] - size && glyph.x0 <= rect[2] + 0.5
    });
    let glyphs: Vec<usize> = found.lines.iter().flatten().copied().chain(blanks).collect();
    let most = |of: &dyn Fn(&Glyph) -> bool| found.lines.iter().flatten().filter(|at| of(&page.glyphs[**at])).count() * 2 > found.lines.iter().map(Vec::len).sum::<usize>();
    let mut inks: HashMap<[u8; 3], usize> = HashMap::new();
    for at in found.lines.iter().flatten() { *inks.entry(page.glyphs[*at].ink).or_default() += 1 }
    let parts = vec![Part { page: found.page, rect, indent: if centred { 0. } else { indent }, lines: found.lines.len(), glyphs }];
    let mut things = vec![];
    let nodes = nodes(pages, &parts, &mut things);
    Passage {
        text: text_of(&nodes), line: Line::new(nodes, &run), things, parts, size, centred, heading, skip,
        serif: most(&|glyph| glyph.serif), hidden: most(&|glyph| glyph.hidden),
        ink: inks.into_iter().max_by_key(|(ink, count)| (*count, *ink)).map_or([0; 3], |(ink, _)| ink),
    }
}

/// The words of a paragraph over all its boxes, with how each is set, and the formulas among them.
fn nodes(pages: &[Page], parts: &[Part], things: &mut Vec<Thing>) -> Vec<Node> {
    let mut out: Vec<Node> = vec![];
    // The text so far, as far as the next line's joint asks for it.
    let mut before = String::new();
    let put = |out: &mut Vec<Node>, before: &mut String, look: usize, text: &str| {
        before.push_str(text);
        match out.last_mut() { Some(Node::Text(last, words)) if *last == look || text.trim().is_empty() => words.push_str(text), _ => out.push(Node::Text(look, text.to_string())) }
    };
    for part in parts {
        let page = &pages[part.page];
        let own: Vec<usize> = part.glyphs.iter().copied().filter(|at| page.glyphs[*at].text.as_ref().is_none_or(|text| !text.trim().is_empty())).collect();
        let marks: Vec<Mark> = own.iter().map(|at| mark(&page.glyphs[*at])).collect();
        let mut start = 0;
        for end in 1..=marks.len() {
            if end < marks.len() && !pdftext::starts_line(&marks[end - 1], &marks[end]) { continue }
            let line = start..end;
            start = end;
            let Some(read) = pdftext::line_of(&marks[line.clone()]) else { continue };
            let (size, y) = (read.size, read.y);
            let small = |mark: &Mark| if mark.size >= size * 0.86 { 0 } else if mark.y < y - size * 0.12 { 1 } else if mark.y > y + size * 0.06 { -1 } else { 0 };
            // The joint with the line before.
            let first = marks[line.start].text.chars().next();
            let broken = before.ends_with(['-', '\u{ad}']) && before.chars().rev().nth(1).is_some_and(char::is_alphabetic) && first.is_some_and(char::is_lowercase);
            if broken {
                if let Some(Node::Text(_, words)) = out.last_mut() { words.pop(); }
                before.pop();
            } else if !before.is_empty() && !(before.ends_with(|c| structure::is_cjk(c) || structure::cjk_mark(c)) && first.is_some_and(|c| structure::is_cjk(c) || structure::cjk_mark(c))) {
                put(&mut out, &mut before, 0, " ");
            }
            let mut at = line.start;
            while at < line.end {
                let far = |mark: &Mark| mark.text.chars().any(|c| structure::is_cjk(c) || structure::cjk_mark(c));
                if at > line.start && pdftext::spaced(&marks[at - 1], &marks[at]) && !(far(&marks[at - 1]) && far(&marks[at])) { put(&mut out, &mut before, 0, " ") }
                // A word: up to the next gap, or the next Chinese character.
                let mut to = at + 1;
                while to < line.end && !far(&marks[at]) && !far(&marks[to]) && !pdftext::spaced(&marks[to - 1], &marks[to]) { to += 1 }
                let written = |mark: &Mark| -> Option<String> {
                    let table: &[(char, char)] = match small(mark) { 0 => return (!mark.text.contains('\u{fffd}')).then(|| mark.text.clone()), 1 => &RAISED, _ => &LOWERED };
                    mark.text.chars().map(|c| if c == ',' { Some(',') } else { table.iter().find(|(plain, _)| *plain == c).map(|(_, small)| *small) }).collect()
                };
                let odd = |at: usize| written(&marks[at]).is_none();
                let (mut first, mut last) = (at..to).fold((to, at), |(first, last), n| if odd(n) { (first.min(n), last.max(n + 1)) } else { (first, last) });
                if first < last {
                    // What cannot be written as text goes as it stands, with the letters it hangs on.
                    let holds = |at: usize| marks[at].text.chars().all(|c| c.is_alphanumeric() || matches!(c, '\u{fffd}' | '−' | '+' | '/' | '^' | '_' | '±' | '×' | '·' | '′' | '*'));
                    while first > at && holds(first - 1) { first -= 1 }
                    while last < to && holds(last) { last += 1 }
                } else {
                    (first, last) = (to, to);
                }
                for n in at..first { put(&mut out, &mut before, page.glyphs[own[n]].look & (BOLD | ITALIC), &written(&marks[n]).unwrap_or_default()) }
                if first < last {
                    let of = &marks[first..last];
                    things.push(Thing { page: part.page, glyphs: own[first..last].to_vec(), x0: of.iter().map(|m| m.x0).fold(f32::MAX, f32::min), x1: of.iter().map(|m| m.x1).fold(f32::MIN, f32::max), y, size });
                    let shown: String = of.iter().map(|m| m.text.replace('\u{fffd}', "")).collect();
                    out.push(Node::Atom(Atom { raw: format!("\u{2}{}", char::from_u32(0x100 + things.len() as u32 - 1).unwrap_or('\u{100}')), shown, copy: true }));
                    before.push('x');
                    for n in last..to { put(&mut out, &mut before, page.glyphs[own[n]].look & (BOLD | ITALIC), &written(&marks[n]).unwrap_or_default()) }
                }
                at = to;
            }
        }
    }
    out
}

/// A piece of a line to be set, `width` in sizes.
#[derive(Clone, Copy, Debug)]
struct Cell { what: What, width: f32, scale: f32, rise: f32, letter: char }

#[derive(Clone, Copy, Debug, PartialEq)]
enum What { Letter(Letter), Space(Letter), Thing(usize) }

/// How small and how high a raised or lowered letter stands.
const SCRIPT: f32 = 0.62;

/// The space between Chinese and Latin letters.
const GAP: f32 = 0.18;

fn cjk(c: char) -> bool { structure::is_cjk(c) || structure::cjk_mark(c) }
/// What no line begins with, and what none ends with.
fn closes(c: char) -> bool { "。，、；：？！）】》」』〉〕”’…—·,.;:?!)]}%‰℃°".contains(c) }
fn opens(c: char) -> bool { "（【《「『〈〔“‘([{".contains(c) }

/// A translation as it is set: letters, spaces and formulas in a row.
fn cells(fonts: &mut Fonts, said: &str, passage: &Passage, wide: bool) -> Vec<Cell> {
    enum Bit { Letter(char, usize), Thing(usize) }
    let (mut bits, mut chars, mut look) = (vec![], said.chars(), 0);
    while let Some(c) = chars.next() {
        match c {
            '\u{1}' => look = chars.next().map_or(0, |c| (c as usize).saturating_sub('0' as usize) & 3),
            '\u{2}' => bits.push(Bit::Thing(chars.next().map_or(0, |c| (c as usize).saturating_sub(0x100)))),
            c if c.is_whitespace() => if !matches!(bits.last(), Some(Bit::Letter(' ', _)) | None) { bits.push(Bit::Letter(' ', look)) },
            c if c.is_control() || c == '\u{ad}' || c == '\u{200b}' => {}
            c => bits.push(Bit::Letter(c, look)),
        }
    }
    while matches!(bits.last(), Some(Bit::Letter(' ', _))) { bits.pop(); }
    let letter_at = |at: usize| match bits.get(at) { Some(Bit::Letter(c, _)) => Some(*c), _ => None };
    let mut out: Vec<Cell> = vec![];
    for (at, bit) in bits.iter().enumerate() {
        let (c, look) = match bit {
            Bit::Thing(nth) => {
                if let Some(thing) = passage.things.get(*nth) { out.push(Cell { what: What::Thing(*nth), width: (thing.x1 - thing.x0) / thing.size.max(1.), scale: 1., rise: 0., letter: 'x' }) }
                continue;
            }
            Bit::Letter(c, look) => (*c, *look),
        };
        let (last, next) = (at.checked_sub(1).and_then(letter_at), letter_at(at + 1));
        let raised = |c: Option<char>| c.and_then(script).filter(|(_, rise)| *rise > 0.).is_some();
        let (c, rise) = match script(c) { Some(small) => small, None if matches!(c, ',' | '-' | '–') && raised(last) && raised(next) => (c, 1.), None => (c, 0.) };
        let style = Style { serif: passage.serif, bold: look & BOLD != 0, italic: look & ITALIC != 0 };
        // A mark both scripts have is Chinese in a Chinese sentence, but not within a word (it’s) or a number.
        let plain = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
        let far = cjk(c) && wide && !(matches!(c, '’' | '‘' | '…' | '—') && plain(last) && plain(next));
        let letter = fonts.letter(c, far, style).or_else(|| {
            let near = match c { '−' | '‐' | '‑' | '‒' => '-', '\u{2009}' | '\u{a0}' => ' ', '⁄' | '∕' => '/', '∼' => '~', '′' => '\'', _ => '□' };
            fonts.letter(near, wide, style)
        });
        let Some(letter) = letter else { continue };
        if c == ' ' {
            // Between Chinese and Latin letters a gap reads better than a space.
            let mixed = wide && (last.is_some_and(cjk) != next.is_some_and(cjk));
            out.push(Cell { what: What::Space(letter), width: if mixed { GAP } else { letter.width }, scale: 1., rise: 0., letter: ' ' });
            continue;
        }
        // Between a Chinese character and a Latin letter or a figure there is a little space, whether the model wrote one or not.
        let word = |c: char| c.is_alphanumeric() && !structure::is_cjk(c);
        if wide && let Some(last) = last && ((structure::is_cjk(last) && word(c)) || (word(last) && structure::is_cjk(c))) && let Some(blank) = fonts.letter(' ', false, style) {
            out.push(Cell { what: What::Space(blank), width: GAP, scale: 1., rise: 0., letter: ' ' });
        }
        let scale = if rise == 0. { 1. } else { SCRIPT };
        out.push(Cell { what: What::Letter(letter), width: letter.width * scale, scale, rise: if rise > 0. { 0.34 } else if rise < 0. { -0.14 } else { 0. }, letter: c });
    }
    out
}

/// Whether a line may end between two cells.
fn parts_at(before: &Cell, after: &Cell) -> bool {
    if matches!(after.what, What::Space(_)) { return false }
    if matches!(before.what, What::Space(_)) { return true }
    if after.rise != 0. || closes(after.letter) || opens(before.letter) { return false }
    let far = |cell: &Cell| matches!(cell.what, What::Letter(_)) && cjk(cell.letter);
    far(before) || far(after) || (matches!(before.letter, '-' | '–' | '/') && before.rise == 0. && after.letter.is_alphabetic())
}

/// Whether a line would end in a letter that stands for a name with its rest after it: `M.` of `M. cassini`.
fn initial(line: &[Cell]) -> bool {
    let mut back = line.iter().rev().map(|cell| cell.letter).skip_while(|c| *c == ' ');
    back.next() == Some('.') && back.next().is_some_and(|c| c.is_ascii_uppercase()) && back.next().is_some_and(|c| !c.is_ascii_alphanumeric() && c != '.')
}

/// The lines cells are broken into, `width` being how wide the nth is, in sizes.
fn broken(cells: &[Cell], width: &dyn Fn(usize) -> f32) -> Vec<Range<usize>> {
    let mut out = vec![];
    let mut start = 0;
    while start < cells.len() {
        if matches!(cells[start].what, What::Space(_)) { start += 1; continue }
        let room = width(out.len());
        let (mut used, mut at, mut last, mut spare) = (0., start, None, None);
        while at < cells.len() {
            if at > start && parts_at(&cells[at - 1], &cells[at]) { if initial(&cells[start..at]) { spare = Some(at) } else { last = Some(at) } }
            used += cells[at].width;
            // A mark at a line's end may stand out over it by its empty half.
            let over = if "。，、；：".contains(cells[at].letter) { 0.5 } else { 0. };
            if used - over > room + 0.01 && !matches!(cells[at].what, What::Space(_)) { break }
            at += 1;
        }
        let end = if at == cells.len() { at } else { last.or(spare).unwrap_or(at).max(start + 1) };
        let mut to = end;
        while to > start && matches!(cells[to - 1].what, What::Space(_)) { to -= 1 }
        out.push(start..to);
        start = end;
    }
    out
}

/// The box a part's translation may take: its own, and the blank beside it and under it.
#[derive(Clone, Copy, Debug)]
struct Room { x0: f32, x1: f32, top: f32, bottom: f32 }

fn room(pages: &[Page], passage: &Passage, part: &Part, columns: &[[f32; 4]]) -> Room {
    let page = &pages[part.page];
    let [x0, y0, x1, y1] = part.rect;
    let size = passage.size;
    let own: HashSet<usize> = part.glyphs.iter().copied().collect();
    let others = || page.glyphs.iter().enumerate().filter(|(at, glyph)| !own.contains(at) && glyph.upright && glyph.text.as_ref().is_none_or(|text| !text.trim().is_empty())).map(|(_, glyph)| [glyph.x0, glyph.y - glyph.size * 0.8, glyph.x1, glyph.y + glyph.size * 0.25]);
    let drawn = || page.drawings.iter().filter(|drawing| !drawing.pale).map(|drawing| drawing.rect).filter(|[a, b, c, d]| !(*a <= x0 && *b <= y0 && *c >= x1 && *d >= y1));
    let mut out = Room { x0, x1, top: y0, bottom: y1 };
    let mut floor = f32::MAX;
    if part.lines == 1 {
        // As far as its column goes, or the text of the page.
        let column = columns.iter().filter(|[a, _, c, _]| *a <= x0 + size && *c >= x1).map(|[_, _, c, _]| *c).fold(f32::MAX, f32::min);
        let edge = if column < f32::MAX { column } else { columns.iter().map(|[_, _, c, _]| *c).fold(page.size.0 * 0.9, f32::max).min(page.size.0 - size) };
        let stop = others().chain(drawn()).filter(|[a, b, _, d]| *a >= x1 - 0.5 && *b < y1 && *d > y0).map(|[a, ..]| a - size * 0.5).fold(edge, f32::min);
        out.x1 = stop.max(x1);
        if passage.centred {
            let more = (out.x1 - x1).min(x0 - size * 2.).max(0.);
            (out.x0, out.x1) = (x0 - more, x1 + more);
        }
    }
    // Within the box it stands in, a table's cell or a panel, with as much room at the right as it has at the left.
    for [a, b, c, d] in page.drawings.iter().filter(|drawing| drawing.square).map(|drawing| drawing.rect).filter(|[a, b, c, d]| *a <= x0 + 0.5 && *b <= y0 + 1. && *c >= x1 - 0.5 && *d >= y1 - 1. && (c - a) < page.size.0 * 0.95) {
        out.x1 = out.x1.min((c - (x0 - a).clamp(1., size)).max(x1));
        floor = floor.min((d - (y0 - b).clamp(1., size * 0.5)).max(y1));
    }
    let below = others().chain(drawn()).filter(|[a, b, c, _]| *b >= y1 - size * 0.3 && *a < out.x1 && *c > out.x0).map(|[_, b, ..]| b).fold(page.size.1 - size * 2., f32::min);
    out.bottom = (y1 + (below - y1 - size * 0.25).clamp(0., size * 1.6)).min(floor);
    out
}

/// A translation laid into its boxes: each line with its box, its baseline, and whether it is a last line.
struct Laid { size: f32, lines: Vec<(usize, Range<usize>, f32, f32, bool)> }

/// How close lines may stand, by the size.
fn least(wide: bool) -> f32 { if wide { 1.28 } else { 1.14 } }

/// The translation set at a size; whether it all stands in its boxes.
fn lay(cells: &[Cell], passage: &Passage, rooms: &[Room], size: f32, wide: bool) -> (Laid, bool) {
    let pitch = size * least(wide);
    // The first line stands where the first line stood, a smaller one a little higher.
    let first = |room: &Room| room.top + passage.size * 0.8 - (passage.size - size) * 0.4;
    let holds: Vec<usize> = rooms.iter().map(|room| (((room.bottom - size * 0.22 - first(room)) / pitch + 0.02).floor().max(0.) as usize) + 1).collect();
    let place = |mut nth: usize| {
        for (at, holds) in holds.iter().enumerate() { if nth < *holds || at + 1 == rooms.len() { return (at, nth) } nth -= holds }
        (0, nth)
    };
    let inset = |at: usize, nth: usize| {
        let indent = passage.parts[at].indent * size / passage.size;
        if at == 0 && nth == 0 { indent.max(0.) } else if at == 0 || passage.parts[0].indent < 0. { (-passage.parts[0].indent).max(0.) } else { 0. }
    };
    let lines = broken(cells, &|line| {
        let (at, nth) = place(line);
        (rooms[at].x1 - rooms[at].x0 - inset(at, nth)) / size
    });
    let fits = lines.len() <= holds.iter().sum::<usize>();
    // The lines of a box spread over it, as far apart as text is set and no further than the original's were.
    let mut out = vec![];
    for (at, room) in rooms.iter().enumerate() {
        let here: Vec<usize> = (0..lines.len()).filter(|line| place(*line).0 == at).collect();
        let part = &passage.parts[at];
        let own = if part.lines > 1 { (part.rect[3] - part.rect[1] - passage.size * 1.05) / (part.lines - 1) as f32 } else { passage.size * 1.5 };
        let spread = if here.len() > 1 { (part.rect[3] - size * 0.22 - first(room)) / (here.len() - 1) as f32 } else { pitch };
        let step = spread.min(size * if wide { 1.65 } else { 1.4 }).min(own * 1.2).max(pitch);
        for (nth, line) in here.iter().enumerate() { out.push((at, lines[*line].clone(), room.x0 + inset(at, nth), first(room) + step * nth as f32, *line + 1 == lines.len())) }
    }
    (Laid { size, lines: out }, fits)
}

/// The largest size a translation stands in its boxes at.
fn fitted(cells: &[Cell], passage: &Passage, rooms: &[Room], wide: bool) -> f32 {
    let mut size = passage.size;
    while size > SMALLEST && !lay(cells, passage, rooms, size, wide).1 { size -= 0.2 }
    size.max(SMALLEST.min(passage.size))
}

impl File {
    pub fn units(&self) -> Vec<Unit> {
        self.passages.iter().map(|passage| Unit { text: passage.line.sent.clone(), heading: passage.heading, skip: passage.skip, group: 0 }).collect()
    }

    pub fn write(&self, said: &dyn Fn(usize) -> Option<String>, both: bool, to: &str, ground: Ground) -> Result<Written> {
        let done = (0..self.passages.len()).filter_map(|at| {
            let line = &self.passages[at].line;
            let said = said(at).filter(|said| !said.trim().is_empty() && !same(said, &line.sent))?;
            Some(Put { passage: at, text: line.written(&said, false, &run), said })
        }).collect();
        self.set(done, both, to, ground)
    }

    fn set(&self, done: Vec<Put>, both: bool, to: &str, ground: Ground) -> Result<Written> {
        let wide = matches!(to, "zh" | "ja");
        let mut fonts = Fonts::new(to);
        if !fonts.ready(to) { bail!("这台电脑上没有找到能写译文的字体，PDF 的译文排不出来。") }
        if done.is_empty() { bail!("没有可以写进文件的译文。") }

        // The words taken out, page by page, and the file read again to see that nothing else went.
        let mut gone: Vec<HashSet<usize>> = vec![HashSet::new(); self.pages.len()];
        for put in &done { for part in &self.passages[put.passage].parts { gone[part.page].extend(&part.glyphs) } }
        let mut doc = self.doc.clone();
        let mut bare: Vec<Option<(Vec<u8>, Dictionary)>> = self.pages.iter().zip(&gone).map(|(page, gone)| {
            if gone.is_empty() { return None }
            page.content.as_ref()?.without(&mut doc, &drawn(&page.glyphs), &|glyph| gone.contains(&glyph))
        }).collect();
        Self::held(&self.pages, &doc, &mut bare, &gone)?;

        // Every passage at the size it fits its box, then those of one size of the original brought near each other.
        let columns: Vec<Vec<[f32; 4]>> = (0..self.pages.len()).map(|page| self.passages.iter().flat_map(|passage| &passage.parts).filter(|part| part.page == page && part.lines >= 3).map(|part| part.rect).collect()).collect();
        struct Set { passage: usize, cells: Vec<Cell>, rooms: Vec<Room>, size: f32 }
        let mut sets: Vec<Set> = vec![];
        for put in &done {
            let passage = &self.passages[put.passage];
            // A formula is set again with its own glyphs, which only a page that could be read by its operators gives.
            let copy = passage.things.iter().any(|thing| bare[thing.page].is_none() && self.pages[thing.page].content.is_none());
            let mut text = put.text.clone();
            if copy { for (nth, thing) in passage.things.iter().enumerate() { text = text.replace(&format!("\u{2}{}", char::from_u32(0x100 + nth as u32).unwrap_or(' ')), &thing.glyphs.iter().filter_map(|glyph| self.pages[thing.page].glyphs[*glyph].text.clone()).collect::<String>()) } }
            let cells = cells(&mut fonts, &text, passage, wide);
            if cells.is_empty() { continue }
            let rooms: Vec<Room> = passage.parts.iter().map(|part| room(&self.pages, passage, part, &columns[part.page])).collect();
            let size = fitted(&cells, passage, &rooms, wide);
            sets.push(Set { passage: put.passage, cells, rooms, size });
        }
        let mut common: HashMap<i32, Vec<f32>> = HashMap::new();
        for set in &sets { if self.passages[set.passage].parts.iter().any(|part| part.lines >= 2) { common.entry((self.passages[set.passage].size * 2.).round() as i32).or_default().push(set.size) } }
        // The size nine in ten of them can have.
        let common: HashMap<i32, f32> = common.into_iter().map(|(size, mut fits)| { fits.sort_by(f32::total_cmp); (size, fits[fits.len() / 10]) }).collect();

        let mut over: Vec<Overlay> = self.pages.iter().map(|_| Overlay::default()).collect();
        let mut out = Written::default();
        for set in &sets {
            let passage = &self.passages[set.passage];
            let size = common.get(&((passage.size * 2.).round() as i32)).map_or(set.size, |common| set.size.min(common.max(passage.size * 0.7)));
            if size < SMALL && size < passage.size - 0.5 { out.small += 1 }
            let (laid, _) = lay(&set.cells, passage, &set.rooms, size, wide);
            let mut ink = passage.ink;
            for part in &passage.parts {
                if bare[part.page].is_some() && !passage.hidden { continue }
                // The words are still there, or are in the picture of a scanned page: the page's own colour goes over them.
                let [x0, y0, x1, y1] = part.rect;
                let colour = ground(part.page, part.rect).unwrap_or([255; 3]);
                over[part.page].fill([x0 - 1., y0 - 1., x1 + 1., y1 + 1.], colour);
                if passage.hidden { ink = if colour.iter().map(|c| u32::from(*c)).sum::<u32>() < 300 { [255; 3] } else { [0; 3] } }
            }
            for line in &laid.lines { self.line(&mut over[passage.parts[line.0].page], &mut fonts, passage, &set.cells, &set.rooms, laid.size, line, ink) }
        }
        out.covered = self.pages.iter().zip(&gone).zip(&bare).filter(|((_, gone), bare)| !gone.is_empty() && bare.is_none()).count();
        let fonts = fonts.embed(&mut doc);
        for (at, page) in self.pages.iter().enumerate() {
            if gone[at].is_empty() && !both { continue }
            self.put(&mut doc, page, bare[at].take(), &over[at], &fonts, both)?;
            if !both { unlinked(&mut doc, page, self.passages.iter().zip(0..).filter(|(_, nth)| done.iter().any(|put| put.passage == *nth)).flat_map(|(passage, _)| &passage.parts).filter(|part| part.page == at)) }
        }
        self.said_elsewhere(&mut doc, &done, to, both);
        for id in crate::shrink::unused(&doc) { doc.objects.remove(&id); }
        doc.compress();
        doc.save_to(&mut out.bytes).context("无法写出译好的 PDF")?;
        Ok(out)
    }

    /// Read the file again without its words: a page that lost another glyph than was meant, or shows one elsewhere,
    /// is not used.
    fn held(pages: &[Page], doc: &Document, bare: &mut [Option<(Vec<u8>, Dictionary)>], gone: &[HashSet<usize>]) -> Result<()> {
        if bare.iter().all(Option::is_none) { return Ok(()) }
        let mut trial = doc.clone();
        for (page, bare) in pages.iter().zip(&*bare) {
            let Some((bytes, resources)) = bare else { continue };
            let content = trial.add_object(Stream::new(Dictionary::new(), bytes.clone()));
            let dict = trial.get_dictionary_mut(page.id)?;
            dict.set("Contents", content);
            dict.set("Resources", resources.clone());
        }
        let mut bytes = vec![];
        trial.save_to(&mut bytes)?;
        let Ok(pdf) = Pdf::new(bytes) else { bare.iter_mut().for_each(|one| *one = None); return Ok(()) };
        let cache = InterpreterCache::new();
        for (at, page) in pdf.pages().iter().enumerate().take(bare.len()) {
            if bare[at].is_none() { continue }
            let now = glyphs(page, &cache).all;
            let kept: Vec<&Glyph> = pages[at].glyphs.iter().enumerate().filter(|(glyph, _)| !gone[at].contains(glyph)).map(|(_, glyph)| glyph).collect();
            let same = now.len() == kept.len() && now.iter().zip(kept).all(|(now, kept)| now.code == kept.code && (now.x0 - kept.x0).abs() < 0.4 && (now.y - kept.y).abs() < 0.4);
            if !same { bare[at] = None }
        }
        Ok(())
    }

    /// A line of a translation written on its page.
    #[allow(clippy::too_many_arguments)]
    fn line(&self, over: &mut Overlay, fonts: &mut Fonts, passage: &Passage, cells: &[Cell], rooms: &[Room], size: f32, (part, range, x, y, last): &(usize, Range<usize>, f32, f32, bool), ink: [u8; 3]) {
        let cells = &cells[range.clone()];
        let wide = cells.iter().map(|cell| cell.width).sum::<f32>() * size;
        let room = rooms[*part].x1 - x;
        // Set to both edges as the original was, when the line is nearly full; a centred one in the middle.
        let gaps = |at: usize| at + 1 < cells.len() && (matches!(cells[at].what, What::Space(_)) || (cjk(cells[at].letter) && cjk(cells[at + 1].letter)));
        let count = (0..cells.len()).filter(|at| gaps(*at)).count();
        let full = !passage.centred && !last && passage.parts[*part].lines > 1 && count > 0 && (room - wide) < room * 0.14 && (room - wide) / (count as f32) < size * 0.4;
        let more = if full { ((room - wide) / count as f32).max(-size * 0.04) } else { 0. };
        let mut pen = if passage.centred { x + (room - wide) / 2. } else { *x };
        over.ink(ink);
        for (at, cell) in cells.iter().enumerate() {
            match cell.what {
                What::Letter(letter) | What::Space(letter) => {
                    let glyph = fonts.used(letter, cell.letter);
                    over.letter(letter.font, glyph, size * cell.scale, pen, y - cell.rise * size, letter.width * size * cell.scale);
                }
                What::Thing(nth) => self.thing(over, &passage.things[nth], size, (pen, *y), ink),
            }
            pen += cell.width * size + if gaps(at) { more } else { 0. };
        }
        over.end();
    }

    /// A formula set again: its glyphs by the page's own fonts, moved and made as small as the words round it.
    fn thing(&self, over: &mut Overlay, thing: &Thing, size: f32, (x, y): (f32, f32), ink: [u8; 3]) {
        let page = &self.pages[thing.page];
        let Some(content) = &page.content else { return };
        over.end();
        let k = f64::from(size / thing.size.max(1.));
        let to = Affine::translate((f64::from(x), f64::from(y))) * Affine::scale(k) * Affine::translate((-f64::from(thing.x0), -f64::from(thing.y)));
        let own: HashSet<usize> = thing.glyphs.iter().copied().collect();
        content.each(&mut |show| {
            for (nth, (glyph, _)) in show.glyphs.iter().enumerate() {
                let (true, Some(font)) = (own.contains(glyph), &show.font) else { continue };
                let place = (to * page.glyphs[*glyph].place * Affine::scale(1000.)).as_coeffs();
                let at = over.owned.iter().position(|known| known == font).unwrap_or_else(|| { over.owned.push(font.clone()); over.owned.len() - 1 });
                over.ink(page.glyphs[*glyph].ink);
                let Object::String(code, _) = content::hex(&show.code(nth)) else { continue };
                let code: String = code.iter().map(|b| format!("{b:02X}")).collect();
                over.draw.push_str(&format!("/WispOwn{at} 1 Tf {} Tm <{code}> Tj\n", place.map(|v| n(v as f32)).join(" ")));
            }
        });
        over.ink(ink);
    }

    /// The page with its words exchanged, or beside the original on a page twice as wide.
    fn put(&self, doc: &mut Document, page: &Page, bare: Option<(Vec<u8>, Dictionary)>, over: &Overlay, fonts: &[(String, ObjectId)], both: bool) -> Result<()> {
        let original = inherited(doc, page.id, b"Resources").and_then(|own| content::direct(doc, &own)).unwrap_or_default();
        let (bytes, mut resources) = bare.unwrap_or_else(|| (page.bytes.clone(), original.clone()));
        let mut known = resources.get(b"Font").ok().and_then(|known| content::direct(doc, known)).unwrap_or_default();
        for (name, id) in fonts { if over.draw.contains(&format!("/{name} ")) { known.set(name.as_bytes().to_vec(), *id) } }
        for (at, font) in over.owned.iter().enumerate() { known.set(format!("WispOwn{at}"), font.clone()) }
        resources.set("Font", known);
        let mut drawn = b"q\n".to_vec();
        drawn.extend_from_slice(&bytes);
        drawn.extend_from_slice(b"\nQ\n");
        if !over.draw.is_empty() { drawn.extend_from_slice(format!("q {}{}BT\n{}ET Q\n", cm(page.to_pdf), over.ground, over.draw).as_bytes()) }
        if !both {
            let content = doc.add_object(Stream::new(Dictionary::new(), drawn));
            let dict = doc.get_dictionary_mut(page.id)?;
            dict.set("Contents", content);
            dict.set("Resources", resources);
            return Ok(());
        }
        // The page as it is seen, in the file's own space, and the step to the one beside it.
        let (w, h) = (f64::from(page.size.0), f64::from(page.size.1));
        let (a, b) = (page.to_pdf * Point::new(0., 0.), page.to_pdf * Point::new(w, h));
        let seen = Rect::from_points(a, b);
        let step = page.to_pdf * Point::new(w, 0.) - a;
        let bbox = |rect: Rect| -> Object { Object::Array([rect.x0, rect.y0, rect.x1, rect.y1].map(|v| Object::Real(v as f32)).to_vec()) };
        let form = doc.add_object(Stream::new(dictionary! {"Type" => "XObject", "Subtype" => "Form", "BBox" => bbox(seen), "Resources" => resources}, drawn));
        let mut content = b"q\n".to_vec();
        content.extend_from_slice(&page.bytes);
        // Whatever the page left open is closed by what stands round it.
        for _ in 0..page.content.as_ref().map_or(0, Content::left_open) { content.extend_from_slice(b" Q") }
        content.extend_from_slice(format!("\nQ\nq 1 0 0 1 {} {} cm /WispBeside Do Q\n", n(step.x as f32), n(step.y as f32)).as_bytes());
        let content = doc.add_object(Stream::new(Dictionary::new(), content));
        let mut own = original;
        let mut forms = own.get(b"XObject").ok().and_then(|known| content::direct(doc, known)).unwrap_or_default();
        forms.set("WispBeside", form);
        own.set("XObject", forms);
        let whole = bbox(seen.union(seen + step));
        let dict = doc.get_dictionary_mut(page.id)?;
        for key in ["MediaBox", "CropBox"] { dict.set(key, whole.clone()) }
        for key in [b"TrimBox".as_slice(), b"BleedBox", b"ArtBox"] { dict.remove(key); }
        dict.set("Contents", content);
        dict.set("Resources", own);
        Ok(())
    }

    /// What else of the file says its words: the outline, which is translated where it says what a heading does, and
    /// the tagged text, which would still read the original aloud.
    fn said_elsewhere(&self, doc: &mut Document, done: &[Put], to: &str, both: bool) {
        let plain = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        if !both {
            let titles: HashMap<String, String> = done.iter().filter(|put| self.passages[put.passage].parts[0].lines <= 3).map(|put| (plain(&tags::plain(&self.passages[put.passage].line.sent)), tags::plain(&put.said))).collect();
            let root = doc.catalog().ok().and_then(|catalog| catalog.get(b"Outlines").and_then(Object::as_reference).ok());
            let (mut todo, mut seen) = (root.into_iter().collect::<Vec<_>>(), HashSet::new());
            while let Some(id) = todo.pop() {
                if !seen.insert(id) { continue }
                let Ok(item) = doc.get_dictionary_mut(id) else { continue };
                todo.extend([b"First".as_slice(), b"Next"].iter().filter_map(|key| item.get(key).and_then(Object::as_reference).ok()));
                let Some(title) = item.get(b"Title").ok().and_then(|title| lopdf::decode_text_string(title).ok()) else { continue };
                // "1 Introduction" in the outline, the number and the name apart on the page.
                let own = plain(&title);
                let name = own.trim_start_matches(|c: char| c.is_ascii_digit());
                if let Some(said) = titles.get(&own).or_else(|| titles.get(name)) {
                    let number = title.trim_start().split(char::is_alphabetic).next().filter(|_| !titles.contains_key(&own)).unwrap_or("");
                    let mut bytes = vec![0xfe, 0xff];
                    bytes.extend(format!("{number}{said}").encode_utf16().flat_map(u16::to_be_bytes));
                    item.set("Title", Object::String(bytes, lopdf::StringFormat::Hexadecimal));
                }
            }
        }
        if let Ok(catalog) = doc.catalog_mut() {
            catalog.remove(b"StructTreeRoot");
            catalog.remove(b"MarkInfo");
            if !both { catalog.set("Lang", Object::string_literal(if to == "zh" { "zh-CN" } else { to })) }
        }
    }
}

/// The links whose words went elsewhere: a citation's number in a sentence. One that takes in most of a line (a line
/// of the contents) still stands on it.
fn unlinked<'a>(doc: &mut Document, page: &Page, parts: impl Iterator<Item = &'a Part>) {
    let boxes: Vec<[f32; 4]> = parts.map(|part| part.rect).collect();
    let Some(list) = doc.get_dictionary(page.id).ok().and_then(|dict| dict.get(b"Annots").ok()).and_then(|list| doc.dereference(list).ok()).and_then(|(_, list)| list.as_array().ok().cloned()) else { return };
    let from_pdf = page.to_pdf.inverse();
    let kept: Vec<Object> = list.iter().filter(|one| {
        let Some(dict) = content::direct(doc, one) else { return true };
        if dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Link") { return true }
        let Some(rect) = dict.get(b"Rect").ok().and_then(|rect| doc.dereference(rect).ok()).and_then(|(_, rect)| rect.as_array().ok()?.iter().map(|v| v.as_float().ok()).collect::<Option<Vec<f32>>>()).filter(|rect| rect.len() == 4) else { return true };
        let shown = from_pdf.transform_rect_bbox(Rect::new(rect[0].into(), rect[1].into(), rect[2].into(), rect[3].into()));
        let (x, y) = (shown.center().x as f32, shown.center().y as f32);
        !boxes.iter().any(|[x0, y0, x1, y1]| x > *x0 && x < *x1 && y > *y0 && y < *y1 && (shown.width() as f32) < (x1 - x0) * 0.6)
    }).cloned().collect();
    if kept.len() < list.len() && let Ok(dict) = doc.get_dictionary_mut(page.id) { dict.set("Annots", kept) }
}

/// What is drawn over a page: grounds first, then words.
#[derive(Default)]
struct Overlay {
    ground: String,
    draw: String,
    /// The page's own fonts, for its formulas.
    owned: Vec<Object>,
    set: Option<[u8; 3]>,
    /// The letters being gathered into one operator: font, size, baseline, where the next one would stand by itself.
    open: Option<(usize, f32, f32, f32)>,
}

impl Overlay {
    fn fill(&mut self, [x0, y0, x1, y1]: [f32; 4], colour: [u8; 3]) {
        self.ground.push_str(&format!("{} rg {} {} {} {} re f\n", rgb(colour), n(x0), n(y0), n(x1 - x0), n(y1 - y0)));
    }

    fn ink(&mut self, colour: [u8; 3]) {
        if self.set == Some(colour) { return }
        self.end();
        self.set = Some(colour);
        self.draw.push_str(&format!("{} rg\n", rgb(colour)));
    }

    fn letter(&mut self, font: usize, glyph: u16, size: f32, x: f32, y: f32, width: f32) {
        match self.open {
            Some((known, at, line, next)) if known == font && at == size && line == y => {
                let step = (x - next) / size * 1000.;
                if step.abs() > 1. { self.draw.push_str(&format!(">{}<", n(-step))) }
            }
            _ => {
                self.end();
                self.draw.push_str(&format!("/{} {} Tf 1 0 0 -1 {} {} Tm [<", Fonts::name(font), n(size), n(x), n(y)));
            }
        }
        self.draw.push_str(&format!("{glyph:04X}"));
        self.open = Some((font, size, y, x + width));
    }

    fn end(&mut self) {
        if self.open.take().is_some() { self.draw.push_str(">]TJ\n") }
    }
}

fn rgb(colour: [u8; 3]) -> String { colour.map(|c| n(f32::from(c) / 255.)).join(" ") }

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of 300 by 400 points with these lines on it: where each stands from the bottom left, its size, its words.
    fn page(lines: &[(f32, f32, f32, &str)], more: &str, rotate: i64) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages = doc.new_object_id();
        let font = doc.add_object(dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Times-Roman", "Encoding" => "WinAnsiEncoding"});
        let mut content = String::from("0.2 0.4 0.6 rg BT ");
        for (x, y, size, text) in lines {
            // On a page turned a quarter the words are written upwards, to stand upright once it is turned.
            let place = if rotate == 90 { format!("0 1 -1 0 {} {x}", 380. - y) } else { format!("1 0 0 1 {x} {y}") };
            content.push_str(&format!("/F {size} Tf {place} Tm ({text}) Tj "));
        }
        content.push_str(&format!("ET {more}"));
        let content = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        let link = doc.add_object(dictionary! {"Type" => "Annot", "Subtype" => "Link", "Rect" => vec![60.into(), 338.into(), 75.into(), 350.into()]});
        let page = doc.add_object(dictionary! {"Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), 300.into(), 400.into()], "Rotate" => rotate, "Contents" => content, "Annots" => vec![link.into()], "Resources" => dictionary! {"Font" => dictionary! {"F" => font}}});
        doc.objects.insert(pages, dictionary! {"Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1}.into());
        let title = doc.new_object_id();
        let outline = doc.add_object(dictionary! {"First" => title, "Last" => title, "Count" => 1});
        doc.objects.insert(title, dictionary! {"Title" => Object::string_literal("1 Methods"), "Parent" => outline}.into());
        let catalog = doc.add_object(dictionary! {"Type" => "Catalog", "Pages" => pages, "Outlines" => outline});
        doc.trailer.set("Root", catalog);
        let mut out = vec![];
        doc.save_to(&mut out).unwrap();
        out
    }

    const LINES: [(f32, f32, f32, &str); 6] = [(40., 370., 14., "Methods"), (40., 340., 10., "Roots of the plants were grown in soil for ten"), (40., 328., 10., "days and measured by hand, as others did be-"), (40., 316., 10., "fore us in the field."), (40., 290., 10., "y = ax + b"), (145., 20., 9., "12")];

    fn write(data: Vec<u8>, to: &str, both: bool, said: &dyn Fn(&str) -> Option<String>) -> Option<Written> {
        // A machine without a font of the language has nothing to set it in.
        if !Fonts::new(to).ready(to) { return None }
        let file = read(data).unwrap();
        let units = file.units();
        Some(file.write(&|at| said(&units[at].text), both, to, &|_, _| None).unwrap())
    }

    fn translated(text: &str) -> Option<String> {
        if text.starts_with("Methods") { Some("Verfahren".into()) } else if text.starts_with("Roots") { Some("Wurzeln wuchsen zehn Tage in Erde.".into()) } else { None }
    }

    #[test]
    fn paragraphs_are_read_whole_and_formulas_are_none() {
        let file = read(page(&LINES, "", 0)).unwrap();
        assert_eq!(file.units().iter().map(|unit| unit.text.clone()).collect::<Vec<_>>(), ["Methods", "Roots of the plants were grown in soil for ten days and measured by hand, as others did before us in the field."]);
    }

    #[test]
    fn an_entry_of_a_list_closes_with_a_year_behind_a_page() {
        for text in ["Nat. Genet. 49, 303–309 (2017).", "Curr. Biol. 26, 1126 (2016). 41. Miao, J. et al. Targeted"] { assert!(closes_entry(text), "{text}") }
        for text in ["as Miao et al. (2013) found", "in 14 plants (2 lines)", "in 14 plants (20", "49, 303 (2017a)", "表 3（2017）"] { assert!(!closes_entry(text), "{text}") }
    }

    #[test]
    fn a_running_head_does_not_end_the_list() {
        let sheet = |lines: &[(f32, f32, f32, &str)]| page(&[&[(40., 380., 14., "Article")], lines].concat(), "", 0);
        let files = vec![
            sheet(&[(40., 340., 10., "Roots of the plants were grown in soil for ten days."), (40., 300., 14., "References"), (40., 270., 10., "Miao J. Targeted mutagenesis. Cell Res. 2013.")]),
            sheet(&[(40., 340., 10., "Ryu K. Single cells of the root. Plant Physiol. 2019.")]),
            sheet(&[(40., 340., 10., "Zhai N. The middle layer of callus. Nat. Plants. 2021."), (40., 300., 14., "Methods"), (40., 270., 10., "Seeds were sown in the dark and grown for a week.")]),
        ];
        let picks: Vec<crate::pdfpages::Pick> = (0..3).map(|source| crate::pdfpages::Pick { source, page: 0, turn: 0, sign: None }).collect();
        let units = read(crate::pdfpages::Sources::read(files).unwrap().assemble(&picks).unwrap()).unwrap().units();
        let left: Vec<&str> = units.iter().filter(|unit| unit.skip).map(|unit| &unit.text[..4]).collect();
        assert_eq!(left, ["Miao", "Ryu ", "Zhai"], "{:?}", units.iter().map(|unit| &unit.text).collect::<Vec<_>>());
    }

    #[test]
    fn a_list_without_a_heading_is_left_as_it_is() {
        let entry = |n: usize| format!("{n}. Miao, J. et al. Targeted mutagenesis in rice, number {n}. Cell Res. 23, {n}233 \\(2013\\).");
        let entries: Vec<String> = (1..=6).map(entry).collect();
        let mut lines = vec![(40., 370., 10., "Miao et al. \\(2013\\) grew the plants in soil for ten days.")];
        lines.extend(entries.iter().enumerate().map(|(n, text)| (40., 330. - 30. * n as f32, 6., text.as_str())));
        let units = read(page(&lines, "", 0)).unwrap().units();
        assert_eq!(units.iter().map(|unit| unit.skip).collect::<Vec<_>>(), [false, true, true, true, true, true, true], "{:?}", units.iter().map(|unit| &unit.text).collect::<Vec<_>>());
    }

    #[test]
    fn the_words_are_exchanged_and_nothing_else() {
        let Some(out) = write(page(&LINES, "", 0), "de", false, &translated) else { return };
        assert_eq!((out.covered, out.small), (0, 0));
        let text = pdftext::pages(out.bytes.clone()).unwrap().remove(0);
        assert!(text.contains("Verfahren") && text.contains("Wurzeln wuchsen zehn Tage in Erde.") && text.contains("y = ax + b") && text.contains("12"), "{text}");
        assert!(!text.contains("Roots") && !text.contains("Methods") && !text.contains("before"), "{text}");
        // In the colour it had, at the place it had; the link in the sentence has lost its words, the outline has the new ones.
        let read = read(out.bytes.clone()).unwrap();
        let glyph = read.pages[0].glyphs.iter().find(|glyph| glyph.text.as_deref() == Some("V")).unwrap();
        assert!((glyph.x0 - 40.).abs() < 1. && (glyph.y - 30.).abs() < 1. && glyph.ink == [51, 102, 153], "{glyph:?}");
        let doc = Document::load_mem(&out.bytes).unwrap();
        assert!(doc.get_dictionary(read.pages[0].id).unwrap().get(b"Annots").unwrap().as_array().unwrap().is_empty());
        assert!(doc.objects.values().filter_map(|object| object.as_dict().ok()?.get(b"Title").ok()).any(|title| lopdf::decode_text_string(title).unwrap() == "1 Verfahren"));
    }

    #[test]
    fn beside_the_original_on_a_page_twice_as_wide_however_it_is_turned() {
        for rotate in [0, 90] {
            let data = page(&LINES, "", rotate);
            let before = read(data.clone()).unwrap();
            let Some(out) = write(data, "de", true, &translated) else { return };
            let after = read(out.bytes).unwrap();
            assert_eq!(after.pages[0].size, (before.pages[0].size.0 * 2., before.pages[0].size.1));
            let find = |text: &str| after.pages[0].glyphs.iter().filter(|glyph| glyph.text.as_deref() == Some(text)).map(|glyph| glyph.x0.round()).collect::<Vec<_>>();
            assert_eq!((find("M"), find("V")), (vec![40.], vec![40. + before.pages[0].size.0]));
        }
    }

    #[test]
    fn a_page_that_is_not_understood_is_covered() {
        // Text that also cuts what is drawn after it cannot be taken out.
        let Some(out) = write(page(&[], "BT 7 Tr /F 10 Tf 40 340 Td (Roots of the plants were grown) Tj ET", 0), "de", false, &translated) else { return };
        assert_eq!(out.covered, 1);
        assert!(pdftext::pages(out.bytes).unwrap()[0].contains("Wurzeln"));
    }

    #[test]
    fn lines_break_where_chinese_does() {
        let cell = |letter: char| Cell { what: if letter == ' ' { What::Space(Letter { font: 0, glyph: 1, width: 0.25 }) } else { What::Letter(Letter { font: 0, glyph: 1, width: 1. }) }, width: if letter == ' ' { 0.25 } else if letter.is_ascii() { 0.5 } else { 1. }, scale: 1., rise: 0., letter };
        let lines = |text: &str, width: f32| {
            let cells: Vec<Cell> = text.chars().map(cell).collect();
            broken(&cells, &|_| width).into_iter().map(|line| cells[line].iter().map(|cell| cell.letter).collect::<String>()).collect::<Vec<_>>()
        };
        // A stop may hang over the edge, and none begins a line; a word stays whole unless it is longer than a line.
        assert_eq!(lines("根系生长。土壤", 4.5), ["根系生长。", "土壤"]);
        assert_eq!(lines("根系（生长）", 3.), ["根系", "（生", "长）"]);
        assert_eq!(lines("the roots grow", 4.), ["the", "roots", "grow"]);
        // A name stays with its initial, unless the line has no room for both.
        assert_eq!(lines("种群 M. cassini", 5.), ["种群", "M. cassini"]);
        assert_eq!(lines("M. cassini", 4.), ["M.", "cassini"]);
        assert_eq!(lines("abcdefgh", 2.), ["abcd", "efgh"]);
    }
}
