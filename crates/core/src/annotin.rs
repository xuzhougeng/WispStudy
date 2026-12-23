//! The marks other readers left, as this app's own: the way in, where `annotpdf` is the way out. They come from two
//! places: written into a PDF as annotations (`lifted`), and kept beside it by Zotero's reader (`zotero::marks`). Both
//! make `Draft`s, marks not in a library yet, with their place in points from the top left of the page as it is drawn.
//!
//! `lifted` gives the marks of a file and the file without them, so that a copy taken in is clean and what the person
//! wrote in it is theirs to change, search and ask about. Only what a person writes into a PDF is taken out: links,
//! form fields, stamps and attached files are the document's and stay. What cannot be taken over stays in the file too,
//! and a file that restricts what may be done with it, or that would not read the same afterwards, is left as it is:
//! nothing is ever lost by it. The bytes given are never written over the original.
//!
//! | In the PDF | Here |
//! |---|---|
//! | `Highlight`, `StrikeOut` | a highlight |
//! | `Underline`, `Squiggly` | an underline |
//! | `Text`, `Caret` | a sticky note |
//! | `FreeText` | a text box |
//! | `Square`, `Circle` | a box |
//! | `Ink`, `Line`, `PolyLine`, `Polygon` | a picture of the strokes, and a sticky note for what was written with it |
//!
//! A highlight of a page with no text (a scan) is a box: a mark on words needs words.

use crate::annotation::{Annotation, COLORS, Kind, TextStyle, valid_rect};
use crate::annotpdf::{Place, places};
use crate::model::new_id;
use crate::pdftext::{self, Mark};
use crate::store::Store;
use anyhow::Result;
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::hayro_syntax::object::{Array, Dict, Name};
use hayro_interpret::kurbo::Point;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The annotations a person makes: what `lifted` takes over.
const MADE: [&str; 13] = ["Highlight", "StrikeOut", "Underline", "Squiggly", "Text", "Caret", "FreeText", "Square", "Circle", "Ink", "Line", "PolyLine", "Polygon"];
/// How finely strokes are drawn, in pixels a point, and the most pixels a side of the picture has.
const FINE: f32 = 3.;
const MOST: f32 = 2400.;

/// A mark not in a library yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    /// 1-based, as `Annotation::page`.
    pub page: usize,
    pub kind: Option<Kind>,
    pub quote: String,
    pub boxes: Vec<[f32; 4]>,
    pub note: String,
    pub color: String,
    pub style: Option<TextStyle>,
    /// A PNG, for a picture.
    pub picture: Vec<u8>,
}

/// A PDF whose marks were taken out.
pub struct Lifted {
    pub bytes: Vec<u8>,
    /// Each annotation by a name that is the same whenever this file is read, with when it was made (empty: not said) and
    /// the marks it became.
    pub marks: Vec<(String, String, Vec<Draft>)>,
}

/// The pages of a PDF as marks are put on them: where each lies in the PDF's own space, and the words on it.
pub struct Sheets {
    pdf: Pdf,
    places: Vec<Place>,
    /// Of the pages asked about, the glyphs in the PDF's space with the page not turned.
    glyphs: RefCell<HashMap<usize, Vec<Mark>>>,
}

type Spot = (f64, f64);

impl Sheets {
    pub fn read(data: Vec<u8>) -> Option<Self> {
        catch_unwind(|| {
            let pdf = Pdf::new(data).ok()?;
            let places = places(&pdf);
            Some(Sheets { pdf, places, glyphs: RefCell::default() })
        }).ok().flatten()
    }

    pub fn len(&self) -> usize { self.places.len() }

    pub fn is_empty(&self) -> bool { self.places.is_empty() }

    /// A point of the PDF's space on the page as it is drawn (0-based).
    fn at(&self, page: usize, (x, y): Spot) -> Option<(f32, f32)> {
        let p = self.places.get(page)?.to_pdf.inverse() * Point::new(x, y);
        (p.x.is_finite() && p.y.is_finite()).then_some((p.x as f32, p.y as f32))
    }

