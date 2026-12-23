//! A paragraph as a model is sent it: its words, with what is not words standing in them as signs. `<g1>…</g1>` is
//! words set another way than most of the paragraph (bold, raised, a link), `<x2/>` is something that is no text at
//! all (a picture, a formula, a citation's field, a footnote's number). The signs are XLIFF's, which models have seen.
//!
//! What comes back is put together again whatever a model made of the signs: one it left out is not lost (a thing goes
//! to the end of the paragraph, a setting is let go of), one it made up is dropped.

/// Something that is no text: how the file writes it, what it reads as (a citation's words), and whether a second one
/// of it may stand in the file (a formula may, a bookmark may not).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Atom {
    pub raw: String,
    pub shown: String,
    pub copy: bool,
}

/// What a paragraph is made of, `look` being a number the caller gives to a way of setting words.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Node {
    Text(usize, String),
    Atom(Atom),
    /// Something round words: a link, a bookmark over them. `once`: the file may have it only once.
    Wrap { open: String, close: String, once: bool, inner: Vec<Node> },
}

#[derive(Clone, Debug, PartialEq)]
enum Mark {
    Look(usize),
    Wrap { open: String, close: String, once: bool, look: usize },
    Atom(Atom),
}

/// A paragraph ready to be sent: what stands before its first word and after its last is not sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Line {
    lead: Vec<Atom>,
    tail: Vec<Atom>,
    /// The white space the paragraph opens with (an indent typed as spaces).
    pad: String,
    pub sent: String,
    marks: Vec<Mark>,
    base: usize,
}

fn silent(node: &Node) -> bool {
    match node {
        Node::Text(_, text) => text.trim().is_empty(),
        Node::Atom(_) => true,
        Node::Wrap { inner, .. } => inner.iter().all(silent),
    }
}

/// A node that says nothing, as one thing.
fn flat(node: Node, run: &dyn Fn(usize, &str) -> String) -> Atom {
    match node {
        Node::Atom(atom) => atom,
        Node::Text(look, text) => Atom { raw: run(look, &text), shown: text, copy: true },
        Node::Wrap { open, close, inner, .. } => {
            let inner: Vec<Atom> = inner.into_iter().map(|node| flat(node, run)).collect();
            Atom { raw: format!("{open}{}{close}", inner.iter().map(|atom| atom.raw.as_str()).collect::<String>()), shown: inner.iter().map(|atom| atom.shown.as_str()).collect(), copy: false }
        }
    }
}

/// The look most letters of these nodes have.
fn dominant(nodes: &[Node]) -> usize {
    fn count(nodes: &[Node], tally: &mut Vec<(usize, usize)>) {
        for node in nodes {
            match node {
                Node::Text(look, text) => {
                    let letters = text.chars().filter(|c| !c.is_whitespace()).count();
                    match tally.iter_mut().find(|(known, _)| known == look) { Some((_, sum)) => *sum += letters, None => tally.push((*look, letters)) }
                }
                Node::Wrap { inner, .. } => count(inner, tally),
                Node::Atom(_) => {}
            }
        }
    }
    let mut tally = vec![];
    count(nodes, &mut tally);
    // The first of those that tie.
    tally.iter().rev().max_by_key(|(_, sum)| *sum).map_or(0, |(look, _)| *look)
}

impl Line {
    /// A paragraph of these nodes; `run` writes words in a look, for the white space that goes along with a picture.
    pub fn new(mut nodes: Vec<Node>, run: &dyn Fn(usize, &str) -> String) -> Line {
        let mut line = Line::default();
        // What stands round the words is taken off from outside in; something round all of them is no sign to send.
        loop {
            let first = nodes.iter().position(|node| !silent(node));
            let Some(first) = first else {
                line.lead.extend(nodes.into_iter().map(|node| flat(node, run)));
                return line;
            };
            let last = nodes.iter().rposition(|node| !silent(node)).unwrap_or(first);
            let after: Vec<Atom> = nodes.split_off(last + 1).into_iter().map(|node| flat(node, run)).collect();
            line.tail.splice(0..0, after);
            let mut rest = nodes.split_off(first);
            line.lead.extend(nodes.into_iter().map(|node| flat(node, run)));
            if rest.len() == 1 && matches!(rest[0], Node::Wrap { .. }) {
                let Some(Node::Wrap { open, close, inner, .. }) = rest.pop() else { unreachable!("looked at just now") };
                line.lead.push(Atom { raw: open, ..Atom::default() });
                line.tail.insert(0, Atom { raw: close, ..Atom::default() });
                nodes = inner;
                continue;
            }
            nodes = rest;
            break;
        }
        line.base = dominant(&nodes);
        let base = line.base;
        line.put(nodes, base);
        let body = line.sent.trim_start();
        line.pad = line.sent[..line.sent.len() - body.len()].to_string();
        line.sent = body.trim_end().to_string();
        line
    }

