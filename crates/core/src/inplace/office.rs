//! Word and PowerPoint files translated where they stand: every paragraph of the text, the tables, the text boxes,
//! the headers and the notes gets other words, and everything else of the file stays as it was to the byte.
//!
//! Both formats write a paragraph the same way, runs of text each with its setting (`w:p` / `w:r` / `w:rPr`, `a:p` /
//! `a:r` / `a:rPr`), so one reader does for both (`Flavor`). A paragraph is read into the nodes of `tags`: words, what
//! is no text, and what stands round words. The same walk (`each`) reads and writes, so a paragraph has one number.
//!
//! Word's citations (Zotero, EndNote, Mendeley), cross-references and page numbers are fields or content controls,
//! and go through whole: the file keeps being one its citation program can go on with. A list of references made by
//! such a program is left alone, and so is one typed under a heading that says so.

use super::tags::{Atom, Line, Node};
use super::{Unit, reference_heading};
use crate::docx::{Styles, Zip, attr, beside, children, element_end, inside, node, open_tag, rels_of, styles_of, unescape, val_of, without};
use crate::manuscript::xml_escape as escape;
use crate::slideref::{Package, first, find, frame};
use anyhow::Result;

#[derive(Clone, Copy, PartialEq)]
enum Flavor { Word, Drawing }

impl Flavor {
    fn para(self) -> &'static str { if self == Flavor::Word { "w:p" } else { "a:p" } }
}

/// A part of the package with paragraphs in it, and how it writes them.
struct Part {
    name: String,
    flavor: Flavor,
    xml: String,
}

pub(super) struct File {
    zip: Zip,
    parts: Vec<Part>,
    styles: Styles,
    /// For slides: the package they are read with, for the places their layouts give.
    slides: bool,
    /// The file had revisions, which a translated paragraph has no longer.
    pub revised: bool,
}

/// What is known of a paragraph beside its words.
struct Place {
    heading: bool,
    /// A line of the table of contents, which Word makes again of the headings.
    contents: bool,
    /// Of a list of references: left as it is.
    listed: bool,
}

pub(super) fn word(bytes: &[u8]) -> Result<File> {
    let zip = Zip::read(bytes)?;
    let main = zip.main()?;
    let styles = styles_of(&zip, &main)?;
    let folder = main.rsplit_once('/').map_or(String::new(), |(folder, _)| format!("{folder}/"));
    let beside = |name: &str, start: &str| name.strip_prefix(folder.as_str()).is_some_and(|name| name.starts_with(start) && name.ends_with(".xml") && !name.contains("_rels"));
    let mut names = vec![(main.clone(), Flavor::Word)];
    for start in ["footnotes", "endnotes", "header", "footer"] { names.extend(sorted(&zip, |name| beside(name, start)).into_iter().map(|name| (name, Flavor::Word))) }
    for start in ["diagrams/data", "diagrams/drawing", "charts/chart"] { names.extend(sorted(&zip, |name| beside(name, start)).into_iter().map(|name| (name, Flavor::Drawing))) }
    File::of(zip, names, styles, false)
}

pub(super) fn slides(bytes: &[u8]) -> Result<File> {
    let package = Package::open(bytes)?;
    let folder = package.main.rsplit_once('/').map_or("ppt/".to_string(), |(folder, _)| format!("{folder}/"));
    let mut names = vec![];
    for start in ["slides/slide", "notesSlides/notesSlide", "diagrams/data", "diagrams/drawing", "charts/chart"] {
        names.extend(sorted(&package.zip, |name| name.strip_prefix(folder.as_str()).is_some_and(|name| name.starts_with(start) && name.ends_with(".xml"))).into_iter().map(|name| (name, Flavor::Drawing)));
    }
    File::of(package.zip, names, Styles::default(), true)
}

/// The parts of the package `wanted` names, `slide2` before `slide10`.
fn sorted(zip: &Zip, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let mut names: Vec<String> = zip.names().filter(|name| wanted(name)).map(str::to_string).collect();
    names.sort_by_key(|name| (name.chars().filter(char::is_ascii_digit).collect::<String>().parse::<u64>().unwrap_or(0), name.clone()));
    names
}

/// The fields of a Word part, from the `<` of their first mark to the end of their last, with what they are.
fn fields(xml: &str) -> Vec<(usize, usize, String)> {
    let (mut out, mut open, mut at) = (vec![], Vec::<(usize, String)>::new(), 0);
    while let Some(found) = xml[at..].find("<w:") {
        let start = at + found;
        let rest = &xml[start..];
        at = start + 3;
        if rest.starts_with("<w:fldChar") {
            let Some((_, end)) = node(xml, start) else { break };
            match attr(open_tag(rest), "w:fldCharType").as_deref() {
                Some("begin") => open.push((start, String::new())),
                Some("end") => if let Some((from, code)) = open.pop() { out.push((from, end, code)) },
                _ => {}
            }
            at = end;
        } else if rest.starts_with("<w:instrText") {
            let end = element_end(xml, start);
            if let Some((_, code)) = open.last_mut() { code.push_str(&unescape(inside(&xml[start..end]))) }
            at = end;
        }
    }
    out
}

/// A field whose words are the document's own (a link, the table of contents), not made by a program from elsewhere.
fn holds_words(code: &str) -> bool {
    let name = code.split_whitespace().next().unwrap_or("").to_uppercase();
    ["HYPERLINK", "TOC", "INCLUDETEXT", "QUOTE"].contains(&name.as_str())
}

