//! An EPUB translated where it stands: the chapters, the table of contents (the navigation document and the NCX) and
//! the book's title get other words, and everything else of the package, style sheets, pictures, fonts and the tags
//! round the words, is copied to the byte.
//!
//! A chapter is not made anew from the pieces `crate::epub` reads for the window: those leave out how the book is set.
//! It is gone through as it is written (`tokens`), and cut wherever a tag is no part of a line (`cuts`): what stands
//! between two such places with words in it is a paragraph, whether the book says `<p>` or puts its text straight
//! into a `<div>`. An element of a line that holds one that is not (`<a><p>…</p></a>`), or that is never closed, cuts as
//! well, so what is written anew is always whole.

use super::tags::{Atom, Line, Node};
use super::{Unit, reference_heading};
use crate::docx::Zip;
use crate::epub::{Parts, entities, local, value};
use crate::manuscript::xml_escape as escape;
use crate::structure::is_cjk;
use crate::webpage::attributes;
use anyhow::{Result, bail};
use std::ops::Range;

/// Said of a book each page of which is a picture with its words nailed onto it.
const FIXED: &str = "这本 EPUB 是固定版面的，每个词都钉在页面的一个位置上，没法换成译文。";

/// Elements that set words within a line.
const INLINE: [&str; 26] = ["a", "abbr", "acronym", "b", "bdi", "bdo", "big", "cite", "del", "dfn", "em", "font", "i", "ins", "label", "mark", "q", "s", "small", "span", "strike", "strong", "sub", "sup", "u", "var"];
/// Elements that stand in a line and go through whole.
const THINGS: [&str; 20] = ["audio", "br", "button", "canvas", "code", "embed", "iframe", "image", "img", "input", "kbd", "math", "object", "samp", "script", "select", "style", "svg", "tt", "video"];
/// Elements with no words for a reader, or with words that are to stay.
const LEFT: [&str; 3] = ["head", "pre", "template"];
const VOID: [&str; 12] = ["br", "hr", "img", "image", "input", "meta", "link", "col", "source", "wbr", "area", "embed"];

#[derive(Clone, Copy, PartialEq)]
enum What {
    Open,
    Close,
    /// Closed by itself, or never holding anything.
    Empty,
    Text,
    /// A comment, a declaration, an instruction.
    Aside,
    Cdata,
}

struct Token {
    what: What,
    /// In lowercase without its prefix.
    name: String,
    at: Range<usize>,
    /// Where the tag that closes it is, for one that opens.
    end: Option<usize>,
}

/// The file cut into tags and what stands between them, every byte in one of them.
fn tokens(xml: &str) -> Vec<Token> {
    let (mut out, mut at): (Vec<Token>, usize) = (vec![], 0);
    let mut open: Vec<usize> = vec![];
    while at < xml.len() {
        let rest = &xml[at..];
        let upto = |close: &str| rest.find(close).map_or(rest.len(), |n| n + close.len());
        let (what, name, len) = if rest.starts_with("<!--") {
            (What::Aside, String::new(), upto("-->"))
        } else if rest.starts_with("<![CDATA[") {
            (What::Cdata, String::new(), upto("]]>"))
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            // A document type may have declarations of its own in brackets.
            let inner = rest.find('[').filter(|bracket| rest.starts_with("<!") && rest.find('>').is_some_and(|end| *bracket < end));
            (What::Aside, String::new(), inner.and_then(|from| rest[from..].find("]>").map(|n| from + n + 2)).unwrap_or_else(|| upto(">")))
        } else if rest.starts_with('<') && rest[1..].trim_start_matches('/').starts_with(char::is_alphabetic) {
            let from = if rest.starts_with("</") { 2 } else { 1 };
            let length = rest[from..].find(|c: char| c.is_whitespace() || matches!(c, '>' | '/')).unwrap_or(rest.len() - from);
            let name = local(&rest[from..from + length]);
            let (_, end) = attributes(rest, from + length);
            let what = if from == 2 { What::Close } else if rest[..end].ends_with("/>") || VOID.contains(&name.as_str()) { What::Empty } else { What::Open };
            (what, name, end)
        } else {
            // `a < b`, not escaped, is text.
            (What::Text, String::new(), rest.char_indices().skip(1).find(|(_, c)| *c == '<').map_or(rest.len(), |(n, _)| n))
        };
        let n = out.len();
        match what {
            What::Open => open.push(n),
            What::Close => if let Some(k) = open.iter().rposition(|k| out[*k].name == name) {
                out[open[k]].end = Some(n);
                open.truncate(k);
            },
            _ => {}
        }
        out.push(Token { what, name, at: at..at + len, end: None });
        at += len;
    }
    out
}