    fn put(&mut self, nodes: Vec<Node>, within: usize) {
        let mut nodes = nodes.into_iter().peekable();
        while let Some(node) = nodes.next() {
            match node {
                Node::Text(look, mut text) => {
                    // Neighbours in one look are one stretch; white space alone has none of its own.
                    while let Some(Node::Text(next, more)) = nodes.peek() && (*next == look || more.trim().is_empty()) {
                        text.push_str(more);
                        nodes.next();
                    }
                    if look == within || text.trim().is_empty() {
                        self.sent.push_str(&text);
                    } else {
                        self.marks.push(Mark::Look(look));
                        let n = self.marks.len();
                        // White space at its edges stays outside, where a model leaves it alone.
                        let (body, start) = (text.trim(), text.len() - text.trim_start().len());
                        self.sent.push_str(&format!("{}<g{n}>{body}</g{n}>{}", &text[..start], &text[start + body.len()..]));
                    }
                }
                Node::Atom(atom) => {
                    self.marks.push(Mark::Atom(atom));
                    self.sent.push_str(&format!("<x{}/>", self.marks.len()));
                }
                Node::Wrap { open, close, once, inner } => {
                    let look = dominant(&inner);
                    self.marks.push(Mark::Wrap { open, close, once, look });
                    let n = self.marks.len();
                    self.sent.push_str(&format!("<g{n}>"));
                    self.put(inner, look);
                    self.sent.push_str(&format!("</g{n}>"));
                }
            }
        }
    }

    /// The look most of its words have.
    pub fn base(&self) -> usize { self.base }

    /// Whether there is something to translate.
    pub fn empty(&self) -> bool {
        self.sent.is_empty()
    }

    /// The paragraph's content with `said` for its words. `copy`: it stands beside the original, so nothing the file
    /// may have only once is in it, a citation's field being its words.
    pub fn written(&self, said: &str, copy: bool, run: &dyn Fn(usize, &str) -> String) -> String {
        let mut out = Out { body: String::new(), text: String::new(), look: self.base, run };
        let atom = |out: &mut Out, atom: &Atom| if !copy || atom.copy { out.raw(&atom.raw) } else if !atom.shown.is_empty() { out.text.push_str(&atom.shown) };
        // A formula or a note's number at an edge is of the sentence; what the file may have only once is not.
        self.lead.iter().filter(|atom| !copy || atom.copy).for_each(|atom| out.raw(&atom.raw));
        out.text.push_str(&self.pad);
        let mut used = vec![false; self.marks.len()];
        // The signs open at a place: which, and whether its opening was written.
        let mut open: Vec<(usize, bool)> = vec![];
        let end = |out: &mut Out, (n, wrote): (usize, bool)| if wrote && let Mark::Wrap { close, .. } = &self.marks[n] { out.raw(close) };
        let look = |open: &[(usize, bool)]| open.last().map_or(self.base, |(n, _)| match self.marks[*n] { Mark::Look(look) | Mark::Wrap { look, .. } => look, Mark::Atom(_) => self.base });
        for piece in pieces(said.trim()) {
            match piece {
                Piece::Text(text) => out.text.push_str(text),
                Piece::Open(n) => {
                    let Some(mark) = self.marks.get(n) else { continue };
                    let wrote = match mark {
                        Mark::Look(_) => false,
                        Mark::Wrap { open, once, .. } if !copy && !(*once && used[n]) => { out.raw(open); true }
                        Mark::Wrap { .. } => false,
                        Mark::Atom(_) => continue,
                    };
                    used[n] = true;
                    open.push((n, wrote));
                    out.set(look(&open));
                }
                Piece::Close(n) => {
                    let Some(at) = open.iter().rposition(|(m, _)| *m == n) else { continue };
                    while open.len() > at { let one = open.pop().expect("there is one past `at`"); end(&mut out, one) }
                    out.set(look(&open));
                }
                Piece::Thing(n) => {
                    if let Some(Mark::Atom(thing)) = self.marks.get(n) && !std::mem::replace(&mut used[n], true) { atom(&mut out, thing) }
                }
            }
        }
        while let Some(one) = open.pop() { end(&mut out, one) }
        out.set(self.base);
        // What was left out of the translation is not lost.
        for (mark, used) in self.marks.iter().zip(&used) {
            if *used { continue }
            match mark {
                Mark::Atom(thing) => atom(&mut out, thing),
                // A bookmark or a link with nothing under it: a bookmark is what others point to.
                Mark::Wrap { open, close, once: true, .. } if !copy => out.raw(&format!("{open}{close}")),
                _ => {}
            }
        }
        self.tail.iter().filter(|atom| !copy || atom.copy).for_each(|atom| out.raw(&atom.raw));
        out.flush();
        out.body
    }
}

