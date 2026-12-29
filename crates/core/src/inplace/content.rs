//! A page's content read as the operators it is made of, just far enough to take words out of it: every operator that
//! shows text with the state it is shown in, the forms a page draws among them, and the stream written again without
//! some of the glyphs. Every other byte stays what it was. Which glyph an operator shows is not worked out here but
//! matched with what the interpreter drew (`matched`): it reads fonts, this reads bytes.

use lopdf::{Dictionary, Document, Object, ObjectId, Stream as PdfStream, StringFormat};
use std::ops::Range;

/// How deep forms may stand in each other.
const DEPTH: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Arg {
    Num(f32),
    Name(Vec<u8>),
    Str(Vec<u8>),
    Array(Vec<Arg>),
    Other,
}

/// An operator with its operands: where it stands in the stream.
#[derive(Clone, Debug, PartialEq)]
struct Op<'a> {
    name: &'a [u8],
    span: Range<usize>,
    args: Vec<Arg>,
}

fn white(b: u8) -> bool { matches!(b, 0 | 9 | 10 | 12 | 13 | 32) }
fn delimiter(b: u8) -> bool { matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%') }

struct Reader<'a> { bytes: &'a [u8], at: usize }

impl<'a> Reader<'a> {
    fn skip(&mut self) {
        while let Some(&b) = self.bytes.get(self.at) {
            if white(b) { self.at += 1 } else if b == b'%' { while self.bytes.get(self.at).is_some_and(|b| !matches!(b, 10 | 13)) { self.at += 1 } } else { break }
        }
    }

    fn word(&mut self) -> &'a [u8] {
        let from = self.at;
        while self.bytes.get(self.at).is_some_and(|b| !white(*b) && !delimiter(*b)) { self.at += 1 }
        &self.bytes[from..self.at]
    }

    fn string(&mut self) -> Vec<u8> {
        let (mut out, mut depth) = (vec![], 1);
        self.at += 1;
        while let Some(&b) = self.bytes.get(self.at) {
            self.at += 1;
            match b {
                b'(' => { depth += 1; out.push(b) }
                b')' => { depth -= 1; if depth == 0 { break } out.push(b) }
                b'\\' => {
                    let Some(&next) = self.bytes.get(self.at) else { break };
                    self.at += 1;
                    match next {
                        b'n' => out.push(10),
                        b'r' => out.push(13),
                        b't' => out.push(9),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'0'..=b'7' => {
                            let mut value = u32::from(next - b'0');
                            for _ in 0..2 {
                                let Some(&digit) = self.bytes.get(self.at).filter(|b| (b'0'..=b'7').contains(*b)) else { break };
                                value = value * 8 + u32::from(digit - b'0');
                                self.at += 1;
                            }
                            out.push(value as u8);
                        }
                        13 => if self.bytes.get(self.at) == Some(&10) { self.at += 1 },
                        10 => {}
                        other => out.push(other),
                    }
                }
                13 => { if self.bytes.get(self.at) == Some(&10) { self.at += 1 } out.push(10) }
                b => out.push(b),
            }
        }
        out
    }

    fn hex(&mut self) -> Vec<u8> {
        self.at += 1;
        let mut digits = vec![];
        while let Some(&b) = self.bytes.get(self.at) {
            self.at += 1;
            if b == b'>' { break }
            if let Some(digit) = (b as char).to_digit(16) { digits.push(digit as u8) }
        }
        if digits.len() % 2 == 1 { digits.push(0) }
        digits.chunks(2).map(|pair| pair[0] * 16 + pair[1]).collect()
    }

    /// An operand, or the operator's name.
    fn next(&mut self, depth: usize) -> Option<Result<Arg, &'a [u8]>> {
        self.skip();
        let b = *self.bytes.get(self.at)?;
        Some(match b {
            b'(' => Ok(Arg::Str(self.string())),
            b'<' if self.bytes.get(self.at + 1) == Some(&b'<') => {
                self.at += 2;
                self.until(b'>', depth);
                self.at = (self.at + 1).min(self.bytes.len());
                Ok(Arg::Other)
            }
            b'<' => Ok(Arg::Str(self.hex())),
            b'[' => { self.at += 1; Ok(Arg::Array(self.until(b']', depth))) }
            b'/' => { self.at += 1; Ok(Arg::Name(unescaped(self.word()))) }
            b')' | b'>' | b']' | b'{' | b'}' => { self.at += 1; Ok(Arg::Other) }
            _ => {
                let word = self.word();
                match number(word) {
                    Some(number) => Ok(Arg::Num(number)),
                    None if matches!(word, b"true" | b"false" | b"null") => Ok(Arg::Other),
                    None => Err(word),
                }
            }
        })
    }

    fn until(&mut self, close: u8, depth: usize) -> Vec<Arg> {
        let mut out = vec![];
        loop {
            self.skip();
            match self.bytes.get(self.at) {
                None => break,
                Some(b) if *b == close => { self.at += 1; break }
                Some(_) if depth > 20 => self.at += 1,
                Some(_) => if let Some(Ok(arg)) = self.next(depth + 1) { out.push(arg) },
            }
        }
        out
    }

    /// Past the bytes of a picture written into the stream, which begin after `ID`: to its `EI`.
    fn picture(&mut self) {
        self.at += 1;
        let mut at = self.at;
        while at + 2 <= self.bytes.len() {
            let ends = &self.bytes[at..at + 2] == b"EI" && at > 0 && white(self.bytes[at - 1]) && self.bytes.get(at + 2).is_none_or(|b| white(*b));
            // What comes after a picture is operators again, not more of its bytes.
            if ends && self.bytes[at + 2..].iter().take(12).all(|b| white(*b) || (32..127).contains(b)) { self.at = at + 2; return }
            at += 1;
        }
        self.at = self.bytes.len();
    }
}