/// The setting of a run without what says nothing of how it looks: the language, the checker's marks, a revision.
fn look_of(flavor: Flavor, set: &str) -> String {
    if flavor == Flavor::Word {
        let mut inner = inside(set).to_string();
        for name in ["w:rPrChange", "w:lang", "w:noProof"] { inner = without(&inner, name) }
        for hint in ["eastAsia", "default", "cs"] { inner = inner.replace(&format!(" w:hint=\"{hint}\""), "") }
        return inner.replace("<w:rFonts/>", "");
    }
    let tag = open_tag(set);
    let mut kept = String::from("<a:rPr");
    let mut rest = tag.trim_start_matches("<a:rPr").trim_end_matches('>').trim_end_matches('/');
    while let Some(at) = rest.find('=') {
        let name = rest[..at].trim();
        let Some(quote) = rest[at + 1..].chars().next().filter(|c| matches!(c, '"' | '\'')) else { break };
        let Some(end) = rest[at + 2..].find(quote).map(|end| at + 2 + end + 1) else { break };
        if !["lang", "altLang", "dirty", "err", "smtClean", "noProof", "kumimoji"].contains(&name) { kept.push_str(&format!(" {name}{}", &rest[at..end])) }
        rest = &rest[end..];
    }
    format!("{kept}>{}</a:rPr>", inside(set))
}

/// A look without what no reader sees a difference of: what Word cuts a sentence into runs by.
fn gist(flavor: Flavor, look: &str) -> String {
    let mut out = look.to_string();
    if flavor == Flavor::Word {
        for name in ["w:spacing", "w:kern", "w:w", "w:szCs", "w:bCs", "w:iCs", "w:rtl", "w:cs"] { out = without(&out, name) }
    }
    out
}

/// The looks of a paragraph, by number.
struct Looks {
    flavor: Flavor,
    all: Vec<(String, String)>,
}

impl Looks {
    fn number(&mut self, set: &str) -> usize {
        let look = if set.is_empty() { String::new() } else { look_of(self.flavor, set) };
        let gist = gist(self.flavor, &look);
        self.all.iter().position(|(known, _)| *known == gist).unwrap_or_else(|| { self.all.push((gist, look)); self.all.len() - 1 })
    }

    /// Words as runs in a look; `to` is the language they are in.
    fn run(&self, look: usize, text: &str, to: &str) -> String {
        let look = self.all.get(look).map_or("", |(_, look)| look.as_str());
        if self.flavor == Flavor::Word {
            // Quotation marks and dashes are of a Chinese font or a Latin one by this hint alone.
            let far = matches!(to, "zh" | "ja") && text.chars().any(|c| matches!(c, '“' | '”' | '‘' | '’' | '…' | '—' | '·'));
            let look = match (far, look.find("<w:rFonts")) {
                (false, _) => look.to_string(),
                (true, Some(at)) => format!("{}<w:rFonts w:hint=\"eastAsia\"{}", &look[..at], &look[at + 9..]),
                (true, None) => {
                    let at = find(look, "w:rStyle", 0).map_or(0, |(_, end)| end);
                    format!("{}<w:rFonts w:hint=\"eastAsia\"/>{}", &look[..at], &look[at..])
                }
            };
            let set = if look.is_empty() { String::new() } else { format!("<w:rPr>{look}</w:rPr>") };
            let mut out = format!("<w:r>{set}");
            for (n, line) in text.split('\n').enumerate() {
                if n > 0 { out.push_str("<w:br/>") }
                if !line.is_empty() { out.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", escape(line))) }
            }
            return out + "</w:r>";
        }
        let lang = match to { "zh" => "zh-CN\" altLang=\"en-US", "ja" => "ja-JP\" altLang=\"en-US", "de" => "de-DE", "fr" => "fr-FR", "es" => "es-ES", _ => "en-US" };
        let rest = look.strip_prefix("<a:rPr").unwrap_or("></a:rPr>");
        let set = format!("<a:rPr lang=\"{lang}\"{rest}");
        let mut out = String::new();
        for (n, line) in text.split('\n').enumerate() {
            if n > 0 { out.push_str(&format!("<a:br>{set}</a:br>")) }
            if !line.is_empty() { out.push_str(&format!("<a:r>{set}<a:t>{}</a:t></a:r>", escape(line))) }
        }
        out
    }
}

/// A paragraph's content in the order it is written, before what stands round words has its two ends together.
enum Tok {
    Text(usize, String),
    Atom(Atom),
    /// `loose`: an end of its own (a bookmark, a comment's range, a field), not an element that nests.
    Open { key: String, raw: String, loose: bool, once: bool },
    Close { key: String, raw: String },
}

struct Reader {
    looks: Looks,
    toks: Vec<Tok>,
    /// A field being read: what it was written as so far, its code, its words, how deep in fields, and whether its
    /// words have begun.
    field: Option<(String, String, String, usize, bool)>,
    fields: usize,
    /// The fields whose words are read as the paragraph's, by number.
    held: Vec<usize>,
    revised: bool,
}

/// The words of a piece of a paragraph as they read.
fn words(xml: &str) -> String {
    let (mut out, mut at) = (String::new(), 0);
    while let Some((start, end)) = [find(xml, "w:t", at), find(xml, "a:t", at), find(xml, "m:t", at)].into_iter().flatten().min() {
        out.push_str(&unescape(inside(&xml[start..end])));
        at = end.max(start + 1);
    }
    out
}

impl Reader {
    fn atom(&mut self, raw: String, shown: String, copy: bool) {
        match self.field.as_mut() {
            Some((all, _, said, _, begun)) => {
                all.push_str(&raw);
                if *begun { said.push_str(&shown) }
            }
            None => self.toks.push(Tok::Atom(Atom { raw, shown, copy })),
        }
    }

    fn text(&mut self, look: usize, text: &str, raw: impl Fn() -> String) {
        if self.field.is_some() { return self.atom(raw(), text.to_string(), true) }
        self.toks.push(Tok::Text(look, text.to_string()));
    }

