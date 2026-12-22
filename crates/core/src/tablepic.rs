//! A table with merged cells as a picture (SVG), for a file whose readers know none
//! (`manuscript::tables_as_pictures`): a three-line table as the Word file has it, each cell where it
//! stands in the grid, its words wrapped inside it. The text is measured by eye (`advance`), since the font is not
//! known here: the columns are cut a little wide.

use crate::manuscript::xml_escape;
use crate::markdown::{self, Align, Marks, Rich, Merge};

const SIZE: f32 = 14.;
const LINE: f32 = 20.;
const PAD_X: f32 = 10.;
const PAD_Y: f32 = 6.;
/// The widest a column's words run before they wrap, and what a cell over several columns may widen them to.
const WIDEST: f32 = 280.;

/// About how wide a character is drawn.
fn advance(c: char, marks: &Marks) -> f32 {
    let em = if !c.is_ascii() {
        if ('\u{80}'..'\u{2000}').contains(&c) { 0.62 } else { 1. }
    } else if marks.code {
        0.62
    } else {
        match c {
            'i' | 'j' | 'l' | 'I' | '\'' | '|' | '.' | ',' | ':' | ';' | '!' | ' ' | 'f' | 't' | '(' | ')' | '[' | ']' | '/' => 0.34,
            'm' | 'w' | 'M' | 'W' | '%' | '@' => 0.95,
            'A'..='Z' | '&' => 0.74,
            _ => 0.58,
        }
    };
    em * SIZE * if marks.sup || marks.sub { 0.72 } else if marks.bold { 1.08 } else { 1. }
}

type Letter = (char, Marks);

fn wide(letters: &[Letter]) -> f32 {
    letters.iter().map(|(c, marks)| advance(*c, marks)).sum()
}

/// A cell's words as lines no wider than `room`: broken where it breaks them (`<br>`), at a space, on either side
/// of a letter of Chinese, and inside a word only when the word alone is too wide.
fn wrapped(cell: &Rich, bold: bool, room: f32) -> Vec<Vec<Letter>> {
    let letters: Vec<Letter> = cell.spans().flat_map(|(range, marks)| {
        let marks = Marks { bold: marks.bold || bold, ..marks.clone() };
        cell.text[range].chars().map(move |c| (c, marks.clone())).collect::<Vec<_>>()
    }).collect();
    let mut out = vec![];
    for line in letters.split(|(c, _)| *c == '\n') {
        let mut rest = line;
        while wide(rest) > room {
            let mut at = 0.;
            let fits = rest.iter().take_while(|(c, marks)| { at += advance(*c, marks); at <= room }).count().max(1);
            let apart = |k: usize| rest[k - 1].0 == ' ' || rest[k].0 == ' ' || rest[k - 1].0 >= '\u{2e80}' || rest[k].0 >= '\u{2e80}';
            let end = (1..=fits.min(rest.len() - 1)).rev().find(|&k| apart(k)).unwrap_or(fits);
            out.push(trimmed(&rest[..end]).to_vec());
            rest = trimmed(&rest[end..]);
        }
        out.push(trimmed(rest).to_vec());
    }
    out
}

fn trimmed(letters: &[Letter]) -> &[Letter] {
    let Some(start) = letters.iter().position(|(c, _)| *c != ' ') else { return &[] };
    let end = letters.iter().rposition(|(c, _)| *c != ' ').map_or(start, |at| at + 1);
    &letters[start..end]
}