fn number(word: &[u8]) -> Option<f32> {
    if !word.first().is_some_and(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')) { return None }
    let text = std::str::from_utf8(word).ok()?;
    // `--5` and `5-3`, as some programs write.
    text.parse().ok().or_else(|| text.trim_start_matches('-').split('-').next()?.parse::<f32>().ok().map(|number| if text.starts_with('-') { -number } else { number }))
}

fn unescaped(name: &[u8]) -> Vec<u8> {
    let (mut out, mut at) = (vec![], 0);
    while at < name.len() {
        let digits = (name[at] == b'#').then(|| name.get(at + 1..at + 3).and_then(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok())).flatten();
        match digits { Some(byte) => { out.push(byte); at += 3 } None => { out.push(name[at]); at += 1 } }
    }
    out
}

fn ops(bytes: &[u8]) -> Vec<Op<'_>> {
    let mut reader = Reader { bytes, at: 0 };
    let (mut out, mut args, mut from) = (vec![], vec![], None);
    loop {
        reader.skip();
        let start = reader.at;
        match reader.next(0) {
            None => break,
            Some(Ok(arg)) => { from.get_or_insert(start); args.push(arg) }
            Some(Err(name)) => {
                if name.is_empty() { reader.at += 1; continue }
                if name == b"ID" { reader.picture() }
                out.push(Op { name, span: from.take().unwrap_or(start)..reader.at, args: std::mem::take(&mut args) });
            }
        }
    }
    out
}

/// A piece of what an operator shows: codes, or a step along the line.
#[derive(Clone, Debug, PartialEq)]
enum Item { Codes(Vec<u8>), Step(f32) }

/// An operator that shows text, and the state it does so in.
#[derive(Clone, Debug)]
pub(super) struct Show {
    span: Range<usize>,
    /// What it does before it shows anything: `'` and `"` go to the next line, `"` sets the spacing.
    before: String,
    items: Vec<Item>,
    /// The font as the resources name it.
    pub font: Option<Object>,
    /// What the font calls itself.
    pub face: String,
    size: f32,
    spacing: f32,
    word_spacing: f32,
    render: i64,
    /// Its glyphs as the interpreter drew them, by number, with how many bytes of code each takes (`matched`).
    pub glyphs: Vec<(usize, usize)>,
}

impl Show {
    fn codes(&self) -> Vec<u8> {
        self.items.iter().flat_map(|item| match item { Item::Codes(codes) => codes.as_slice(), Item::Step(_) => &[] }).copied().collect()
    }
}

#[derive(Clone, Debug)]
enum Piece {
    Show(Show),
    Form { span: Range<usize>, id: ObjectId, stream: Content },
    /// A `Q` with no `q` before it, which would undo what is put round the page.
    Loose(Range<usize>),
}

/// A stream of a page, or of a form it draws.
#[derive(Clone, Debug, Default)]
pub(super) struct Content {
    bytes: Vec<u8>,
    resources: Dictionary,
    pieces: Vec<Piece>,
    /// How many `q` have no `Q`.
    open: usize,
}

#[derive(Clone, Default)]
struct State { font: Option<Object>, face: String, size: f32, spacing: f32, word_spacing: f32, render: i64 }

/// The bytes of a stream, decoded.
pub(super) type Decode<'a> = &'a dyn Fn(ObjectId) -> Option<Vec<u8>>;