    fn run(&mut self, xml: &str) {
        let inner = children(inside(xml));
        let set = inner.iter().find(|(name, _)| matches!(*name, "w:rPr" | "a:rPr")).map_or("", |(_, xml)| *xml);
        let look = self.looks.number(set);
        let alone = |piece: &str| format!("<w:r>{set}{piece}</w:r>");
        for (name, piece) in &inner {
            match *name {
                "" | "w:rPr" | "a:rPr" | "w:lastRenderedPageBreak" | "w:softHyphen" | "w:delText" | "w:delInstrText" => {}
                "w:t" | "a:t" => self.text(look, &unescape(inside(piece)), || alone(piece)),
                "w:cr" => self.text(look, "\n", || alone(piece)),
                "w:br" if !matches!(attr(open_tag(piece), "w:type").as_deref(), Some("page" | "column")) => self.text(look, "\n", || alone(piece)),
                "w:noBreakHyphen" => self.text(look, "-", || alone(piece)),
                "w:tab" => self.atom(alone(piece), "\t".into(), true),
                "w:sym" => self.atom(alone(piece), String::new(), true),
                "w:fldChar" => self.field_mark(attr(open_tag(piece), "w:fldCharType").as_deref().unwrap_or(""), alone(piece)),
                "w:instrText" => match self.field.as_mut() {
                    Some((all, code, ..)) => {
                        all.push_str(&alone(piece));
                        code.push_str(&unescape(inside(piece)));
                    }
                    None => self.atom(alone(piece), String::new(), false),
                },
                _ => self.atom(alone(piece), String::new(), false),
            }
        }
    }

    fn field_mark(&mut self, kind: &str, raw: String) {
        match (kind, self.field.as_mut()) {
            ("begin", None) => self.field = Some((raw, String::new(), String::new(), 1, false)),
            ("begin", Some((all, _, _, depth, _))) => {
                all.push_str(&raw);
                *depth += 1;
            }
            ("separate", Some((all, code, _, 1, begun))) => {
                all.push_str(&raw);
                *begun = true;
                if holds_words(code) {
                    let (raw, ..) = self.field.take().expect("looked at just now");
                    self.fields += 1;
                    self.held.push(self.fields);
                    self.toks.push(Tok::Open { key: format!("field{}", self.fields), raw, loose: true, once: true });
                }
            }
            ("end", Some((all, _, _, depth, _))) => {
                all.push_str(&raw);
                *depth -= 1;
                if *depth == 0 {
                    let (raw, _, shown, ..) = self.field.take().expect("looked at just now");
                    self.toks.push(Tok::Atom(Atom { raw, shown, copy: false }));
                }
            }
            // The end of one whose words are the paragraph's, begun here or in a paragraph before.
            ("end", None) => {
                let key = self.held.pop().map_or("field".to_string(), |n| format!("field{n}"));
                self.toks.push(Tok::Close { key, raw });
            }
            (_, Some((all, ..))) => all.push_str(&raw),
            (_, None) => self.toks.push(Tok::Atom(Atom { raw, ..Atom::default() })),
        }
    }

    fn content(&mut self, xml: &str) {
        for (name, piece) in children(xml) {
            // In a field that goes through whole, whatever is no run goes with it.
            if self.field.is_some() && !matches!(name, "w:r" | "w:ins" | "w:del" | "w:smartTag") {
                self.atom(piece.to_string(), words(piece), false);
                continue;
            }
            match name {
                "" | "w:pPr" | "a:pPr" | "a:endParaRPr" | "w:proofErr" => {}
                "w:r" | "a:r" => self.run(piece),
                "a:br" => {
                    let look = self.looks.number(first(piece, "a:rPr").unwrap_or(""));
                    self.toks.push(Tok::Text(look, "\n".into()));
                }
                // What somebody took out is gone, what they put in is there: a translation is of the text as it reads.
                "w:del" | "w:moveFrom" | "w:moveFromRangeStart" | "w:moveFromRangeEnd" | "w:moveToRangeStart" | "w:moveToRangeEnd" => self.revised = true,
                "w:ins" | "w:moveTo" => {
                    self.revised = true;
                    self.content(inside(piece));
                }
                "w:smartTag" | "w:customXml" => self.content(inside(piece)),
                "w:hyperlink" => {
                    let key = format!("link{}", self.toks.len());
                    self.toks.push(Tok::Open { key: key.clone(), raw: open_tag(piece).to_string(), loose: false, once: false });
                    self.content(inside(piece));
                    self.toks.push(Tok::Close { key, raw: "</w:hyperlink>".into() });
                }
                "w:bookmarkStart" | "w:commentRangeStart" => {
                    let tag = open_tag(piece);
                    // Where the caret last was: nothing points to it.
                    if attr(tag, "w:name").as_deref() == Some("_GoBack") { continue }
                    self.toks.push(Tok::Open { key: format!("{}{}", &name[2..5], attr(tag, "w:id").unwrap_or_default()), raw: piece.to_string(), loose: true, once: true });
                }
                "w:bookmarkEnd" | "w:commentRangeEnd" => self.toks.push(Tok::Close { key: format!("{}{}", &name[2..5], attr(open_tag(piece), "w:id").unwrap_or_default()), raw: piece.to_string() }),
                "w:sdt" => {
                    let about = first(piece, "w:sdtPr").unwrap_or("");
                    let made = ["<w:citation", "<w:bibliography", "MENDELEY", "Citavi", "<w:date", "<w:dropDownList", "<w:comboBox", "<w14:checkbox", "<w:docPartObj", "<w:picture"].iter().any(|mark| about.contains(mark));
                    match find(piece, "w:sdtContent", 0) {
                        Some((start, end)) if !made => {
                            let within = &piece[start..end];
                            let key = format!("control{}", self.toks.len());
                            self.toks.push(Tok::Open { key: key.clone(), raw: format!("{}{}", &piece[..start], open_tag(within)), loose: false, once: true });
                            self.content(inside(within));
                            self.toks.push(Tok::Close { key, raw: format!("</w:sdtContent>{}", &piece[end..]) });
                        }
                        _ => self.atom(piece.to_string(), words(piece), false),
                    }
                }
                "m:oMath" | "m:oMathPara" | "a14:m" => self.atom(piece.to_string(), String::new(), true),
                _ => self.atom(piece.to_string(), words(piece), matches!(name, "a:fld")),
            }
        }
    }