    /// The box round some points of the PDF's space, on the page as it is drawn.
    pub fn around(&self, page: usize, points: &[Spot]) -> Option<[f32; 4]> {
        let mut out: Option<[f32; 4]> = None;
        for &point in points {
            let (x, y) = self.at(page, point)?;
            out = Some(out.map_or([x, y, x, y], |b| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]));
        }
        out
    }

    /// The words under some rectangles of the PDF's space. Read with the page not turned: a page set sideways is still read.
    fn words(&self, page: usize, rects: &[[f64; 4]]) -> String {
        let mut glyphs = self.glyphs.borrow_mut();
        let glyphs = glyphs.entry(page).or_insert_with(|| self.pdf.pages().get(page).map(pdftext::level_marks).unwrap_or_default());
        // The glyphs are measured downwards from 0: `level_marks`.
        let boxes: Vec<[f32; 4]> = rects.iter().map(|r| [r[0].min(r[2]) as f32, -r[1].max(r[3]) as f32, r[0].max(r[2]) as f32, -r[1].min(r[3]) as f32]).collect();
        crate::pdflink::shown_under(glyphs, &boxes)
    }

    /// A mark on words: `rects` in the PDF's space, `quote` its words when they are known. On a page that has none it is a box.
    pub fn on_words(&self, page: usize, kind: Kind, rects: &[[f64; 4]], quote: &str, note: &str, color: &str) -> Option<Draft> {
        let boxes: Vec<[f32; 4]> = rects.iter().filter_map(|r| self.around(page, &[(r[0], r[1]), (r[2], r[3])])).filter(|b| b[2] - b[0] > 0.1 && b[3] - b[1] > 0.1).collect();
        let whole = boxes.iter().copied().reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])?;
        let quote = match quote.trim() { "" => self.words(page, rects), said => said.to_string() };
        if quote.trim().is_empty() { return self.boxed(page, whole, note, color) }
        // Some readers keep the words themselves as what was written about them.
        let squashed = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let note = if squashed(note) == squashed(&quote) { "" } else { note };
        let color = if kind == Kind::Highlight { color } else { "" };
        Some(Draft { page: page + 1, kind: Some(kind), quote, boxes: in_lines(boxes, matches!(self.places[page].rotate, 90 | 270)), note: note.trim().into(), color: color.into(), ..Default::default() })
    }

    fn boxed(&self, page: usize, rect: [f32; 4], note: &str, color: &str) -> Option<Draft> {
        let rect = valid_rect(Kind::Box, rect).ok()?;
        Some(Draft { page: page + 1, kind: Some(Kind::Box), boxes: vec![rect], note: note.trim().into(), color: color.into(), ..Default::default() })
    }

    /// A box round part of a page.
    pub fn frame(&self, page: usize, rect: [f64; 4], note: &str, color: &str) -> Option<Draft> {
        self.boxed(page, self.around(page, &[(rect[0], rect[1]), (rect[2], rect[3])])?, note, color)
    }

    /// A sticky note, where the top left corner of its icon was.
    pub fn sticky(&self, page: usize, rect: [f64; 4], note: &str) -> Option<Draft> {
        let [x, y, ..] = self.around(page, &[(rect[0], rect[1]), (rect[2], rect[3])])?;
        Some(Draft { page: page + 1, kind: Some(Kind::Note), boxes: vec![[x, y, x, y]], note: note.trim().into(), ..Default::default() })
    }

    /// A text box; `None` for one that says nothing.
    pub fn text(&self, page: usize, rect: [f64; 4], text: &str, ink: &str, fill: &str, size: f32) -> Option<Draft> {
        if text.trim().is_empty() { return None }
        let rect = valid_rect(Kind::Text, self.around(page, &[(rect[0], rect[1]), (rect[2], rect[3])])?).ok()?;
        let style = TextStyle { fill: fill.into(), border: "none".into(), ink: ink.into(), ..TextStyle::default() }.sized(size);
        Some(Draft { page: page + 1, kind: Some(Kind::Text), boxes: vec![rect], note: text.trim().into(), style: Some(style), ..Default::default() })
    }

    /// Strokes of a pen as a picture, clear but for them; what was written with them is a sticky note at their corner,
    /// since a picture has no words of its own.
    pub fn strokes(&self, page: usize, paths: &[Vec<Spot>], width: f32, rgb: [f32; 3], note: &str) -> Vec<Draft> {
        let paths: Vec<Vec<(f32, f32)>> = paths.iter().map(|path| path.iter().filter_map(|&p| self.at(page, p)).collect::<Vec<_>>()).filter(|path| !path.is_empty()).collect();
        let Some((rect, picture)) = drawn(&paths, width, rgb) else { return vec![] };
        let mut out = vec![Draft { page: page + 1, kind: Some(Kind::Picture), boxes: vec![rect], picture, ..Default::default() }];
        if !note.trim().is_empty() { out.push(Draft { page: page + 1, kind: Some(Kind::Note), boxes: vec![[rect[2], rect[1], rect[2], rect[1]]], note: note.trim().into(), ..Default::default() }) }
        out
    }
}

/// Boxes that follow one another on a line are one: some readers write one for each word. `sideways`: the page is shown
/// turned by a quarter, and its lines run up or down.
fn in_lines(boxes: Vec<[f32; 4]>, sideways: bool) -> Vec<[f32; 4]> {
    let mut out: Vec<[f32; 4]> = vec![];
    let (along, across) = if sideways { (1, 0) } else { (0, 1) };
    for b in boxes {
        let follows = |last: &[f32; 4]| (last[across] - b[across]).abs() < 2. && (last[across + 2] - b[across + 2]).abs() < 2. && (b[along] - last[along + 2]).max(last[along] - b[along + 2]) < 0.6 * (b[across + 2] - b[across]);
        match out.last_mut().filter(|last| follows(last)) {
            Some(last) => *last = [last[0].min(b[0]), last[1].min(b[1]), last[2].max(b[2]), last[3].max(b[3])],
            None => out.push(b),
        }
    }
    out
}

