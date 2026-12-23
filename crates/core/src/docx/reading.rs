//! A Word file read to be read, as an EPUB is (`flowing`): its headings, lists with the numbers Word shows, tables,
//! pictures, formulas, links and notes, in order, as pieces (`epub::Piece`). `read` is another thing: the paragraphs a
//! manuscript is made of, and what is needed to write them back. Here nothing is written back, so what a manuscript
//! has to leave alone (a table, the words in a text box) is read too.
//!
//! The text is the one Word shows with every revision accepted. What it cannot show is said where it stands: a chart is
//! a picture without bytes, and an equation of the old editor (an object with a drawing of its own) is `［公式］`.

use super::*;
use crate::epub::{Book, Kind, Piece, Reader, outside, trimmed};
use crate::markdown::{Marks, Rich};
use crate::model::Paper;
use crate::structure::is_cjk;

pub fn book(bytes: &[u8]) -> Result<Book> {
    let zip = Zip::read(bytes)?;
    let main = zip.main()?;
    let xml = zip.text(&main)?;
    let body = tag_at(&xml, "w:body").map(|at| inside(&xml[at..element_end(&xml, at)])).ok_or_else(|| anyhow!("读不懂这个 Word 文件的正文。"))?;
    let rels = zip.text(&rels_of(&main))?;
    let part = |kind: &str| -> Result<String> { zip.text(&relationships(&rels).into_iter().find(|(known, _)| known.ends_with(&format!("/{kind}"))).map(|(_, target)| beside(&main, &target)).unwrap_or_else(|| beside(&main, &format!("{kind}.xml")))) };
    let styles = styles_of(&zip, &main)?;
    let numbers = Numbers::read(&part("numbering")?, &part("styles")?);
    let mut walk = Walk { main: &main, rels, styles: &styles, numbers, read: Reader::web(), notes: vec![], title: String::new(), cell: None, boxed: false, chinese: xml.chars().any(is_cjk) };
    walk.blocks(body);
    walk.noted(&notes_parts(&zip, &main)?, &zip)?;
    let Walk { read, title, .. } = walk;
    let mut record = Paper { title: title.split_whitespace().collect::<Vec<_>>().join(" "), ..Default::default() };
    if record.title.is_empty() { record.title = crate::flowing::title(&read.pieces) }
    Ok(crate::flowing::bound(record, read, zip))
}

/// Where the first element of this name opens.
fn tag_at(xml: &str, name: &str) -> Option<usize> {
    let open = format!("<{name}");
    xml.match_indices(&open).map(|(at, _)| at).find(|at| xml[at + open.len()..].starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>'))
}

/// Every element of this name that stands in no other of its name.
fn each<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let (mut out, mut at) = (vec![], 0);
    while let Some(found) = tag_at(&xml[at..], name) {
        let start = at + found;
        at = element_end(xml, start).max(start + 1);
        out.push(&xml[start..at]);
    }
    out
}

// ---- the numbers of lists and headings

#[derive(Default)]
struct Level {
    start: u32,
    format: String,
    text: String,
    /// The paragraph style that has this level.
    style: String,
}

#[derive(Default)]
struct Numbers {
    /// By the id of an abstract numbering: its levels, and how far each has counted.
    kinds: BTreeMap<String, (Vec<Level>, Vec<Option<u32>>)>,
    /// A list (`w:numId`): the numbering it is of, and the levels it begins anew, until it has.
    lists: BTreeMap<String, (String, Vec<(usize, u32)>)>,
    /// A paragraph style: the list and the level it gives, and the style it is based on.
    styles: BTreeMap<String, (Option<String>, Option<usize>, String)>,
}

impl Numbers {
    fn read(xml: &str, styles: &str) -> Numbers {
        let mut out = Numbers::default();
        for kind in each(xml, "w:abstractNum") {
            let Some(id) = attr(open_tag(kind), "w:abstractNumId") else { continue };
            let levels: Vec<Level> = each(kind, "w:lvl").into_iter().map(|level| Level { start: val_of(level, "w:start").and_then(|n| n.parse().ok()).unwrap_or(1), format: val_of(level, "w:numFmt").unwrap_or_default(), text: val_of(level, "w:lvlText").unwrap_or_default(), style: val_of(level, "w:pStyle").unwrap_or_default() }).collect();
            let count = levels.len();
            out.kinds.insert(id, (levels, vec![None; count]));
        }
        for list in each(xml, "w:num") {
            let (Some(id), Some(kind)) = (attr(open_tag(list), "w:numId"), val_of(list, "w:abstractNumId")) else { continue };
            let anew = each(list, "w:lvlOverride").into_iter().filter_map(|level| Some((attr(open_tag(level), "w:ilvl")?.parse().ok()?, val_of(level, "w:startOverride")?.parse().ok()?))).collect();
            out.lists.insert(id, (kind, anew));
        }
        for style in each(styles, "w:style") {
            let Some(id) = attr(open_tag(style), "w:styleId") else { continue };
            out.styles.insert(id, (val_of(style, "w:numId"), val_of(style, "w:ilvl").and_then(|n| n.parse().ok()), val_of(style, "w:basedOn").unwrap_or_default()));
        }
        out
    }

