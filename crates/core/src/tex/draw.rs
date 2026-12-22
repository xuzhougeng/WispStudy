//! A text of LaTeX line by line as the editor draws it: the shapes Markdown is drawn from (`markdown::Line`), read
//! off the commands. What dresses words is out of sight (`Part::Syntax`), what builds the page is in sight and set
//! back (`Part::Command`): a person writing LaTeX wants to see where a figure begins, not `\textbf{`.

use super::*;

struct Draw<'a> {
    text: &'a str,
    /// The pieces of the whole text, in order; a line's are cut from them after.
    pieces: Vec<Piece>,
    /// Where a heading's words are and how deep it is; where an item's mark is, and which it is.
    heads: Vec<(Range<usize>, u8)>,
    items: Vec<(usize, Marker)>,
    pictures: Vec<(usize, Range<usize>)>,
    code: Vec<Range<usize>>,
    quotes: Vec<Range<usize>>,
    /// The lists open, each with the number its next item has when it counts.
    lists: Vec<Option<u32>>,
}

/// The commands whose words wear a look, and which.
fn look(name: &str, marks: &Marks) -> Option<Marks> {
    let mut marks = marks.clone();
    match name {
        "textbf" | "textsb" | "bfseries" | "bf" => marks.bold = true,
        "textit" | "emph" | "textsl" | "itshape" | "slshape" | "it" | "em" | "sl" => marks.italic = true,
        "texttt" | "ttfamily" | "tt" => marks.code = true,
        "underline" | "uline" | "ul" => marks.underline = true,
        "sout" | "st" | "xout" => marks.strike = true,
        "hl" => marks.background = Some(crate::tint::MARK.to_string()),
        "textsuperscript" | "up" => marks.sup = true,
        "textsubscript" => marks.sub = true,
        "textrm" | "textsf" | "textsc" | "textnormal" | "textup" | "mbox" => {}
        _ => return None,
    }
    Some(marks)
}