/// Whether a paragraph ends at each token: a tag that is no part of a line, or one of a line that is not whole in it.
fn cuts(xml: &str, tokens: &[Token]) -> Vec<bool> {
    let mut cut = vec![false; tokens.len()];
    let mut closed = vec![false; tokens.len()];
    for token in tokens { if let Some(end) = token.end { closed[end] = true } }
    let mut n = 0;
    while n < tokens.len() {
        let token = &tokens[n];
        let name = token.name.as_str();
        match token.what {
            What::Open if LEFT.contains(&name) => {
                let end = token.end.unwrap_or(n);
                cut[n..=end].fill(true);
                n = end;
            }
            What::Open if token.end.is_some() && (THINGS.contains(&name) || name == "ruby") => n = token.end.unwrap_or(n),
            What::Open => cut[n] = token.end.is_none() || !INLINE.contains(&name),
            What::Close => cut[n] = !closed[n] || !INLINE.contains(&name),
            What::Empty => cut[n] = !(INLINE.contains(&name) || THINGS.contains(&name) || name == "wbr"),
            _ => {}
        }
        n += 1;
    }
    // Two line breaks in a row part paragraphs, in books that have no other mark for one.
    let broken = |n: usize| tokens[n].what == What::Empty && tokens[n].name == "br";
    let mut last: Option<usize> = None;
    for n in 0..tokens.len() {
        if broken(n) {
            if let Some(last) = last { (cut[last], cut[n]) = (true, true) }
            last = Some(n);
        } else if !(tokens[n].what == What::Text && blank(&xml[tokens[n].at.clone()])) {
            last = None;
        }
    }
    // What holds a cut is one, from the innermost out.
    let mut sum = vec![0usize; tokens.len() + 1];
    for n in (0..tokens.len()).rev() {
        if let (What::Open, Some(end), false) = (tokens[n].what, tokens[n].end, cut[n]) && sum[n + 1] > sum[end] { (cut[n], cut[end]) = (true, true) }
        sum[n] = sum[n + 1] + usize::from(cut[n]);
    }
    cut
}

fn blank(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() && c != '\u{a0}')
}

/// The words of a stretch as they read: entities read, white space of the file one space, none where a line of Chinese was
/// broken for width, no hyphens that only say where a word may be broken.
fn words(raw: &str) -> String {
    let text = entities(raw);
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        if c == '\u{ad}' { continue }
        if !matches!(c, ' ' | '\t' | '\n' | '\r') { out.push(c); continue }
        let mut line = c == '\n';
        while let Some(more) = rest.next_if(|c| matches!(c, ' ' | '\t' | '\n' | '\r')) { line |= more == '\n' }
        if !(line && out.ends_with(is_cjk) && rest.peek().is_some_and(|c| is_cjk(*c))) { out.push(' ') }
    }
    out
}

/// A tag with the attributes `keep` says yes to, and what it gives in place of a value.
fn retag(tag: &str, edit: &dyn Fn(&str, &str) -> Option<String>) -> String {
    let bytes = tag.as_bytes();
    let mut at = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
    let mut out = tag[..at].to_string();
    while at < tag.len() {
        let start = at;
        while at < tag.len() && bytes[at].is_ascii_whitespace() { at += 1 }
        let name = at;
        while at < tag.len() && !bytes[at].is_ascii_whitespace() && !matches!(bytes[at], b'=' | b'>' | b'/') { at += 1 }
        if name == at { out.push_str(&tag[start..]); break }
        let known = tag[name..at].to_ascii_lowercase();
        let after = at + tag[at..].len() - tag[at..].trim_start().len();
        if bytes.get(after) != Some(&b'=') {
            if edit(&known, "").is_some() { out.push_str(&tag[start..at]) }
            continue;
        }
        let from = after + 1 + tag[after + 1..].len() - tag[after + 1..].trim_start().len();
        let quote = bytes.get(from).copied().filter(|b| matches!(b, b'"' | b'\''));
        let (value, end) = match quote {
            Some(quote) => { let end = tag[from + 1..].find(quote as char).map_or(tag.len(), |n| from + 1 + n); (from + 1..end, (end + 1).min(tag.len())) }
            None => { let end = tag[from..].find(|c: char| c.is_whitespace() || c == '>').map_or(tag.len(), |n| from + n); (from..end, end) }
        };
        at = end;
        let old = &tag[value.clone()];
        match edit(&known, old) {
            None => {}
            Some(new) if new == old => out.push_str(&tag[start..end]),
            Some(new) => out.push_str(&format!("{}\"{}\"", &tag[start..from], escape(&new))),
        }
    }
    out
}

fn speaks(name: &str) -> bool { matches!(name, "lang" | "xml:lang") }