/// The table as an SVG on white, its words in the first of the families `font` names that is there. `rows` and
/// `spans` are a table's as `markdown::pipe_table` reads it.
pub fn svg(aligns: &[Align], rows: &[Vec<Rich>], spans: &[Vec<Merge>], font: &str) -> String {
    let columns = spans.first().map_or(0, Vec::len);
    let heads = markdown::head_rows(spans);
    let bold = |r: usize| r < heads || markdown::is_title(&spans[r]);
    // The cells there are: their row, column, and how far they reach.
    let cells: Vec<(usize, usize, usize, usize)> = spans.iter().enumerate().flat_map(|(r, row)| row.iter().enumerate().filter_map(move |(c, span)| match *span {
        Merge::Own { cols, rows } => Some((r, c, cols, rows)),
        _ => None,
    })).collect();
    let asks = |r: usize, c: usize| wrapped(&rows[r][c], bold(r), f32::MAX).iter().map(|line| wide(line)).fold(0., f32::max).min(WIDEST) + 2. * PAD_X;
    let mut across = vec![2. * PAD_X + SIZE; columns];
    for &(r, c, _, _) in cells.iter().filter(|cell| cell.2 == 1) { across[c] = across[c].max(asks(r, c)) }
    // A cell over several columns widens them evenly where they are too narrow for it.
    for &(r, c, cols, _) in cells.iter().filter(|cell| cell.2 > 1) {
        let short = asks(r, c) - across[c..c + cols].iter().sum::<f32>();
        if short > 0. { for width in &mut across[c..c + cols] { *width += short / cols as f32 } }
    }
    let texts: Vec<Vec<Vec<Letter>>> = cells.iter().map(|&(r, c, cols, _)| wrapped(&rows[r][c], bold(r), across[c..c + cols].iter().sum::<f32>() - 2. * PAD_X + 0.5)).collect();
    let mut down = vec![LINE + 2. * PAD_Y; spans.len()];
    let needs = |text: &Vec<Vec<Letter>>| text.len() as f32 * LINE + 2. * PAD_Y;
    for (cell, text) in cells.iter().zip(&texts).filter(|(cell, _)| cell.3 == 1) { down[cell.0] = down[cell.0].max(needs(text)) }
    for (&(r, _, _, high), text) in cells.iter().zip(&texts).filter(|(cell, _)| cell.3 > 1) {
        let short = needs(text) - down[r..r + high].iter().sum::<f32>();
        if short > 0. { down[r + high - 1] += short }
    }
    let left = |c: usize| across[..c].iter().sum::<f32>() + 1.;
    let top = |r: usize| down[..r].iter().sum::<f32>() + 2.;
    let (width, height) = (left(columns) + 1., top(spans.len()) + 2.);
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" viewBox=\"0 0 {width:.1} {height:.1}\" font-family=\"{}\"><rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>", xml_escape(&font.replace('"', "'")));
    let rule = |x: f32, to: f32, y: f32, thick: f32| format!("<line x1=\"{x:.1}\" y1=\"{y:.1}\" x2=\"{to:.1}\" y2=\"{y:.1}\" stroke=\"#1f2328\" stroke-width=\"{thick}\"/>");
    out.push_str(&rule(1., left(columns), 1.5, 1.6));
    out.push_str(&rule(1., left(columns), height - 1.5, 1.6));
    if heads < spans.len() { out.push_str(&rule(1., left(columns), top(heads), 0.8)) }
    for (&(r, c, cols, high), text) in cells.iter().zip(&texts) {
        let (x, to) = (left(c), left(c + cols));
        // Inside the head, a cell over several columns is ruled off from them; two beside each other are told apart by the gap.
        let gap = if cols == columns { 0. } else { 4. };
        if cols > 1 && r + high < heads { out.push_str(&rule(x + gap, to - gap, top(r + high), 0.8)) }
        let (at, anchor) = match markdown::side(aligns, spans, r, c) {
            Align::Left => (x + PAD_X, "start"),
            Align::Center => ((x + to) / 2., "middle"),
            Align::Right => (to - PAD_X, "end"),
        };
        for (n, line) in text.iter().enumerate().filter(|(_, line)| !line.is_empty()) {
            let y = top(r) + PAD_Y + n as f32 * LINE + 15.;
            out.push_str(&format!("<text xml:space=\"preserve\" x=\"{at:.1}\" y=\"{y:.1}\" text-anchor=\"{anchor}\" font-size=\"{SIZE}\" fill=\"#1f2328\">"));
            for run in line.chunk_by(|a, b| a.1 == b.1) { out.push_str(&set(run)) }
            out.push_str("</text>");
        }
    }
    out.push_str("</svg>");
    out
}