impl Draw<'_> {
    fn put(&mut self, range: Range<usize>, marks: &Marks, part: Part, cite: bool) {
        if range.is_empty() { return }
        if let Some(last) = self.pieces.last_mut()
            && last.part == part
            && !cite
            && !last.cite
            && last.range.end == range.start
            && (part != Part::Text || last.marks == *marks)
        {
            last.range.end = range.end;
            return;
        }
        self.pieces.push(Piece { range, marks: marks.clone(), part, cite });
    }

    fn walk(&mut self, mut i: usize, end: usize, marks: &Marks) {
        let text = self.text;
        while i < end {
            let c = text[i..].chars().next().unwrap_or(' ');
            match c {
                '%' => {
                    let to = text[i..end].find('\n').map_or(end, |n| i + n);
                    self.put(i..to, marks, Part::Command, false);
                    i = to;
                }
                '\\' => i = self.command(i, end, marks).clamp(i + 1, end),
                '$' => {
                    let mark = if text[i..end].starts_with("$$") { "$$" } else { "$" };
                    match closing(text, i + mark.len(), end, mark) {
                        Some(close) => {
                            let inner = i + mark.len()..close;
                            self.put(i..inner.start, marks, Part::Command, false);
                            self.put(inner.clone(), &Marks { math: true, ..marks.clone() }, Part::Text, false);
                            self.put(close..close + mark.len(), marks, Part::Command, false);
                            i = close + mark.len();
                            if mark == "$$" { self.alone(inner.start - 2..i) }
                        }
                        None => {
                            self.put(i..i + mark.len(), marks, Part::Text, false);
                            i += mark.len();
                        }
                    }
                }
                '{' => match group(text, i).filter(|inner| inner.end < end) {
                    Some(inner) => {
                        self.put(i..i + 1, marks, Part::Command, false);
                        self.walk(inner.start, inner.end, marks);
                        self.put(inner.end..inner.end + 1, marks, Part::Command, false);
                        i = inner.end + 1;
                    }
                    None => {
                        self.put(i..i + 1, marks, Part::Command, false);
                        i += 1;
                    }
                },
                '}' | '&' | '~' => {
                    self.put(i..i + 1, marks, Part::Command, false);
                    i += 1;
                }
                '[' if text[i..end].starts_with("[@") || text[i..end].starts_with("[-@") => {
                    let to = text[i..end].find([']', '\n']).filter(|n| text[i + n..].starts_with(']')).map(|n| i + n + 1);
                    self.put(i..to.unwrap_or(i + 1), marks, Part::Text, to.is_some());
                    i = to.unwrap_or(i + 1);
                }
                _ => {
                    let to = i + text[i..end].char_indices().skip(1).find(|(_, c)| "%\\${}&~[".contains(*c)).map_or(end - i, |(n, _)| n);
                    self.put(i..to, marks, Part::Text, false);
                    i = to;
                }
            }
        }
    }

    /// The whole lines `range` covers are set apart, as code is; one that shares its lines with words is not.
    fn alone(&mut self, range: Range<usize>) {
        let start = self.text[..range.start].rfind('\n').map_or(0, |n| n + 1);
        let end = self.text[range.end..].find('\n').map_or(self.text.len(), |n| range.end + n);
        if self.text[start..range.start].trim().is_empty() && self.text[range.end..end].trim().is_empty() { self.code.push(start..end) }
    }

    fn command(&mut self, i: usize, end: usize, marks: &Marks) -> usize {
        let text = self.text;
        let Some((name, after)) = command(text, i) else {
            self.put(i..i + 1, marks, Part::Text, false);
            return i + 1;
        };
        let arg = |at: usize| argument(text, at).filter(|(_, to)| *to <= end);
        if let Some(cited) = cite_at(text, i).filter(|cited| cited.whole.end <= end) {
            // How a citation is set is its style's to say.
            self.put(cited.whole.clone(), &Marks { sup: false, sub: false, ..marks.clone() }, Part::Text, true);
            return cited.whole.end;
        }
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            match name {
                "(" | "[" => {
                    let mark = if name == "(" { "\\)" } else { "\\]" };
                    if let Some(close) = text[after..end].find(mark).map(|n| after + n) {
                        self.put(i..after, marks, Part::Command, false);
                        self.put(after..close, &Marks { math: true, ..marks.clone() }, Part::Text, false);
                        self.put(close..close + 2, marks, Part::Command, false);
                        if name == "[" { self.alone(i..close + 2) }
                        return close + 2;
                    }
                    self.put(i..after, marks, Part::Command, false);
                }
                // The character itself.
                "%" | "&" | "#" | "_" | "$" | "{" | "}" => {
                    self.put(i..i + 1, marks, Part::Syntax, false);
                    self.put(i + 1..after, marks, Part::Text, false);
                }
                _ => self.put(i..after, marks, Part::Command, false),
            }
            return after;
        }
        let bare = name.trim_end_matches('*');
        if let Some(dressed) = look(bare, marks) {
            if let Some(inner) = group(text, after).filter(|inner| inner.end < end) {
                self.put(i..inner.start, marks, Part::Syntax, false);
                self.walk(inner.start, inner.end, &dressed);
                self.put(inner.end..inner.end + 1, marks, Part::Syntax, false);
                return inner.end + 1;
            }
            if matches!(bare, "bfseries" | "bf" | "itshape" | "slshape" | "it" | "em" | "sl" | "ttfamily" | "tt") {
                self.put(i..after, marks, Part::Command, false);
                self.walk(after, end, &dressed);
                return end;
            }
        }
        match bare {
            "begin" => {
                let Some((name, inner, to)) = begins(text, i).filter(|(.., to)| *to <= end) else {
                    let to = arg(after).map_or(after, |(_, to)| to);
                    self.put(i..to, marks, Part::Command, false);
                    return to;
                };
                let plain = name.trim_end_matches('*');
                if typed(name) || matches!(plain, "tikzpicture" | "equation" | "align" | "gather" | "multline" | "eqnarray" | "displaymath" | "flalign" | "alignat" | "dmath" | "math" | "algorithmic") {
                    self.put(i..inner.start, marks, Part::Command, false);
                    self.put(inner.clone(), &Marks { math: !typed(name) && !matches!(plain, "tikzpicture" | "algorithmic"), code: typed(name), ..marks.clone() }, Part::Text, false);
                    self.put(inner.end..to, marks, Part::Command, false);
                    self.alone(i..to);
                    return to;
                }
                let from = match plain {
                    "tabularx" | "tabulary" => skip_settings(text, inner.clone()),
                    "tabular" | "longtable" | "minipage" | "subfigure" | "subtable" | "figure" | "table" | "wrapfigure" | "wraptable" | "thebibliography" | "itemize" | "enumerate" | "description" | "multicols" => skip_settings(text, inner.clone()),
                    _ => optional(text, inner.start).map_or(inner.start, |set| set.end + 1),
                };
                self.put(i..from, marks, Part::Command, false);
                let list = match plain { "itemize" | "description" | "compactitem" => Some(None), "enumerate" | "compactenum" => Some(Some(1)), _ => None };
                if let Some(list) = list { self.lists.push(list) }
                self.walk(from, inner.end, marks);
                if list.is_some() { self.lists.pop(); }
                self.put(inner.end..to, marks, Part::Command, false);
                if plain.starts_with("tabular") || plain == "longtable" { self.alone(i..to) }
                if matches!(plain, "quote" | "quotation" | "verse") { self.quotes.push(inner) }
                return to;
            }
            "item" => {
                let marker = match self.lists.last_mut() { Some(Some(n)) => { *n += 1; Marker::Number(*n - 1) } _ => Marker::Bullet };
                self.items.push((i, marker));
                self.put(i..after, marks, Part::Bullet, false);
                if let Some(own) = optional(text, after).filter(|own| own.end < end) {
                    self.put(after..own.start, marks, Part::Syntax, false);
                    self.walk(own.start, own.end, &Marks { bold: true, ..marks.clone() });
                    self.put(own.end..own.end + 1, marks, Part::Syntax, false);
                    return own.end + 1;
                }
                return after;
            }
            "includegraphics" => {
                let from = optional(text, after).map_or(after, |set| set.end + 1);
                if let Some((inner, to)) = arg(from) {
                    self.put(i..to, marks, Part::Command, false);
                    let word = text[inner.clone()].trim();
                    let lead = text[inner.clone()].len() - text[inner.clone()].trim_start().len();
                    self.pictures.push((i, inner.start + lead..inner.start + lead + word.len()));
                    return to;
                }
            }
            "href" => {
                if let Some((address, to)) = arg(after) && let Some(inner) = group(text, to).filter(|inner| inner.end < end) {
                    self.put(i..inner.start, marks, Part::Syntax, false);
                    self.walk(inner.start, inner.end, &Marks { link: Some(text[address].to_string()), ..marks.clone() });
                    self.put(inner.end..inner.end + 1, marks, Part::Syntax, false);
                    return inner.end + 1;
                }
            }
            "url" => {
                if let Some(inner) = group(text, after).filter(|inner| inner.end < end) {
                    self.put(i..inner.start, marks, Part::Syntax, false);
                    self.put(inner.clone(), &Marks { link: Some(text[inner.clone()].to_string()), ..marks.clone() }, Part::Text, false);
                    self.put(inner.end..inner.end + 1, marks, Part::Syntax, false);
                    return inner.end + 1;
                }
            }
            "textcolor" | "colorbox" => {
                let from = optional(text, after).map_or(after, |set| set.end + 1);
                if let Some((color, to)) = arg(from) && let Some(inner) = group(text, to).filter(|inner| inner.end < end) {
                    let named = text[color].trim();
                    let key = crate::tint::key(&named.to_lowercase()).or_else(|| (from > after).then(|| crate::tint::key(&format!("#{named}"))).flatten());
                    let mut dressed = marks.clone();
                    if bare == "textcolor" { dressed.color = key.or(dressed.color) } else { dressed.background = key.or(dressed.background) }
                    self.put(i..inner.start, marks, Part::Syntax, false);
                    self.walk(inner.start, inner.end, &dressed);
                    self.put(inner.end..inner.end + 1, marks, Part::Syntax, false);
                    return inner.end + 1;
                }
            }
            // What they take is no words: a label, a length, a file.
            "label" | "ref" | "eqref" | "autoref" | "cref" | "Cref" | "pageref" | "vspace" | "hspace" | "input" | "include" | "bibliography" | "bibliographystyle" | "end" | "SI" | "si" | "qty" | "unit" | "num" | "ce" | "cmidrule" | "cline" | "multicolumn" | "multirow" | "setlength" | "setcounter" | "vspace*" => {
                let mut to = after;
                let takes = match bare { "SI" | "qty" | "setlength" | "setcounter" | "multicolumn" | "multirow" => 2, _ => 1 };
                if text[to..end].starts_with('(') { to = text[to..end].find(')').map_or(to, |n| to + n + 1) }
                for _ in 0..takes {
                    if let Some(set) = optional(text, to) { to = set.end + 1 }
                    to = arg(to).map_or(to, |(_, next)| next);
                }
                self.put(i..to, marks, Part::Command, false);
                return to;
            }
            _ => {}
        }
        if let Some(depth) = super::HEADINGS.iter().position(|known| *known == bare) {
            let from = optional(text, after).map_or(after, |short| short.end + 1);
            if let Some(inner) = group(text, from).filter(|inner| inner.end < end) {
                self.put(i..inner.start, marks, Part::Syntax, false);
                self.walk(inner.start, inner.end, marks);
                self.put(inner.end..inner.end + 1, marks, Part::Syntax, false);
                self.heads.push((i..inner.end + 1, depth as u8 + 1));
                return inner.end + 1;
            }
        }
        // A sign, or a command not drawn as anything: as written.
        self.put(i..after, marks, Part::Command, false);
        after
    }
}

