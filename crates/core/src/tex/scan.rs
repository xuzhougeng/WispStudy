//! Where the parts of a text of LaTeX are: a command, its arguments, a surrounding with its end, the rows of a table.
//! All of it looks at the letters alone and gives places in them; a text still being typed, with a brace left open or
//! a surrounding without its end, gives nothing where the part is not whole.

use std::ops::Range;

/// The command at `at`, a backslash: its name without the backslash (a star kept), and where it ends. One that is no
/// letter is one character (`\%`, `\\`).
pub fn command(text: &str, at: usize) -> Option<(&str, usize)> {
    let rest = text.get(at..)?.strip_prefix('\\')?;
    let letters = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
    if letters == 0 {
        let c = rest.chars().next()?;
        return Some((&rest[..c.len_utf8()], at + 1 + c.len_utf8()));
    }
    let name = letters + usize::from(rest[letters..].starts_with('*'));
    Some((&rest[..name], at + 1 + name))
}

/// Where reading goes on after the comment at `at`: past its line and the blanks the next one opens with. A blank
/// line after it still parts two paragraphs.
pub fn comment(text: &str, at: usize) -> usize {
    let Some(end) = text[at..].find('\n').map(|n| at + n) else { return text.len() };
    let next = end + 1;
    let lead = text[next..].len() - text[next..].trim_start_matches([' ', '\t']).len();
    if text[next + lead..].starts_with('\n') { end } else { next + lead }
}

/// What stands between the brace at `at` and the one that closes it.
pub fn group(text: &str, at: usize) -> Option<Range<usize>> {
    paired(text, at, b'{', b'}')
}

/// What stands in the square brackets that open at `at`.
pub fn optional(text: &str, at: usize) -> Option<Range<usize>> {
    paired(text, at, b'[', b']').filter(|inner| !text[inner.clone()].contains("\n\n"))
}

fn paired(text: &str, at: usize, open: u8, close: u8) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    if bytes.get(at) != Some(&open) { return None }
    // How many braces are open inside: a bracket in braces closes nothing.
    let (mut braces, mut depth, mut i) = (0usize, 0usize, at + 1);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'%' => {
                i = comment(text, i);
                continue;
            }
            b if b == close && braces == 0 && depth == 0 => return Some(at + 1..i),
            b if b == close && b != b'}' && braces == 0 => depth -= 1,
            b if b == open && b != b'{' && braces == 0 => depth += 1,
            b'{' => braces += 1,
            b'}' => braces = braces.checked_sub(1)?,
            _ => {}
        }
        i += 1;
    }
    None
}

pub fn skip_blanks(text: &str, at: usize) -> usize {
    let mut i = at;
    loop {
        let rest = &text[i..];
        let lead = rest.len() - rest.trim_start().len();
        // A blank line ends what an argument is looked for in.
        if rest[..lead].matches('\n').count() > 1 { return at }
        i += lead;
        if text[i..].starts_with('%') { i = comment(text, i) } else { return i }
    }
}

/// The argument a command takes at `at`: what is in the braces there, or one character or command without any; and
/// where it ends.
pub fn argument(text: &str, at: usize) -> Option<(Range<usize>, usize)> {
    let from = skip_blanks(text, at);
    if let Some(inner) = group(text, from) { return Some((inner.clone(), inner.end + 1)) }
    let c = text[from..].chars().next()?;
    if matches!(c, '{' | '}' | '&' | '$' | '%') || c.is_whitespace() { return None }
    if c == '\\' {
        let (_, end) = command(text, from)?;
        return Some((from..end, end));
    }
    Some((from..from + c.len_utf8(), from + c.len_utf8()))
}

/// Whether what stands in a surrounding is set as it is typed: no command in it is one.
pub fn typed(name: &str) -> bool {
    matches!(name.trim_end_matches('*'), "verbatim" | "Verbatim" | "BVerbatim" | "lstlisting" | "minted" | "alltt" | "comment" | "filecontents")
}

/// The surrounding that `\begin{…}` at `at` opens: its name, what stands in it, and where it ends.
pub fn begins(text: &str, at: usize) -> Option<(&str, Range<usize>, usize)> {
    let (_, end) = command(text, at).filter(|(name, _)| *name == "begin")?;
    let inner = group(text, end)?;
    let name = &text[inner.clone()];
    let from = inner.end + 1;
    let (open, close) = (format!("\\begin{{{name}}}"), format!("\\end{{{name}}}"));
    if typed(name) { return text[from..].find(&close).map(|n| (name, from..from + n, from + n + close.len())) }
    let (mut depth, mut i) = (0usize, from);
    while i < text.len() {
        match text.as_bytes()[i] {
            b'%' => i = comment(text, i),
            b'\\' if text[i..].starts_with(&close) => {
                if depth == 0 { return Some((name, from..i, i + close.len())) }
                depth -= 1;
                i += close.len();
            }
            b'\\' if text[i..].starts_with(&open) => {
                depth += 1;
                i += open.len();
            }
            b'\\' => i = command(text, i).map_or(i + 1, |(_, end)| end),
            _ => i += 1,
        }
    }
    None
}