/// XHTML that is to stand in the file a second time: nothing in it is what a link leads to, nor of the old language.
fn again(xml: &str) -> String {
    tagged(xml, &|name, value| (name != "id" && name != "name" && !speaks(name)).then(|| value.to_string()))
}

/// Every tag of a stretch through `retag`.
fn tagged(xml: &str, edit: &dyn Fn(&str, &str) -> Option<String>) -> String {
    tokens(xml).iter().map(|token| { let raw = &xml[token.at.clone()]; if matches!(token.what, What::Open | What::Empty) { retag(raw, edit) } else { raw.to_string() } }).collect()
}

/// The ways words are set in a paragraph: the tags open round them, by number.
#[derive(Default)]
struct Looks(Vec<Vec<String>>);

impl Looks {
    fn of(&mut self, tags: &[String]) -> usize {
        self.0.iter().position(|known| known == tags).unwrap_or_else(|| { self.0.push(tags.to_vec()); self.0.len() - 1 })
    }

    fn wrap(tags: &[String], inner: &str) -> String {
        format!("{}{inner}{}", tags.concat(), Looks::closed(tags))
    }

    fn closed(tags: &[String]) -> String {
        tags.iter().rev().map(|tag| format!("</{}>", tag[1..].split(|c: char| c.is_whitespace() || matches!(c, '>' | '/')).next().unwrap_or_default())).collect()
    }

    /// The words of a run with its number, for `sewn`. No XML has these letters in it.
    fn loose(look: usize, text: &str) -> String { format!("\u{0}{look}\u{1}{}\u{2}", escape(&text.replace(['\u{0}', '\u{1}', '\u{2}'], ""))) }

    /// `loose` runs in their tags, a tag that is round one and the next being written once: the box round
    /// `<span>12 (<b>3</b>)</span>` is one box, not three. A space between two runs has no look of its own (`Line`
    /// sends it outside the signs): it stands in what is round both.
    fn sewn(&self, body: &str) -> String {
        let tags = |look: &str| look.parse().ok().and_then(|look: usize| self.0.get(look)).map_or(&[][..], Vec::as_slice);
        let shared = |one: &[String], other: &[String]| one.iter().zip(other).take_while(|(one, other)| one == other).count();
        // What no run is, and each run with its tags, in their order.
        let mut pieces: Vec<(Option<&[String]>, &str)> = vec![];
        for (n, part) in body.split('\u{0}').enumerate() {
            let run = part.split_once('\u{2}').and_then(|(run, after)| Some((run.split_once('\u{1}')?, after))).filter(|_| n > 0);
            let raw = match run { Some(((look, text), after)) => { pieces.push((Some(tags(look)), text)); after } None => part };
            if !raw.is_empty() { pieces.push((None, raw)) }
        }
        let (mut out, mut open): (String, &[String]) = (String::with_capacity(body.len() * 2), &[]);
        for (n, (set, text)) in pieces.iter().enumerate() {
            let mut set = set.unwrap_or_default();
            if text.trim().is_empty() && let (Some((Some(before), _)), Some((Some(after), _))) = (n.checked_sub(1).and_then(|n| pieces.get(n)), pieces.get(n + 1)) {
                let both = shared(before, after);
                if both > 0 { set = &before[..both] }
            }
            let kept = shared(open, set);
            out.push_str(&Looks::closed(&open[kept..]));
            out.push_str(&set[kept..].concat());
            out.push_str(text);
            open = set;
        }
        out.push_str(&Looks::closed(open));
        out
    }

    fn run(&self, look: usize, text: &str) -> String {
        Looks::wrap(self.0.get(look).map_or(&[], Vec::as_slice), &escape(text))
    }
}

struct Reader<'a> {
    xml: &'a str,
    tokens: &'a [Token],
    looks: Looks,
}