    /// The tokens with the two ends of everything put together. Two loose ones that cross are no pair: a bookmark then
    /// begins with the paragraph and ends with it.
    fn nodes(toks: Vec<Tok>) -> Vec<Node> {
        struct Frame { key: String, raw: String, loose: bool, once: bool, inner: Vec<Node> }
        let (mut lead, mut tail) = (vec![], vec![]);
        let mut stack = vec![Frame { key: String::new(), raw: String::new(), loose: false, once: false, inner: vec![] }];
        fn loosen(stack: &mut Vec<Frame>, at: usize, lead: &mut Vec<Node>) {
            let frame = stack.remove(at);
            lead.push(Node::Atom(Atom { raw: frame.raw, ..Atom::default() }));
            // Its content comes before that of the one opened in it.
            stack[at - 1].inner.extend(frame.inner);
        }
        for tok in toks {
            match tok {
                Tok::Text(look, text) => stack.last_mut().expect("the bottom stays").inner.push(Node::Text(look, text)),
                Tok::Atom(atom) => stack.last_mut().expect("the bottom stays").inner.push(Node::Atom(atom)),
                Tok::Open { key, raw, loose, once } => stack.push(Frame { key, raw, loose, once, inner: vec![] }),
                Tok::Close { key, raw } => {
                    let Some(at) = stack.iter().rposition(|frame| !frame.key.is_empty() && frame.key == key) else {
                        tail.push(Node::Atom(Atom { raw, ..Atom::default() }));
                        continue;
                    };
                    if stack[at + 1..].iter().any(|frame| !frame.loose) {
                        loosen(&mut stack, at, &mut lead);
                        tail.push(Node::Atom(Atom { raw, ..Atom::default() }));
                        continue;
                    }
                    while stack.len() > at + 1 {
                        let last = stack.len() - 1;
                        loosen(&mut stack, last, &mut lead);
                    }
                    let frame = stack.pop().expect("there is one at `at`");
                    stack.last_mut().expect("the bottom stays").inner.push(Node::Wrap { open: frame.raw, close: raw, once: frame.once, inner: frame.inner });
                }
            }
        }
        while stack.len() > 1 {
            let last = stack.len() - 1;
            loosen(&mut stack, last, &mut lead);
        }
        lead.extend(stack.pop().expect("the bottom stays").inner);
        lead.extend(tail);
        lead
    }
}

/// The order of a paragraph's properties, as far as one put in has to keep to it.
const AFTER_NUMBERING: [&str; 24] = ["w:suppressLineNumbers", "w:pBdr", "w:shd", "w:tabs", "w:suppressAutoHyphens", "w:kinsoku", "w:wordWrap", "w:overflowPunct", "w:topLinePunct", "w:autoSpaceDE", "w:autoSpaceDN", "w:bidi", "w:adjustRightInd", "w:snapToGrid", "w:spacing", "w:ind", "w:contextualSpacing", "w:mirrorIndents", "w:suppressOverlap", "w:jc", "w:textDirection", "w:textAlignment", "w:textboxTightWrap", "w:outlineLvl"];
const LAST: [&str; 5] = ["w:divId", "w:cnfStyle", "w:rPr", "w:sectPr", "w:pPrChange"];

/// The properties of the paragraph with the translation, under the one with the original: it takes no number of its
/// own and stands where the words of the numbered one do, is no second heading, and begins no page.
fn twin(flavor: Flavor, set: &str) -> String {
    if flavor == Flavor::Drawing {
        if set.is_empty() { return "<a:pPr indent=\"0\"><a:buNone/></a:pPr>".into() }
        let (mut before, mut after) = (String::new(), String::new());
        for (name, piece) in children(inside(set)) {
            match name {
                "a:buNone" | "a:buAutoNum" | "a:buChar" | "a:buBlip" => {}
                "a:tabLst" | "a:defRPr" | "a:extLst" => after.push_str(piece),
                _ => before.push_str(piece),
            }
        }
        let open = unset(open_tag(set), "indent");
        return format!("{} indent=\"0\">{before}<a:buNone/>{after}</a:pPr>", open.trim_end_matches('>').trim_end_matches('/').trim_end());
    }
    let (mut head, mut middle, mut tail) = (String::new(), Vec::<(&str, String)>::new(), String::new());
    let listed = children(inside(set)).into_iter().find(|(name, _)| *name == "w:numPr").map(|(_, piece)| piece);
    for (name, piece) in children(inside(set)) {
        match name {
            "w:numPr" | "w:pageBreakBefore" | "w:outlineLvl" | "w:pPrChange" => {}
            "w:ind" if listed.is_some() => middle.push((name, ["w:hanging", "w:hangingChars", "w:firstLine", "w:firstLineChars"].iter().fold(piece.to_string(), |piece, set| unset(&piece, set)).replacen("<w:ind", "<w:ind w:firstLine=\"0\"", 1))),
            _ if AFTER_NUMBERING.contains(&name) => middle.push((name, piece.to_string())),
            _ if LAST.contains(&name) => tail.push_str(piece),
            _ => head.push_str(piece),
        }
    }
    // Set in by its numbering alone, which the translation does not have: as far as Word sets in a level by itself.
    if let Some(listed) = listed && !middle.iter().any(|(name, _)| *name == "w:ind") {
        let level = find(listed, "w:ilvl", 0).and_then(|(start, _)| attr(open_tag(&listed[start..]), "w:val")).and_then(|level| level.parse::<usize>().ok()).unwrap_or(0);
        let place = |name: &str| AFTER_NUMBERING.iter().position(|known| *known == name);
        let at = middle.iter().position(|(name, _)| place(name) > place("w:ind")).unwrap_or(middle.len());
        middle.insert(at, ("w:ind", format!("<w:ind w:left=\"{}\"/>", 720 * (level + 1))));
    }
    let middle: String = middle.into_iter().map(|(_, piece)| piece).collect();
    let numbered = "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"0\"/></w:numPr>";
    format!("<w:pPr>{head}{numbered}{middle}<w:outlineLvl w:val=\"9\"/>{tail}</w:pPr>")
}

/// A tag without one of its attributes.
fn unset(tag: &str, name: &str) -> String {
    let mark = format!(" {name}=\"");
    let Some(at) = tag.find(&mark) else { return tag.to_string() };
    let from = at + mark.len();
    match tag[from..].find('"') { Some(end) => format!("{}{}", &tag[..at], &tag[from + end + 1..]), None => tag.to_string() }
}

/// Every paragraph of `xml` handed to `visit`, those inside one (a text box) before it, and `xml` with what came back
/// in their places. `visit` is given where the paragraph starts in the part (from `base`) and how it is written.
fn each(xml: &str, name: &str, base: usize, visit: &mut dyn FnMut(usize, usize, &str) -> Option<String>) -> String {
    let (mut out, mut at) = (String::with_capacity(xml.len()), 0);
    while let Some((start, end)) = find(xml, name, at) {
        out.push_str(&xml[at..start]);
        let whole = &xml[start..end];
        let (open, inner) = (open_tag(whole), inside(whole));
        let settled = if find(inner, name, 0).is_some() { format!("{open}{}</{name}>", each(inner, name, base + start + open.len(), visit)) } else { whole.to_string() };
        match visit(base + start, base + end, &settled) { Some(new) => out.push_str(&new), None => out.push_str(&settled) }
        at = end.max(start + 1);
    }
    out.push_str(&xml[at..]);
    out
}

/// A paragraph read: how its words are sent, and the looks they have.
fn read_para(flavor: Flavor, xml: &str) -> (Line, Looks, bool) {
    let mut reader = Reader { looks: Looks { flavor, all: vec![] }, toks: vec![], field: None, fields: 0, held: vec![], revised: false };
    reader.content(inside(xml));
    let mut toks = std::mem::take(&mut reader.toks);
    // A field begun and not ended here; `whole` has seen to it that it is none that goes through whole.
    if let Some((raw, ..)) = reader.field.take() { toks.push(Tok::Atom(Atom { raw, ..Atom::default() })) }
    let looks = reader.looks;
    let line = Line::new(Reader::nodes(toks), &|look, text| looks.run(look, text, ""));
    (line, looks, reader.revised)
}

impl File {
    fn of(zip: Zip, names: Vec<(String, Flavor)>, styles: Styles, slides: bool) -> Result<File> {
        let mut parts = vec![];
        for (name, flavor) in names {
            let xml = zip.text(&name)?;
            if find(&xml, flavor.para(), 0).is_some() { parts.push(Part { name, flavor, xml }) }
        }
        Ok(File { zip, parts, styles, slides, revised: false })
    }