struct Out<'a> {
    body: String,
    text: String,
    look: usize,
    run: &'a dyn Fn(usize, &str) -> String,
}

impl Out<'_> {
    fn flush(&mut self) {
        if !self.text.is_empty() { self.body.push_str(&(self.run)(self.look, &std::mem::take(&mut self.text))) }
    }
    fn set(&mut self, look: usize) {
        if look != self.look { self.flush(); self.look = look }
    }
    fn raw(&mut self, raw: &str) {
        self.flush();
        self.body.push_str(raw);
    }
}

enum Piece<'a> {
    Text(&'a str),
    /// By place among the marks, from 0.
    Open(usize),
    Close(usize),
    Thing(usize),
}

/// The sign `text` starts with, and its length.
fn sign(text: &str) -> Option<(Piece<'static>, usize)> {
    let end = text.find('>').filter(|end| *end <= 12)?;
    let inner = text[1..end].trim();
    let (closing, inner) = inner.strip_prefix('/').map_or((false, inner), |rest| (true, rest.trim()));
    let (empty, inner) = inner.strip_suffix('/').map_or((false, inner), |rest| (true, rest.trim()));
    let kind = inner.chars().next().filter(|c| matches!(c, 'g' | 'x' | 'G' | 'X'))?;
    let n = inner[1..].trim().parse::<usize>().ok()?.checked_sub(1)?;
    Some((match (kind.to_ascii_lowercase(), closing) {
        ('g', false) if !empty => Piece::Open(n),
        ('g', true) => Piece::Close(n),
        ('x', false) => Piece::Thing(n),
        // `</x1>`, `<g1/>`: nothing.
        _ => Piece::Text(""),
    }, end + 1))
}

fn pieces(text: &str) -> Vec<Piece<'_>> {
    let (mut out, mut from, mut at) = (vec![], 0, 0);
    while let Some(found) = text[at..].find('<') {
        let start = at + found;
        match sign(&text[start..]) {
            Some((piece, len)) => {
                if start > from { out.push(Piece::Text(&text[from..start])) }
                out.push(piece);
                (from, at) = (start + len, start + len);
            }
            None => at = start + 1,
        }
    }
    if from < text.len() { out.push(Piece::Text(&text[from..])) }
    out
}

/// Whether every thing of `sent` is in `said`, once: what a translation is asked for again over.
pub(super) fn kept(sent: &str, said: &str) -> bool {
    let things = |text: &str| {
        let mut out: Vec<usize> = pieces(text).into_iter().filter_map(|piece| match piece { Piece::Thing(n) => Some(n), _ => None }).collect();
        out.sort_unstable();
        out
    };
    things(sent) == things(said)
}

/// What a model wrote without the signs it had no reason to write: those it copied from what it is told of them
/// (`<x/>`, `<xN/>`), and the HTML it writes a raised number in (`<sup>92</sup>` for `⁹²`). They are no signs, so they
/// would stand in the file as they are. One the source has itself, as Markdown may, is the text's.
pub(super) fn tidied(sent: &str, said: &str) -> String {
    let (mut out, mut rest) = (String::new(), said);
    // Where the words of a `<sup>` or `<sub>` not closed yet begin, and whether they are raised.
    let mut small: Option<(usize, bool)> = None;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let written = rest.find('>').filter(|end| *end <= 12).map(|end| &rest[..=end]).filter(|tag| !sent.contains(tag));
        let name = written.map(|tag| tag[1..tag.len() - 1].replace([' ', '/'], "").to_ascii_lowercase());
        match (name.as_deref(), written) {
            (Some(name @ ("sup" | "sub")), Some(tag)) => {
                if !tag.contains('/') { small = Some((out.len(), name == "sup")) }
                else if let Some((from, raised)) = small.take() && let Some(set) = super::pdf::small(&out[from..], raised) { out.replace_range(from.., &set) }
                rest = &rest[tag.len()..];
            }
            (Some("x" | "xn" | "g" | "gn" | "b" | "i" | "u" | "em" | "strong"), Some(tag)) => rest = &rest[tag.len()..],
            _ => { out.push('<'); rest = &rest[1..] }
        }
    }
    out.push_str(rest);
    out
}