impl Reader<'_> {
    /// The words from one token to another, without the reading aids over them.
    fn said(&self, range: Range<usize>) -> String {
        let (mut out, mut n) = (String::new(), range.start);
        while n < range.end {
            let token = &self.tokens[n];
            if token.what == What::Text { out.push_str(&words(&self.xml[token.at.clone()])) }
            if token.what == What::Open && matches!(token.name.as_str(), "rt" | "rp") { n = token.end.unwrap_or(n) }
            n += 1;
        }
        out
    }

    fn nodes(&mut self, range: Range<usize>, tags: &mut Vec<String>) -> Vec<Node> {
        let (mut out, mut n) = (vec![], range.start);
        while n < range.end {
            let (token, last) = (&self.tokens[n], self.tokens[n].end.unwrap_or(n));
            let raw = &self.xml[token.at.clone()];
            let whole = &self.xml[token.at.start..self.tokens[last].at.end];
            let name = token.name.as_str();
            let thing = |raw: &str, shown: String, copy: bool, tags: &[String]| Node::Atom(Atom { raw: Looks::wrap(tags, raw), shown, copy });
            match token.what {
                What::Text => { let look = self.looks.of(tags); out.push(Node::Text(look, words(raw))) }
                What::Cdata => out.push(thing(raw, String::new(), true, tags)),
                What::Aside | What::Close => {}
                What::Empty if name == "wbr" => {}
                // A line break stands in no tags: it is no word that could be set some way.
                What::Empty if name == "br" => out.push(thing(raw, String::new(), true, &[])),
                // An empty `<a id="page12"/>` is a place that is linked to.
                What::Empty => out.push(thing(raw, String::new(), THINGS.contains(&name), tags)),
                What::Open => {
                    let said = self.said(n + 1..last);
                    let id = attributes(raw, 1 + name.len()).0.iter().any(|(name, _)| name == "id" || (token.name == "a" && name == "name"));
                    if name == "ruby" {
                        let look = self.looks.of(tags);
                        out.push(Node::Text(look, said));
                    } else if THINGS.contains(&name) {
                        out.push(thing(whole, if name == "code" { said } else { String::new() }, true, tags));
                    } else if said.trim().is_empty() && !self.tokens[n + 1..last].iter().any(|token| THINGS.contains(&token.name.as_str())) {
                        // Only white space, or nothing: kept for its place.
                        if id || said.is_empty() { out.push(thing(whole, String::new(), false, tags)) } else { let look = self.looks.of(tags); out.push(Node::Text(look, said)) }
                    } else if matches!(name, "a" | "sup") && !said.chars().any(char::is_alphabetic) && self.tokens[n..last].iter().any(|token| token.name == "a") {
                        // A note's number: the link with how it is raised.
                        out.push(thing(whole, said, true, tags));
                    } else if name == "a" || id && !raw.contains("koboSpan") {
                        let inner = self.nodes(n + 1..last, tags);
                        out.push(Node::Wrap { open: raw.to_string(), close: self.xml[self.tokens[last].at.clone()].to_string(), once: id, inner });
                    } else if raw.contains("koboSpan") {
                        // Kobo's marks round every sentence.
                        out.extend(self.nodes(n + 1..last, tags));
                    } else {
                        tags.push(raw.to_string());
                        out.extend(self.nodes(n + 1..last, tags));
                        tags.pop();
                    }
                    n = last;
                }
            }
            n += 1;
        }
        out
    }
}

/// A picture or a line break before the words or after them stands there once, also with the translation beside.
fn once(nodes: &mut [Node]) {
    /// Whether words were come to.
    fn edge(nodes: &mut [Node], back: bool) -> bool {
        let count = nodes.len();
        (0..count).any(|n| match &mut nodes[if back { count - 1 - n } else { n }] {
            Node::Atom(atom) => {
                if ["<img", "<br", "<svg", "<image"].iter().any(|tag| atom.raw.contains(tag)) { atom.copy = false }
                false
            }
            Node::Text(_, text) => !text.trim().is_empty(),
            Node::Wrap { inner, .. } => edge(inner, back),
        })
    }
    edge(nodes, false);
    edge(nodes, true);
}

/// A capital set large at the start of a word is of that word: `<span class="drop">T</span>he`.
fn undropped(mut nodes: Vec<Node>) -> Vec<Node> {
    let first = nodes.iter().position(|node| !matches!(node, Node::Text(_, text) if text.trim().is_empty())).unwrap_or(0);
    let joined = match (nodes.get(first), nodes.get(first + 1)) {
        (Some(Node::Text(a, large)), Some(Node::Text(b, rest))) if a != b && large.trim_start().chars().count() <= 2 && large.ends_with(char::is_alphabetic) && !large.ends_with(is_cjk) && rest.starts_with(char::is_alphabetic) => Some(Node::Text(*b, format!("{large}{rest}"))),
        _ => None,
    };
    if let Some(joined) = joined { nodes.splice(first..first + 2, [joined]); }
    nodes
}

/// How a translation stands beside its original.
#[derive(Clone, PartialEq)]
enum Beside {
    /// In its place all the same: a line of the contents.
    Not,
    /// As a paragraph of its own after the one that ends here, opened by this tag.
    After(usize, String),
    /// On a line of its own in the same element: a heading stays one heading, a cell one cell.
    Under,
}

/// A paragraph of a file.
struct Spot {
    at: Range<usize>,
    line: Line,
    looks: Looks,
    beside: Beside,
    heading: bool,
    skip: bool,
}

struct Part {
    name: String,
    xml: String,
    spots: Vec<Spot>,
    /// A chapter, whose tags say its language.
    chapter: bool,
}

pub(super) struct File {
    zip: Zip,
    opf: String,
    parts: Vec<Part>,
}