/// Letters set alike, as a piece of a line.
fn set(run: &[Letter]) -> String {
    let marks = &run[0].1;
    let mut look = String::new();
    if marks.bold { look.push_str(" font-weight=\"700\"") }
    if marks.italic { look.push_str(" font-style=\"italic\"") }
    if marks.code { look.push_str(" font-family=\"Menlo, Consolas, monospace\"") }
    if marks.sup || marks.sub { look.push_str(&format!(" font-size=\"10\" baseline-shift=\"{}\"", if marks.sup { "super" } else { "sub" })) }
    let lines: Vec<&str> = [(marks.underline || marks.link.is_some()).then_some("underline"), marks.strike.then_some("line-through")].into_iter().flatten().collect();
    if !lines.is_empty() { look.push_str(&format!(" text-decoration=\"{}\"", lines.join(" "))) }
    if let Some(rgb) = marks.color.as_deref().and_then(crate::tint::ink) { look.push_str(&format!(" fill=\"#{rgb:06x}\"")) }
    format!("<tspan{look}>{}</tspan>", xml_escape(&run.iter().map(|(c, _)| *c).collect::<String>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(text: &str) -> String {
        let Some((markdown::Block::Table { aligns, rows, spans }, _)) = markdown::pipe_table(&text.lines().collect::<Vec<_>>()) else { panic!("{text}") };
        svg(&aligns, &rows, &spans, "\"A B\", sans-serif")
    }

    /// Where the line of text that begins with `words` is put: its x and y.
    fn place(svg: &str, words: &str) -> (f32, f32) {
        let text = svg.split("<text ").find(|text| text.split_once("<tspan").is_some_and(|(_, said)| said.split_once('>').unwrap().1.starts_with(words))).unwrap_or_else(|| panic!("{words}: {svg}"));
        let read = |name: &str| text.split_once(&format!(" {name}=\"")).unwrap().1.split('"').next().unwrap().parse().unwrap();
        (read("x"), read("y"))
    }

    #[test]
    fn a_cell_under_a_merged_one_stays_in_its_column() {
        let svg = drawn("| Group | Yield | < |\n|---|---|---|\n| ^ | 2023 | 2024 |\n| Compacted | 1.2 | 5 |\n| ^ | 1.4 | 6 |");
        assert_eq!(place(&svg, "1.4").0, place(&svg, "1.2").0);
        assert_eq!(place(&svg, "6").0, place(&svg, "2024").0);
        assert!(place(&svg, "Yield").0 > place(&svg, "2023").0 && place(&svg, "Yield").0 < place(&svg, "2024").0);
        assert!(place(&svg, "1.4").1 > place(&svg, "1.2").1);
        // The three lines, and one under the name over two columns.
        assert!(svg.matches("<line ").count() == 4 && svg.contains("font-family=\"'A B', sans-serif\""), "{svg}");
    }

    #[test]
    fn long_words_wrap_and_looks_are_kept() {
        let long = "很长的一句说明".repeat(8);
        let svg = drawn(&format!("| A | B |\n|---|---|\n| **b** 10^3^ & c | {long} |\n| x<br>y | z |"));
        // Two names, a cell of one line and one of three, two lines and one.
        assert_eq!(svg.matches("<text ").count(), 9, "{svg}");
        assert!(svg.contains("font-weight=\"700\">b<") && svg.contains("<tspan> 10<") && svg.contains("baseline-shift=\"super\">3<") && svg.contains("&amp;"), "{svg}");
        // No line of it is wider than a column may be.
        let widest = wrapped(&Rich::plain(&long), false, WIDEST).iter().map(|line| wide(line)).fold(0., f32::max);
        assert!(widest <= WIDEST && widest > WIDEST - 2. * SIZE);
        assert_eq!(wrapped(&Rich::plain("one two  three"), false, 60.).iter().map(|line| line.iter().map(|(c, _)| *c).collect::<String>()).collect::<Vec<_>>(), ["one two", "three"]);
        // A word too wide for any line is broken, not lost.
        assert_eq!(wrapped(&Rich::plain(&"m".repeat(40)), false, 60.).concat().len(), 40);
    }
}