    /// Every paragraph with words, in order, handed to `visit` with its line; what comes back is written in its place.
    fn walk(&self, part: &Part, visit: &mut dyn FnMut(&Line, &Place, bool) -> Option<Box<dyn Fn(&Line, &Looks, &str) -> String>>) -> String {
        let fields = if part.flavor == Flavor::Word { fields(&part.xml) } else { vec![] };
        let mut listing = false;
        each(&part.xml, part.flavor.para(), 0, &mut |start, end, xml| {
            let mut place = Place { heading: false, contents: false, listed: false };
            if part.flavor == Flavor::Word {
                for (from, to, code) in &fields {
                    let (inside, across) = (*from <= start && *to >= start, *from < end && *to > start && !(*from >= start && *to <= end));
                    if !inside && !across { continue }
                    if holds_words(code) { place.contents |= code.trim_start().to_uppercase().starts_with("TOC") } else { return None }
                }
                let set = first(xml, "w:pPr").filter(|_| inside(xml).starts_with("<w:pPr")).unwrap_or("");
                let style = val_of(set, "w:pStyle").unwrap_or_default();
                place.heading = val_of(&without(set, "w:rPr"), "w:outlineLvl").and_then(|level| level.parse::<u8>().ok()).map_or_else(|| self.styles.level(&style).is_some(), |level| level < 9);
                place.contents |= self.styles.named(&style, "toc");
                place.listed = ["bibliography", "endnote bibliography", "参考文献", "书目"].iter().any(|name| self.styles.named(&style, name));
            }
            let (line, looks, revised) = read_para(part.flavor, xml);
            if line.empty() { return None }
            let said = super::tags::plain(&line.sent);
            if part.flavor == Flavor::Word && !place.contents {
                match reference_heading(&said, place.heading) { Some(true) => listing = true, Some(false) => listing = false, None => place.listed |= listing }
            }
            let write = visit(&line, &place, revised)?;
            Some(write(&line, &looks, xml))
        })
    }

    pub fn units(&mut self) -> Vec<Unit> {
        let (mut out, mut seen) = (vec![], false);
        for part in &self.parts {
            let notes = part.name.contains("notesSlide");
            self.walk(part, &mut |line, place, revised| {
                seen |= revised;
                out.push(Unit { text: line.sent.clone(), heading: place.heading, skip: place.listed, group: if notes { 1 } else { 0 } });
                None
            });
        }
        self.revised = seen;
        out
    }

