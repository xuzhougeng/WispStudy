//! A formula in TeX as MathML, which a browser sets by itself: for a page handed to someone else (`webshare`), which
//! loads nothing from the network and brings no fonts or scripts for its formulas. The TeX is read by the reader of
//! Word's equations (`omml`), so what is known there is known here, and what is not is an error here too: whoever
//! asked keeps the TeX as words.
//!
//! Only what browsers agree on is written (MathML Core): letters by `mi`, `mn`, `mo`, and what Core has no element
//! for (a box, a stroke through, a face) as CSS on the element.

use super::{Class, Face, Node, Reader, class};
use crate::manuscript::xml_escape;

/// `tex` as a `<math>` element, or what is wrong with it. `display` is whether it stands alone.
pub fn mathml(tex: &str, display: bool) -> Result<String, String> {
    let mut reader = Reader { chars: tex.chars().collect(), at: 0, face: Face::Auto, color: None, display, depth: 0 };
    let rows = reader.rows(None)?;
    if rows.iter().any(|row| row.len() > 1) { return Err("&".into()) }
    let mut rows: Vec<Vec<Node>> = rows.into_iter().flatten().collect();
    let nodes = if rows.len() > 1 { vec![Node::Lines(rows)] } else { rows.pop().unwrap_or_default() };
    if nodes.is_empty() { return Err(String::new()) }
    let mut inner = String::new();
    all(&nodes, &mut inner);
    Ok(format!("<math{}>{inner}</math>", if display { " display=\"block\"" } else { "" }))
}

/// Things beside each other. The figures of a number are one `mn`.
fn all(nodes: &[Node], out: &mut String) {
    fn flat<'a>(nodes: &'a [Node], into: &mut Vec<&'a Node>) {
        for node in nodes {
            match node { Node::Group(nodes) => flat(nodes, into), node => into.push(node) }
        }
    }
    let mut every = vec![];
    flat(nodes, &mut every);
    let mut number: Option<(String, Face, Option<u32>)> = None;
    for node in every {
        if let Node::Sign { text, face, color, .. } = node && !matches!(face, Face::Words { .. }) && !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == '.') {
            match &mut number {
                Some((digits, known, ink)) if known == face && ink == color => digits.push_str(text),
                _ => {
                    if let Some((digits, face, color)) = number.take() { sign(&digits, face, color, Class::Ordinary, out) }
                    number = Some((text.clone(), *face, *color));
                }
            }
            continue;
        }
        if let Some((digits, face, color)) = number.take() { sign(&digits, face, color, Class::Ordinary, out) }
        one(node, out);
    }
    if let Some((digits, face, color)) = number { sign(&digits, face, color, Class::Ordinary, out) }
}

/// A part of a structure: always one element, an empty one where TeX leaves it empty.
fn part(nodes: &[Node], out: &mut String) {
    out.push_str("<mrow>");
    all(nodes, out);
    out.push_str("</mrow>");
}

fn sign(text: &str, face: Face, color: Option<u32>, class: Class, out: &mut String) {
    if class == Class::Align || text.is_empty() { return }
    let mut style = match face {
        Face::Auto | Face::Upright => String::new(),
        Face::Bold | Face::BoldItalic => "font-weight:bold;".into(),
        Face::Sans => "font-family:sans-serif;".into(),
        Face::Mono => "font-family:monospace;".into(),
        Face::Words { bold, italic } => format!("{}{}", if bold { "font-weight:bold;" } else { "" }, if italic { "font-style:italic;" } else { "" }),
    };
    if let Some(rgb) = color { style.push_str(&format!("color:#{rgb:06X};")) }
    let style = if style.is_empty() { style } else { format!(" style=\"{style}\"") };
    let mut put = |tag: &str, more: &str, text: &str| out.push_str(&format!("<{tag}{more}{style}>{}</{tag}>", xml_escape(text)));
    if matches!(face, Face::Words { .. }) || matches!(class, Class::Space | Class::Parts) && text.chars().all(char::is_whitespace) {
        // A space at the end of an element is dropped by the browser unless it is one that does not break.
        return put("mtext", "", &text.replace(' ', "\u{A0}"))
    }
    if text.chars().all(|c| c.is_ascii_digit() || c == '.') { return put("mn", "", text) }
    let upright = matches!(face, Face::Upright | Face::Bold | Face::Sans | Face::Mono);
    // A name set upright (`sin`, `Var`) is one word; letters in italics are each a letter of their own.
    if upright && text.chars().all(char::is_alphanumeric) { return put("mi", if text.chars().count() == 1 { " mathvariant=\"normal\"" } else { "" }, text) }
    for c in text.chars() {
        let one = c.to_string();
        match c {
            c if c.is_alphabetic() || c == '∞' || c == '∅' || c == '∂' || c == '∇' => put("mi", if upright || !c.is_alphabetic() { " mathvariant=\"normal\"" } else { "" }, &one),
            c if c.is_ascii_digit() => put("mn", "", &one),
            c if c.is_whitespace() => put("mtext", "", "\u{A0}"),
            // Brackets written as signs keep the size of the line, as TeX has them.
            '(' | ')' | '[' | ']' | '{' | '}' | '|' | '‖' | '⟨' | '⟩' | '⌈' | '⌉' | '⌊' | '⌋' => put("mo", " stretchy=\"false\"", &one),
            _ => put("mo", "", &one),
        }
    }
}