fn typed(xml: &str, token: &Token, kinds: &[&str]) -> bool {
    let (attrs, _) = attributes(&xml[token.at.clone()], xml[token.at.clone()].find(char::is_whitespace).unwrap_or(token.at.len() - 1));
    ["type", "role"].iter().filter_map(|name| value(&attrs, name)).any(|said| said.split_whitespace().any(|word| kinds.contains(&word)))
}

fn chapter(xml: &str, contents: bool) -> Vec<Spot> {
    let tokens = tokens(xml);
    let cut = cuts(xml, &tokens);
    let (mut out, mut listing, mut n) = (vec![], false, 0);
    // What is open: where each ends, and whether it is of the contents or of a list of references.
    let mut open: Vec<(usize, bool, bool)> = vec![];
    while n < tokens.len() {
        open.retain(|(end, ..)| *end > n);
        if cut[n] {
            if let (What::Open, Some(end)) = (tokens[n].what, tokens[n].end) {
                let listed = typed(xml, &tokens[n], &["bibliography", "biblioentry", "doc-bibliography", "doc-biblioentry"]);
                if tokens[n].name == "nav" || listed { open.push((end, tokens[n].name == "nav", listed)) }
            }
            n += 1;
            continue;
        }
        let from = n;
        while n < tokens.len() && !cut[n] { n += 1 }
        let mut to = n;
        let mut first = from;
        let empty = |n: usize| tokens[n].what == What::Aside || (tokens[n].what == What::Text && blank(&xml[tokens[n].at.clone()]));
        while first < to && empty(first) { first += 1 }
        while to > first && empty(to - 1) { to -= 1 }
        if first == to { continue }
        let mut reader = Reader { xml, tokens: &tokens, looks: Looks::default() };
        let mut nodes = undropped(reader.nodes(first..to, &mut vec![]));
        once(&mut nodes);
        let looks = reader.looks;
        let line = Line::new(nodes, &|look, text| looks.run(look, text));
        if line.empty() { continue }
        let said = super::tags::plain(&line.sent);
        let (before, after) = (from.checked_sub(1).map(|n| &tokens[n]), tokens.get(n));
        let within = before.filter(|token| token.what == What::Open).map_or("", |token| token.name.as_str());
        let heading = matches!(within, "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
        if let Some(found) = reference_heading(&said, heading) { listing = found }
        let listed = open.iter().any(|(_, _, listed)| *listed);
        let beside = match (before, after) {
            _ if contents || open.iter().any(|(_, contents, _)| *contents) => Beside::Not,
            (Some(tag), Some(end)) if within == "p" && end.what == What::Close && end.name == "p" => Beside::After(end.at.end, xml[tag.at.clone()].to_string()),
            _ => Beside::Under,
        };
        out.push(Spot { at: tokens[first].at.start..tokens[to - 1].at.end, line, looks, beside, heading, skip: listed || (listing && !reference_heading(&said, heading).unwrap_or(false)) });
    }
    out
}

/// The words of the elements of a name in a file of the package, of those `within` another.
fn labels(xml: &str, name: &str, within: &str, most: usize) -> Vec<Spot> {
    let tokens = tokens(xml);
    let (mut out, mut inside) = (vec![], within.is_empty());
    for token in &tokens {
        if !within.is_empty() && token.name == within { inside = token.what == What::Open }
        let (true, true, What::Open, Some(end)) = (inside, token.name == name, token.what, token.end) else { continue };
        let at = token.at.end..tokens[end].at.start;
        // Only words: a tag in it is not what these files have.
        if xml[at.clone()].contains('<') { continue }
        let line = Line::new(vec![Node::Text(0, words(&xml[at.clone()]))], &|_, text| escape(text));
        if line.empty() || out.len() == most { continue }
        out.push(Spot { at, line, looks: Looks(vec![vec![]]), beside: Beside::Not, heading: true, skip: false });
    }
    out
}

pub(super) fn read(bytes: &[u8]) -> Result<File> {
    let Parts { zip, opf, spine, nav, ncx } = Parts::read(bytes)?;
    let package = zip.text(&opf)?;
    if elements_say(&package, "pre-paginated") { bail!(FIXED) }
    let mut parts: Vec<Part> = vec![];
    let mut empty = true;
    // The title comes first: it is what the whole is about.
    parts.push(Part { spots: labels(&package, "title", "metadata", 1), name: opf.clone(), xml: package, chapter: false });
    for (name, contents) in spine.into_iter().map(|name| (name, false)).chain(nav.map(|name| (name, true))) {
        if parts.iter().any(|part| part.name == name) { continue }
        // Not of an encoding that can be written again: it stays as it is.
        let Some(Ok(xml)) = zip.get(&name)?.map(String::from_utf8) else { continue };
        let spots = chapter(&xml, contents);
        empty &= contents || spots.is_empty();
        parts.push(Part { spots, name, xml, chapter: true });
    }
    if let Some(name) = ncx {
        let xml = zip.text(&name)?;
        parts.push(Part { spots: labels(&xml, "text", "navlabel", usize::MAX), name, xml, chapter: false });
    }
    if empty { bail!(crate::epub::NO_WORDS) }
    Ok(File { zip, opf, parts })
}

/// Whether the package says of the whole book that its pages are fixed; one page of it may be all the same.
fn elements_say(opf: &str, layout: &str) -> bool {
    let tokens = tokens(opf);
    tokens.windows(2).any(|pair| pair[0].name == "meta" && opf[pair[0].at.clone()].contains("rendition:layout") && opf[pair[1].at.clone()].trim() == layout)
}

/// Whether a language's code is of a language: `en-GB` of `en`.
fn of(code: &str, language: &str) -> bool {
    code.split(['-', '_']).next().is_some_and(|head| head.trim().eq_ignore_ascii_case(language))
}

impl File {
    pub fn units(&self) -> Vec<Unit> {
        self.parts.iter().flat_map(|part| &part.spots).map(|spot| Unit { text: spot.line.sent.clone(), heading: spot.heading, skip: spot.skip, group: 0 }).collect()
    }

    /// The book with the paragraphs `said` has a translation of; `both`: after the original, the title staying what it was.
    pub fn write(&self, said: &dyn Fn(usize) -> Option<String>, both: bool, from: &str, to: &str) -> Vec<u8> {
        let mut zip = Zip::read(&self.zip.write()).expect("written just now");
        let mut n = 0;
        for part in &self.parts {
            let (mut out, mut at) = (String::with_capacity(part.xml.len() * 2), 0);
            let put = |out: &mut String, upto: usize, at: &mut usize| { out.push_str(&part.xml[*at..upto]); *at = upto };
            for spot in &part.spots {
                n += 1;
                let Some(text) = said(n - 1) else { continue };
                if both && part.name == self.opf { continue }
                if !both || spot.beside == Beside::Not {
                    put(&mut out, spot.at.start, &mut at);
                    out.push_str(&spot.looks.sewn(&spot.line.written(&text, false, &Looks::loose)));
                    at = spot.at.end;
                    continue;
                }
                let twin = again(&spot.looks.sewn(&spot.line.written(&text, true, &Looks::loose)));
                match &spot.beside {
                    Beside::After(end, tag) => {
                        put(&mut out, *end, &mut at);
                        let tag = again(tag);
                        out.push_str(&format!("\n{} xml:lang=\"{to}\">{twin}</{}>", tag.trim_end_matches('>').trim_end(), tag[1..].split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or("p")));
                    }
                    _ => {
                        put(&mut out, spot.at.end, &mut at);
                        out.push_str(&format!("<br/><span xml:lang=\"{to}\">{twin}</span>"));
                    }
                }
            }
            out.push_str(&part.xml[at..]);
            let out = if part.name == self.opf { languages(&out, both, to) } else if part.chapter && !both { spoken(&out, from, to) } else { out };
            if out != part.xml { zip.set(&part.name, out.as_bytes()) }
        }
        zip.write()
    }
}

/// The package saying the language its book is in now; with the original kept, both.
fn languages(opf: &str, both: bool, to: &str) -> String {
    let tokens = tokens(opf);
    let Some((first, end)) = tokens.iter().find(|token| token.what == What::Open && token.name == "language").and_then(|token| Some((token, &tokens[token.end?]))) else { return opf.to_string() };
    if both {
        if of(&opf[first.at.end..end.at.start], to) { return opf.to_string() }
        return format!("{}{}{to}{}{}", &opf[..end.at.end], again(&opf[first.at.clone()]), &opf[end.at.clone()], &opf[end.at.end..]);
    }
    format!("{}{to}{}", &opf[..first.at.end], &opf[end.at.start..])
}

/// A chapter whose tags say the language it is in now: a reader takes its letters and its line breaks by that.
fn spoken(xml: &str, from: &str, to: &str) -> String {
    let out = tagged(xml, &|name, value| Some(if speaks(name) && of(value, from) { to.to_string() } else { value.to_string() }));
    let tokens = tokens(&out);
    let Some(root) = tokens.iter().find(|token| token.what == What::Open && token.name == "html") else { return out };
    let tag = &out[root.at.clone()];
    if attributes(tag, tag.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(tag.len())).0.iter().any(|(name, _)| speaks(name)) { return out }
    format!("{} xml:lang=\"{to}\"{}", &out[..root.at.end - 1], &out[root.at.end - 1..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inplace::{Document, Kind};

    const OPF: &str = r#"<package><metadata><dc:title>Roots</dc:title><dc:language>en-GB</dc:language></metadata><manifest><item id="c" href="c.xhtml"/><item id="n" href="n.xhtml" properties="nav"/><item id="x" href="t.ncx" media-type="application/x-dtbncx+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#;
    const NAV: &str = r#"<html lang="en"><body><nav epub:type="toc"><ol><li><a href="c.xhtml">One root</a></li></ol></nav></body></html>"#;
    const NCX: &str = "<ncx><docTitle><text>Roots</text></docTitle><navMap><navPoint><navLabel><text>One root</text></navLabel><content src=\"c.xhtml\"/></navPoint></navMap></ncx>";

    fn book(opf: &str, body: &str) -> Vec<u8> {
        let mut zip = Zip::default();
        zip.set("mimetype", b"application/epub+zip");
        zip.set("META-INF/container.xml", br#"<container><rootfiles><rootfile full-path="O/p.opf"/></rootfiles></container>"#);
        zip.set("O/p.opf", opf.as_bytes());
        zip.set("O/c.xhtml", page(body).as_bytes());
        zip.set("O/n.xhtml", NAV.as_bytes());
        zip.set("O/t.ncx", NCX.as_bytes());
        zip.set("O/s.css", b"p { color: red }");
        zip.write()
    }

    fn page(body: &str) -> String {
        format!("<?xml version=\"1.0\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>Roots</title></head><body>{body}</body></html>")
    }

    fn sent(body: &str) -> Vec<String> {
        chapter(&page(body), false).iter().map(|spot| spot.line.sent.clone()).collect()
    }

    /// The chapter with each paragraph said as `say` has it.
    fn made(body: &str, both: bool, say: &dyn Fn(&str) -> String) -> String {
        let file = Document::read(Kind::Epub, book(OPF, body)).unwrap();
        let bytes = file.write(&|at| Some(say(&file.units[at].text)), both, "zh", &|_, _| None).unwrap().bytes;
        let text = Zip::read(&bytes).unwrap().text("O/c.xhtml").unwrap();
        text[text.find("<body>").unwrap() + 6..text.find("</body>").unwrap()].to_string()
    }

    #[test]
    fn paragraphs_are_what_stands_between_blocks() {
        assert_eq!(sent("<h1>One</h1><div>loose\n  words<p>in <i>Zea</i> it</p>tail</div><ul><li>item<ul><li>deep</li></ul></li></ul><table><tr><td>cell</td></tr></table>"), ["One", "loose words", "in <g1>Zea</g1> it", "tail", "item", "deep", "cell"]);
        // A link round blocks, two line breaks, a tag never closed.
        assert_eq!(sent("<a href=\"x\"><p>one</p></a><div>two<br/> <br/>three<br/>four</div><p>five<p><b>six"), ["one", "two", "three<x1/>four", "five", "six"]);
        // Code, scripts and pictures say nothing.
        assert!(sent("<pre>let x</pre><script>if (a < b) {}</script><p><img src=\"a.png\"/></p><p><code>x</code></p>").is_empty());
    }

    #[test]
    fn what_is_in_a_line_is_a_sign_or_goes_with_its_words() {
        assert_eq!(sent("<p><span class=\"drop\">T</span>he root<sup><a href=\"#n1\" id=\"r1\">1</a></sup> of <span id=\"p2\"></span><a href=\"http://a.b\">this plant</a> &amp; <math><mi>x</mi></math></p>"), ["The root<x1/> of <x2/><g3>this plant</g3> &"]);
        assert_eq!(sent("<p><span class=\"koboSpan\" id=\"k.1\">One.</span> <span class=\"koboSpan\" id=\"k.2\">Two.</span></p><p>根系\n生长<ruby>根<rt>gen</rt></ruby></p>"), ["One. Two.", "根系生长根"]);
    }

    #[test]
    fn a_box_round_words_set_in_several_ways_stays_one() {
        // The line of volume and issue as PNAS has it, each class drawn with a rule beside it.
        let line = "<div><span class=\"n\"><span class=\"v\"><b>123</b></span> (<span class=\"i\"><b>50</b></span>) <u>e26</u></span><span class=\"d\">pages 3 to 9</span></div>";
        assert_eq!(made(line, false, &|text| text.replace("pages 3 to 9", "第 3 至 9 页")), line.replace("pages 3 to 9", "第 3 至 9 页"));
        // A thing between two runs: each side whole, and nothing left open at the end.
        let line = "<p>as <i>one <b>two</b><img src=\"a.png\"/> <b>three</b></i></p>";
        let out = made(line, false, &|text| text.replace("three", "三"));
        assert!(out.matches("<i>").count() == out.matches("</i>").count() && out.matches("<b>").count() == out.matches("</b>").count() && out.ends_with("三</b></i></p>"), "{out}");
    }

    #[test]
    fn words_change_and_the_rest_stays_to_the_byte() {
        let body = "\n<h1 class='t' id=\"h\">One</h1>\n<!-- c --><p class=\"a\">The <i>Zea</i> root<a href=\"#n\">1</a></p>\n<hr/><pre>x  y</pre>";
        assert_eq!(made(body, false, &|text| text.to_string()), body);
        assert_eq!(made("<p id=\"a\">x <b>b</b> <a id=\"q\" href=\"#z\">y w</a></p>", false, &|_| "甲<g2>乙</g2><g1>丙 & 丁</g1>".into()), "<p id=\"a\">甲<a id=\"q\" href=\"#z\">乙</a><b>丙 &amp; 丁</b></p>");
    }

    #[test]
    fn beside_the_original_a_paragraph_follows_and_the_rest_is_a_line_more() {
        let body = "<h1 id=\"h\"><a href=\"b\"><img src=\"a.png\"/>One</a></h1><p id=\"a\" class=\"c\" lang=\"en\">The <i>Zea</i> root<a id=\"r\" href=\"#n\">1</a></p><ul><li>item</li></ul>";
        let say = |text: &str| match text { "One" => "一", "item" => "项", _ => "<g1>玉米</g1>的根<x2/>" }.to_string();
        assert_eq!(made(body, true, &say), "<h1 id=\"h\"><a href=\"b\"><img src=\"a.png\"/>One</a><br/><span xml:lang=\"zh\">一</span></h1><p id=\"a\" class=\"c\" lang=\"en\">The <i>Zea</i> root<a id=\"r\" href=\"#n\">1</a></p>\n<p class=\"c\" xml:lang=\"zh\"><i>玉米</i>的根<a href=\"#n\">1</a></p><ul><li>item<br/><span xml:lang=\"zh\">项</span></li></ul>");
    }

    #[test]
    fn the_contents_the_title_and_the_language_go_with_the_book() {
        let source = book(OPF, "<p>One root</p>");
        let file = Document::read(Kind::Epub, source.clone()).unwrap();
        assert_eq!(file.units.iter().map(|unit| unit.text.as_str()).collect::<Vec<_>>(), ["Roots", "One root", "One root", "One root"]);
        let write = |both: bool| Zip::read(&file.write(&|at| Some(if at == 0 { "根" } else { "一条根" }.into()), both, "zh", &|_, _| None).unwrap().bytes).unwrap();
        let (only, both) = (write(false), write(true));
        let text = |zip: &Zip, name: &str| zip.text(name).unwrap();
        assert!(text(&only, "O/p.opf").contains("<dc:title>根</dc:title><dc:language>zh</dc:language>"));
        assert!(text(&both, "O/p.opf").contains("<dc:title>Roots</dc:title><dc:language>en-GB</dc:language><dc:language>zh</dc:language>"));
        for zip in [&only, &both] {
            assert!(text(zip, "O/n.xhtml").contains("<a href=\"c.xhtml\">一条根</a>") && text(zip, "O/t.ncx").contains("<navLabel><text>一条根</text>"));
            assert_eq!((zip.names().next(), text(zip, "O/s.css").as_str()), (Some("mimetype"), "p { color: red }"));
        }
        assert!(text(&only, "O/n.xhtml").starts_with("<html lang=\"zh\">") && text(&only, "O/c.xhtml").contains("xhtml\" xml:lang=\"zh\"><head>") && !text(&both, "O/c.xhtml").contains("xhtml\" xml:lang"));
        // What is written is a book `crate::epub` reads.
        assert_eq!(crate::epub::Book::read(&only.write()).unwrap().pieces[0].text.text, "一条根");
    }

    #[test]
    fn references_stay_and_a_book_that_cannot_be_written_says_why() {
        let skipped = |body: &str| chapter(&page(body), false).iter().map(|spot| spot.skip).collect::<Vec<_>>();
        assert_eq!(skipped("<p>Text</p><h2>References</h2><p>Smith J. Roots.</p><h2>Notes</h2><p>More</p>"), [false, false, true, false, false]);
        assert_eq!(skipped("<section epub:type=\"bibliography\"><p>Smith J. Roots.</p></section><p>More</p>"), [true, false]);
        let why = |opf: &str, body: &str| Document::read(Kind::Epub, book(opf, body)).err().unwrap().to_string();
        assert_eq!(why(&OPF.replace("</metadata>", "<meta property=\"rendition:layout\">pre-paginated</meta></metadata>"), "<p>a</p>"), FIXED);
        assert_eq!(why(OPF, "<img src=\"a.png\"/>"), crate::epub::NO_WORDS);
        assert_eq!(Document::read(Kind::Epub, b"no".to_vec()).err().unwrap().to_string(), crate::epub::BROKEN);
    }
}