    /// What stands before a paragraph, as its own properties or its style say: the mark, and how deep it is.
    fn mark(&mut self, ppr: &str, style: &str) -> Option<(String, usize)> {
        let (mut list, mut level) = (val_of(ppr, "w:numId"), val_of(ppr, "w:ilvl").and_then(|n| n.parse::<usize>().ok()));
        let mut at = style;
        for _ in 0..12 {
            if list.is_some() { break }
            let Some((id, depth, based)) = self.styles.get(at) else { break };
            list = id.clone();
            if level.is_none() { level = *depth }
            at = based;
        }
        let (kind, anew) = self.lists.get_mut(&list?)?;
        let (levels, counts) = self.kinds.get_mut(kind)?;
        let level = level.or_else(|| levels.iter().position(|level| level.style == style && !style.is_empty())).unwrap_or(0);
        let this = levels.get(level)?;
        for (at, start) in std::mem::take(anew) { if let Some(count) = counts.get_mut(at) { *count = start.checked_sub(1) } }
        counts[level] = Some(counts[level].map_or(this.start, |n| n + 1));
        for deeper in &mut counts[level + 1..] { *deeper = None }
        if this.format == "bullet" { return Some(("•".into(), level)) }
        let mut said = String::new();
        let mut chars = this.text.chars();
        while let Some(c) = chars.next() {
            let of = if c == '%' { chars.next().and_then(|n| n.to_digit(10)).and_then(|n| (n as usize).checked_sub(1)) } else { None };
            match of.and_then(|n| Some((levels.get(n)?, counts.get(n)?))) {
                Some((level, count)) => said.push_str(&numeral(count.unwrap_or(level.start), &level.format)),
                None => said.push(c),
            }
        }
        Some((said.trim().to_string(), level))
    }
}

/// A number as a list writes it.
fn numeral(n: u32, format: &str) -> String {
    let letters = |first: u8| { let n = n.max(1) - 1; ((first + (n % 26) as u8) as char).to_string().repeat(n as usize / 26 + 1) };
    let roman = || {
        let mut left = n;
        [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")].iter().fold(String::new(), |mut out, (value, said)| { while left >= *value { out.push_str(said); left -= value } out })
    };
    match format {
        "none" => String::new(),
        "lowerLetter" => letters(b'a'),
        "upperLetter" => letters(b'A'),
        "lowerRoman" => roman(),
        "upperRoman" => roman().to_uppercase(),
        "decimalZero" => format!("{n:02}"),
        "chineseCounting" | "chineseCountingThousand" | "ideographDigital" | "japaneseCounting" | "taiwaneseCountingThousand" if (1..100).contains(&n) => {
            let digit = |n: u32| ["", "一", "二", "三", "四", "五", "六", "七", "八", "九"][n as usize];
            match (n / 10, n % 10) { (0, one) => digit(one).into(), (1, one) => format!("十{}", digit(one)), (ten, one) => format!("{}十{}", digit(ten), digit(one)) }
        }
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" if (1..=20).contains(&n) => char::from_u32(0x2460 + n - 1).map(String::from).unwrap_or_default(),
        _ => n.to_string(),
    }
}

// ---- the document gone through

struct Walk<'a> {
    main: &'a str,
    /// The relationships of the part being read.
    rels: String,
    styles: &'a Styles,
    numbers: Numbers,
    read: Reader,
    /// The notes referred to, in order: which part (0 footnotes, 1 endnotes) and the id there.
    notes: Vec<(usize, String)>,
    title: String,
    /// In a cell of a table: the piece the table will be, for what leads into it.
    cell: Option<usize>,
    /// In a text box, whose pictures were read with the drawing it is of.
    boxed: bool,
    chinese: bool,
}