/// Strokes on the page as a PNG that is clear round them, and where it stands.
fn drawn(paths: &[Vec<(f32, f32)>], width: f32, rgb: [f32; 3]) -> Option<([f32; 4], Vec<u8>)> {
    let half = (if width.is_finite() { width } else { 1. }).clamp(0.5, 60.) / 2.;
    let points = || paths.iter().flatten();
    points().next()?;
    let room = half + 1.;
    let rect = [points().map(|p| p.0).fold(f32::MAX, f32::min) - room, points().map(|p| p.1).fold(f32::MAX, f32::min) - room, points().map(|p| p.0).fold(f32::MIN, f32::max) + room, points().map(|p| p.1).fold(f32::MIN, f32::max) + room];
    let (w, h) = (rect[2] - rect[0], rect[3] - rect[1]);
    // Nothing on a page is this large: a file that says so is wrong.
    if w > 20_000. || h > 20_000. { return None }
    let scale = FINE.min(MOST / w.max(h));
    let (across, down) = ((w * scale).ceil() as usize, (h * scale).ceil() as usize);
    let mut ink = vec![0f32; across * down];
    for path in paths {
        for i in 0..path.len().saturating_sub(1).max(1) {
            let ((x0, y0), (x1, y1)) = (path[i], *path.get(i + 1).unwrap_or(&path[i]));
            let to = |v: f32, from: f32| (v - from) * scale;
            let (x0, y0, x1, y1, r) = (to(x0, rect[0]), to(y0, rect[1]), to(x1, rect[0]), to(y1, rect[1]), half * scale);
            let (dx, dy) = (x1 - x0, y1 - y0);
            let long = dx * dx + dy * dy;
            let span = |a: f32, b: f32, most: usize| ((a.min(b) - r - 1.).max(0.) as usize)..(((a.max(b) + r + 2.).max(0.) as usize).min(most));
            for y in span(y0, y1, down) {
                for x in span(x0, x1, across) {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let along = if long > 0. { (((px - x0) * dx + (py - y0) * dy) / long).clamp(0., 1.) } else { 0. };
                    let away = (px - x0 - along * dx).hypot(py - y0 - along * dy);
                    let cover = (r - away + 0.5).clamp(0., 1.);
                    let held = &mut ink[y * across + x];
                    if cover > *held { *held = cover }
                }
            }
        }
    }
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let pixels = ink.iter().flat_map(|&a| [byte(rgb[0]), byte(rgb[1]), byte(rgb[2]), byte(a)]).collect();
    let mut out = std::io::Cursor::new(vec![]);
    image::RgbaImage::from_raw(across as u32, down as u32, pixels)?.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some((rect, out.into_inner()))
}

/// A colour as hue in degrees, saturation and lightness.
fn hue_of([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let (c, l) = (high - low, (high + low) / 2.);
    if c < 1e-4 { return (0., 0., l) }
    let h = if high == r { ((g - b) / c).rem_euclid(6.) } else if high == g { (b - r) / c + 2. } else { (r - g) / c + 4. };
    (h * 60., c / (1. - (2. * l - 1.).abs()).max(1e-4), l)
}

/// The colour of `COLORS` another reader's colour is here. A grey has none: it is the blue, the quietest of them,
/// and never the yellow every new highlight has.
pub fn color_of(rgb: [f32; 3]) -> &'static str {
    let (h, s, _) = hue_of(rgb);
    if s < 0.12 { return "blue" }
    match h {
        h if h < 14. => "red",
        h if h < 38. => "orange",
        h if h < 75. => "yellow",
        h if h < 170. => "green",
        h if h < 250. => "blue",
        h if h < 285. => "purple",
        h if h < 345. => "pink",
        _ => "red",
    }
}

/// The colour a text box's words have here: those of `TEXT_INKS`, which read on white.
pub fn ink_of(rgb: [f32; 3]) -> &'static str {
    let (_, s, l) = hue_of(rgb);
    if l < 0.2 { return "black" }
    if s < 0.12 { return "gray" }
    match color_of(rgb) { "yellow" => "orange", "pink" => "purple", other => other }
}

/// `#ffd400`.
pub fn hex(text: &str) -> Option<[f32; 3]> {
    let digits = text.trim().strip_prefix('#').filter(|d| d.len() == 6 && d.is_ascii())?;
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok().map(|v| v as f32 / 255.);
    Some([part(0)?, part(2)?, part(4)?])
}