    /// The file with the paragraphs `said` has a translation of in that language, `both` after the original.
    pub fn write(&self, said: &dyn Fn(usize) -> Option<String>, both: bool, to: &str) -> Vec<u8> {
        let mut zip = Zip::read(&self.zip.write()).expect("written just now");
        let mut n = 0;
        for part in &self.parts {
            let written = self.walk(part, &mut |_, place, _| {
                n += 1;
                let text = said(n - 1)?;
                let (to, contents, flavor) = (to.to_string(), place.contents, part.flavor);
                Some(Box::new(move |line: &Line, looks: &Looks, xml: &str| {
                    let run = |look: usize, text: &str| looks.run(look, text, &to);
                    let (open, inner) = (open_tag(xml), inside(xml));
                    let set = if flavor == Flavor::Word { "w:pPr" } else { "a:pPr" };
                    let set = children(inner).into_iter().find(|(name, _)| !name.is_empty()).filter(|(name, _)| *name == set).map_or("", |(_, xml)| xml);
                    let name = flavor.para();
                    if !both || contents {
                        let end = if flavor == Flavor::Drawing { children(inner).into_iter().find(|(name, _)| *name == "a:endParaRPr").map_or("", |(_, xml)| xml) } else { "" };
                        return format!("{open}{set}{}{end}</{name}>", line.written(&text, false, &run));
                    }
                    // The section a paragraph ends goes on over the one after it.
                    let first = if set.contains("<w:sectPr") { xml.replacen(set, &without(set, "w:sectPr"), 1) } else { xml.to_string() };
                    format!("{first}<{name}>{}{}</{name}>", twin(flavor, set), line.written(&text, true, &run))
                }))
            });
            if written == part.xml { continue }
            let written = if self.slides && part.name.contains("/slides/") { self.fitted(part, &written) } else { written };
            zip.set(&part.name, written.as_bytes());
        }
        zip.write()
    }
}

// ---- slides: words that take more room than those they stand for

/// How high the paragraphs of a shape stand, by their sizes, `scale` of them, in a box `width` wide (points).
fn height(shape: &str, usual: f32, scale: f32, width: f32) -> f32 {
    let mut at = 0;
    let mut sum = 0.;
    while let Some((start, end)) = find(shape, "a:p", at) {
        let para = &shape[start..end];
        let mut size: f32 = 0.;
        let mut from = 0;
        while let Some((start, end)) = find(para, "a:rPr", from) {
            size = size.max(attr(open_tag(&para[start..end]), "sz").and_then(|sz| sz.parse::<f32>().ok()).map_or(0., |sz| sz / 100.));
            from = end.max(start + 1);
        }
        let size = if size > 0. { size } else { usual } * scale;
        let text: String = children(inside(para)).into_iter().map(|(name, xml)| if name == "a:br" { "\n".to_string() } else { words(xml) }).collect();
        sum += text.split('\n').map(|line| crate::pptx::line_count(line, size, width)).sum::<usize>() as f32 * size * 1.2;
        at = end.max(start + 1);
    }
    sum
}

impl File {
    /// The size and the text size a placeholder has from its slide's layout or the master behind it.
    fn holder(&self, slide: &str, shape: &str) -> (Option<(f32, f32)>, Option<f32>) {
        let Some(holder) = first(shape, "p:ph").map(open_tag) else { return (None, None) };
        let (kind, at) = (attr(holder, "type").unwrap_or_else(|| "body".into()), attr(holder, "idx"));
        let led = |part: &str, kind: &str| -> Option<String> {
            let rels = self.zip.text(&rels_of(part)).ok()?;
            let mut from = 0;
            while let Some((start, end)) = find(&rels, "Relationship", from) {
                let tag = open_tag(&rels[start..end]);
                if attr(tag, "Type").is_some_and(|name| name.ends_with(&format!("/{kind}"))) { return attr(tag, "Target").map(|target| beside(part, &target)) }
                from = end.max(start + 1);
            }
            None
        };
        let same = |kind: &str| match kind { "ctrTitle" => "title".to_string(), "obj" | "subTitle" => "body".to_string(), kind => kind.to_string() };
        let (mut room, mut size) = (None, None);
        let layout = led(slide, "slideLayout");
        let master = layout.as_deref().and_then(|layout| led(layout, "slideMaster"));
        for (part, of_layout) in [(layout, true), (master, false)] {
            let Some(xml) = part.and_then(|part| self.zip.text(&part).ok()) else { continue };
            let mut from = 0;
            while let Some((start, end)) = find(&xml, "p:sp", from) {
                let sp = &xml[start..end];
                from = end.max(start + 1);
                let Some(ph) = first(sp, "p:ph").map(open_tag) else { continue };
                let their = attr(ph, "type").unwrap_or_else(|| "body".into());
                let fits = if of_layout && at.is_some() { attr(ph, "idx") == at } else { same(&their) == same(&kind) };
                if !fits { continue }
                if room.is_none() { room = frame(sp).map(|frame| (frame.w, frame.h)) }
                if size.is_none() { size = first(sp, "a:lvl1pPr").and_then(|level| first(level, "a:defRPr")).and_then(|set| attr(open_tag(set), "sz")).and_then(|sz| sz.parse::<f32>().ok()).map(|sz| sz / 100.) }
            }
            if !of_layout && size.is_none() {
                let styles = if same(&kind) == "title" { "p:titleStyle" } else { "p:bodyStyle" };
                size = first(&xml, styles).and_then(|style| first(style, "a:defRPr")).and_then(|set| attr(open_tag(set), "sz")).and_then(|sz| sz.parse::<f32>().ok()).map(|sz| sz / 100.);
            }
        }
        (room, size)
    }

    /// A slide whose shapes hold their new words: one that would run over its box is set smaller, as PowerPoint does it
    /// (`normAutofit`), and no smaller than it was wherever the words were already over it.
    fn fitted(&self, part: &Part, written: &str) -> String {
        let (mut out, mut at, mut before) = (String::with_capacity(written.len()), 0, 0);
        while let Some((start, end)) = find(written, "p:sp", at) {
            out.push_str(&written[at..start]);
            at = end.max(start + 1);
            let new = &written[start..end];
            let old = find(&part.xml, "p:sp", before).map(|(start, end)| { before = end; &part.xml[start..end] });
            match old.filter(|old| *old != new).and_then(|old| self.smaller(&part.name, old, new)) { Some(shape) => out.push_str(&shape), None => out.push_str(new) }
        }
        out.push_str(&written[at..]);
        out
    }