pub(super) fn direct(doc: &Document, object: &Object) -> Option<Dictionary> {
    match doc.dereference(object).ok()?.1 { Object::Dictionary(dict) => Some(dict.clone()), Object::Stream(stream) => Some(stream.dict.clone()), _ => None }
}

fn entry(doc: &Document, resources: &Dictionary, kind: &[u8], name: &[u8]) -> Option<Object> {
    direct(doc, resources.get(kind).ok()?)?.get(name).ok().cloned()
}

/// A page's stream taken apart; none when it cannot be.
pub(super) fn read(doc: &Document, decode: Decode, bytes: Vec<u8>, resources: Dictionary) -> Option<Content> {
    stream(doc, decode, bytes, resources, State::default(), 0)
}

fn stream(doc: &Document, decode: Decode, bytes: Vec<u8>, resources: Dictionary, mut state: State, depth: usize) -> Option<Content> {
    if depth > DEPTH { return None }
    let (mut pieces, mut saved) = (vec![], vec![]);
    for op in ops(&bytes) {
        let num = |at: usize| match op.args.get(at) { Some(Arg::Num(number)) => *number, _ => 0. };
        let name = |at: usize| match op.args.get(at) { Some(Arg::Name(name)) => Some(name.as_slice()), _ => None };
        match op.name {
            b"q" => saved.push(state.clone()),
            b"Q" => match saved.pop() { Some(before) => state = before, None => pieces.push(Piece::Loose(op.span)) },
            b"Tc" => state.spacing = num(0),
            b"Tw" => state.word_spacing = num(0),
            b"Tr" => state.render = num(0) as i64,
            b"Tf" => {
                state.font = name(0).and_then(|name| entry(doc, &resources, b"Font", name));
                // Chromium's Type 3 subsets have no BaseFont. Their descriptor still names the family and weight.
                state.face = state.font.as_ref().and_then(|font| direct(doc, font)).and_then(|font| {
                    let name = |dict: &Dictionary, key: &[u8]| dict.get(key).and_then(Object::as_name).ok().map(|name| String::from_utf8_lossy(name).into_owned());
                    name(&font, b"BaseFont").or_else(|| name(&direct(doc, font.get(b"FontDescriptor").ok()?)?, b"FontName"))
                }).unwrap_or_default();
                state.size = num(1);
            }
            b"gs" => {
                // A font may be set by a graphics state too.
                let font = name(0).and_then(|name| entry(doc, &resources, b"ExtGState", name)).and_then(|set| direct(doc, &set)).is_some_and(|set| set.has(b"Font"));
                if font { return None }
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                let mut before = String::new();
                if op.name == b"\"" {
                    (state.word_spacing, state.spacing) = (num(0), num(1));
                    before = format!("{} Tw {} Tc ", state.word_spacing, state.spacing);
                }
                if matches!(op.name, b"'" | b"\"") { before.push_str("T* ") }
                let items = match op.args.last() {
                    Some(Arg::Str(codes)) => vec![Item::Codes(codes.clone())],
                    Some(Arg::Array(items)) => items.iter().filter_map(|item| match item { Arg::Str(codes) => Some(Item::Codes(codes.clone())), Arg::Num(step) => Some(Item::Step(*step)), _ => None }).collect(),
                    _ => vec![],
                };
                pieces.push(Piece::Show(Show { span: op.span, before, items, font: state.font.clone(), face: state.face.clone(), size: state.size, spacing: state.spacing, word_spacing: state.word_spacing, render: state.render, glyphs: vec![] }));
            }
            b"Do" => {
                let Some(Object::Reference(id)) = name(0).and_then(|name| entry(doc, &resources, b"XObject", name)) else { continue };
                let Some(dict) = direct(doc, &Object::Reference(id)) else { continue };
                if dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Form") { continue }
                let own = dict.get(b"Resources").ok().and_then(|own| direct(doc, own)).unwrap_or_else(|| resources.clone());
                let inner = stream(doc, decode, decode(id)?, own, state.clone(), depth + 1)?;
                // One that shows no text is let be.
                if inner.shows() { pieces.push(Piece::Form { span: op.span, id, stream: inner }) }
            }
            _ => {}
        }
    }
    Some(Content { open: saved.len(), bytes, resources, pieces })
}

/// A glyph as far as an operator is told by it.
pub(super) struct Drawn { pub code: u32, pub width: f32 }

impl Content {
    fn shows(&self) -> bool {
        self.pieces.iter().any(|piece| matches!(piece, Piece::Show(_) | Piece::Form { .. }))
    }

    pub fn left_open(&self) -> usize { self.open }