/// The marks other readers wrote into this PDF, and the PDF without them; `None` when it has none, or cannot be written
/// again safely, and is to be kept as it is.
pub fn lifted(data: &[u8]) -> Option<Lifted> {
    catch_unwind(AssertUnwindSafe(|| {
        let sheets = Sheets::read(data.to_vec())?;
        // Asked of the parser that reads a page at a time: nearly every file ends here.
        let has = |pdf: &Pdf| pdf.pages().iter().any(|page| page.raw().get::<Array>(b"Annots").is_some_and(|all| all.iter::<Dict>().any(|one| one.get::<Name>(b"Subtype").is_some_and(|name| MADE.contains(&name.as_str())))));
        if !has(&sheets.pdf) { return None }
        let mut doc = Document::load_mem(data).ok()?;
        if crate::shrink::guarded(&doc) { return None }
        let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
        if pages.len() != sheets.len() { return None }
        let written = |doc: &Document| pages.iter().map(|&page| doc.get_page_content(page).unwrap_or_default()).collect::<Vec<_>>();
        let before = written(&doc);
        let (mut marks, mut names) = (vec![], HashSet::new());
        for (index, &page) in pages.iter().enumerate() {
            let taken = of_page(&doc, page, index, &sheets);
            if taken.marks.is_empty() && taken.gone.is_empty() { continue }
            for (name, made, drafts) in taken.marks {
                // Two annotations a program gave one name are still two.
                let mut own = name.clone();
                for n in 2.. { if names.insert(own.clone()) { break } own = format!("{name}-{n}") }
                marks.push((own, made, drafts));
            }
            without(&mut doc, page, &taken.gone)?;
        }
        if marks.is_empty() { return None }
        for id in crate::shrink::unused(&doc) { doc.objects.remove(&id); }
        doc.compress();
        let mut bytes = vec![];
        doc.save_to(&mut bytes).ok()?;
        // It has to open as before: the same pages, of the same size, that draw the same.
        let again = Sheets::read(bytes.clone())?;
        let sizes = |sheets: &Sheets| sheets.pdf.pages().iter().map(|page| page.render_dimensions()).collect::<Vec<_>>();
        if sizes(&again) != sizes(&sheets) || written(&Document::load_mem(&bytes).ok()?) != before { return None }
        Some(Lifted { bytes, marks })
    })).ok().flatten()
}

/// What `lifted` takes of a page: the marks, and the places of the annotations among the page's that go.
#[derive(Default)]
struct Taken {
    marks: Vec<(String, String, Vec<Draft>)>,
    gone: HashSet<usize>,
}

fn of_page(doc: &Document, page: ObjectId, index: usize, sheets: &Sheets) -> Taken {
    let mut taken = Taken::default();
    let all: Vec<(Option<ObjectId>, &Dictionary)> = annots(doc, page).into_iter().map(|one| match doc.dereference(one) {
        Ok((id, Object::Dictionary(dict))) => (id, dict),
        _ => (None, EMPTY.get_or_init(Dictionary::new)),
    }).collect();
    let whose = |dict: &Dictionary, key: &[u8]| dict.get(key).ok().and_then(|o| o.as_reference().ok()).and_then(|id| all.iter().position(|(own, _)| *own == Some(id)));
    let mut became: BTreeMap<usize, usize> = BTreeMap::new();
    // An answer to another annotation belongs to that one; the parts of one change (a word struck out, and what goes in
    // its place) say each their own.
    let answers = |dict: &Dictionary| (name(doc, dict, b"RT") != "Group").then(|| whose(dict, b"IRT")).flatten();
    for (at, (_, dict)) in all.iter().enumerate() {
        let kind = name(doc, dict, b"Subtype");
        if !MADE.contains(&kind.as_str()) || answers(dict).is_some() { continue }
        // Hidden, or not for the screen: not seen by anyone, and not made to be.
        if number(doc, dict, b"F").unwrap_or_default() as i64 & (2 | 32) != 0 { continue }
        let drafts = drafts(doc, dict, &kind, index, sheets);
        if drafts.is_empty() { continue }
        let own = match words(doc, dict, b"NM") {
            said if !said.is_empty() => said,
            _ => format!("{index} {kind} {:?} {:?} {}", numbers(doc, dict, b"Rect"), numbers(doc, dict, b"QuadPoints"), words(doc, dict, b"Contents")),
        };
        became.insert(at, taken.marks.len());
        taken.gone.insert(at);
        taken.marks.push((crate::zotero::since::print(&own), moment(&[words(doc, dict, b"CreationDate"), words(doc, dict, b"M")]), drafts));
    }
    for (at, (_, dict)) in all.iter().enumerate() {
        // An answer to an answer goes to what the first one was about.
        let Some(mut about) = answers(dict).filter(|_| MADE.contains(&name(doc, dict, b"Subtype").as_str())) else { continue };
        for _ in 0..all.len() { match answers(all[about].1) { Some(next) => about = next, None => break } }
        let Some(&mark) = became.get(&about) else { continue };
        taken.gone.insert(at);
        // 「已接受」 and the like is a state, not words.
        let said = words(doc, dict, b"Contents");
        if said.is_empty() || dict.has(b"StateModel") { continue }
        let drafts = &mut taken.marks[mark].2;
        match drafts.iter_mut().find(|draft| draft.kind != Some(Kind::Picture)) {
            Some(draft) => draft.note = [draft.note.as_str(), said.as_str()].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join("\n\n"),
            None => {
                let Some(corner) = drafts.first().and_then(|draft| draft.boxes.first()).map(|b| [b[2], b[1], b[2], b[1]]) else { continue };
                drafts.push(Draft { page: index + 1, kind: Some(Kind::Note), boxes: vec![corner], note: said, ..Default::default() });
            }
        }
    }
    // The window a reader opens for a mark goes with it.
    for (at, (_, dict)) in all.iter().enumerate() {
        if name(doc, dict, b"Subtype") == "Popup" && whose(dict, b"Parent").is_none_or(|parent| taken.gone.contains(&parent)) && !taken.gone.is_empty() { taken.gone.insert(at); }
    }
    taken
}