/// Whether the number of a paragraph (`</p3>`) stands in a text.
pub(super) fn numbered(text: &str) -> bool {
    text.match_indices("</p").any(|(at, sign)| text[at + sign.len()..].split_once('>').is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
}

/// The words of a text without its signs.
pub(super) fn plain(text: &str) -> String {
    pieces(text).into_iter().filter_map(|piece| match piece { Piece::Text(text) => Some(text), _ => None }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(look: usize, text: &str) -> String { format!("[{look}:{text}]") }
    fn atom(raw: &str, shown: &str, copy: bool) -> Node { Node::Atom(Atom { raw: raw.into(), shown: shown.into(), copy }) }
    fn text(look: usize, text: &str) -> Node { Node::Text(look, text.into()) }

    #[test]
    fn signs_stand_for_what_is_no_plain_word_and_come_back_as_it() {
        let line = Line::new(vec![
            atom("{pic}", "", false), text(0, "The long roots of "), text(1, "Arabidopsis"), text(1, " thaliana "), text(0, "grow"), atom("{cite}", "[1]", false),
            Node::Wrap { open: "(".into(), close: ")".into(), once: true, inner: vec![text(2, "fast")] }, text(0, ". "), atom("{end}", "", false),
        ], &run);
        assert_eq!(line.sent, "The long roots of <g1>Arabidopsis thaliana</g1> grow<x2/><g3>fast</g3>.");
        // In another order, as another language has it.
        assert_eq!(line.written("<g1>拟南芥</g1>的根长得<g3>快</g3><x2/>。", false, &run), "{pic}[1:拟南芥][0:的根长得]([2:快]){cite}[0:。]{end}");
        // Beside the original: a citation is its words, and nothing the file may have only once.
        assert_eq!(line.written("<g1>拟南芥</g1>的根长得<g3>快</g3><x2/>。", true, &run), "[1:拟南芥][0:的根长得][2:快][0:[1]。]");
    }

    #[test]
    fn nothing_is_lost_whatever_a_model_makes_of_the_signs() {
        let line = Line::new(vec![text(0, "a "), atom("{x}", "", false), text(0, " b "), Node::Wrap { open: "(".into(), close: ")".into(), once: true, inner: vec![text(0, "c")] }, text(0, " d")], &run);
        assert_eq!(line.sent, "a <x1/> b <g2>c</g2> d");
        // Left out, made up, said twice, never closed, crossed.
        assert_eq!(line.written("甲乙", false, &run), "[0:甲乙]{x}()");
        assert_eq!(line.written("甲<x1/><x1/><x9/><g7>乙</g7><g2>丙", false, &run), "[0:甲]{x}[0:乙]([0:丙])");
        assert!(kept("a <x1/> b", "甲< x1 />乙") && !kept("a <x1/> b", "甲乙") && !kept("a <x1/>", "<x1/><x1/>"));
        // What only looks like a sign is text.
        assert_eq!(plain("p <0.05, <g1>n</g1> < 3 <b>x</b>"), "p <0.05, n < 3 <b>x</b>");
    }

    #[test]
    fn what_a_model_makes_up_of_the_signs_is_not_left_in_the_text() {
        // As models wrote them, in a paper's abstract and its methods.
        assert_eq!(tidied("restricted to Arabidopsis callus", "仅限于<x/>拟南芥愈伤组织"), "仅限于拟南芥愈伤组织");
        assert_eq!(tidied("during <g1>de novo</g1> organogenesis", "在<xN/><g1>从头</g1>器官发生中"), "在<g1>从头</g1>器官发生中");
        assert_eq!(tidied("modifications⁹³,⁹⁴.", "修改<sup>93,94</sup>。用 H<sub>2</sub>O"), "修改⁹³,⁹⁴。用 H₂O");
        // No small letter for it: the words alone.
        assert_eq!(tidied("a", "甲<sup>乙</sup>，<b>丙</b>"), "甲乙，丙");
        // The text's own, signs that are numbered, and what is no tag at all.
        for (sent, said) in [("x<sup>2</sup> and <b>y</b>", "x<sup>2</sup> 与 <b>y</b>"), ("a <x1/>", "甲 <x1/><g2>乙</g2>"), ("p < 0.05", "p < 0.05，n > 3，**P <0.01"), ("a", "甲<")] {
            assert_eq!(tidied(sent, said), said);
        }
    }

    #[test]
    fn what_is_round_all_the_words_is_not_sent() {
        let line = Line::new(vec![Node::Wrap { open: "(".into(), close: ")".into(), once: true, inner: vec![atom("{a}", "", false), text(3, "  Title ")] }], &run);
        assert_eq!((line.sent.as_str(), line.base), ("Title", 3));
        assert_eq!(line.written("题目", false, &run), "({a}[3:  题目])");
        assert!(Line::new(vec![atom("{a}", "", false), text(0, " ")], &run).empty());
    }
}