fn scripts(base: &str, sub: Option<&[Node]>, sup: Option<&[Node]>, around: bool, out: &mut String) {
    let names = if around { ["munderover", "munder", "mover"] } else { ["msubsup", "msub", "msup"] };
    let name = match (sub, sup) { (Some(_), Some(_)) => names[0], (Some(_), None) => names[1], (None, Some(_)) => names[2], _ => return out.push_str(base) };
    out.push_str(&format!("<{name}>{base}"));
    for ends in [sub, sup].into_iter().flatten() { part(ends, out) }
    out.push_str(&format!("</{name}>"));
}

fn written(nodes: &[Node]) -> String {
    let mut out = String::new();
    part(nodes, &mut out);
    out
}

/// An accent as a sign of its own: the marks Word takes are those that join the letter before them.
fn mark(c: char) -> char {
    match c {
        '\u{300}' => '`', '\u{301}' => '´', '\u{302}' => '^', '\u{303}' => '~', '\u{304}' | '\u{305}' => '¯', '\u{306}' => '˘', '\u{307}' => '˙', '\u{308}' => '¨', '\u{30A}' => '˚', '\u{30C}' => 'ˇ',
        '\u{20D7}' => '→', '\u{20D6}' => '←', '\u{20E1}' => '↔', '\u{20DB}' => '⃛', '\u{20D1}' => '⇀', '\u{20D0}' => '↼',
        c => c,
    }
}

fn one(node: &Node, out: &mut String) {
    match node {
        Node::Sign { text, face, color, class } => sign(text, *face, *color, *class, out),
        Node::Group(nodes) => part(nodes, out),
        Node::Fraction { over, under, bar } => {
            out.push_str(if *bar { "<mfrac>" } else { "<mfrac linethickness=\"0\">" });
            part(over, out);
            part(under, out);
            out.push_str("</mfrac>");
        }
        Node::Root { degree: None, of } => {
            out.push_str("<msqrt>");
            all(of, out);
            out.push_str("</msqrt>");
        }
        Node::Root { degree: Some(degree), of } => {
            out.push_str("<mroot>");
            part(of, out);
            part(degree, out);
            out.push_str("</mroot>");
        }
        Node::Script { base, sub, sup } => scripts(&written(std::slice::from_ref(base)), sub.as_deref(), sup.as_deref(), false, out),
        Node::Limits { base, under, over } => scripts(&written(std::slice::from_ref(base)), under.as_deref(), over.as_deref(), true, out),
        Node::Large { sign, sub, sup, limits, of } => {
            // Where the ends stand was decided when the TeX was read; the sign must not move them again.
            scripts(&format!("<mo movablelimits=\"false\">{sign}</mo>"), sub.as_deref(), sup.as_deref(), *limits, out);
            all(of, out);
        }
        Node::Function { name, of } => {
            all(std::slice::from_ref(name), out);
            if !of.is_empty() {
                out.push_str("<mo>\u{2061}</mo><mspace width=\"0.17em\"/>");
                all(of, out);
            }
        }
        Node::Brackets { open, close, middle, parts } => {
            let fence = |sign: &str, out: &mut String| if !sign.is_empty() { out.push_str(&format!("<mo stretchy=\"true\" symmetric=\"true\">{}</mo>", xml_escape(sign))) };
            out.push_str("<mrow>");
            fence(open, out);
            for (n, piece) in parts.iter().enumerate() {
                if n > 0 { fence(middle.as_deref().unwrap_or("|"), out) }
                all(piece, out);
            }
            fence(close, out);
            out.push_str("</mrow>");
        }
        Node::Accent { mark: c, on } => {
            // A bar and an arrow reach over all of it, a hat stays the size it is.
            let wide = matches!(c, '\u{305}' | '\u{20D7}' | '\u{20D6}' | '\u{20E1}') && on.len() > 1;
            out.push_str(&format!("<mover accent=\"true\">{}<mo stretchy=\"{wide}\">{}</mo></mover>", written(on), mark(*c)));
        }
        Node::Line { over: true, on } => out.push_str(&format!("<mover accent=\"true\">{}<mo stretchy=\"true\">¯</mo></mover>", written(on))),
        Node::Line { over: false, on } => out.push_str(&format!("<munder>{}<mo stretchy=\"true\">_</mo></munder>", written(on))),
        // A brace stands off the words; an arrow is on the line, with its words over it.
        Node::Stretched { sign: '⏞', on, .. } => out.push_str(&format!("<mover>{}<mo stretchy=\"true\">⏞</mo></mover>", written(on))),
        Node::Stretched { sign: '⏟', on, .. } => out.push_str(&format!("<munder>{}<mo stretchy=\"true\">⏟</mo></munder>", written(on))),
        Node::Stretched { sign, on, .. } => out.push_str(&format!("<mover><mo stretchy=\"true\" minsize=\"2em\">{sign}</mo>{}</mover>", written(on))),
        Node::Matrix { rows, columns } => {
            let wide = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
            table(rows.iter().map(|row| (0..wide).map(|c| row.get(c).map_or(&[][..], Vec::as_slice)).collect()), &|c| match columns.get(c) { Some('l') => "left", Some('r') => "right", _ => "center" }, "", out);
        }
        // Lines aligned at their `&`: what stands before one is set to the right, what follows to the left.
        Node::Lines(lines) => {
            let cells: Vec<Vec<&[Node]>> = lines.iter().map(|line| line.split(|node| class(node) == Class::Align).collect()).collect();
            let aligned = cells.iter().any(|row| row.len() > 1);
            table(cells.into_iter(), &|c| if !aligned { "center" } else if c % 2 == 0 { "right" } else { "left" }, "padding-left:0;padding-right:0;", out);
        }
        Node::Boxed { on, struck } => {
            let style = if *struck { "background:linear-gradient(to top right,transparent 47%,currentColor 48%,currentColor 52%,transparent 53%)" } else { "border:1px solid;padding:.2em .3em" };
            out.push_str(&format!("<mrow style=\"{style}\">"));
            all(on, out);
            out.push_str("</mrow>");
        }
        Node::Phantom { on, wide, high } => {
            out.push_str(&format!("<mpadded{}{}><mphantom>", if *wide { "" } else { " width=\"0\"" }, if *high { "" } else { " height=\"0\" depth=\"0\"" }));
            all(on, out);
            out.push_str("</mphantom></mpadded>");
        }
    }
}