static EMPTY: std::sync::OnceLock<Dictionary> = std::sync::OnceLock::new();

/// The marks one annotation becomes; none when it cannot be one.
fn drafts(doc: &Document, dict: &Dictionary, kind: &str, page: usize, sheets: &Sheets) -> Vec<Draft> {
    let Some(rect) = numbers(doc, dict, b"Rect").try_into().ok().filter(|r: &[f64; 4]| r.iter().all(|v| v.is_finite())) else { return vec![] };
    let note = words(doc, dict, b"Contents");
    let rgb = color(&numbers(doc, dict, b"C"));
    let named = rgb.map_or(COLORS[0], color_of);
    let width = doc_dict(doc, dict, b"BS").and_then(|style| number(doc, style, b"W")).or_else(|| numbers(doc, dict, b"Border").get(2).copied()).unwrap_or(1.) as f32;
    let pairs = |values: Vec<f64>| values.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect::<Vec<Spot>>();
    let strokes = |paths: &[Vec<Spot>]| sheets.strokes(page, paths, width, rgb.unwrap_or_default(), &note);
    match kind {
        "Highlight" | "StrikeOut" | "Underline" | "Squiggly" => {
            let mut rects: Vec<[f64; 4]> = numbers(doc, dict, b"QuadPoints").as_chunks::<8>().0.iter().map(|q| {
                let (xs, ys) = ([q[0], q[2], q[4], q[6]], [q[1], q[3], q[5], q[7]]);
                let least = |all: [f64; 4]| all.into_iter().fold(f64::MAX, f64::min);
                let most = |all: [f64; 4]| all.into_iter().fold(f64::MIN, f64::max);
                [least(xs), least(ys), most(xs), most(ys)]
            }).collect();
            if rects.is_empty() { rects.push(rect) }
            let kind = if matches!(kind, "Highlight" | "StrikeOut") { Kind::Highlight } else { Kind::Underline };
            sheets.on_words(page, kind, &rects, "", &note, named).into_iter().collect()
        }
        "Text" | "Caret" => sheets.sticky(page, rect, &note).into_iter().collect(),
        "FreeText" => {
            // `1 0 0 rg /Helv 12 Tf`: the colour and the size its words are set in.
            let look = words(doc, dict, b"DA");
            let parts: Vec<&str> = look.split_whitespace().collect();
            let before = |operator: &str, count: usize| parts.iter().position(|part| *part == operator).filter(|at| *at >= count).map(|at| parts[at - count..at].iter().filter_map(|part| part.parse::<f64>().ok()).collect::<Vec<_>>());
            let ink = before("rg", 3).or_else(|| before("g", 1)).or_else(|| before("k", 4)).and_then(|values| color(&values)).map_or("black", ink_of);
            let size = before("Tf", 1).and_then(|size| size.first().copied()).filter(|size| *size > 0.).unwrap_or(crate::annotation::TEXT_SIZE as f64);
            let fill = match rgb { None => "none", Some(c) if c.iter().all(|v| *v > 0.97) => "white", Some(c) => match color_of(c) { "red" => "pink", other => other } };
            sheets.text(page, rect, &note, ink, fill, size as f32).into_iter().collect()
        }
        "Square" | "Circle" => {
            // The rectangle goes round the line it is drawn with, and round what else its look needs.
            let half = (width.clamp(0., 20.) / 2.) as f64;
            let out: [f64; 4] = numbers(doc, dict, b"RD").try_into().unwrap_or_default();
            let inner = [rect[0].min(rect[2]) + out[0] + half, rect[1].min(rect[3]) + out[3] + half, rect[0].max(rect[2]) - out[2] - half, rect[1].max(rect[3]) - out[1] - half];
            let rect = if inner[2] - inner[0] > 4. && inner[3] - inner[1] > 4. { inner } else { rect };
            sheets.frame(page, rect, &note, named).into_iter().collect()
        }
        "Ink" => strokes(&list(doc, dict, b"InkList").into_iter().map(|path| pairs(all_numbers(doc, path))).collect::<Vec<_>>()),
        "Line" => strokes(&[pairs(numbers(doc, dict, b"L"))]),
        _ => {
            let mut path = pairs(numbers(doc, dict, b"Vertices"));
            if kind == "Polygon" { path.extend(path.first().copied()) }
            strokes(&[path])
        }
    }
}

/// Take these annotations off a page, whether its list is its own or an object apart.
fn without(doc: &mut Document, page: ObjectId, gone: &HashSet<usize>) -> Option<()> {
    let left: Vec<Object> = annots(doc, page).into_iter().enumerate().filter(|(at, _)| !gone.contains(at)).map(|(_, one)| one.clone()).collect();
    let page = doc.get_dictionary_mut(page).ok()?;
    if left.is_empty() { page.remove(b"Annots"); } else { page.set("Annots", left) }
    Some(())
}

fn annots(doc: &Document, page: ObjectId) -> Vec<&Object> {
    doc.get_dictionary(page).map(|page| list(doc, page, b"Annots")).unwrap_or_default()
}

