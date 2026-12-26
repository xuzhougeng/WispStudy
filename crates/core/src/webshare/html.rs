//! Markdown as HTML for the pages of `webshare`.
//!
//! Links to a PDF and formulas are taken out of a text before its Markdown is read, a character of a private plane
//! standing for each, so nothing in a quotation is read as Markdown and a table keeps its cells.

use super::escape;
use crate::ai;
use crate::markdown::{Align, Block, Marker, Marks, Rich, inline, parse};
use crate::omml::{Held, mathml::mathml};

/// The first of the characters that stand for a piece of HTML; `omml::Held` has its own on the plane before.
const FIRST: u32 = 0x10_0000;
const MOST: usize = 0xF000;

#[derive(Default)]
pub struct Html {
    /// What the held characters stand for.
    held: Vec<String>,
    formulas: Held,
}

impl Html {
    /// Take a piece of HTML out of a text: the character that stands for it there.
    pub fn hold(&mut self, html: String) -> String {
        match char::from_u32(FIRST + self.held.len() as u32).filter(|_| self.held.len() < MOST) {
            Some(c) => { self.held.push(html); c.to_string() }
            None => String::new(),
        }
    }

    /// A whole text; its headings begin at h3.
    pub fn markdown(&mut self, text: &str) -> String {
        let text = self.formulas.hold(text);
        let mut out = String::new();
        self.blocks(&parse(&text), &mut out);
        out
    }

    /// One line of a text: its bold and italics, its formulas set.
    pub fn line(&mut self, text: &str) -> String {
        let text = self.formulas.hold(text);
        self.rich(&inline(&text))
    }

    pub fn words(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            if let Some(html) = (c as u32).checked_sub(FIRST).and_then(|n| self.held.get(n as usize)) { out.push_str(html); continue }
            if let Some((said, formula)) = self.formulas.get(c) {
                out.push_str(&mathml(&formula.tex, formula.display).unwrap_or_else(|_| format!("<code>{}</code>", escape(&said))));
                continue;
            }
            match c {
                '&' => out.push_str("&amp;"), '<' => out.push_str("&lt;"), '>' => out.push_str("&gt;"), '"' => out.push_str("&quot;"),
                '\n' => out.push_str("<br>"),
                c => out.push(c),
            }
        }
        out
    }

    pub fn rich(&self, text: &Rich) -> String {
        let mut out = String::new();
        for (range, marks) in text.spans() {
            let Marks { bold, italic, strike, code, link, underline, sup, sub, .. } = marks;
            let mut html = self.words(&text.text[range]);
            for (on, tag) in [(code, "code"), (sup, "sup"), (sub, "sub"), (underline, "u"), (strike, "s"), (italic, "em"), (bold, "strong")] {
                if *on { html = format!("<{tag}>{html}</{tag}>") }
            }
            if let Some(link) = link { html = format!("<a href=\"{}\" target=\"_blank\" rel=\"noopener\">{html}</a>", escape(link)) }
            out.push_str(&html);
        }
        out
    }

    fn blocks(&self, blocks: &[Block], out: &mut String) {
        let mut list: Option<&str> = None;
        for block in blocks {
            if let Block::Item { marker, text, children } = block {
                let tag = if matches!(marker, Marker::Number(_)) { "ol" } else { "ul" };
                if list != Some(tag) {
                    if let Some(open) = list { out.push_str(&format!("</{open}>")) }
                    // A list cut in two by a paragraph goes on counting.
                    match marker { Marker::Number(n) if n.to_string() != "1" => out.push_str(&format!("<ol start=\"{n}\">")), _ => out.push_str(&format!("<{tag}>")) }
                    list = Some(tag);
                }
                out.push_str(&format!("<li>{}", self.rich(text)));
                self.blocks(children, out);
                out.push_str("</li>");
                continue;
            }
            if let Some(open) = list.take() { out.push_str(&format!("</{open}>")) }
            match block {
                Block::Paragraph(text) => out.push_str(&format!("<p>{}</p>", self.rich(text))),
                Block::Heading(level, text) => {
                    let level = (level + 2).clamp(3, 6);
                    out.push_str(&format!("<h{level}>{}</h{level}>", self.rich(text)));
                }
                Block::Code { lang, text, .. } => match crate::mermaid::is_mermaid(lang).then(|| crate::mermaid::draw(text, &crate::mermaid::Palette::light())) {
                    Some(Ok(drawing)) => out.push_str(&format!("<p><img alt=\"\" width=\"{:.0}\" src=\"data:image/svg+xml;base64,{}\"></p>", drawing.width, ai::base64(drawing.svg.as_bytes()))),
                    _ => out.push_str(&format!("<pre><code>{}</code></pre>", self.words(text).replace("<br>", "\n"))),
                },
                Block::Math { tex, .. } => out.push_str(&mathml(tex, true).unwrap_or_else(|_| format!("<pre>{}</pre>", escape(tex)))),
                Block::Quote(inner) => {
                    out.push_str("<blockquote>");
                    self.blocks(inner, out);
                    out.push_str("</blockquote>");
                }
                Block::Rule => out.push_str("<hr>"),
                Block::Table { aligns, rows, .. } => {
                    out.push_str("<div class=\"table\"><table>");
                    for (n, row) in rows.iter().enumerate() {
                        let cell = if n == 0 { "th" } else { "td" };
                        out.push_str("<tr>");
                        for (c, text) in row.iter().enumerate() {
                            let side = match aligns.get(c) { Some(Align::Center) => " style=\"text-align:center\"", Some(Align::Right) => " style=\"text-align:right\"", _ => "" };
                            out.push_str(&format!("<{cell}{side}>{}</{cell}>", self.rich(text)));
                        }
                        out.push_str("</tr>");
                    }
                    out.push_str("</table></div>");
                }
                Block::Item { .. } => {}
            }
        }
        if let Some(open) = list { out.push_str(&format!("</{open}>")) }
    }
}