    /// Every operator that shows text, in the order they are drawn.
    pub fn each<'a>(&'a self, to: &mut dyn FnMut(&'a Show)) {
        for piece in &self.pieces {
            match piece { Piece::Show(show) => to(show), Piece::Form { stream, .. } => stream.each(to), Piece::Loose(_) => {} }
        }
    }

    fn each_mut(&mut self, to: &mut dyn FnMut(&mut Show)) {
        for piece in &mut self.pieces {
            match piece { Piece::Show(show) => to(show), Piece::Form { stream, .. } => stream.each_mut(to), Piece::Loose(_) => {} }
        }
    }

    /// Say of each operator which glyphs it drew: `runs` are the interpreter's, one after another, by the numbers of
    /// their glyphs. False when the two do not tell of the same page, and nothing can be taken out of it.
    pub fn matched(&mut self, glyphs: &[Drawn], runs: &[Range<usize>]) -> bool {
        let (mut at, mut agree) = (0, true);
        self.each_mut(&mut |show| {
            let codes = show.codes();
            if !agree || codes.is_empty() { return }
            let Some(run) = runs.get(at) else { agree = false; return };
            at += 1;
            // Filled and drawn round: the same glyphs twice.
            if matches!(show.render, 2 | 6) && runs.get(at).is_some_and(|twice| twice.len() == run.len()) { at += 1 }
            match lengths(&codes, run.clone().map(|glyph| glyphs[glyph].code)) {
                Some(lengths) => show.glyphs = run.clone().zip(lengths).collect(),
                None => agree = false,
            }
        });
        agree && at == runs.len()
    }

    /// The stream without the glyphs that are `gone`, each step they made along the line kept. Forms it changes are
    /// written as new ones, since another page may draw them too. With the stream come its resources.
    pub fn without(&self, doc: &mut Document, glyphs: &[Drawn], gone: &dyn Fn(usize) -> bool) -> Option<(Vec<u8>, Dictionary)> {
        let mut out = Vec::with_capacity(self.bytes.len());
        let mut resources = self.resources.clone();
        let mut forms = vec![];
        let mut last = 0;
        for piece in &self.pieces {
            match piece {
                Piece::Loose(span) => {
                    out.extend_from_slice(&self.bytes[last..span.start]);
                    last = span.end;
                }
                Piece::Show(show) if show.glyphs.iter().any(|(glyph, _)| gone(*glyph)) => {
                    // Shown and cut to at once, or set in no size: not to be taken out.
                    if show.render >= 4 || show.size == 0. { return None }
                    out.extend_from_slice(&self.bytes[last..show.span.start]);
                    out.extend_from_slice(show.without(glyphs, gone).as_bytes());
                    last = show.span.end;
                }
                Piece::Show(_) => {}
                Piece::Form { span, id, stream } => {
                    let mut any = false;
                    stream.each(&mut |show| any |= show.glyphs.iter().any(|(glyph, _)| gone(*glyph)));
                    if !any { continue }
                    let (bytes, own) = stream.without(doc, glyphs, gone)?;
                    let mut dict = direct(doc, &Object::Reference(*id))?;
                    for key in [b"Filter".as_slice(), b"DecodeParms", b"Length"] { dict.remove(key); }
                    dict.set("Resources", own);
                    let id = doc.add_object(PdfStream::new(dict, bytes));
                    let name = format!("WispForm{}", id.0);
                    out.extend_from_slice(&self.bytes[last..span.start]);
                    out.extend_from_slice(format!("/{name} Do").as_bytes());
                    last = span.end;
                    forms.push((name, id));
                }
            }
        }
        out.extend_from_slice(&self.bytes[last..]);
        for _ in 0..self.open { out.extend_from_slice(b" Q") }
        if !forms.is_empty() {
            let mut known = resources.get(b"XObject").ok().and_then(|known| direct(doc, known)).unwrap_or_default();
            for (name, id) in forms { known.set(name, id) }
            resources.set("XObject", known);
        }
        Some((out, resources))
    }
}