/// What a paragraph's items come to.
#[derive(Default)]
struct Found<'a> {
    text: Rich,
    /// The formulas, with where each stands in the text.
    math: Vec<(String, Range<usize>)>,
    pictures: Vec<Kind>,
    boxes: Vec<&'a str>,
}

impl Walk<'_> {
    fn blocks(&mut self, xml: &str) {
        for (name, piece) in children(xml) {
            match name {
                "w:p" => self.para(&Para::parse(piece)),
                "w:tbl" => self.table(piece),
                "w:sdt" => if let Some((opened, closed)) = sdt_blocks(piece) { self.blocks(&piece[opened..closed]) },
                "w:customXml" | "w:ins" | "w:moveTo" => self.blocks(inside(piece)),
                _ => {}
            }
        }
    }

    fn push(&mut self, kind: Kind, text: Rich, indent: usize) {
        self.read.pieces.push(Piece { kind, text, indent, quote: self.boxed });
    }

    fn para(&mut self, para: &Para) {
        let style = para.style();
        if self.styles.named(&style, "toc") || self.styles.named(&style, "table of figures") { return }
        let mut found = Found::default();
        self.items(&para.items, None, &mut found);
        let Found { text, math, pictures, boxes } = found;
        let mark = self.numbers.mark(&para.ppr, &style).filter(|_| !text.text.trim().is_empty());
        // Nothing but formulas: each stands alone.
        let alone = !math.is_empty() && { let mut at = 0; math.iter().all(|(_, range)| { let blank = text.text[at..range.start].trim().is_empty(); at = range.end; blank }) && text.text[at..].trim().is_empty() };
        let text = trimmed(text);
        if alone {
            for (tex, _) in math { self.push(Kind::Math(tex), Rich::default(), 0) }
        } else if !text.text.is_empty() {
            let titled = self.styles.named(&style, "title");
            let level = para.outline().or_else(|| self.styles.level(&style));
            if titled {
                if !self.title.is_empty() { self.title.push(' ') }
                self.title.push_str(&text.text);
                self.push(Kind::Heading(1), text, 0);
            } else if let Some(level) = level {
                let mut whole = Rich::default();
                if let Some((mark, _)) = mark.filter(|(mark, _)| !mark.is_empty() && mark != "•") { whole.push(&format!("{mark} "), Marks::default()) }
                for (range, marks) in text.spans() { whole.push(&text.text[range], marks.clone()) }
                self.push(Kind::Heading(level.min(6)), whole, 0);
            } else if let Some((mark, level)) = mark {
                self.push(Kind::Item(mark), text, level + 1);
            } else {
                let quote = ["quote", "intense quote"].iter().any(|name| self.styles.named(&style, name));
                self.push(Kind::Text, text, 0);
                if quote && let Some(last) = self.read.pieces.last_mut() { last.quote = true }
            }
        }
        for picture in pictures { self.push(picture, Rich::default(), 0) }
        for words in boxes {
            let was = std::mem::replace(&mut self.boxed, true);
            self.blocks(words);
            self.boxed = was;
        }
    }

    fn items<'x>(&mut self, items: &'x [Item], link: Option<&str>, found: &mut Found<'x>) {
        for item in items {
            match item {
                Item::Raw(xml) => self.raw(xml, link, found),
                Item::Wrap { open, items, .. } => {
                    let to = open.starts_with("<w:hyperlink").then(|| attr(open, "r:id").and_then(|id| leads_to(&self.rels, &id)).filter(|to| outside(to)).or_else(|| attr(open, "w:anchor").map(|name| format!("#{name}")))).flatten();
                    self.items(items, to.as_deref().or(link), found);
                }
                Item::Run(run) => {
                    let set = Set::of(&run.rpr);
                    let marks = Marks { bold: set.bold, italic: set.italic, strike: set.struck, underline: set.underline && link.is_none(), sup: set.raised, sub: set.lowered, link: link.map(str::to_string), ..Default::default() };
                    for part in &run.parts {
                        match part {
                            Part::Text(text) => found.text.push(text, marks.clone()),
                            Part::Shown(xml, _) if xml.starts_with("<w:br") || xml.starts_with("<w:cr") => found.text.push(if attr(open_tag(xml), "w:type").is_none_or(|kind| kind == "textWrapping") { "\n" } else { " " }, Marks::default()),
                            Part::Shown(_, shown) => found.text.push(shown, marks.clone()),
                            Part::Raw(xml) => self.raw(xml, link, found),
                        }
                    }
                }
            }
        }
    }

    fn raw<'x>(&mut self, xml: &'x str, link: Option<&str>, found: &mut Found<'x>) {
        if xml.starts_with("<w:bookmarkStart") {
            if let Some(name) = attr(open_tag(xml), "w:name") { let at = self.cell.unwrap_or(self.read.pieces.len()); self.read.places.entry(format!("#{name}")).or_insert(at); }
            return;
        }
        if let Some(part) = note_reference(xml) {
            // A mark of the person's own (`*`) follows the reference as words.
            let own = attr(open_tag(xml), "w:customMarkFollows").is_some_and(|on| on != "0");
            let Some(id) = attr(open_tag(xml), "w:id") else { return };
            self.notes.push((part, id));
            if !own { let n = self.notes.len(); found.text.push(&n.to_string(), Marks { sup: true, link: Some(format!("#note {n}")), ..Default::default() }) }
            return;
        }
        if xml.starts_with("<m:oMath") {
            for one in each(xml, "m:oMath") {
                let tex = tex_of(inside(one));
                if tex.trim().is_empty() { continue }
                let from = found.text.text.len();
                found.text.push(&crate::math::linear(&tex), Marks { math: true, link: link.map(str::to_string), ..Default::default() });
                found.math.push((tex.trim().to_string(), from..found.text.text.len()));
            }
            return;
        }
        if xml.starts_with("<w:object") {
            let formula = tag_of(xml, "o:OLEObject").and_then(|tag| attr(tag, "ProgID")).is_some_and(|program| program.starts_with("Equation"));
            if formula { found.text.push(if self.chinese { "［公式］" } else { "[equation]" }, Marks::default()); return }
        }
        if !is_content(xml) { return }
        // The same drawing written for older programs comes after the one for newer ones.
        let newer = xml.find("<mc:Fallback").map_or(xml, |at| &xml[..at]);
        if !self.boxed {
            let mut shown = self.drawn(newer);
            if shown.is_empty() && newer.len() < xml.len() { shown = self.drawn(xml) }
            // A sign in a line of words has no place of its own under it (`SIGN_HEIGHT`).
            let sign = one_picture(newer).is_some_and(|(_, floats, height, _)| !floats && (1..SIGN_HEIGHT).contains(&height));
            if sign && !found.text.text.trim().is_empty() { found.text.push(if self.chinese { "［图］" } else { "[image]" }, Marks::default()) } else { found.pictures.extend(shown) }
        }
        if let Some(at) = tag_at(newer, "w:txbxContent") { found.boxes.push(inside(&newer[at..element_end(newer, at)])) }
    }

    /// The pictures of a drawing: those the file has, or the drawing itself without bytes when it is a chart.
    fn drawn(&self, xml: &str) -> Vec<Kind> {
        let alt = tag_of(xml, "wp:docPr").and_then(|tag| attr(tag, "descr").or_else(|| attr(tag, "title"))).unwrap_or_default();
        let named = |element: &str, key: &str| -> Vec<Kind> {
            each(xml, element).into_iter().filter_map(|tag| related(&self.rels, &attr(open_tag(tag), key)?)).map(|target| Kind::Picture { file: beside(self.main, &target), alt: alt.clone() }).collect()
        };
        let mut found = named("a:blip", "r:embed");
        if found.is_empty() { found = named("v:imagedata", "r:id") }
        if found.is_empty() && (xml.contains("<c:chart") || xml.contains("<dgm:relIds")) { found.push(Kind::Picture { file: String::new(), alt }) }
        found
    }

    fn table(&mut self, xml: &str) {
        // The rows of a table and the cells of a row may stand in a content control or in another's insertion.
        fn of<'a>(xml: &'a str, name: &str, out: &mut Vec<&'a str>) {
            for (this, piece) in children(xml) {
                if this == name { out.push(piece) } else if matches!(this, "w:sdt" | "w:sdtContent" | "w:ins" | "w:customXml") { of(inside(piece), name, out) }
            }
        }
        let mut written = vec![];
        of(inside(xml), "w:tr", &mut written);
        let (mut rows, mut head, mut pictures): (Vec<Vec<Rich>>, usize, Vec<Kind>) = (vec![], 0, vec![]);
        let mut formula: Option<String> = None;
        for (n, row) in written.iter().enumerate() {
            let inner = inside(row);
            let props = children(inner).into_iter().find(|(name, _)| *name == "w:trPr").map_or("", |(_, piece)| piece);
            if props.contains("<w:del ") { continue }
            if head == n && switched_on(props, "w:tblHeader") { head += 1 }
            let mut cells = vec![];
            of(inner, "w:tc", &mut cells);
            let mut out = vec![];
            for cell in cells {
                let props = children(inside(cell)).into_iter().find(|(name, _)| *name == "w:tcPr").map_or("", |(_, piece)| piece);
                let goes_on = tag_of(props, "w:vMerge").is_some_and(|tag| attr(tag, "w:val").as_deref() != Some("restart"));
                let mut said = Rich::default();
                if !goes_on {
                    let (outer, at) = (std::mem::take(&mut self.read.pieces), self.cell);
                    self.cell = Some(at.unwrap_or(outer.len()));
                    self.blocks(inside(cell));
                    self.cell = at;
                    for piece in std::mem::replace(&mut self.read.pieces, outer) {
                        if let Kind::Math(tex) = &piece.kind && written.len() == 1 { formula = Some(tex.clone()) }
                        if let Kind::Picture { .. } = piece.kind { pictures.push(piece.kind); continue }
                        if !said.text.is_empty() { said.push("\n", Marks::default()) }
                        if matches!(piece.kind, Kind::Text | Kind::Heading(_)) { for (range, marks) in piece.text.spans() { said.push(&piece.text.text[range], marks.clone()) } } else { said.push(&piece.words(), Marks::default()) }
                    }
                }
                out.push(said);
                let wide = val_of(props, "w:gridSpan").and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).min(64);
                for _ in 1..wide { out.push(Rich::default()) }
            }
            rows.push(out);
        }
        // A row that only sets a formula in the middle and its number at the end.
        if let Some(tex) = formula {
            let beside: Vec<&str> = rows.iter().flatten().map(|cell| cell.text.trim()).filter(|said| !said.is_empty() && *said != crate::math::linear(&tex)).collect();
            if beside.iter().map(|said| said.chars().count()).sum::<usize>() <= 12 {
                let number = beside.join(" ");
                return self.push(Kind::Math(if number.is_empty() { tex } else { format!("{tex} \\qquad \\text{{{number}}}") }), Rich::default(), 0);
            }
        }
        if rows.iter().flatten().any(|cell| !cell.text.trim().is_empty()) {
            let head = if head > 0 { head } else { usize::from(rows.len() > 1) };
            self.read.table(rows, head);
        }
        for picture in pictures { self.push(picture, Rich::default(), 0) }
    }

    /// The notes after the text, in the order they are referred to; each reference leads to its own.
    fn noted(&mut self, parts: &[(String, String); 2], zip: &Zip) -> Result<()> {
        let notes = std::mem::take(&mut self.notes);
        if notes.is_empty() { return Ok(()) }
        self.push(Kind::Rule, Rich::default(), 0);
        let held = [notes_in(&parts[0].1, "w:footnote"), notes_in(&parts[1].1, "w:endnote")];
        for (n, (part, id)) in notes.into_iter().enumerate() {
            let Some((_, range)) = held[part].iter().find(|(known, _)| *known == id) else { continue };
            self.rels = zip.text(&rels_of(&parts[part].0))?;
            let first = self.read.pieces.len();
            self.read.places.insert(format!("#note {}", n + 1), first);
            self.blocks(inside(&parts[part].1[range.clone()]));
            for (at, piece) in self.read.pieces[first..].iter_mut().enumerate() {
                if piece.kind == Kind::Text { (piece.kind, piece.indent) = (Kind::Item(if at == 0 { format!("{}.", n + 1) } else { String::new() }), 1) }
            }
        }
        Ok(())
    }
}