fn table<'a>(rows: impl Iterator<Item = Vec<&'a [Node]>>, side: &dyn Fn(usize) -> &'static str, more: &str, out: &mut String) {
    out.push_str("<mtable>");
    for row in rows {
        out.push_str("<mtr>");
        for (c, cell) in row.into_iter().enumerate() {
            out.push_str(&format!("<mtd style=\"text-align:{};{more}\">", side(c)));
            all(cell, out);
            out.push_str("</mtd>");
        }
        out.push_str("</mtr>");
    }
    out.push_str("</mtable>");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(tex: &str, display: bool) -> String {
        let out = mathml(tex, display).unwrap_or_else(|err| panic!("{tex}: {err}"));
        // Every element closes, in order.
        let (mut open, mut rest) = (vec![], out.as_str());
        while let Some(at) = rest.find('<') {
            let end = at + rest[at..].find('>').unwrap();
            let tag = &rest[at + 1..end];
            if let Some(name) = tag.strip_prefix('/') { assert_eq!(open.pop(), Some(name), "{out}") } else if !tag.ends_with('/') { open.push(tag.split(' ').next().unwrap()) }
            rest = &rest[end + 1..];
        }
        assert!(open.is_empty(), "{out}");
        out
    }

    #[test]
    fn a_formula_is_set_by_the_browser() {
        assert_eq!(made("x_1^{2}", false), "<math><msubsup><mrow><mi>x</mi></mrow><mrow><mn>1</mn></mrow><mrow><mn>2</mn></mrow></msubsup></math>");
        assert_eq!(made(r"\frac{a}{12}", true), "<math display=\"block\"><mfrac><mrow><mi>a</mi></mrow><mrow><mn>12</mn></mrow></mfrac></math>");
        // A sum's ends stand over and under it alone on its line, beside it among words.
        assert!(made(r"\sum_{i=1}^{n} x_i", true).contains("<munderover><mo movablelimits=\"false\">∑</mo>") && made(r"\sum_{i=1}^{n} x_i", false).contains("<msubsup>"));
        assert!(made(r"\begin{aligned} a &= b \\ c &= d \end{aligned}", true).matches("<mtd").count() == 4);
        assert!(made(r"37\,^\circ\mathrm{C}", false).contains("mathvariant=\"normal\">C<"));
        assert!(made("a < b", false).contains("&lt;"));
        assert!(mathml(r"\unknowncommand x", false).is_err() && mathml("{", false).is_err());
    }

    #[test]
    fn formulas_as_they_are_written_by_the_models() {
        for tex in crate::omml::tests::WRITTEN {
            for display in [true, false] { made(tex, display); }
        }
    }
}