    fn smaller(&self, slide: &str, old: &str, new: &str) -> Option<String> {
        let (start, end) = find(new, "a:bodyPr", 0)?;
        let body = &new[start..end];
        // A box that grows with its words does so by itself; one that breaks no lines is not measured.
        if body.contains("<a:spAutoFit") || attr(open_tag(body), "wrap").as_deref() == Some("none") { return None }
        let (held, usual) = self.holder(slide, old);
        let (width, high) = frame(old).map(|frame| (frame.w, frame.h)).or(held)?;
        let inset = |name: &str, usual: f32| attr(open_tag(body), name).and_then(|emu| emu.parse::<f32>().ok()).map_or(usual, |emu| emu / 12700.);
        let width = (width - inset("lIns", 7.2) - inset("rIns", 7.2)).max(10.);
        let usual = usual.unwrap_or(18.);
        let was = first(body, "a:normAutofit").and_then(|fit| attr(open_tag(fit), "fontScale")).and_then(|scale| scale.trim_end_matches('%').parse::<f32>().ok()).map_or(1., |scale| if scale > 1000. { scale / 100_000. } else { scale / 100. });
        let room = (high - inset("tIns", 3.6) - inset("bIns", 3.6)).max(height(old, usual, was, width));
        let mut scale = was;
        while scale > 0.35 && height(new, usual, scale, width) > room { scale -= 0.025 }
        if scale >= was { return None }
        let kept: Vec<(&str, &str)> = children(inside(body)).into_iter().filter(|(name, _)| !matches!(*name, "a:normAutofit" | "a:noAutofit" | "")).collect();
        let warp: String = kept.iter().filter(|(name, _)| *name == "a:prstTxWarp").map(|(_, xml)| *xml).collect();
        let rest: String = kept.iter().filter(|(name, _)| *name != "a:prstTxWarp").map(|(_, xml)| *xml).collect();
        let open = open_tag(body).trim_end_matches('>').trim_end_matches('/');
        Some(format!("{}{open}>{warp}<a:normAutofit fontScale=\"{}\"/>{rest}</a:bodyPr>{}", &new[..start], (scale * 1000.).round() as u32 * 100, &new[end..]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = "<w:document><w:body>";

    fn package(body: &str) -> Vec<u8> {
        let mut zip = Zip::default();
        zip.set("_rels/.rels", b"<Relationships><Relationship Id=\"r\" Type=\"x/officeDocument\" Target=\"word/document.xml\"/></Relationships>");
        zip.set("word/document.xml", format!("{W}{body}</w:body></w:document>").as_bytes());
        zip.set("word/styles.xml", b"<w:styles><w:style w:styleId=\"H1\"><w:name w:val=\"heading 1\"/></w:style></w:styles>");
        zip.write()
    }

    fn sent(file: &mut File) -> Vec<String> { file.units().into_iter().filter(|unit| !unit.skip).map(|unit| unit.text).collect() }
    fn body(bytes: &[u8]) -> String { Zip::read(bytes).unwrap().text("word/document.xml").unwrap().replace(W, "").replace("</w:body></w:document>", "") }
    fn r(text: &str) -> String { format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>") }
    fn set(set: &str, text: &str) -> String { format!("<w:r><w:rPr>{set}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>") }
    fn mark(kind: &str) -> String { format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>") }
    fn code(code: &str) -> String { format!("<w:r><w:instrText>{code}</w:instrText></w:r>") }

    #[test]
    fn the_translation_of_an_item_stands_under_its_words() {
        let listed = |more: &str| twin(Flavor::Word, &format!("<w:pPr><w:numPr><w:ilvl w:val=\"1\"/><w:numId w:val=\"3\"/></w:numPr>{more}<w:jc w:val=\"both\"/></w:pPr>"));
        assert!(listed("<w:ind w:left=\"600\" w:hanging=\"300\"/>").contains("<w:ind w:firstLine=\"0\" w:left=\"600\"/><w:jc"), "{}", listed("<w:ind w:left=\"600\" w:hanging=\"300\"/>"));
        assert!(listed("<w:spacing w:after=\"0\"/>").contains("<w:spacing w:after=\"0\"/><w:ind w:left=\"1440\"/><w:jc"));
        assert_eq!(twin(Flavor::Drawing, "<a:pPr marL=\"300\" indent=\"-300\"/>"), "<a:pPr marL=\"300\" indent=\"0\"><a:buNone/></a:pPr>");
    }

    #[test]
    fn a_sentence_cut_into_runs_is_one_and_keeps_its_settings() {
        let xml = format!("<w:p w:rsidR=\"1\"><w:pPr><w:jc w:val=\"both\"/></w:pPr>{}<w:proofErr w:type=\"x\"/>{}{}{}</w:p>", r("Roots of "), set("<w:i/><w:lang w:val=\"en-US\"/>", "Arabidopsis"), set("<w:lang w:val=\"en-GB\"/>", " grow"), r(" slowly."));
        let mut file = word(&package(&xml)).unwrap();
        assert_eq!(sent(&mut file), ["Roots of <g1>Arabidopsis</g1> grow slowly."]);
        let done = file.write(&|_| Some("<g1>拟南芥</g1>的根长得慢 & 短。".into()), false, "zh");
        assert_eq!(body(&done), format!("<w:p w:rsidR=\"1\"><w:pPr><w:jc w:val=\"both\"/></w:pPr>{}{}</w:p>", set("<w:i/>", "拟南芥"), r("的根长得慢 &amp; 短。")));
        // Nothing said, nothing changed.
        assert_eq!(body(&file.write(&|_| None, false, "zh")), xml);
    }

    #[test]
    fn citations_go_through_whole_and_lists_made_of_them_stay() {
        let cite = format!("{}{}{}{}{}", mark("begin"), code(" ADDIN ZOTERO_ITEM CSL_CITATION {}"), mark("separate"), r("[1]"), mark("end"));
        let link = format!("{}{}{}{}{}", mark("begin"), code("HYPERLINK \"https://a.b\""), mark("separate"), r("the site"), mark("end"));
        let list = format!("<w:p>{}{}{}{}</w:p><w:p>{}{}</w:p>", mark("begin"), code("ADDIN ZOTERO_BIBL {}"), mark("separate"), r("[1] A. Roots."), r("[2] B. Soil."), mark("end"));
        let mut file = word(&package(&format!("<w:p>{}{cite}{}{link}{}</w:p>{list}<w:p>{}</w:p>", r("As shown "), r(", see "), r("."), r("After.")))).unwrap();
        assert_eq!(sent(&mut file), ["As shown <x1/>, see <g2>the site</g2>.", "After."]);
        let done = body(&file.write(&|n| (n == 0).then(|| "见<g2>网站</g2>，如<x1/>所示。".into()), false, "zh"));
        assert!(done.starts_with(&format!("<w:p>{}{}{}{}{}{}{}{cite}{}</w:p>", r("见"), mark("begin"), code("HYPERLINK \"https://a.b\""), mark("separate"), r("网站"), mark("end"), r("，如"), r("所示。"))), "{done}");
        assert!(done.contains(&list));
        // Beside the original the citation is its words.
        let both = body(&file.write(&|n| (n == 0).then(|| "如<x1/>所示。".into()), true, "zh"));
        assert_eq!(both.matches("ZOTERO_ITEM").count(), 1);
        assert!(both.contains(&r("如[1]所示。")) && both.contains("<w:numId w:val=\"0\"/>"));
    }

    #[test]
    fn boxes_tables_and_typed_references() {
        let boxed = format!("<w:p><w:r><w:drawing><wps:txbx><w:txbxContent><w:p>{}</w:p></w:txbxContent></wps:txbx></w:drawing></w:r>{}</w:p>", r("In a box"), r("Round it"));
        let xml = format!("{boxed}<w:tbl><w:tr><w:tc><w:p>{}</w:p></w:tc></w:tr></w:tbl><w:p><w:pPr><w:pStyle w:val=\"H1\"/></w:pPr>{}</w:p><w:p>{}</w:p><w:p><w:pPr><w:pStyle w:val=\"H1\"/></w:pPr>{}</w:p><w:p>{}</w:p>", r("A cell"), r("References"), r("Smith J. Roots. 2020."), r("Appendix"), r("More."));
        let mut file = word(&package(&xml)).unwrap();
        assert_eq!(sent(&mut file), ["In a box", "Round it", "A cell", "References", "Appendix", "More."]);
        let units = file.units();
        assert_eq!(units.iter().map(|unit| unit.heading).collect::<Vec<_>>(), [false, false, false, true, false, true, false]);
        let done = body(&file.write(&|n| (n < 2).then(|| ["盒子里", "盒子外"][n].into()), false, "zh"));
        assert!(done.starts_with(&boxed.replace("In a box", "盒子里").replace("Round it", "盒子外")), "{done}");
    }

    #[test]
    fn revisions_read_as_accepted_and_crossed_marks_hold() {
        let start = |id: &str| format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"b{id}\"/>");
        let end = |id: &str| format!("<w:bookmarkEnd w:id=\"{id}\"/>");
        let xml = format!("<w:p>{}{}{}{}{}{}<w:del>{}</w:del><w:ins>{}</w:ins></w:p>", start("1"), r("Figure 1"), start("2"), r(" shows"), end("1"), end("2"), r(" a"), r(" roots"));
        let mut file = word(&package(&xml)).unwrap();
        let said = sent(&mut file);
        assert!(file.revised);
        assert_eq!(said, ["<g1>Figure 1 shows</g1> roots"]);
        let done = body(&file.write(&|_| Some("<g1>图 1 显示</g1>根".into()), false, "zh"));
        for id in ["1", "2"] { assert!(done.find(&start(id)).unwrap() < done.find(&end(id)).unwrap(), "{done}") }
        assert_eq!((done.matches("bookmarkStart").count(), done.matches("bookmarkEnd").count()), (2, 2));
    }

    fn deck(shapes: &str) -> Vec<u8> {
        let mut zip = Zip::default();
        zip.set("_rels/.rels", b"<Relationships><Relationship Id=\"r\" Type=\"x/officeDocument\" Target=\"ppt/presentation.xml\"/></Relationships>");
        zip.set("ppt/presentation.xml", b"<p:presentation/>");
        zip.set("ppt/slides/slide1.xml", format!("<p:sld>{shapes}</p:sld>").as_bytes());
        zip.write()
    }

    #[test]
    fn a_slide_keeps_its_settings_and_its_words_stay_in_their_box() {
        let shape = |body: &str, set: &str, text: &str| format!("<p:sp><p:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"2540000\" cy=\"508000\"/></a:xfrm></p:spPr><p:txBody>{body}<a:p><a:pPr lvl=\"1\"/><a:r><a:rPr {set}/><a:t>{text}</a:t></a:r><a:endParaRPr lang=\"en-US\"/></a:p></p:txBody></p:sp>");
        let mut file = slides(&deck(&shape("<a:bodyPr/>", "lang=\"zh-CN\" sz=\"1800\" b=\"1\" dirty=\"0\"", "根系"))).unwrap();
        assert_eq!(sent(&mut file), ["根系"]);
        let text = |bytes: &[u8]| Zip::read(bytes).unwrap().text("ppt/slides/slide1.xml").unwrap();
        let short = text(&file.write(&|_| Some("Roots".into()), false, "en"));
        assert_eq!(short, format!("<p:sld>{}</p:sld>", shape("<a:bodyPr/>", "lang=\"en-US\" sz=\"1800\" b=\"1\"", "Roots").replace("/><a:t>", "></a:rPr><a:t>")));
        let long = text(&file.write(&|_| Some("The root system of seedlings grown in compacted soil for two weeks and more".into()), false, "en"));
        assert!(long.contains("<a:normAutofit fontScale=\""), "{long}");
        let both = text(&file.write(&|_| Some("Roots".into()), true, "en"));
        assert!(both.contains("根系") && both.contains("<a:pPr lvl=\"1\" indent=\"0\"><a:buNone/></a:pPr><a:r>"), "{both}");
    }
}