/// Where a relationship leads, out of the file too.
fn leads_to(rels: &str, id: &str) -> Option<String> {
    each(rels, "Relationship").into_iter().map(open_tag).find(|tag| attr(tag, "Id").as_deref() == Some(id)).and_then(|tag| attr(tag, "Target"))
}

// ---- formulas

/// Word's own formula (`m:oMath`'s content) as TeX. What is not known here is the words in it.
fn tex_of(xml: &str) -> String {
    children(xml).into_iter().map(|(name, piece)| tex(name, piece)).collect()
}

fn tex(name: &str, xml: &str) -> String {
    let parts = children(inside(xml));
    let part = |name: &str| parts.iter().find(|(known, _)| *known == name).map(|(_, piece)| tex_of(inside(piece))).unwrap_or_default();
    // A property of the element, as `m:chr` of its `m:naryPr`; none when it is not said, for what Word takes then.
    let said = |key: &str| parts.iter().find(|(known, _)| known.ends_with("Pr")).and_then(|(_, props)| tag_of(props, key)).map(|tag| attr(tag, "m:val").unwrap_or_default());
    let fence = |c: String| match c.as_str() { "" => ".".to_string(), "{" | "}" => format!("\\{c}"), "‖" => "\\|".into(), "⟨" => "\\langle ".into(), "⟩" => "\\rangle ".into(), _ => c };
    match name {
        "m:r" => {
            let words: String = parts.iter().filter(|(known, _)| *known == "m:t").map(|(_, piece)| unescape(inside(piece))).collect();
            let plain = parts.iter().find(|(known, _)| *known == "m:rPr").is_some_and(|(_, props)| props.contains("<m:nor"));
            let upright = parts.iter().find(|(known, _)| *known == "m:rPr").and_then(|(_, props)| tag_of(props, "m:sty")).and_then(|tag| attr(tag, "m:val")).as_deref() == Some("p");
            let out = words.chars().fold(String::new(), |mut out, c| { if matches!(c, '{' | '}' | '%' | '#' | '&' | '_' | '$') { out.push('\\') } out.push(c); out });
            if plain { format!("\\text{{{out}}}") } else if upright && words.chars().count() > 1 && words.chars().all(char::is_alphabetic) { format!("\\mathrm{{{out}}}") } else { out }
        }
        "m:f" => if said("m:type").as_deref() == Some("lin") { format!("{}/{}", part("m:num"), part("m:den")) } else { format!("\\frac{{{}}}{{{}}}", part("m:num"), part("m:den")) },
        "m:sSup" => format!("{{{}}}^{{{}}}", part("m:e"), part("m:sup")),
        "m:sSub" => format!("{{{}}}_{{{}}}", part("m:e"), part("m:sub")),
        "m:sSubSup" => format!("{{{}}}_{{{}}}^{{{}}}", part("m:e"), part("m:sub"), part("m:sup")),
        "m:sPre" => format!("{{}}_{{{}}}^{{{}}}{{{}}}", part("m:sub"), part("m:sup"), part("m:e")),
        "m:rad" => { let degree = part("m:deg"); if degree.trim().is_empty() { format!("\\sqrt{{{}}}", part("m:e")) } else { format!("\\sqrt[{degree}]{{{}}}", part("m:e")) } }
        "m:nary" => {
            let sign = said("m:chr").unwrap_or_else(|| "∫".into());
            let sign = [("∑", "\\sum"), ("∏", "\\prod"), ("∫", "\\int"), ("∬", "\\iint"), ("∮", "\\oint"), ("⋃", "\\bigcup"), ("⋂", "\\bigcap")].iter().find(|(known, _)| *known == sign).map_or(sign.clone(), |(_, tex)| tex.to_string());
            let limits: String = [("_", part("m:sub")), ("^", part("m:sup"))].into_iter().filter(|(_, limit)| !limit.trim().is_empty()).map(|(side, limit)| format!("{side}{{{limit}}}")).collect();
            format!("{sign}{limits} {}", part("m:e"))
        }
        "m:d" => {
            let (open, close) = (fence(said("m:begChr").unwrap_or_else(|| "(".into())), fence(said("m:endChr").unwrap_or_else(|| ")".into())));
            let within: Vec<String> = parts.iter().filter(|(known, _)| *known == "m:e").map(|(_, piece)| tex_of(inside(piece))).collect();
            format!("\\left{open}{}\\right{close}", within.join(&said("m:sepChr").filter(|c| !c.is_empty()).unwrap_or_else(|| "|".into())))
        }
        "m:func" => format!("{} {}", part("m:fName"), part("m:e")),
        "m:acc" => {
            let sign = match said("m:chr").as_deref() { Some("\u{303}" | "~") => "\\tilde", Some("\u{304}" | "\u{305}" | "¯") => "\\bar", Some("\u{20d7}" | "→") => "\\vec", Some("\u{307}" | "˙") => "\\dot", Some("\u{308}" | "¨") => "\\ddot", _ => "\\hat" };
            format!("{sign}{{{}}}", part("m:e"))
        }
        "m:bar" => format!("{}{{{}}}", if said("m:pos").as_deref() == Some("top") { "\\overline" } else { "\\underline" }, part("m:e")),
        "m:limLow" => format!("\\underset{{{}}}{{{}}}", part("m:lim"), part("m:e")),
        "m:limUpp" => format!("\\overset{{{}}}{{{}}}", part("m:lim"), part("m:e")),
        "m:m" | "m:eqArr" => {
            let cells = |row: &str| children(inside(row)).into_iter().filter(|(known, _)| *known == "m:e").map(|(_, piece)| tex_of(inside(piece))).collect::<Vec<_>>().join(" & ");
            let rows: Vec<String> = if name == "m:m" { parts.iter().filter(|(known, _)| *known == "m:mr").map(|(_, row)| cells(row)).collect() } else { parts.iter().filter(|(known, _)| *known == "m:e").map(|(_, piece)| tex_of(inside(piece)).replace("\\&", " ")).collect() };
            format!("\\begin{{matrix}}{}\\end{{matrix}}", rows.join("\\\\ "))
        }
        known if known.ends_with("Pr") => String::new(),
        "" => String::new(),
        _ => tex_of(inside(xml)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(body: &str) -> Vec<u8> {
        let mut zip = Zip::default();
        for (name, text) in [
            ("_rels/.rels", r#"<Relationships><Relationship Id="r" Type="x/officeDocument" Target="word/document.xml"/></Relationships>"#.to_string()),
            ("word/document.xml", format!("<w:document><w:body>{body}<w:sectPr/></w:body></w:document>")),
            ("word/_rels/document.xml.rels", r#"<Relationships><Relationship Id="p1" Type="x/image" Target="media/a.png"/><Relationship Id="l1" Type="x/hyperlink" Target="https://a.org/x" TargetMode="External"/></Relationships>"#.into()),
            ("word/media/a.png", "png".into()),
            ("word/styles.xml", r#"<w:styles><w:style w:styleId="T"><w:name w:val="Title"/></w:style><w:style w:styleId="1"><w:name w:val="heading 1"/><w:pPr><w:numPr><w:numId w:val="2"/></w:numPr></w:pPr></w:style><w:style w:styleId="2"><w:name w:val="heading 2"/><w:pPr><w:numPr><w:numId w:val="2"/></w:numPr></w:pPr></w:style><w:style w:styleId="TOC1"><w:name w:val="toc 1"/></w:style></w:styles>"#.into()),
            ("word/numbering.xml", r#"<w:numbering><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="(%1)"/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="bullet"/><w:lvlText w:val=""/></w:lvl></w:abstractNum>
                <w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:pStyle w:val="1"/><w:lvlText w:val="%1"/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:pStyle w:val="2"/><w:lvlText w:val="%1.%2"/></w:lvl></w:abstractNum>
                <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#.into()),
            ("word/footnotes.xml", r#"<w:footnotes><w:footnote w:type="separator" w:id="0"><w:p/></w:footnote><w:footnote w:id="2"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t>A note.</w:t></w:r></w:p></w:footnote></w:footnotes>"#.into()),
        ] { zip.set(name, text.as_bytes()) }
        zip.write()
    }

    fn p(props: &str, runs: &str) -> String { format!("<w:p><w:pPr>{props}</w:pPr>{runs}</w:p>") }
    fn r(text: &str) -> String { format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>") }
    fn styled(style: &str, text: &str) -> String { p(&format!("<w:pStyle w:val=\"{style}\"/>"), &r(text)) }

    #[test]
    fn a_word_file_is_read_with_its_numbers_tables_pictures_and_notes() {
        let item = |level: usize, text: &str| p(&format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"1\"/></w:numPr>"), &r(text));
        let cell = |props: &str, text: &str| format!("<w:tc><w:tcPr>{props}</w:tcPr>{}</w:tc>", p("", &r(text)));
        let body = [
            styled("T", "Roots &amp; water"), styled("TOC1", "One 1"), styled("1", "One"), styled("2", "Why"), styled("2", "How"),
            p("", &format!("{}<w:r><w:rPr><w:b/></w:rPr><w:t>grow</w:t></w:r><w:del><w:r><w:delText>no</w:delText></w:r></w:del><w:r><w:footnoteReference w:id=\"2\"/></w:r><w:hyperlink r:id=\"l1\">{}</w:hyperlink>", r("Roots "), r("there"))),
            item(0, "first"), item(1, "deep"), item(0, "second"),
            format!("<w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}{}</w:tr></w:tbl>", cell("<w:gridSpan w:val=\"2\"/>", "Gene"), cell("", "n"), cell("<w:vMerge/>", "gone"), cell("", "WOX5"), cell("", "3")),
            p("", "<w:r><w:drawing><wp:inline><wp:extent cx=\"9\" cy=\"900000\"/><wp:docPr id=\"1\" descr=\"A root\"/><a:blip r:embed=\"p1\"/></wp:inline></w:drawing></w:r>"),
            p("", "<m:oMathPara><m:oMath><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:sSup><m:e><m:r><m:t>b</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:den></m:f></m:oMath></m:oMathPara>"),
            p("", &format!("{}<w:r><mc:AlternateContent><mc:Choice><w:drawing><wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx></w:drawing></mc:Choice><mc:Fallback><w:pict><w:txbxContent>{}</w:txbxContent></w:pict></mc:Fallback></mc:AlternateContent></w:r>", r("beside"), styled("", "in a box"), styled("", "in a box"))),
        ].concat();
        let book = book(&file(&body)).unwrap();
        assert_eq!(book.record.title, "Roots & water");
        let kinds: Vec<(&Kind, &str, usize)> = book.pieces.iter().map(|p| (&p.kind, p.text.text.as_str(), p.indent)).collect();
        assert_eq!(kinds[..5], [(&Kind::Heading(1), "Roots & water", 0), (&Kind::Heading(1), "1 One", 0), (&Kind::Heading(2), "1.1 Why", 0), (&Kind::Heading(2), "1.2 How", 0), (&Kind::Text, "Roots grow1there", 0)]);
        assert_eq!(kinds[5..8], [(&Kind::Item("(a)".into()), "first", 1), (&Kind::Item("•".into()), "deep", 2), (&Kind::Item("(b)".into()), "second", 1)]);
        let Kind::Table { rows, head: 1 } = kinds[8].0 else { panic!("{kinds:?}") };
        assert_eq!(rows.iter().map(|row| row.iter().map(|cell| cell.text.as_str()).collect::<Vec<_>>()).collect::<Vec<_>>(), [["Gene", "", "n"], ["", "WOX5", "3"]]);
        assert_eq!(kinds[9].0, &Kind::Picture { file: "word/media/a.png".into(), alt: "A root".into() });
        assert_eq!(book.picture("word/media/a.png").as_deref(), Some(&b"png"[..]));
        assert_eq!(kinds[10].0, &Kind::Math("\\frac{a}{{b}^{2}}".into()));
        assert_eq!((kinds[11].1, kinds[12].1, book.pieces[12].quote), ("beside", "in a box", true));
        assert_eq!(kinds[13..], [(&Kind::Rule, "", 0), (&Kind::Item("1.".into()), "A note.", 1)]);
        let links: Vec<&str> = book.pieces[4].text.runs.iter().filter_map(|(_, marks)| marks.link.as_deref()).collect();
        assert_eq!(links, ["#14", "https://a.org/x"]);
        assert_eq!(book.contents.iter().map(|e| e.depth).collect::<Vec<_>>(), [0, 0, 1, 1]);
    }

    #[test]
    fn a_formula_set_in_a_row_of_its_own_has_its_number() {
        let math = "<w:p><m:oMath><m:nary><m:naryPr><m:chr m:val=\"∑\"/></m:naryPr><m:sub><m:r><m:t>i</m:t></m:r></m:sub><m:sup/><m:e><m:r><m:t>x</m:t></m:r></m:e></m:nary></m:oMath></w:p>";
        let book = book(&file(&format!("<w:tbl><w:tr><w:tc><w:p/></w:tc><w:tc>{math}</w:tc><w:tc>{}</w:tc></w:tr></w:tbl>", p("", &r("(1)"))))).unwrap();
        assert_eq!(book.pieces.iter().map(|p| &p.kind).collect::<Vec<_>>(), [&Kind::Math("\\sum_{i} x \\qquad \\text{(1)}".into())]);
        assert!(super::book(b"nothing").is_err());
    }

    #[test]
    fn numbers_are_written_as_word_writes_them() {
        assert_eq!([numeral(28, "lowerLetter"), numeral(14, "upperRoman"), numeral(21, "chineseCounting"), numeral(10, "chineseCounting"), numeral(3, "decimalEnclosedCircle")], ["bb", "XIV", "二十一", "十", "③"]);
    }
}