/// A text line by line, as an editor that keeps the LaTeX as written draws it.
pub fn lines(text: &str) -> Vec<Line> {
    let mut draw = Draw { text, pieces: vec![], heads: vec![], items: vec![], pictures: vec![], code: vec![], quotes: vec![], lists: vec![] };
    draw.walk(0, text.len(), &Marks::default());
    let Draw { pieces, heads, items, pictures, code, quotes, .. } = draw;
    let mut out = vec![];
    let mut next = pieces.into_iter().peekable();
    let mut start = 0;
    let mut written = false;
    for raw in text.split('\n') {
        let range = start..start + raw.len();
        start = range.end + 1;
        let mut line = Line { range: range.clone(), joined: written, ..Line::default() };
        while let Some(piece) = next.peek_mut().filter(|piece| piece.range.start < range.end) {
            let end = piece.range.end;
            let from = piece.range.start.max(range.start);
            let to = end.min(range.end);
            if from < to { line.pieces.push(Piece { range: from..to, ..piece.clone() }) }
            // A citation over two lines is no citation to draw: a fold is within one.
            if end > range.end { piece.range.start = range.end + 1; if piece.cite { piece.cite = false; if let Some(last) = line.pieces.last_mut() { last.cite = false } } break }
            next.next();
        }
        line.heading = heads.iter().find(|(at, _)| at.start < range.end && range.start < at.end).map_or(0, |(_, depth)| *depth);
        line.item = items.iter().find(|(at, _)| range.contains(at)).map(|(_, marker)| *marker);
        line.picture = pictures.iter().find(|(at, _)| range.contains(at)).map(|(_, address)| address.clone());
        line.code = code.iter().any(|at| at.start <= range.start && range.end <= at.end);
        line.quote = quotes.iter().filter(|at| at.start < range.end && range.start < at.end).count().min(3) as u8;
        line.quiet = line.picture.is_none() && !line.code && !line.pieces.is_empty() && line.pieces.iter().all(|piece| piece.part == Part::Command || text[piece.range.clone()].trim().is_empty());
        written = !raw.trim().is_empty();
        out.push(line);
    }
    out
}