fn list<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Vec<&'a Object> {
    match dict.get(key).and_then(|value| doc.dereference(value)) { Ok((_, Object::Array(all))) => all.iter().collect(), _ => vec![] }
}

fn doc_dict<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    dict.get(key).and_then(|value| doc.dereference(value)).ok().and_then(|(_, value)| value.as_dict().ok())
}

fn as_number(doc: &Document, value: &Object) -> Option<f64> {
    match doc.dereference(value).ok()?.1 { Object::Integer(n) => Some(*n as f64), Object::Real(n) => Some(*n as f64), _ => None }
}

fn number(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<f64> { as_number(doc, dict.get(key).ok()?) }

fn numbers(doc: &Document, dict: &Dictionary, key: &[u8]) -> Vec<f64> {
    list(doc, dict, key).into_iter().filter_map(|value| as_number(doc, value)).collect()
}

fn all_numbers(doc: &Document, value: &Object) -> Vec<f64> {
    match doc.dereference(value) { Ok((_, Object::Array(all))) => all.iter().filter_map(|value| as_number(doc, value)).collect(), _ => vec![] }
}

fn name(doc: &Document, dict: &Dictionary, key: &[u8]) -> String {
    dict.get(key).and_then(|value| doc.dereference(value)).ok().and_then(|(_, value)| value.as_name().ok()).map(|name| String::from_utf8_lossy(name).to_string()).unwrap_or_default()
}

fn words(doc: &Document, dict: &Dictionary, key: &[u8]) -> String {
    let said = dict.get(key).and_then(|value| doc.dereference(value)).ok().and_then(|(_, value)| value.as_str().ok()).map(crate::pdflink::decode).unwrap_or_default();
    said.replace("\r\n", "\n").replace('\r', "\n").trim().to_string()
}

/// A colour of a PDF: one number is a grey, three are red, green and blue, four the inks of a printer.
fn color(values: &[f64]) -> Option<[f32; 3]> {
    let v: Vec<f32> = values.iter().map(|v| *v as f32).collect();
    match v[..] {
        [g] => Some([g; 3]),
        [r, g, b] => Some([r, g, b]),
        [c, m, y, k] => Some([(1. - c) * (1. - k), (1. - m) * (1. - k), (1. - y) * (1. - k)]),
        _ => None,
    }
}

/// The first of these that is a moment as a PDF writes one (`D:20261223101500+09'00'`), as moments are kept here; empty when none is.
fn moment(said: &[String]) -> String {
    said.iter().find_map(|said| {
        let said = said.trim().trim_start_matches("D:");
        let digits: String = said.chars().take_while(char::is_ascii_digit).take(14).collect();
        if digits.len() < 8 { return None }
        let full = format!("{digits}{}", &"00000101000000"[digits.len()..]);
        let zone = &said[digits.len()..];
        let hours: String = zone.chars().skip(1).filter(char::is_ascii_digit).collect();
        let zone = match zone.chars().next() { Some(sign @ ('+' | '-')) if hours.len() >= 2 => format!("{sign}{}:{}", &hours[..2], hours.get(2..4).unwrap_or("00")), _ => "+00:00".into() };
        crate::time::utc(&format!("{}-{}-{}T{}:{}:{}{zone}", &full[..4], &full[4..6], &full[6..8], &full[8..10], &full[10..12], &full[12..14]))
    }).unwrap_or_default()
}

impl Store {
    /// Put marks of another reader on a file. `made` and `changed` are when they were (empty: now). Those written, by id
    /// and by the moment they were last changed: one that says another moment later was changed here. One that lies on the
    /// file already, the same in the same place, is not written a second time and not among them.
    pub fn put_drafts(&mut self, paper: &str, resource: &str, drafts: &[Draft], made: &str, changed: &str) -> Result<BTreeMap<String, String>> {
        let mut out = BTreeMap::new();
        let here = self.pdf_annotations(paper, resource)?;
        let made = if made.is_empty() { crate::time::now_iso() } else { made.to_string() };
        let changed = if changed.is_empty() { made.clone() } else { changed.to_string() };
        for draft in drafts {
            let Some(kind) = draft.kind else { continue };
            let near = |mark: &Annotation| mark.boxes.len() == draft.boxes.len() && mark.boxes.iter().zip(&draft.boxes).all(|(a, b)| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.5));
            if here.iter().any(|mark| mark.kind == kind && mark.page == draft.page && mark.note == draft.note && near(mark)) { continue }
            let picture = if kind == Kind::Picture { self.keep_picture(&draft.picture)? } else { String::new() };
            let mark = Annotation {
                id: new_id("A"), paper_id: paper.into(), resource_id: resource.into(), page: draft.page, kind, quote: draft.quote.trim().into(), boxes: draft.boxes.clone(),
                note: draft.note.clone(), color: draft.color.clone(), style: draft.style.clone(), picture, place: None, created_at: made.clone(), updated_at: changed.clone(),
            };
            self.restore_pdf_annotation(&mark)?;
            out.insert(mark.id, mark.updated_at);
        }
        Ok(out)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 「Roots grow toward water.」 at 72 720 of a page that is `page` besides (`/Rotate 90`), with these annotations,
    /// objects from number 6 on.
    pub(crate) fn sheet(page: &str, annots: &[&str]) -> Vec<u8> {
        let content = "BT /F1 12 Tf 72 720 Td (Roots grow toward water.) Tj ET";
        let list = if annots.is_empty() { String::new() } else { format!("/Annots [{}]", (0..annots.len()).map(|n| format!("{} 0 R", n + 6)).collect::<Vec<_>>().join(" ")) };
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(), "<< /Type /Pages /Kids [4 0 R] /Count 1 >>".into(), "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {page} /Resources << /Font << /F1 3 0 R >> >> /Contents 5 0 R {list} >>"), format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        objects.extend(annots.iter().map(|one| format!("<< /Type /Annot {one} >>")));
        crate::fulltext::pdf_of(&objects)
    }

    /// The quad of 「Roots」 of `sheet`.
    pub(crate) const ROOTS: &str = "/Rect [72 717 104.6 731] /QuadPoints [72 731 104.6 731 72 717 104.6 717]";

    fn left(bytes: &[u8]) -> Vec<String> {
        let doc = Document::load_mem(bytes).unwrap();
        let page = *doc.get_pages().values().next().unwrap();
        annots(&doc, page).into_iter().map(|one| name(&doc, doc.dereference(one).unwrap().1.as_dict().unwrap(), b"Subtype")).collect()
    }

    fn all(lifted: &Lifted) -> Vec<&Draft> { lifted.marks.iter().flat_map(|(_, _, drafts)| drafts).collect() }

    fn close(a: &[f32; 4], b: &[f32; 4]) -> bool { a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.1) }

    #[test]
    fn what_is_written_out_comes_back_as_it_was() {
        let mark = |kind: Kind, rect: [f32; 4], color: &str| Annotation {
            id: format!("A-{}-{color}", kind.key()), paper_id: "P".into(), resource_id: "R".into(), page: 1, kind, quote: if kind.shape() { String::new() } else { "Roots".into() }, boxes: vec![rect], note: "看 α".into(), color: color.into(),
            style: (kind == Kind::Text).then(|| TextStyle { fill: "none".into(), ink: "red".into(), size: 12., ..TextStyle::default() }), picture: String::new(), place: None, created_at: "2026-11-20T08:30:00.000Z".into(), updated_at: "2026-11-24T10:05:09.000Z".into(),
        };
        for page in ["", "/Rotate 90", "/Rotate 180", "/Rotate 270", "/CropBox [30 25 575 766]", "/Rotate 90 /CropBox [30 25 575 766]"] {
            let clean = sheet(page, &[]);
            let sheets = Sheets::read(clean.clone()).unwrap();
            let roots = sheets.around(0, &[(72., 717.), (104.6, 731.)]).unwrap();
            let mut marks: Vec<Annotation> = COLORS.iter().map(|color| mark(Kind::Highlight, roots, color)).collect();
            marks.extend([mark(Kind::Underline, roots, ""), mark(Kind::Note, [90., 200., 90., 200.], ""), mark(Kind::Box, [40., 300., 140., 340.], "green"), mark(Kind::Text, [40., 400., 180., 440.], "")]);
            let written = crate::annotpdf::marked(&clean, &marks).unwrap();
            assert_eq!(written.written, marks.len());
            let lifted = lifted(&written.bytes).unwrap();
            let back = all(&lifted);
            assert_eq!(back.len(), marks.len(), "{page}");
            for (mark, draft) in marks.iter().zip(back) {
                assert_eq!((draft.kind, draft.quote.as_str(), draft.note.as_str(), draft.color.as_str()), (Some(mark.kind), mark.quote.as_str(), "看 α", mark.color.as_str()), "{page} {}", mark.id);
                assert!(close(&draft.boxes[0], &mark.boxes[0]), "{page} {}: {:?} {:?}", mark.id, draft.boxes, mark.boxes);
            }
            assert_eq!(lifted.marks[0].1, "2026-11-20T08:30:00.000Z");
            // Clean, and once clean there is nothing more to take.
            assert!(left(&lifted.bytes).is_empty() && super::lifted(&lifted.bytes).is_none());
            assert_eq!(pdftext::pages(lifted.bytes.clone()), pdftext::pages(clean));
        }
    }

    #[test]
    fn only_what_a_person_made_is_taken_out() {
        let file = sheet("", &[
            &format!("/Subtype /Highlight {ROOTS} /C [0.37 0.7 0.21] /Contents (Roots) /NM (one) /Popup 7 0 R"),
            "/Subtype /Popup /Rect [300 700 400 760] /Parent 6 0 R",
            "/Subtype /Text /Rect [72 717 90 735] /IRT 6 0 R /Contents (Agreed)",
            "/Subtype /Text /Rect [72 717 90 735] /IRT 6 0 R /StateModel (Review) /State (Accepted) /Contents (Accepted set by A)",
            "/Subtype /Link /Rect [72 600 90 610] /A << /S /URI /URI (https://example.org) >>",
            "/Subtype /Stamp /Rect [72 500 90 510]",
            "/Subtype /Text /Rect [72 400 90 418] /F 2 /Contents (Hidden)",
            &format!("/Subtype /StrikeOut {ROOTS} /C [1 0 0] /Contents (cut?)"),
            "/Subtype /Ink /Rect [100 100 160 140] /C [0 0 1] /BS << /W 2 >> /InkList [[100 100 130 140 160 100]] /Contents (peak)",
            "/Subtype /Circle /Rect [200 100 260 140] /C [0 0 1] /Contents (here)",
        ]);
        let lifted = lifted(&file).unwrap();
        assert_eq!(left(&lifted.bytes), ["Link", "Stamp", "Text"]);
        let marks = all(&lifted);
        let said: Vec<_> = marks.iter().map(|m| (m.kind.unwrap(), m.quote.as_str(), m.note.as_str(), m.color.as_str())).collect();
        // The words themselves as the comment are no comment; an answer is, and a state is not.
        assert_eq!(said, [(Kind::Highlight, "Roots", "Agreed", "green"), (Kind::Highlight, "Roots", "cut?", "red"), (Kind::Picture, "", "", ""), (Kind::Note, "", "peak", ""), (Kind::Box, "", "here", "blue")]);
        let ink = image::load_from_memory(&marks[2].picture).unwrap().to_rgba8();
        // On the stroke it is blue, beside it clear; the picture stands where the stroke was.
        let at = |x: f32, y: f32| ink.get_pixel(((x - marks[2].boxes[0][0]) * FINE) as u32, ((y - marks[2].boxes[0][1]) * FINE) as u32).0;
        assert_eq!((at(115., 672.), at(130., 690.)[3]), ([0, 0, 255, 255], 0));
        assert_eq!(lifted.marks[0].0, super::lifted(&file).unwrap().marks[0].0);
    }

    #[test]
    fn a_file_is_left_alone_when_it_must_be() {
        let marked = sheet("", &[&format!("/Subtype /Highlight {ROOTS}")]);
        assert!(lifted(&marked).is_some());
        assert!(lifted(&sheet("", &["/Subtype /Link /Rect [72 600 90 610]"])).is_none());
        assert!(lifted(&crate::shrink::tests::locked(&marked, "")).is_none());
        assert!(lifted(b"%PDF-1.4 not really").is_none() && lifted(b"").is_none());
        // On a page without words, as a scan is, a highlight is a box.
        let blank = sheet("", &["/Subtype /Highlight /Rect [72 300 172 320] /QuadPoints [72 320 172 320 72 300 172 300] /C [1 1 0] /Contents (see)"]);
        let boxed = lifted(&blank).unwrap();
        assert_eq!((all(&boxed)[0].kind, all(&boxed)[0].note.as_str(), all(&boxed)[0].boxes[0]), (Some(Kind::Box), "see", [72., 472., 172., 492.]));
    }

    #[test]
    fn the_words_of_a_line_are_one_box() {
        // Two words of a line and one of the next, a quad each: upright, and on a page shown on its side.
        let quad = |x0: i32, y0: i32, x1: i32| format!("{x0} {} {x1} {} {x0} {y0} {x1} {y0}", y0 + 12, y0 + 12);
        for page in ["", "/Rotate 90", "/Rotate 180", "/Rotate 270"] {
            let file = sheet(page, &[&format!("/Subtype /Highlight /Rect [72 703 130 731] /QuadPoints [{} {} {}]", quad(72, 719, 104), quad(107, 719, 130), quad(72, 705, 104))]);
            let boxes = all(&lifted(&file).unwrap())[0].boxes.clone();
            assert_eq!(boxes.len(), 2, "{page}: {boxes:?}");
            let sheets = Sheets::read(file).unwrap();
            assert!(close(&boxes[0], &sheets.around(0, &[(72., 719.), (130., 731.)]).unwrap()), "{page}: {boxes:?}");
        }
    }

    #[test]
    fn colours_and_moments_are_read_as_ours() {
        // Zotero's palette, then what other readers draw with.
        for (theirs, ours) in [("#ffd400", "yellow"), ("#ff6666", "red"), ("#5fb236", "green"), ("#2ea8e5", "blue"), ("#a28ae5", "purple"), ("#e56eee", "pink"), ("#f19837", "orange"), ("#aaaaaa", "blue"), ("#ffff00", "yellow"), ("#00ff00", "green"), ("#ff0000", "red"), ("#0000ff", "blue"), ("#fb5b89", "pink")] {
            assert_eq!(color_of(hex(theirs).unwrap()), ours, "{theirs}");
        }
        assert_eq!((ink_of([0.; 3]), ink_of(hex("#aaaaaa").unwrap()), ink_of(hex("#ffd400").unwrap()), ink_of(hex("#ff6666").unwrap())), ("black", "gray", "orange", "red"));
        assert!(hex("ffd400").is_none() && hex("#ffd4é").is_none());
        let at = |said: &str| moment(&[said.to_string()]);
        assert_eq!((at("D:20261223101500+08'00'").as_str(), at("D:20261223101500Z").as_str(), at("20261223").as_str(), at("yesterday").as_str()), ("2026-12-23T02:15:00.000Z", "2026-12-23T10:15:00.000Z", "2026-12-23T00:00:00.000Z", ""));
    }
}