impl Show {
    fn without(&self, glyphs: &[Drawn], gone: &dyn Fn(usize) -> bool) -> String {
        let mut out = format!("{}[", self.before);
        let (mut kept, mut step) = (String::new(), 0f32);
        let mut flush = |kept: &mut String, step: &mut f32| {
            if !kept.is_empty() { out.push_str(&format!("<{kept}>")); kept.clear() }
            if *step != 0. { out.push_str(&format!("{step}")); *step = 0. }
        };
        let mut shown = self.glyphs.iter();
        for item in &self.items {
            match item {
                Item::Step(by) => step += by,
                Item::Codes(codes) => {
                    let mut at = 0;
                    while at < codes.len() {
                        let Some((glyph, bytes)) = shown.next() else { break };
                        let code = &codes[at..(at + bytes).min(codes.len())];
                        at += bytes;
                        if gone(*glyph) {
                            let space = if code == [32] { self.word_spacing } else { 0. };
                            step -= glyphs[*glyph].width + (self.spacing + space) * 1000. / self.size;
                        } else {
                            if step != 0. { flush(&mut kept, &mut step) }
                            code.iter().for_each(|b| kept.push_str(&format!("{b:02X}")));
                        }
                    }
                }
            }
        }
        flush(&mut kept, &mut step);
        out.push_str("]TJ");
        out
    }
}

/// How many bytes each code of a string takes, the codes being known: all one, all two, or each by itself.
fn lengths(codes: &[u8], known: impl ExactSizeIterator<Item = u32> + Clone) -> Option<Vec<usize>> {
    let count = known.len();
    if count == codes.len() && codes.iter().zip(known.clone()).all(|(byte, code)| u32::from(*byte) == code) { return Some(vec![1; count]) }
    if count * 2 == codes.len() && codes.chunks(2).zip(known.clone()).all(|(two, code)| u32::from(two[0]) * 256 + u32::from(two[1]) == code) { return Some(vec![2; count]) }
    let (mut at, mut out) = (0, vec![]);
    for code in known {
        let len = (1..=4).find(|len| codes.get(at..at + len).is_some_and(|bytes| bytes.iter().fold(0, |code, byte| code << 8 | u32::from(*byte)) == code))?;
        out.push(len);
        at += len;
    }
    (at == codes.len()).then_some(out)
}

/// A string of codes as a stream writes it.
pub(super) fn hex(codes: &[u8]) -> Object { Object::String(codes.to_vec(), StringFormat::Hexadecimal) }

impl Show {
    /// The bytes of the code of its nth glyph.
    pub fn code(&self, nth: usize) -> Vec<u8> {
        let from: usize = self.glyphs[..nth].iter().map(|(_, bytes)| bytes).sum();
        let codes = self.codes();
        codes[from..(from + self.glyphs[nth].1).min(codes.len())].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(content: &str) -> Content {
        read(&Document::new(), &|_| None, content.as_bytes().to_vec(), Dictionary::new()).unwrap()
    }

    fn drawn(text: &str) -> Vec<Drawn> { text.bytes().map(|b| Drawn { code: u32::from(b), width: 500. }).collect() }

    #[test]
    fn operators_are_read_whatever_stands_between_them() {
        let read = ops(b"q 1 0 0 1 0 0 cm % a (note\n/F#31 12 Tf (a\\)\\101(b)) Tj <</A [1]>> BDC BI /W 2 ID \x00EI\xff EI Q");
        assert_eq!(read.iter().map(|op| op.name).collect::<Vec<_>>(), [b"q".as_slice(), b"cm", b"Tf", b"Tj", b"BDC", b"BI", b"ID", b"Q"]);
        assert_eq!((&read[2].args[0], &read[3].args[0]), (&Arg::Name(b"F1".to_vec()), &Arg::Str(b"a)A(b)".to_vec())));
    }

    #[test]
    fn glyphs_go_and_the_others_stay_where_they_stand() {
        let mut content = page("Q q BT /F 10 Tf 1 Tc (ab) Tj [(c) -200 (d e)] TJ (f) ' ET");
        let glyphs = drawn("abcd ef");
        assert!(content.matched(&glyphs, &[0..2, 2..6, 6..7]));
        let (bytes, _) = content.without(&mut Document::new(), &glyphs, &|glyph| [1, 3, 4, 6].contains(&glyph)).unwrap();
        // Each 500 wide and a point of spacing at ten points.
        assert_eq!(String::from_utf8(bytes).unwrap(), " q BT /F 10 Tf 1 Tc [<61>-600]TJ [<63>-1400<65>]TJ T* [-600]TJ ET Q");
        assert!(!page("(ab) Tj").matched(&glyphs, std::slice::from_ref(&(0..1))) && !page("(ab) Tj").matched(&glyphs, &[0..2, 2..3]));
    }

    #[test]
    fn codes_of_two_bytes_and_of_both_kinds() {
        assert_eq!(lengths(&[0, 65, 0, 66], [65, 66].into_iter()), Some(vec![2, 2]));
        assert_eq!(lengths(&[65, 0x81, 0x40], [65, 0x8140].into_iter()), Some(vec![1, 2]));
        assert_eq!(lengths(&[65], [66].into_iter()), None);
    }
}