/// Where the `mark` (`$`, `$$`) that closes a formula stands.
pub fn closing(text: &str, from: usize, end: usize, mark: &str) -> Option<usize> {
    let mut i = from;
    while i < end {
        if text.as_bytes()[i] == b'\\' { i = command(text, i).map_or(i + 1, |(_, end)| end); continue }
        if text[i..end].starts_with(mark) { return (!text[from..i].trim().is_empty()).then_some(i) }
        // One left open does not take the paragraphs after it.
        if text[i..end].starts_with("\n\n") { return None }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// The lines of a formula that `\\` parts, or the whole of one that has none (`lined`).
pub fn rows_of(text: &str, lined: bool) -> Vec<Range<usize>> {
    let mut out = vec![];
    let (mut start, mut i, mut depth) = (0, 0, 0usize);
    while lined && i < text.len() {
        match text.as_bytes()[i] {
            b'%' => i = comment(text, i),
            b'\\' => {
                let Some((name, end)) = command(text, i) else { break };
                match name {
                    "\\" if depth == 0 => { out.push(start..i); start = end }
                    "begin" => depth += 1,
                    "end" => depth = depth.saturating_sub(1),
                    _ => {}
                }
                i = end;
            }
            b'{' => i = group(text, i).map_or(i + 1, |inner| inner.end + 1),
            _ => i += 1,
        }
    }
    out.push(start..text.len());
    if out.len() > 1 && out.last().is_some_and(|last| text[last.clone()].trim().is_empty()) { out.pop(); }
    out
}

/// Every command of a text called `wanted`, at any depth, by where it ends; none in a comment.
fn each(text: &str, wanted: &str) -> Vec<usize> {
    let (mut out, mut i) = (vec![], 0);
    while i < text.len() {
        match text.as_bytes()[i] {
            b'%' => i = comment(text, i),
            b'\\' => {
                let Some((name, end)) = command(text, i) else { break };
                if name.trim_end_matches('*') == wanted { out.push(end) }
                i = begins(text, i).filter(|(name, ..)| typed(name)).map_or(end, |(_, _, after)| after);
            }
            _ => i += 1,
        }
    }
    out
}

pub fn labels_in(text: &str) -> Vec<String> {
    each(text, "label").into_iter().filter_map(|end| argument(text, end)).map(|(inner, _)| text[inner].trim().to_string()).collect()
}

pub fn pictures_in(text: &str) -> usize {
    each(text, "includegraphics").len()
}

/// The words of the captions of a text.
pub fn captions_in(text: &str) -> Vec<Range<usize>> {
    each(text, "caption").into_iter().filter_map(|end| argument(text, optional(text, end).map_or(end, |short| short.end + 1))).map(|(inner, _)| inner).collect()
}

/// The items of a list: where each `\item` stands, and what it says.
pub fn items(text: &str, inner: Range<usize>) -> Vec<(Range<usize>, Range<usize>)> {
    let mut marks: Vec<Range<usize>> = vec![];
    let mut i = inner.start;
    while i < inner.end {
        match text.as_bytes()[i] {
            b'%' => i = comment(text, i),
            b'\\' => {
                let Some((name, end)) = command(text, i) else { break };
                if name == "item" { marks.push(i..end) }
                i = if name == "begin" { begins(text, i).map_or(end, |(_, _, after)| after) } else { end };
            }
            b'{' => i = group(text, i).map_or(i + 1, |inner| inner.end + 1),
            _ => i += 1,
        }
    }
    let ends: Vec<usize> = marks.iter().skip(1).map(|mark| mark.start).chain([inner.end]).collect();
    marks.into_iter().zip(ends).map(|(mark, end)| { let from = mark.end.min(end); (mark, from..end) }).collect()
}

/// The commands that draw a table's rules and say nothing, each with how many arguments it takes.
const RULES: &[(&str, usize)] = &[
    ("hline", 0), ("toprule", 0), ("midrule", 0), ("bottomrule", 0), ("cmidrule", 1), ("cline", 1), ("addlinespace", 0), ("specialrule", 3), ("hhline", 1), ("noalign", 1),
    ("rowcolor", 1), ("Xhline", 1), ("morecmidrules", 0), ("caption", 1), ("label", 1), ("endfoot", 0), ("endlastfoot", 0), ("centering", 0), ("small", 0), ("footnotesize", 0),
];

/// The rows of a table, each as where its cells stand. What a long table says again at the head of each page is left out.
pub fn table_rows(text: &str, inner: Range<usize>) -> Vec<Vec<Range<usize>>> {
    let mut rows: Vec<Vec<Range<usize>>> = vec![];
    let mut cells: Vec<Range<usize>> = vec![];
    let (mut start, mut i) = (inner.start, inner.start);
    // From `\endfirsthead` on, a long table's rows are those its later pages open and close with.
    let mut again: Option<usize> = None;
    // Before the words of a row: where its rules stand.
    let mut opening = true;
    while i < inner.end {
        match text.as_bytes()[i] {
            b'%' => {
                let to = comment(text, i).min(inner.end);
                if opening { start = to }
                i = to;
            }
            b'\\' => {
                let Some((name, end)) = command(text, i) else { break };
                if let Some((_, takes)) = opening.then(|| RULES.iter().find(|(rule, _)| *rule == name.trim_end_matches('*'))).flatten() {
                    let mut to = end;
                    // `\cmidrule(lr){2-3}`, `\midrule[1pt]`.
                    if text[to..].starts_with('(') { to = text[to..].find(')').map_or(to, |n| to + n + 1) }
                    if let Some(set) = optional(text, to) { to = set.end + 1 }
                    if text[to..].starts_with('(') { to = text[to..].find(')').map_or(to, |n| to + n + 1) }
                    for _ in 0..*takes { if let Some((_, after)) = argument(text, to) { to = after } }
                    (start, i) = (to, to);
                    if matches!(name, "endfoot" | "endlastfoot") && let Some(kept) = again { rows.truncate(kept) }
                    continue;
                }
                match name {
                    "endfirsthead" => { again = Some(rows.len()); start = end; i = end; continue }
                    "endhead" => { if let Some(kept) = again { rows.truncate(kept) } else { again = Some(rows.len()) } start = end; i = end; continue }
                    "\\" | "tabularnewline" => {
                        cells.push(start..i);
                        rows.push(std::mem::take(&mut cells));
                        let mut to = end + usize::from(text[end..].starts_with('*'));
                        if let Some(gap) = optional(text, to) { to = gap.end + 1 }
                        (start, i, opening) = (to, to, true);
                        continue;
                    }
                    "begin" => i = begins(text, i).map_or(end, |(_, _, after)| after),
                    _ => i = end,
                }
                opening = false;
            }
            b'{' => {
                i = group(text, i).map_or(i + 1, |inner| inner.end + 1);
                opening = false;
            }
            b'&' => {
                cells.push(start..i);
                i += 1;
                (start, opening) = (i, false);
            }
            b => {
                if !b.is_ascii_whitespace() { opening = false }
                i += 1;
            }
        }
    }
    if !cells.is_empty() || !text[start.min(inner.end)..inner.end].trim().is_empty() {
        cells.push(start.min(inner.end)..inner.end);
        rows.push(cells);
    }
    rows
}

/// The columns of a table by how their words stand: `l`, `c` or `r`.
pub fn sides(columns: &str) -> Vec<char> {
    let mut out = vec![];
    let mut i = 0;
    // What `>{…}` says of the next column.
    let mut told: Option<char> = None;
    while i < columns.len() && out.len() < 60 {
        let c = columns[i..].chars().next().unwrap_or(' ');
        i += c.len_utf8();
        match c {
            '@' | '!' | '<' => i = argument(columns, i).map_or(i, |(_, to)| to),
            '>' => if let Some((said, to)) = argument(columns, i) {
                told = if columns[said.clone()].contains("\\centering") { Some('c') } else if columns[said].contains("\\raggedleft") { Some('r') } else { None };
                i = to;
            },
            '*' => if let Some((n, to)) = argument(columns, i) && let Some((again, to)) = argument(columns, to) {
                let each = sides(&columns[again]);
                for _ in 0..columns[n].trim().parse::<usize>().unwrap_or(1).min(60) { out.extend(&each) }
                i = to;
            },
            'l' | 'c' | 'r' | 'L' | 'C' | 'R' | 'X' | 'S' | 'p' | 'm' | 'b' | 'J' => {
                if matches!(c, 'p' | 'm' | 'b') { i = argument(columns, i).map_or(i, |(_, to)| to) } else if let Some(set) = optional(columns, i) { i = set.end + 1 }
                out.push(told.take().unwrap_or(match c { 'c' | 'C' | 'S' => 'c', 'r' | 'R' => 'r', _ => 'l' }));
            }
            _ => {}
        }
    }
    out
}

/// Past what a surrounding is told after its name: `[htbp]`, `{0.5\textwidth}`.
pub fn skip_settings(text: &str, inner: Range<usize>) -> usize {
    let mut at = inner.start;
    while let Some(set) = optional(text, at).or_else(|| group(text, at)).filter(|set| set.end < inner.end) { at = set.end + 1 }
    at
}

/// The headings of a text: where the command starts, where it ends, how deep it is in a manuscript, and its words.
pub fn headings(text: &str) -> Vec<(usize, usize, u8, Range<usize>)> {
    let (mut out, mut i) = (vec![], 0);
    while i < text.len() {
        match text.as_bytes()[i] {
            b'%' => i = comment(text, i),
            b'\\' => {
                let Some((name, end)) = command(text, i) else { break };
                if let Some(depth) = super::HEADINGS.iter().position(|known| *known == name.trim_end_matches('*'))
                    && let Some((words, to)) = argument(text, optional(text, end).map_or(end, |short| short.end + 1))
                {
                    out.push((i, to, depth as u8 + 1, words));
                    i = to;
                    continue;
                }
                i = begins(text, i).filter(|(name, ..)| typed(name)).map_or(end, |(_, _, after)| after);
            }
            _ => i += 1,
        }
    }
    out
}
