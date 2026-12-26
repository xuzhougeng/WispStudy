//! A formula in TeX as Word's own equation (Office Math, the `m:` elements of a Word file), so that what a
//! manuscript has in `$…$` can be read and changed in Word as an equation typed there. The TeX is what the models
//! write and KaTeX sets in an answer: fractions, roots, raised and lowered parts, sums and integrals with their
//! limits, brackets that grow, accents, matrices, cases, aligned lines, words in `\text{…}`.
//!
//! Nothing is guessed: a command not known here, or braces that do not close, is an error, and whoever asked keeps
//! the formula as its TeX. Word draws an empty part as a dotted box for someone to fill in, so a part TeX leaves
//! empty holds a character without width, and a sum takes the terms after it as what it sums over.

use crate::manuscript::xml_escape;
use crate::markdown;
use crate::math;
use std::collections::HashSet;
use std::ops::Range;

pub mod mathml;

/// The space of the elements (`xmlns:m`), in the usual form of the format and in its strict one.
pub const SPACE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
pub const STRICT_SPACE: &str = "http://purl.oclc.org/ooxml/officeDocument/math";

/// The font Word sets equations in.
const FONT: &str = "<w:rFonts w:ascii=\"Cambria Math\" w:hAnsi=\"Cambria Math\"/>";

/// How deep one part may stand in another.
const DEEPEST: usize = 80;

/// `tex` as what stands inside an `m:oMath`, or what is wrong with it. `display` is whether it stands alone (the
/// limits of a sum over and under it, not beside it). `look` is what the words around it set that an equation
/// keeps, as children of `w:rPr` in their order (a size, a colour).
pub fn equation(tex: &str, display: bool, look: &str) -> Result<String, String> {
    let mut reader = Reader { chars: tex.chars().collect(), at: 0, face: Face::Auto, color: None, display, depth: 0 };
    let rows = reader.rows(None)?;
    if rows.iter().any(|row| row.len() > 1) { return Err("&".into()) }
    let mut rows: Vec<Vec<Node>> = rows.into_iter().flatten().collect();
    let nodes = if rows.len() > 1 { vec![Node::Lines(rows)] } else { rows.pop().unwrap_or_default() };
    if nodes.is_empty() { return Err(String::new()) }
    let mut out = String::new();
    Writer { look }.nodes(&nodes, &mut out);
    Ok(out)
}

// ---- the formulas of a manuscript on their way into a file

/// The first of the characters that stand for a formula while a file is made: the last third of a plane Unicode
/// leaves to whoever uses it, past the part icon fonts took.
const FIRST: u32 = 0xF_A000;
const MOST: usize = 0x5000;

/// Formulas taken out of a manuscript's texts, each standing there as one character. What reads the Markdown, writes
/// the citations and finds what changed then sees a letter and not `_`, `*` and lines of their own; `docx::equations`
/// puts the equation, or the TeX where Word has none for it, in the place of the character once the file is made.
#[derive(Default)]
pub struct Held {
    /// Each as it is written, its marks included.
    written: Vec<(String, Formula)>,
    /// Formulas that stay the words they are.
    left: HashSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formula {
    pub tex: String,
    /// Whether it is written to stand alone, in `$$` or `\[`.
    pub display: bool,
}

impl Held {
    /// `said` is a text whose own formulas are left as the words they are: the Word file a manuscript was made of,
    /// which keeps what nobody changed (an author may have typed TeX there for a program that reads it).
    pub fn beside(said: &str) -> Held {
        Held { written: vec![], left: if said.contains('$') || said.contains('\\') { math::formulas(said).into_iter().map(|(whole, _)| said[whole].to_string()).collect() } else { HashSet::new() } }
    }

    /// `text` with a character for each of its formulas, the same for the same formula.
    pub fn hold(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for (whole, inner) in written(text) {
            let said = &text[whole.clone()];
            if !self.left.is_empty() && (self.left.contains(said) || self.left.contains(&markdown::plain(said))) { continue }
            let n = self.written.iter().position(|(known, _)| known == said).unwrap_or(self.written.len());
            let Some(c) = char::from_u32(FIRST + n as u32).filter(|_| n < MOST) else { break };
            if n == self.written.len() { self.written.push((said.to_string(), Formula { tex: text[inner].trim().to_string(), display: said.starts_with("$$") || said.starts_with("\\[") })) }
            out.push_str(&text[at..whole.start]);
            out.push(c);
            at = whole.end;
        }
        out.push_str(&text[at..]);
        out
    }

    pub fn is_empty(&self) -> bool {
        self.written.is_empty()
    }

    /// The formula a character stands for: as it was written, on one line, and what it is.
    pub fn get(&self, c: char) -> Option<(String, &Formula)> {
        let (said, formula) = self.written.get((c as u32).checked_sub(FIRST)? as usize)?;
        Some((said.split_whitespace().collect::<Vec<_>>().join(" "), formula))
    }
}

/// The formulas of a text in Markdown: `math::formulas` without those in code, those a blank line parts (TeX has
/// none inside one), a `\[` that does not open its line, which is more often a bracket written as itself, and
/// words between two sums of money.
fn written(text: &str) -> Vec<(Range<usize>, Range<usize>)> {
    if !text.contains('$') && !text.contains("\\(") && !text.contains("\\[") { return vec![] }
    let code: Vec<Range<usize>> = markdown::lines(text).into_iter().flat_map(|line| if line.code { vec![line.range] } else { line.pieces.into_iter().filter(|piece| piece.marks.code).map(|piece| piece.range).collect() }).collect();
    let (mut out, mut i) = (vec![], 0);
    while i < text.len() {
        if let Some(code) = code.iter().find(|code| code.contains(&i)) {
            i = code.end;
            continue;
        }
        let rest = &text[i..];
        let escaped = text[..i].bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1;
        if let Some((open, mut end, close)) = math::at(rest, escaped) {
            // `$\text{if $c$}$`: one inside braces closes nothing.
            if open == 1 && !balanced(&rest[1..end]) {
                let line = rest.find('\n').unwrap_or(rest.len());
                end = rest[end + 1..line].match_indices('$').map(|(at, _)| end + 1 + at).find(|at| balanced(&rest[1..*at])).unwrap_or(end);
            }
            let (whole, inner) = (i..i + end + close, i + open..i + end);
            let tex = &text[inner.clone()];
            let alone = || text[..i].rsplit('\n').next().is_some_and(|before| before.trim().is_empty()) && text[whole.end..].split('\n').next().is_some_and(|after| after.trim().is_empty());
            let formula = !tex.trim().lines().any(|line| line.trim().is_empty())
                && !code.iter().any(|code| code.start < whole.end && whole.start < code.end)
                && (!rest.starts_with("\\[") || alone())
                && (open != 1 || !prose(tex));
            if formula {
                out.push((whole.clone(), inner));
                i = whole.end;
                continue;
            }
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// Whether every brace of a piece of TeX has its other one.
fn balanced(tex: &str) -> bool {
    let (mut depth, mut escaped) = (0, false);
    for c in tex.chars() {
        match c {
            '{' if !escaped => depth += 1,
            '}' if !escaped => depth -= 1,
            _ => {}
        }
        escaped = c == '\\' && !escaped;
    }
    depth == 0
}

/// Whether what is between two `$` on a line is words and not a formula: two words one after the other, Chinese with
/// nothing of a formula in it, a sentence's punctuation, or another `$`.
fn prose(tex: &str) -> bool {
    // `$5 to $10, with $x$`: the mark that closes is another's.
    if tex.match_indices('$').any(|(at, _)| !tex[..at].ends_with('\\') && balanced(&tex[..at])) { return true }
    // What a command names or holds is the formula's.
    let mut plain = String::new();
    let mut depth = 0;
    let mut chars = tex.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                while chars.peek().is_some_and(char::is_ascii_alphabetic) { chars.next(); }
                plain.push('\\');
            }
            '{' => depth += 1,
            '}' => depth -= 1,
            c if depth <= 0 => plain.push(c),
            _ => {}
        }
    }
    let word = |word: &str| word.chars().count() > 1 && word.chars().all(|c| c.is_ascii_alphabetic());
    let words: Vec<&str> = plain.split_whitespace().collect();
    let chinese = plain.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
    words.windows(2).any(|two| word(two[0]) && word(two[1])) || plain.contains(['。', '，', '；', '、', '：']) || chinese && !plain.contains(['\\', '=', '^', '_', '<', '>', '+', '×', '/'])
}

// ---- reading TeX

/// The face letters are set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Face {
    /// Word's own: letters in italics, figures and signs upright.
    Auto,
    Upright,
    Bold,
    BoldItalic,
    Sans,
    Mono,
    /// Words, as `\text` has them, in the font of an equation.
    Words { bold: bool, italic: bool },
}

/// What a sign is to those beside it: where what a sum or a function applies to ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Ordinary,
    Relation,
    /// `+` and `−`: where the term a sum is over ends.
    Plus,
    /// Another sign that joins two things.
    Joins,
    Open,
    Close,
    /// A comma, or a space wide enough to part two formulas.
    Parts,
    Space,
    /// `&`: where the lines of an environment are aligned.
    Align,
}

#[derive(Clone, Debug)]
enum Node {
    Sign { text: String, face: Face, color: Option<u32>, class: Class },
    Group(Vec<Node>),
    Fraction { over: Vec<Node>, under: Vec<Node>, bar: bool },
    Root { degree: Option<Vec<Node>>, of: Vec<Node> },
    Script { base: Box<Node>, sub: Option<Vec<Node>>, sup: Option<Vec<Node>> },
    /// Something over or under its base: a limit, the words on a brace.
    Limits { base: Box<Node>, under: Option<Vec<Node>>, over: Option<Vec<Node>> },
    /// A sum, a product, an integral: `limits` is whether its ends stand under and over it.
    Large { sign: &'static str, sub: Option<Vec<Node>>, sup: Option<Vec<Node>>, limits: bool, of: Vec<Node> },
    /// A name set upright (`sin`, `lim`) with what it carries, and what it applies to.
    Function { name: Box<Node>, of: Vec<Node> },
    Brackets { open: String, close: String, middle: Option<String>, parts: Vec<Vec<Node>> },
    Accent { mark: char, on: Vec<Node> },
    Line { over: bool, on: Vec<Node> },
    /// A sign as wide as what it is over or under: a brace, an arrow with words on it.
    Stretched { sign: char, over: bool, on: Vec<Node> },
    /// A matrix, and how each column is set (`l`, `c`, `r`).
    Matrix { rows: Vec<Vec<Vec<Node>>>, columns: Vec<char> },
    /// Lines one under the other, aligned at their `&`.
    Lines(Vec<Vec<Node>>),
    Boxed { on: Vec<Node>, struck: bool },
    /// Room as large as its content, with nothing drawn: as wide, as high.
    Phantom { on: Vec<Node>, wide: bool, high: bool },
}

type Read<T> = Result<T, String>;

/// Sums and their kind: the command, the sign, and whether its ends stand over and under it in a formula that stands alone.
const LARGE: &[(&str, &str, bool)] = &[
    ("sum", "∑", true), ("prod", "∏", true), ("coprod", "∐", true), ("int", "∫", false), ("iint", "∬", false), ("iiint", "∭", false), ("oint", "∮", false), ("oiint", "∯", false),
    ("bigcup", "⋃", true), ("bigcap", "⋂", true), ("bigoplus", "⨁", true), ("bigotimes", "⨂", true), ("bigodot", "⨀", true), ("bigvee", "⋁", true), ("bigwedge", "⋀", true),
    ("bigsqcup", "⨆", true), ("biguplus", "⨄", true),
];

/// The names whose lowered part stands under them in a formula that stands alone.
const UNDER: &[&str] = &["lim", "liminf", "limsup", "max", "min", "sup", "inf", "det", "gcd", "Pr", "argmax", "argmin"];

/// Signs `math`'s tables have not got, or read otherwise in a line of words.
const MORE: &[(&str, &str, Class)] = &[
    ("cdot", "⋅", Class::Joins), ("star", "⋆", Class::Joins), ("ast", "∗", Class::Joins), ("circ", "∘", Class::Joins), ("bullet", "∙", Class::Joins), ("amalg", "⨿", Class::Joins),
    ("sqcup", "⊔", Class::Joins), ("sqcap", "⊓", Class::Joins), ("uplus", "⊎", Class::Joins), ("ltimes", "⋉", Class::Joins), ("rtimes", "⋊", Class::Joins), ("dotplus", "∔", Class::Plus),
    ("pm", "±", Class::Plus), ("mp", "∓", Class::Plus), ("sqsubseteq", "⊑", Class::Relation), ("sqsupseteq", "⊒", Class::Relation), ("dashv", "⊣", Class::Relation), ("vDash", "⊨", Class::Relation),
    ("bowtie", "⋈", Class::Relation), ("smile", "⌣", Class::Relation), ("frown", "⌢", Class::Relation), ("nleq", "≰", Class::Relation), ("ngeq", "≱", Class::Relation), ("nless", "≮", Class::Relation),
    ("ngtr", "≯", Class::Relation), ("nsim", "≁", Class::Relation), ("ncong", "≇", Class::Relation), ("nsubseteq", "⊈", Class::Relation), ("nsupseteq", "⊉", Class::Relation), ("triangleq", "≜", Class::Relation),
    ("lt", "<", Class::Relation), ("gt", ">", Class::Relation), ("approxeq", "≊", Class::Relation), ("leqq", "≦", Class::Relation), ("geqq", "≧", Class::Relation), ("lll", "⋘", Class::Relation),
    ("ggg", "⋙", Class::Relation), ("owns", "∋", Class::Relation), ("hookrightarrow", "↪", Class::Relation), ("hookleftarrow", "↩", Class::Relation), ("rightharpoonup", "⇀", Class::Relation),
    ("rightharpoondown", "⇁", Class::Relation), ("leftharpoonup", "↼", Class::Relation), ("leftharpoondown", "↽", Class::Relation), ("swarrow", "↙", Class::Relation), ("nwarrow", "↖", Class::Relation),
    ("rightsquigarrow", "⇝", Class::Relation), ("leadsto", "⇝", Class::Relation), ("rightrightarrows", "⇉", Class::Relation), ("leftrightarrows", "⇆", Class::Relation), ("rightleftarrows", "⇄", Class::Relation),
    ("nrightarrow", "↛", Class::Relation), ("nRightarrow", "⇏", Class::Relation), ("varpropto", "∝", Class::Relation), ("vert", "|", Class::Ordinary), ("dotsc", "…", Class::Ordinary), ("dotsb", "⋯", Class::Ordinary),
    ("dotsm", "⋯", Class::Ordinary), ("dotsi", "⋯", Class::Ordinary), ("complement", "∁", Class::Ordinary), ("beth", "ℶ", Class::Ordinary), ("mho", "℧", Class::Ordinary), ("eth", "ð", Class::Ordinary),
    ("imath", "ı", Class::Ordinary), ("jmath", "ȷ", Class::Ordinary), ("varkappa", "ϰ", Class::Ordinary), ("digamma", "ϝ", Class::Ordinary), ("measuredangle", "∡", Class::Ordinary),
    ("blacksquare", "■", Class::Ordinary), ("bigstar", "★", Class::Ordinary), ("bigcirc", "◯", Class::Joins), ("surd", "√", Class::Ordinary), ("pounds", "£", Class::Ordinary), ("copyright", "©", Class::Ordinary),
    ("triangledown", "▽", Class::Ordinary), ("bigtriangleup", "△", Class::Ordinary), ("bigtriangledown", "▽", Class::Ordinary), ("triangleleft", "◁", Class::Joins), ("triangleright", "▷", Class::Joins),
    ("lozenge", "◊", Class::Ordinary), ("ulcorner", "⌜", Class::Open), ("urcorner", "⌝", Class::Close), ("lbrack", "[", Class::Open), ("rbrack", "]", Class::Close), ("textmu", "μ", Class::Ordinary),
    ("textdegree", "°", Class::Ordinary), ("varPhi", "Φ", Class::Ordinary), ("varPsi", "Ψ", Class::Ordinary), ("varOmega", "Ω", Class::Ordinary), ("varTheta", "Θ", Class::Ordinary), ("varLambda", "Λ", Class::Ordinary),
    ("varSigma", "Σ", Class::Ordinary), ("varPi", "Π", Class::Ordinary), ("varXi", "Ξ", Class::Ordinary), ("And", "&", Class::Ordinary),
];

/// The spaces, as the characters Word has for them.
const SPACES: &[(&str, &str, Class)] = &[
    (",", "\u{2009}", Class::Space), ("thinspace", "\u{2009}", Class::Space), (":", "\u{205F}", Class::Space), (">", "\u{205F}", Class::Space), ("medspace", "\u{205F}", Class::Space), (";", "\u{2005}", Class::Space),
    ("thickspace", "\u{2005}", Class::Space), (" ", "\u{A0}", Class::Space), ("nobreakspace", "\u{A0}", Class::Space), ("space", "\u{A0}", Class::Space), ("enspace", "\u{2002}", Class::Parts), ("quad", "\u{2003}", Class::Parts),
    ("qquad", "\u{2003}\u{2003}", Class::Parts),
];

/// What changes nothing in an equation of Word's.
const SILENT: &[&str] = &["!", "negthinspace", "nonumber", "notag", "strut", "mathstrut", "allowbreak", "nobreak", "hline", "relax", "limits", "nolimits", "centering", "/"];

/// A bracket's size, set by hand: Word sizes the brackets of `\left` and `\right`, and these are signs in the line.
const SIZES: &[(&str, Class)] = &[
    ("big", Class::Ordinary), ("Big", Class::Ordinary), ("bigg", Class::Ordinary), ("Bigg", Class::Ordinary), ("bigl", Class::Open), ("Bigl", Class::Open), ("biggl", Class::Open), ("Biggl", Class::Open),
    ("bigr", Class::Close), ("Bigr", Class::Close), ("biggr", Class::Close), ("Biggr", Class::Close), ("bigm", Class::Relation), ("Bigm", Class::Relation), ("biggm", Class::Relation), ("Biggm", Class::Relation),
];

struct Reader {
    chars: Vec<char>,
    at: usize,
    face: Face,
    color: Option<u32>,
    display: bool,
    depth: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    /// Past blanks and comments.
    fn skip(&mut self) {
        while let Some(c) = self.peek() {
            if c == '%' {
                while self.peek().is_some_and(|c| c != '\n') { self.at += 1 }
            } else if c.is_whitespace() {
                self.at += 1;
            } else {
                return;
            }
        }
    }

    /// The command at the caret, without going past it: its name (letters, or one other character) and where it ends.
    fn command(&self) -> Option<(String, usize)> {
        if self.peek() != Some('\\') { return None }
        let first = *self.chars.get(self.at + 1)?;
        if !first.is_ascii_alphabetic() { return Some((first.to_string(), self.at + 2)) }
        let end = (self.at + 1..self.chars.len()).find(|i| !self.chars[*i].is_ascii_alphabetic()).unwrap_or(self.chars.len());
        Some((self.chars[self.at + 1..end].iter().collect(), end))
    }

    /// Goes past `name` when it is the next command.
    fn takes(&mut self, name: &str) -> bool {
        self.skip();
        match self.command() {
            Some((known, end)) if known == name => {
                self.at = end;
                true
            }
            _ => false,
        }
    }

    fn sign(&self, text: impl Into<String>, class: Class) -> Node {
        Node::Sign { text: text.into(), face: self.face, color: self.color, class }
    }

    /// An argument in braces as it is written: an environment's name, words, a colour.
    fn raw(&mut self) -> Read<String> {
        self.skip();
        if self.peek() != Some('{') { return Err("{".into()) }
        let (start, mut depth) = (self.at + 1, 0);
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                '\\' => self.at += 1,
                '{' => depth += 1,
                '}' if depth == 1 => return Ok(self.chars[start..self.at - 1].iter().collect()),
                '}' => depth -= 1,
                _ => {}
            }
        }
        Err("}".into())
    }

    /// An argument in square brackets as it is written, when one follows.
    fn optional(&mut self) -> Read<Option<String>> {
        self.skip();
        if self.peek() != Some('[') { return Ok(None) }
        let (start, mut depth) = (self.at + 1, 0);
        for at in start..self.chars.len() {
            match self.chars[at] {
                '{' => depth += 1,
                '}' => depth -= 1,
                ']' if depth == 0 => {
                    self.at = at + 1;
                    return Ok(Some(self.chars[start..at].iter().collect()));
                }
                _ => {}
            }
        }
        Err("]".into())
    }

    /// Another stretch of TeX read as this one is.
    fn within(&self, tex: &str) -> Read<Vec<Node>> {
        let mut reader = Reader { chars: tex.chars().collect(), at: 0, face: self.face, color: self.color, display: false, depth: self.depth + 1 };
        let nodes = reader.list()?;
        if reader.at < reader.chars.len() { return Err(reader.chars[reader.at].to_string()) }
        Ok(nodes)
    }

    /// The next argument: what its braces hold, or one sign or command.
    fn argument(&mut self) -> Read<Vec<Node>> {
        self.skip();
        // `\sqrt\sqrt…` goes as deep as braces do.
        if self.depth >= DEEPEST { return Err("{".into()) }
        self.depth += 1;
        let read = self.one();
        self.depth -= 1;
        read
    }

    fn one(&mut self) -> Read<Vec<Node>> {
        match self.peek() {
            None | Some('}' | '&' | '^' | '_') => Err("{".into()),
            Some(c) if c.is_ascii_digit() => {
                self.at += 1;
                Ok(vec![self.sign(c, Class::Ordinary)])
            }
            Some(_) => Ok(match self.atom()? {
                Some(Node::Group(nodes)) => nodes,
                Some(node) => vec![node],
                None => vec![],
            }),
        }
    }

    /// An argument that is no raised or lowered part, read as a formula in a line is: the limits of a sum beside it.
    fn small(&mut self) -> Read<Vec<Node>> {
        let display = std::mem::replace(&mut self.display, false);
        let read = self.argument();
        self.display = display;
        read
    }

    /// An argument set in `face`.
    fn faced(&mut self, face: Face) -> Read<Option<Node>> {
        let before = std::mem::replace(&mut self.face, face);
        let read = self.argument();
        self.face = before;
        Ok(Some(Node::Group(read?)))
    }

    /// What stands up to the end of a group, a cell or a line; whoever asked goes past that end. A change of face or
    /// colour among them ends with them.
    fn list(&mut self) -> Read<Vec<Node>> {
        self.depth += 1;
        if self.depth > DEEPEST { return Err("{".into()) }
        let (face, color, display) = (self.face, self.color, self.display);
        let mut nodes = vec![];
        loop {
            self.skip();
            if matches!(self.peek(), None | Some('}' | '&')) { break }
            match self.command().as_ref().map(|(name, end)| (name.as_str(), *end)) {
                Some(("\\" | "cr" | "end" | "right" | "middle", _)) => break,
                // The whole group is one fraction: what stood before it over what comes after.
                Some((name @ ("over" | "choose" | "atop"), end)) => {
                    self.at = end;
                    let fraction = Node::Fraction { over: applied(std::mem::take(&mut nodes)), under: self.list()?, bar: name == "over" };
                    nodes.push(if name == "choose" { in_brackets("(", ")", vec![fraction]) } else { fraction });
                    break;
                }
                _ => {}
            }
            if let Some(node) = self.scripted()? { nodes.push(node) }
        }
        (self.face, self.color, self.display) = (face, color, display);
        self.depth -= 1;
        Ok(applied(nodes))
    }

    /// The lines of an environment, each its cells, up to `\end{env}`, or of a whole formula without one.
    fn rows(&mut self, env: Option<&str>) -> Read<Vec<Vec<Vec<Node>>>> {
        let mut rows = vec![vec![]];
        loop {
            let cell = self.list()?;
            rows.last_mut().expect("a row is open").push(cell);
            if self.peek() == Some('&') {
                self.at += 1;
            } else if self.takes("\\") || self.takes("cr") {
                if self.peek() == Some('*') { self.at += 1 }
                // Room between two lines: `\\[6pt]`. A bracket that says no length opens the next line.
                let at = self.at;
                if !self.optional().ok().flatten().is_some_and(|room| room.trim_start().starts_with(|c: char| c.is_ascii_digit() || "-.".contains(c)) && room.trim_end().ends_with(|c: char| c.is_ascii_lowercase())) { self.at = at }
                rows.push(vec![]);
            } else if let Some(env) = env {
                if !self.takes("end") || self.raw()? != env { return Err(format!("\\begin{{{env}}}")) }
                break;
            } else if self.at >= self.chars.len() {
                break;
            } else {
                return Err(self.command().map_or("}".into(), |(name, _)| format!("\\{name}")));
            }
        }
        // A line that ends the last row opens no other.
        if rows.len() > 1 && rows.last().is_some_and(|row| row.iter().all(Vec::is_empty)) { rows.pop(); }
        Ok(rows)
    }

    /// One thing with what is raised and lowered on it.
    fn scripted(&mut self) -> Read<Option<Node>> {
        let Some(base) = self.atom()? else { return Ok(None) };
        let (mut sub, mut sup): (Option<Vec<Node>>, Option<Vec<Node>>) = (None, None);
        let (mut primes, mut limits) = (String::new(), None);
        loop {
            self.skip();
            match self.peek() {
                Some('\'') => {
                    self.at += 1;
                    primes.push('′');
                }
                Some(c @ ('^' | '_')) => {
                    self.at += 1;
                    let part = if c == '^' { &mut sup } else { &mut sub };
                    // Two on one thing is an error to TeX too.
                    if part.is_some() { return Err(c.to_string()) }
                    let read = self.small()?;
                    *(if c == '^' { &mut sup } else { &mut sub }) = Some(read);
                }
                _ if self.takes("limits") => limits = Some(true),
                _ if self.takes("nolimits") => limits = Some(false),
                _ => break,
            }
        }
        if !primes.is_empty() { sup.get_or_insert_default().insert(0, self.sign(primes, Class::Ordinary)) }
        Ok(Some(match base {
            Node::Large { sign, limits: default, of, .. } => Node::Large { sign, sub, sup, limits: limits.unwrap_or(default && self.display), of },
            base if sub.is_none() && sup.is_none() => base,
            // What a brace says stands on its far side.
            base @ Node::Stretched { over: true, .. } if sub.is_none() => Node::Limits { base: base.into(), under: None, over: sup },
            base @ Node::Stretched { over: false, .. } if sup.is_none() => Node::Limits { base: base.into(), under: sub, over: None },
            Node::Function { name, of } => {
                let under = matches!(&*name, Node::Sign { text, .. } if UNDER.contains(&text.replace('\u{2009}', "").as_str()));
                let name = if limits.unwrap_or(under && self.display) { Node::Limits { base: name, under: sub, over: sup } } else { Node::Script { base: name, sub, sup } };
                Node::Function { name: name.into(), of }
            }
            base if limits == Some(true) => Node::Limits { base: base.into(), under: sub, over: sup },
            base => Node::Script { base: base.into(), sub, sup },
        }))
    }

    /// One thing: a sign, a number, a group, or a command with its arguments. None for a command that only sets
    /// how what follows is read, or that says nothing in Word.
    fn atom(&mut self) -> Read<Option<Node>> {
        self.skip();
        let Some(c) = self.peek() else { return Err("{".into()) };
        match c {
            '\\' => return self.named(),
            // Raised or lowered with nothing before it: `^{14}C`.
            '^' | '_' | '\'' => return Ok(Some(Node::Group(vec![]))),
            '{' => {
                self.at += 1;
                let nodes = self.list()?;
                if self.peek() != Some('}') { return Err("}".into()) }
                self.at += 1;
                return Ok(Some(Node::Group(nodes)));
            }
            '$' | '#' | '}' | '&' => return Err(c.to_string()),
            _ => {}
        }
        if c.is_ascii_digit() {
            let start = self.at;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) || self.peek() == Some('.') && self.chars.get(self.at + 1).is_some_and(char::is_ascii_digit) { self.at += 1 }
            return Ok(Some(self.sign(self.chars[start..self.at].iter().collect::<String>(), Class::Ordinary)));
        }
        self.at += 1;
        Ok(Some(match c {
            '-' | '−' => self.sign("−", Class::Plus),
            '+' | '±' | '∓' => self.sign(c, Class::Plus),
            '*' => self.sign("∗", Class::Joins),
            '×' | '·' | '÷' | '/' => self.sign(c, Class::Joins),
            '=' | '<' | '>' | ':' | '≤' | '≥' | '≠' | '≈' | '∼' | '≡' | '∝' | '→' | '←' | '↔' | '⇒' | '⇔' | '∈' | '∉' | '⊂' | '⊆' => self.sign(c, Class::Relation),
            '(' | '[' => self.sign(c, Class::Open),
            ')' | ']' => self.sign(c, Class::Close),
            ',' | ';' | '，' | '；' => self.sign(c, Class::Parts),
            '~' => self.sign("\u{A0}", Class::Space),
            // Word has no italics for these: upright, as the words of the text are.
            c if !c.is_ascii() && c.is_alphabetic() && !matches!(c, 'Ͱ'..='Ͽ') => Node::Sign { text: c.into(), face: if self.face == Face::Auto { Face::Upright } else { self.face }, color: self.color, class: Class::Ordinary },
            c => self.sign(c, Class::Ordinary),
        }))
    }

    /// A bracket after `\left`, `\right`, `\middle` or a size; empty for `.`, which draws none.
    fn bracket(&mut self) -> Read<String> {
        self.skip();
        if let Some((name, end)) = self.command() {
            self.at = end;
            return Ok(match name.as_str() {
                "{" | "lbrace" => "{",
                "}" | "rbrace" => "}",
                "|" | "Vert" | "lVert" | "rVert" => "‖",
                "lgroup" => "⟮",
                "rgroup" => "⟯",
                "lbrack" => "[",
                "rbrack" => "]",
                name => math::SIGNS.iter().find(|(known, sign)| *known == name && "⟨⟩|⌊⌋⌈⌉\\↑↓⇑⇓↕".contains(sign)).map(|(_, sign)| *sign).ok_or_else(|| format!("\\{name}"))?,
            }.to_string());
        }
        let c = self.peek().ok_or("\\left")?;
        self.at += 1;
        match c {
            '.' => Ok(String::new()),
            '<' => Ok("⟨".into()),
            '>' => Ok("⟩".into()),
            '(' | ')' | '[' | ']' | '|' | '/' | '⟨' | '⟩' | '‖' => Ok(c.to_string()),
            c => Err(format!("\\left{c}")),
        }
    }

    /// A command, read with its arguments.
    fn named(&mut self) -> Read<Option<Node>> {
        let Some((name, end)) = self.command() else { return Err("\\".into()) };
        self.at = end;
        let name = name.as_str();
        if SILENT.contains(&name) { return Ok(None) }
        if let Some((_, space, class)) = SPACES.iter().find(|(known, ..)| *known == name) { return Ok(Some(self.sign(*space, *class))) }
        if let Some((_, sign, limits)) = LARGE.iter().find(|(known, ..)| *known == name) { return Ok(Some(Node::Large { sign, sub: None, sup: None, limits: *limits, of: vec![] })) }
        if let Some((_, sign, class)) = MORE.iter().find(|(known, ..)| *known == name) { return Ok(Some(self.sign(*sign, *class))) }
        if let Some((_, class)) = SIZES.iter().find(|(known, _)| *known == name) {
            let sign = self.bracket()?;
            return Ok((!sign.is_empty()).then(|| self.sign(sign, *class)));
        }
        if name == "bmod" { return Ok(Some(Node::Sign { text: "\u{2005}mod\u{2005}".into(), face: Face::Upright, color: self.color, class: Class::Joins })) }
        if let Some((_, mark)) = math::ACCENTS.iter().find(|(known, _)| *known == name) {
            let on = self.argument()?;
            return Ok(Some(match name {
                "overline" => Node::Line { over: true, on },
                "underline" => Node::Line { over: false, on },
                // Over one letter Word sets this one as TeX does; the other is drawn too close.
                "bar" => Node::Accent { mark: '\u{305}', on },
                _ => Node::Accent { mark: *mark, on },
            }));
        }
        if let "xrightarrow" | "xleftarrow" | "xleftrightarrow" | "xRightarrow" | "xLeftarrow" | "xrightleftharpoons" = name {
            let below = self.optional()?.map(|below| self.within(&below)).transpose()?.filter(|below| !below.is_empty());
            let on = self.small()?;
            let sign = match name { "xrightarrow" => '→', "xleftarrow" => '←', "xleftrightarrow" => '↔', "xRightarrow" => '⇒', "xLeftarrow" => '⇐', _ => '⇌' };
            let arrow = Node::Stretched { sign, over: false, on };
            return Ok(Some(match below {
                Some(_) => Node::Limits { base: arrow.into(), under: below, over: None },
                None => arrow,
            }));
        }
        if math::NAMES.contains(&name) {
            let words = match name { "limsup" => "lim\u{2009}sup", "liminf" => "lim\u{2009}inf", "argmax" => "arg\u{2009}max", "argmin" => "arg\u{2009}min", name => name };
            return Ok(Some(Node::Function { name: Node::Sign { text: words.into(), face: Face::Upright, color: self.color, class: Class::Ordinary }.into(), of: vec![] }));
        }
        if let Some((_, sign)) = math::RELATIONS.iter().find(|(known, _)| *known == name) { return Ok(Some(self.sign(*sign, Class::Relation))) }
        if let Some((_, sign)) = math::JOINS.iter().find(|(known, _)| *known == name) { return Ok(Some(self.sign(*sign, Class::Joins))) }
        if let Some((_, sign)) = math::SIGNS.iter().find(|(known, _)| *known == name) {
            let class = match *sign { "⟨" | "⌊" | "⌈" | "{" => Class::Open, "⟩" | "⌋" | "⌉" | "}" => Class::Close, ":" => Class::Relation, _ if name.starts_with('l') && name.ends_with("ert") => Class::Open, _ if name.starts_with('r') && name.ends_with("ert") => Class::Close, _ => Class::Ordinary };
            // TeX sets Greek capitals upright.
            let face = if self.face == Face::Auto && sign.chars().all(|c| ('Α'..='Ω').contains(&c)) && !name.starts_with("var") { Face::Upright } else { self.face };
            return Ok(Some(Node::Sign { text: sign.to_string(), face, color: self.color, class }));
        }
        Ok(Some(match name {
            "{" => self.sign("{", Class::Open),
            "}" => self.sign("}", Class::Close),
            "|" => self.sign("‖", Class::Ordinary),
            "_" | "%" | "#" | "$" | "&" => self.sign(name, Class::Ordinary),
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                if name == "cfrac" { self.optional()?; }
                let (over, under) = (self.small()?, self.small()?);
                Node::Fraction { over, under, bar: true }
            }
            "binom" | "dbinom" | "tbinom" => {
                let (over, under) = (self.small()?, self.small()?);
                in_brackets("(", ")", vec![Node::Fraction { over, under, bar: false }])
            }
            "sqrt" => {
                let degree = self.optional()?.map(|degree| self.within(&degree)).transpose()?.filter(|degree| !degree.is_empty());
                Node::Root { degree, of: self.argument()? }
            }
            "left" => {
                let open = self.bracket()?;
                let (mut parts, mut middle) = (vec![self.list()?], None);
                while self.takes("middle") {
                    let sign = self.bracket()?;
                    // Word has one sign between all the parts.
                    if middle.as_ref().is_some_and(|known| *known != sign) { return Err("\\middle".into()) }
                    middle = Some(sign);
                    parts.push(self.list()?);
                }
                if !self.takes("right") { return Err("\\left".into()) }
                Node::Brackets { open, close: self.bracket()?, middle, parts }
            }
            "begin" => return self.environment().map(Some),
            "text" | "textrm" | "textnormal" | "textup" | "textmd" | "mbox" | "hbox" | "textsf" => return self.words(false, false).map(Some),
            "textbf" => return self.words(true, false).map(Some),
            "textit" | "emph" => return self.words(false, true).map(Some),
            "texttt" => return self.faced(Face::Mono),
            "mathrm" | "mathup" | "operatorname" | "operatornamewithlimits" => {
                let (starred, named_with_limits) = (name == "operatorname" && self.peek() == Some('*'), name == "operatornamewithlimits");
                if starred { self.at += 1 }
                let node = self.faced(Face::Upright)?;
                if name == "mathrm" || name == "mathup" { return Ok(node) }
                // A name of one's own is a function's: its letters are one word, and `*` has its limits under it.
                let Some(Node::Group(nodes)) = node else { return Ok(None) };
                let words: Option<String> = nodes.iter().map(|node| match node { Node::Sign { text, .. } => Some(if text == "−" { "-" } else { text.as_str() }), _ => None }).collect();
                let name = match words { Some(text) => Node::Sign { text, face: Face::Upright, color: self.color, class: Class::Ordinary }, None => Node::Group(nodes) };
                if (starred || named_with_limits) && self.display { return self.limited(name).map(Some) }
                Node::Function { name: name.into(), of: vec![] }
            }
            "mathbf" => return self.faced(Face::Bold),
            "boldsymbol" | "bm" | "pmb" | "mathbfit" => return self.faced(Face::BoldItalic),
            "mathit" | "mathnormal" => return self.faced(Face::Auto),
            "mathsf" => return self.faced(Face::Sans),
            "mathtt" => return self.faced(Face::Mono),
            "mathbb" | "Bbb" | "mathcal" | "mathscr" | "mathfrak" => {
                let mut nodes = self.argument()?;
                each_sign(&mut nodes, &mut |text, face| {
                    *text = text.chars().map(|c| math::alphabet(name, c)).collect();
                    *face = Face::Upright;
                });
                Node::Group(nodes)
            }
            "mathop" | "mathrel" | "mathbin" | "mathord" | "mathopen" | "mathclose" | "mathpunct" | "mathinner" | "smash" => Node::Group(self.argument()?),
            "rm" | "bf" | "it" | "sf" | "tt" => {
                self.face = match name { "rm" => Face::Upright, "bf" => Face::Bold, "sf" => Face::Sans, "tt" => Face::Mono, _ => Face::Auto };
                return Ok(None);
            }
            "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" => {
                self.display = name == "displaystyle";
                return Ok(None);
            }
            "color" => {
                self.color = crate::tint::ink(self.raw()?.trim());
                return Ok(None);
            }
            "textcolor" => {
                let color = crate::tint::ink(self.raw()?.trim());
                let before = std::mem::replace(&mut self.color, color);
                let read = self.argument();
                self.color = before;
                Node::Group(read?)
            }
            "overset" | "stackrel" => {
                let (over, base) = (self.small()?, self.argument()?);
                Node::Limits { base: Node::Group(base).into(), under: None, over: Some(over) }
            }
            "underset" => {
                let (under, base) = (self.small()?, self.argument()?);
                Node::Limits { base: Node::Group(base).into(), under: Some(under), over: None }
            }
            "overbrace" => Node::Stretched { sign: '⏞', over: true, on: self.argument()? },
            "underbrace" => Node::Stretched { sign: '⏟', over: false, on: self.argument()? },
            "dddot" => Node::Accent { mark: '\u{20DB}', on: self.argument()? },
            "overleftrightarrow" => Node::Accent { mark: '\u{20E1}', on: self.argument()? },
            "boxed" | "fbox" => Node::Boxed { on: self.argument()?, struck: false },
            "cancel" => Node::Boxed { on: self.argument()?, struck: true },
            "phantom" => Node::Phantom { on: self.argument()?, wide: true, high: true },
            "hphantom" => Node::Phantom { on: self.argument()?, wide: true, high: false },
            "vphantom" => Node::Phantom { on: self.argument()?, wide: false, high: true },
            "substack" => {
                let inner = self.raw()?;
                let mut reader = Reader { chars: inner.chars().collect(), at: 0, face: self.face, color: self.color, display: false, depth: self.depth + 1 };
                Node::Lines(reader.rows(None)?.into_iter().map(|row| row.into_iter().flatten().collect()).collect())
            }
            "not" => {
                let next = self.argument()?;
                let [Node::Sign { text, class, .. }] = next.as_slice() else { return Err("\\not".into()) };
                let negated = match text.as_str() { "=" => "≠".to_string(), "∈" => "∉".into(), "⊂" => "⊄".into(), "⊆" => "⊈".into(), "≡" => "≢".into(), "<" => "≮".into(), ">" => "≯".into(), "≤" => "≰".into(), "≥" => "≱".into(), "∃" => "∄".into(), "≈" => "≉".into(), "∼" => "≁".into(), other => format!("{other}\u{338}") };
                self.sign(negated, *class)
            }
            "pmod" | "mod" => {
                let of = self.argument()?;
                let words = |text: &str, class| Node::Sign { text: text.into(), face: Face::Upright, color: self.color, class };
                let mut nodes = vec![words("\u{2003}", Class::Parts), words(if name == "pmod" { "(mod\u{2005}" } else { "mod\u{2005}" }, Class::Ordinary)];
                nodes.extend(of);
                if name == "pmod" { nodes.push(words(")", Class::Ordinary)) }
                Node::Group(nodes)
            }
            "tag" => {
                let starred = self.peek() == Some('*');
                if starred { self.at += 1 }
                let label = self.raw()?;
                let label = if starred { label } else { format!("({label})") };
                Node::Sign { text: format!("\u{2003}{}", label.trim()), face: Face::Words { bold: false, italic: false }, color: self.color, class: Class::Parts }
            }
            "label" | "vspace" | "cline" => {
                self.raw()?;
                return Ok(None);
            }
            "hspace" => {
                if self.peek() == Some('*') { self.at += 1 }
                self.raw()?;
                self.sign("\u{2003}", Class::Parts)
            }
            other => return Err(format!("\\{other}")),
        }))
    }

    /// A name whose lowered part stands under it whatever it is called (`\operatorname*`).
    fn limited(&mut self, name: Node) -> Read<Node> {
        self.skip();
        if self.peek() != Some('_') { return Ok(Node::Function { name: name.into(), of: vec![] }) }
        self.at += 1;
        let under = self.small()?;
        Ok(Node::Function { name: Node::Limits { base: name.into(), under: Some(under), over: None }.into(), of: vec![] })
    }

    /// The words of `\text{…}`, their spaces kept, and the formulas among them (`\text{if $x > 0$}`).
    fn words(&mut self, bold: bool, italic: bool) -> Read<Node> {
        let written = self.raw()?;
        let mut nodes = vec![];
        for (n, piece) in written.split('$').enumerate() {
            if n % 2 == 1 {
                nodes.extend(self.within(piece)?);
                continue;
            }
            let mut text = String::new();
            let mut chars = piece.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => match chars.next() {
                        Some(c) if "%&_#{} ".contains(c) => text.push(c),
                        Some(',') => text.push('\u{2009}'),
                        _ => return Err(format!("\\text{{{piece}}}")),
                    },
                    '{' | '}' => {}
                    '~' => text.push('\u{A0}'),
                    '\n' => text.push(' '),
                    c => text.push(c),
                }
            }
            if !text.is_empty() { nodes.push(Node::Sign { text, face: Face::Words { bold, italic }, color: self.color, class: Class::Ordinary }) }
        }
        Ok(Node::Group(nodes))
    }

    /// `\begin{…}` and what it holds.
    fn environment(&mut self) -> Read<Node> {
        let env = self.raw()?;
        let base = env.trim_end_matches('*');
        let lines = matches!(base, "aligned" | "align" | "split" | "gathered" | "gather" | "equation" | "eqnarray" | "alignedat" | "alignat" | "multline");
        let mut columns = vec![];
        match base {
            "array" | "subarray" => {
                self.optional()?;
                columns = self.raw()?.chars().filter(|c| "lcr".contains(*c)).collect();
            }
            "alignedat" | "alignat" => {
                self.raw()?;
            }
            "aligned" | "gathered" => {
                self.optional()?;
            }
            _ if env.ends_with("matrix*") => columns = self.optional()?.unwrap_or_default().chars().filter(|c| "lcr".contains(*c)).collect(),
            "cases" | "dcases" | "rcases" => columns = vec!['l', 'l'],
            "matrix" | "pmatrix" | "bmatrix" | "Bmatrix" | "vmatrix" | "Vmatrix" | "smallmatrix" => {}
            _ if lines => {}
            _ => return Err(format!("\\begin{{{env}}}")),
        }
        let display = std::mem::replace(&mut self.display, lines || base == "dcases");
        let rows = self.rows(Some(&env));
        self.display = display;
        let rows = rows?;
        if lines {
            let align = Node::Sign { text: "&".into(), face: Face::Auto, color: None, class: Class::Align };
            return Ok(Node::Lines(rows.into_iter().map(|row| {
                let mut line = vec![];
                for (n, cell) in row.into_iter().enumerate() {
                    if n > 0 { line.push(align.clone()) }
                    line.extend(cell);
                }
                line
            }).collect()));
        }
        // One letter says how every column of a matrix is set (`\begin{pmatrix*}[r]`).
        if env.ends_with("matrix*") && columns.len() == 1 { columns = vec![columns[0]; rows.iter().map(Vec::len).max().unwrap_or(1)] }
        let matrix = Node::Matrix { rows, columns };
        Ok(match base {
            "pmatrix" => in_brackets("(", ")", vec![matrix]),
            "bmatrix" => in_brackets("[", "]", vec![matrix]),
            "Bmatrix" => in_brackets("{", "}", vec![matrix]),
            "vmatrix" => in_brackets("|", "|", vec![matrix]),
            "Vmatrix" => in_brackets("‖", "‖", vec![matrix]),
            "cases" | "dcases" => in_brackets("{", "", vec![matrix]),
            "rcases" => in_brackets("", "}", vec![matrix]),
            _ => matrix,
        })
    }
}

fn in_brackets(open: &str, close: &str, on: Vec<Node>) -> Node {
    Node::Brackets { open: open.into(), close: close.into(), middle: None, parts: vec![on] }
}

/// Every sign among these, however deep, words not.
fn each_sign(nodes: &mut [Node], f: &mut dyn FnMut(&mut String, &mut Face)) {
    for node in nodes {
        match node {
            Node::Sign { text, face, .. } if !matches!(face, Face::Words { .. }) => f(text, face),
            Node::Group(nodes) => each_sign(nodes, f),
            Node::Script { base, .. } => each_sign(std::slice::from_mut(&mut **base), f),
            _ => {}
        }
    }
}

fn class(node: &Node) -> Class {
    match node {
        Node::Sign { class, .. } => *class,
        // `{=}`, `\mathrel{+}`: what its one sign is.
        Node::Group(nodes) if nodes.len() == 1 => class(&nodes[0]),
        Node::Limits { base, .. } | Node::Script { base, .. } => class(base),
        _ => Class::Ordinary,
    }
}

/// Where the bracket that opens at `at` closes.
fn closes(nodes: &[Node], at: usize) -> Option<usize> {
    let mut depth = 0;
    for (n, node) in nodes.iter().enumerate().skip(at) {
        match class(node) {
            Class::Open => depth += 1,
            Class::Close if depth <= 1 => return (depth == 1).then_some(n),
            Class::Close => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The things of a list with each sum and each function given what it applies to, the last first, so that a sum of
/// a sum holds it. A sum is over the term after it, up to a `+` or a relation; a function of what is in the brackets
/// after it, or of the letters and figures up to the next sign.
fn applied(mut nodes: Vec<Node>) -> Vec<Node> {
    for at in (0..nodes.len()).rev() {
        let first = at + 1 + nodes[at + 1..].iter().take_while(|node| class(node) == Class::Space).count();
        let end = match &nodes[at] {
            Node::Large { of, .. } if of.is_empty() => {
                let (mut end, mut depth) = (first, 0);
                while let Some(node) = nodes.get(end) {
                    match class(node) {
                        Class::Open => depth += 1,
                        Class::Close if depth == 0 => break,
                        Class::Close => depth -= 1,
                        Class::Relation | Class::Parts | Class::Align if depth == 0 => break,
                        Class::Plus if depth == 0 && end > first => break,
                        _ => {}
                    }
                    end += 1;
                }
                end
            }
            Node::Function { of, .. } if of.is_empty() => match nodes.get(first) {
                Some(node) if class(node) == Class::Open => closes(&nodes, first).map_or(first, |end| end + 1),
                Some(Node::Brackets { .. } | Node::Function { .. } | Node::Large { .. }) => first + 1,
                _ => first + nodes[first..].iter().take_while(|node| class(node) == Class::Ordinary && !matches!(node, Node::Brackets { .. } | Node::Function { .. } | Node::Large { .. })).count(),
            },
            _ => continue,
        };
        if end <= first { continue }
        let taken: Vec<Node> = nodes.drain(at + 1..end).skip(first - at - 1).collect();
        if let Node::Large { of, .. } | Node::Function { of, .. } = &mut nodes[at] { *of = taken }
    }
    nodes
}

struct Writer<'a> {
    look: &'a str,
}

impl Writer<'_> {
    /// What the signs of a structure (a fraction's bar, a bracket) are set by: the last of its properties.
    fn control(&self) -> String {
        format!("<m:ctrlPr><w:rPr>{FONT}{}</w:rPr></m:ctrlPr>", self.look)
    }

    fn run(&self, text: &str, face: Face, color: Option<u32>, out: &mut String) {
        let (properties, dress) = match face {
            Face::Auto => (String::new(), ""),
            Face::Upright => ("<m:sty m:val=\"p\"/>".into(), ""),
            Face::Bold => ("<m:sty m:val=\"b\"/>".into(), "<w:b/>"),
            Face::BoldItalic => ("<m:sty m:val=\"bi\"/>".into(), "<w:b/><w:i/>"),
            Face::Sans => ("<m:scr m:val=\"sans-serif\"/><m:sty m:val=\"p\"/>".into(), ""),
            Face::Mono => ("<m:scr m:val=\"monospace\"/><m:sty m:val=\"p\"/>".into(), ""),
            Face::Words { bold, italic } => ("<m:nor/>".into(), match (bold, italic) { (true, true) => "<w:b/><w:i/>", (true, _) => "<w:b/>", (_, true) => "<w:i/>", _ => "" }),
        };
        let properties: String = if properties.is_empty() { properties } else { format!("<m:rPr>{properties}</m:rPr>") };
        // A colour of the formula's own stands instead of that of the words around it.
        let look = match color {
            Some(rgb) => {
                let rest: String = crate::docx::children(self.look).into_iter().filter(|(name, _)| *name != "w:color").map(|(_, xml)| xml).collect();
                format!("<w:color w:val=\"{rgb:06X}\"/>{rest}")
            }
            None => self.look.to_string(),
        };
        out.push_str(&format!("<m:r>{properties}<w:rPr>{FONT}{dress}{look}</w:rPr><m:t xml:space=\"preserve\">{}</m:t></m:r>", xml_escape(text)));
    }

    /// Things beside each other: signs set the same are one run.
    fn nodes(&self, nodes: &[Node], out: &mut String) {
        fn flat<'a>(nodes: &'a [Node], into: &mut Vec<&'a Node>) {
            for node in nodes {
                match node { Node::Group(nodes) => flat(nodes, into), node => into.push(node) }
            }
        }
        let mut all = vec![];
        flat(nodes, &mut all);
        let mut open: Option<(String, Face, Option<u32>)> = None;
        for node in all {
            if let Node::Sign { text, face, color, .. } = node {
                match &mut open {
                    Some((words, known, ink)) if known == face && ink == color => words.push_str(text),
                    _ => {
                        if let Some((words, face, color)) = open.take() { self.run(&words, face, color, out) }
                        open = Some((text.clone(), *face, *color));
                    }
                }
                continue;
            }
            if let Some((words, face, color)) = open.take() { self.run(&words, face, color, out) }
            self.node(node, out);
        }
        if let Some((words, face, color)) = open { self.run(&words, face, color, out) }
    }

    /// A part of a structure, under its name; one that is empty holds a character without width.
    fn part(&self, name: &str, nodes: &[Node], out: &mut String) {
        let mut inner = String::new();
        self.nodes(nodes, &mut inner);
        if inner.is_empty() { self.run("\u{200B}", Face::Auto, None, &mut inner) }
        out.push_str(&format!("<m:{name}>{inner}</m:{name}>"));
    }

    fn scripts(&self, base: &[Node], sub: Option<&[Node]>, sup: Option<&[Node]>, out: &mut String) {
        let name = match (sub.is_some(), sup.is_some()) { (true, true) => "sSubSup", (true, _) => "sSub", (_, true) => "sSup", _ => return self.nodes(base, out) };
        out.push_str(&format!("<m:{name}><m:{name}Pr>{}</m:{name}Pr>", self.control()));
        self.part("e", base, out);
        if let Some(sub) = sub { self.part("sub", sub, out) }
        if let Some(sup) = sup { self.part("sup", sup, out) }
        out.push_str(&format!("</m:{name}>"));
    }

    fn limits(&self, base: &[Node], under: Option<&[Node]>, over: Option<&[Node]>, out: &mut String) {
        let mut inner = String::new();
        self.part("e", base, &mut inner);
        for (name, limit) in [("limLow", under), ("limUpp", over)] {
            let Some(limit) = limit else { continue };
            // The one over stands on the whole of the one under.
            if inner.starts_with("<m:limLow>") { inner = format!("<m:e>{inner}</m:e>") }
            let mut whole = format!("<m:{name}><m:{name}Pr>{}</m:{name}Pr>{inner}", self.control());
            self.part("lim", limit, &mut whole);
            inner = format!("{whole}</m:{name}>");
        }
        out.push_str(&inner);
    }

    fn node(&self, node: &Node, out: &mut String) {
        let control = self.control();
        match node {
            Node::Sign { text, face, color, .. } => self.run(text, *face, *color, out),
            Node::Group(nodes) => self.nodes(nodes, out),
            Node::Fraction { over, under, bar } => {
                out.push_str(&format!("<m:f><m:fPr>{}{control}</m:fPr>", if *bar { "" } else { "<m:type m:val=\"noBar\"/>" }));
                self.part("num", over, out);
                self.part("den", under, out);
                out.push_str("</m:f>");
            }
            Node::Root { degree, of } => {
                out.push_str(&format!("<m:rad><m:radPr>{}{control}</m:radPr>", if degree.is_some() { "" } else { "<m:degHide m:val=\"1\"/>" }));
                match degree { Some(degree) => self.part("deg", degree, out), None => out.push_str("<m:deg/>") }
                self.part("e", of, out);
                out.push_str("</m:rad>");
            }
            Node::Script { base, sub, sup } => self.scripts(std::slice::from_ref(base), sub.as_deref(), sup.as_deref(), out),
            Node::Limits { base, under, over } => self.limits(std::slice::from_ref(base), under.as_deref(), over.as_deref(), out),
            // With nothing to sum over it is a sign: Word would draw a box after it.
            Node::Large { sign, sub, sup, limits, of } if of.is_empty() => {
                let sign = [Node::Sign { text: sign.to_string(), face: Face::Auto, color: None, class: Class::Ordinary }];
                if *limits && (sub.is_some() || sup.is_some()) { self.limits(&sign, sub.as_deref(), sup.as_deref(), out) } else { self.scripts(&sign, sub.as_deref(), sup.as_deref(), out) }
            }
            Node::Large { sign, sub, sup, limits, of } => {
                let hide = |name: &str, part: &Option<Vec<Node>>| if part.is_none() { format!("<m:{name}Hide m:val=\"1\"/>") } else { String::new() };
                out.push_str(&format!("<m:nary><m:naryPr><m:chr m:val=\"{sign}\"/><m:limLoc m:val=\"{}\"/>{}{}{control}</m:naryPr>", if *limits { "undOvr" } else { "subSup" }, hide("sub", sub), hide("sup", sup)));
                match sub { Some(sub) => self.part("sub", sub, out), None => out.push_str("<m:sub/>") }
                match sup { Some(sup) => self.part("sup", sup, out), None => out.push_str("<m:sup/>") }
                self.part("e", of, out);
                out.push_str("</m:nary>");
            }
            Node::Function { name, of } if of.is_empty() => self.nodes(std::slice::from_ref(name), out),
            Node::Function { name, of } => {
                out.push_str(&format!("<m:func><m:funcPr>{control}</m:funcPr>"));
                self.part("fName", std::slice::from_ref(name), out);
                self.part("e", of, out);
                out.push_str("</m:func>");
            }
            Node::Brackets { open, close, middle, parts } => {
                let middle = middle.as_ref().map(|sign| format!("<m:sepChr m:val=\"{}\"/>", xml_escape(sign))).unwrap_or_default();
                out.push_str(&format!("<m:d><m:dPr><m:begChr m:val=\"{}\"/>{middle}<m:endChr m:val=\"{}\"/>{control}</m:dPr>", xml_escape(open), xml_escape(close)));
                for part in parts { self.part("e", part, out) }
                out.push_str("</m:d>");
            }
            Node::Accent { mark, on } => {
                out.push_str(&format!("<m:acc><m:accPr><m:chr m:val=\"{mark}\"/>{control}</m:accPr>"));
                self.part("e", on, out);
                out.push_str("</m:acc>");
            }
            Node::Line { over, on } => {
                out.push_str(&format!("<m:bar><m:barPr><m:pos m:val=\"{}\"/>{control}</m:barPr>", if *over { "top" } else { "bot" }));
                self.part("e", on, out);
                out.push_str("</m:bar>");
            }
            Node::Stretched { sign, over, on } => {
                // A brace stands off the words; an arrow is on the line, with its words over it.
                let place = match (sign, over) { ('⏞', _) => "<m:pos m:val=\"top\"/><m:vertJc m:val=\"bot\"/>", ('⏟', _) => "", _ => "<m:vertJc m:val=\"bot\"/>" };
                out.push_str(&format!("<m:groupChr><m:groupChrPr><m:chr m:val=\"{sign}\"/>{place}{control}</m:groupChrPr>"));
                self.part("e", on, out);
                out.push_str("</m:groupChr>");
            }
            Node::Matrix { rows, columns } => {
                let wide = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                let sides: String = (0..wide).map(|c| format!("<m:mc><m:mcPr><m:count m:val=\"1\"/><m:mcJc m:val=\"{}\"/></m:mcPr></m:mc>", match columns.get(c) { Some('l') => "left", Some('r') => "right", _ => "center" })).collect();
                out.push_str(&format!("<m:m><m:mPr><m:plcHide m:val=\"1\"/><m:mcs>{sides}</m:mcs>{control}</m:mPr>"));
                for row in rows {
                    out.push_str("<m:mr>");
                    for c in 0..wide { self.part("e", row.get(c).map_or(&[], Vec::as_slice), out) }
                    out.push_str("</m:mr>");
                }
                out.push_str("</m:m>");
            }
            // One line is aligned with nothing, and Word would show its `&`.
            Node::Lines(lines) if lines.len() < 2 => {
                let line: Vec<Node> = lines.iter().flatten().filter(|node| class(node) != Class::Align).cloned().collect();
                self.nodes(&line, out);
            }
            Node::Lines(lines) => {
                out.push_str(&format!("<m:eqArr><m:eqArrPr>{control}</m:eqArrPr>"));
                for line in lines { self.part("e", line, out) }
                out.push_str("</m:eqArr>");
            }
            Node::Boxed { on, struck } => {
                let sides = if *struck { "<m:hideTop m:val=\"1\"/><m:hideBot m:val=\"1\"/><m:hideLeft m:val=\"1\"/><m:hideRight m:val=\"1\"/><m:strikeBLTR m:val=\"1\"/>" } else { "" };
                out.push_str(&format!("<m:borderBox><m:borderBoxPr>{sides}{control}</m:borderBoxPr>"));
                self.part("e", on, out);
                out.push_str("</m:borderBox>");
            }
            Node::Phantom { on, wide, high } => {
                let flat = format!("{}{}", if *wide { "" } else { "<m:zeroWid m:val=\"1\"/>" }, if *high { "" } else { "<m:zeroAsc m:val=\"1\"/><m:zeroDesc m:val=\"1\"/>" });
                out.push_str(&format!("<m:phant><m:phantPr><m:show m:val=\"0\"/>{flat}{control}</m:phantPr>"));
                self.part("e", on, out);
                out.push_str("</m:phant>");
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Formulas as models write them, which `mathml` is held to as well.
    pub(crate) const WRITTEN: &[&str] = &[
        r"p_{\text{bound}} = \frac{e^{-(E_f + E_b)/RT}}{1 + e^{-E_f/RT} + e^{-(E_f + E_b)/RT}}", r"\Delta G = -RT \ln K", r"v = \frac{V_{\max}[S]}{K_m + [S]}", r"\hat{\beta} = (X^\top X)^{-1} X^\top y",
        r"\mathcal{L}(\theta) = -\sum_{i=1}^{N} \log p_\theta(y_i \mid x_i) + \lambda \lVert \theta \rVert_2^2", r"\operatorname{Var}(\hat\beta) = \sigma^2 (X^\top X)^{-1}", r"\mathbb{E}_{x \sim p}[f(x)]",
        r"\text{FDR} = \frac{\text{FP}}{\text{FP} + \text{TP}}", r"37\,^\circ\mathrm{C}", r"\underbrace{a + b}_{\text{两项}}", r"A \xrightarrow[k_{-1}]{k_1} B", r"\binom{n}{k} p^k (1-p)^{n-k}",
        r"\frac{\partial u}{\partial t} = D \nabla^2 u", r"\iint_\Omega f \, dA", r"\mathbf{x} \in \mathbb{R}^{n \times d}", r"\overline{X} \pm 1.96 \cdot \frac{s}{\sqrt{n}}", r"\boxed{x = 1} \tag{3}", r"\bigl( a \bigr)",
        r"\begin{array}{c|c} a & b \\ \hline c & d \end{array}", r"\sum_{\substack{i < j \\ j \in S}} w_{ij}", r"\textcolor{red}{x} + {a \over b}", r"a \not= b", r"x \equiv 1 \pmod{5}", r"\max\{a, b\}",
        r"\prod_{i}\sum_{j} a_{ij}", r"\vec{v} \cdot \dot{x}", r"\boldsymbol{\mu}^{(t+1)}", r"\{x : x > 0\}", r"\lim_{n\to\infty} \left(1+\frac1n\right)^n = e", r"50\%", r"f''(x)_0", r"\left\{ \begin{array}{ll} 1 \\ 2 \end{array} \right.",
    ];

    /// An equation with what repeats in all of them taken out: the font, and the properties of signs.
    fn made(tex: &str, display: bool) -> String {
        let xml = equation(tex, display, "").unwrap_or_else(|err| panic!("{tex}: {err}"));
        well_formed(&xml);
        let xml = xml.replace(FONT, "").replace("<w:rPr></w:rPr>", "").replace("<m:ctrlPr></m:ctrlPr>", "").replace(" xml:space=\"preserve\"", "");
        ["f", "rad", "sSub", "sSup", "sSubSup", "limLow", "limUpp", "func", "eqArr"].iter().fold(xml, |xml, name| xml.replace(&format!("<m:{name}Pr></m:{name}Pr>"), ""))
    }

    fn r(text: &str) -> String {
        format!("<m:r><m:t>{text}</m:t></m:r>")
    }

    fn up(text: &str) -> String {
        format!("<m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>{text}</m:t></m:r>")
    }

    /// Every element closes, and holds what the format lets it hold, in the format's order (ECMA-376, shared-math.xsd).
    fn well_formed(xml: &str) {
        const PARTS: &[(&str, &[&str])] = &[
            ("m:f", &["m:fPr", "m:num", "m:den"]), ("m:rad", &["m:radPr", "m:deg", "m:e"]), ("m:sSub", &["m:sSubPr", "m:e", "m:sub"]), ("m:sSup", &["m:sSupPr", "m:e", "m:sup"]),
            ("m:sSubSup", &["m:sSubSupPr", "m:e", "m:sub", "m:sup"]), ("m:nary", &["m:naryPr", "m:sub", "m:sup", "m:e"]), ("m:limLow", &["m:limLowPr", "m:e", "m:lim"]), ("m:limUpp", &["m:limUppPr", "m:e", "m:lim"]),
            ("m:func", &["m:funcPr", "m:fName", "m:e"]), ("m:acc", &["m:accPr", "m:e"]), ("m:bar", &["m:barPr", "m:e"]), ("m:groupChr", &["m:groupChrPr", "m:e"]), ("m:borderBox", &["m:borderBoxPr", "m:e"]),
            ("m:phant", &["m:phantPr", "m:e"]), ("m:r", &["m:rPr", "w:rPr", "m:t"]),
        ];
        const ORDER: &[(&str, &[&str])] = &[
            ("m:naryPr", &["m:chr", "m:limLoc", "m:grow", "m:subHide", "m:supHide", "m:ctrlPr"]), ("m:dPr", &["m:begChr", "m:sepChr", "m:endChr", "m:grow", "m:shp", "m:ctrlPr"]),
            ("m:groupChrPr", &["m:chr", "m:pos", "m:vertJc", "m:ctrlPr"]), ("m:mPr", &["m:baseJc", "m:plcHide", "m:mcs", "m:ctrlPr"]), ("m:rPr", &["m:lit", "m:nor", "m:scr", "m:sty"]),
            ("m:phantPr", &["m:show", "m:zeroWid", "m:zeroAsc", "m:zeroDesc", "m:ctrlPr"]), ("m:borderBoxPr", &["m:hideTop", "m:hideBot", "m:hideLeft", "m:hideRight", "m:strikeH", "m:strikeV", "m:strikeBLTR", "m:ctrlPr"]),
            ("w:rPr", &["w:rFonts", "w:b", "w:i", "w:color", "w:sz", "w:szCs", "w:highlight", "w:shd"]),
        ];
        fn look(name: &str, xml: &str) {
            let kids = crate::docx::children(crate::docx::inside(xml));
            let names: Vec<&str> = kids.iter().map(|(name, _)| *name).collect();
            if let Some((_, parts)) = PARTS.iter().find(|(known, _)| *known == name) {
                let needed: Vec<&str> = parts.iter().copied().filter(|part| name != "m:r" || *part != "m:rPr" || names.contains(part)).collect();
                assert_eq!(names, needed, "{xml}");
            }
            if let Some((_, order)) = ORDER.iter().find(|(known, _)| *known == name) {
                let places: Vec<usize> = names.iter().map(|name| order.iter().position(|known| known == name).unwrap_or_else(|| panic!("{name} in {xml}"))).collect();
                assert!(places.windows(2).all(|two| two[0] < two[1]), "{xml}");
            }
            for (kid, piece) in kids {
                if name.is_empty() || matches!(name, "m:e" | "m:num" | "m:den" | "m:sub" | "m:sup" | "m:deg" | "m:lim" | "m:fName") { assert!(kid == "m:d" || kid == "m:m" || kid == "m:eqArr" || PARTS.iter().any(|(known, _)| *known == kid), "{kid:?} in {xml}") }
                if !matches!(kid, "m:t" | "") { assert!(piece.ends_with("/>") || piece.ends_with(&format!("</{kid}>")), "{piece}") }
                if piece.ends_with(&format!("</{kid}>")) { look(kid, piece) }
            }
        }
        look("", &format!("<x>{xml}</x>"));
    }

    #[test]
    fn a_formula_is_an_equation_of_words() {
        assert_eq!(made("E = mc^2", true), format!("{}<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>", r("E=m"), r("c"), r("2")));
        assert_eq!(made("\\frac{a}{b+1}", false), format!("<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>", r("a"), r("b+1")));
        assert_eq!(made("x_i^2", false), format!("<m:sSubSup><m:e>{}</m:e><m:sub>{}</m:sub><m:sup>{}</m:sup></m:sSubSup>", r("x"), r("i"), r("2")));
        assert_eq!(made("10^{-3}", false), format!("<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>", r("10"), r("−3")));
        assert_eq!(made("f'(x)", false), format!("<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>{}", r("f"), r("′"), r("(x)")));
        assert_eq!(made("\\sqrt[3]{x}", false), format!("<m:rad><m:deg>{}</m:deg><m:e>{}</m:e></m:rad>", r("3"), r("x")));
        assert_eq!(made("\\Delta G \\leq \\alpha", false), format!("{}{}", up("Δ"), r("G≤α")));
        // TeX takes one figure where no braces are.
        assert_eq!(made("\\frac12", false), format!("<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>", r("1"), r("2")));
        // Nothing before a raised number: what is there has no width, or Word draws a box to fill in.
        assert!(made("^{14}\\mathrm{C}", false).starts_with(&format!("<m:sSup><m:e>{}</m:e>", r("\u{200B}"))));
    }

    #[test]
    fn a_sum_holds_its_term_and_a_function_what_it_is_of() {
        let sum = made("\\sum_{i=1}^{n} x_i + c", true);
        assert!(sum.starts_with("<m:nary><m:naryPr><m:chr m:val=\"∑\"/><m:limLoc m:val=\"undOvr\"/></m:naryPr>") && sum.ends_with(&format!("</m:sSub></m:e></m:nary>{}", r("+c"))), "{sum}");
        // In a line, and for an integral anywhere, the ends stand beside the sign.
        assert!(made("\\sum_i x", false).contains("m:val=\"subSup\"/><m:supHide m:val=\"1\"/>"));
        assert!(made("\\int_0^1 f(x)\\,dx = 1", true).contains("m:val=\"subSup\"") && made("\\int_0^1 f(x)\\,dx = 1", true).ends_with(&format!("</m:nary>{}", r("=1"))));
        // With nothing after it, it is a sign and no box.
        assert!(!made("\\sum_i = 3", true).contains("m:nary"));
        assert_eq!(made("\\sin x + 1", false), format!("<m:func><m:fName>{}</m:fName><m:e>{}</m:e></m:func>{}", up("sin"), r("x"), r("+1")));
        assert!(made("\\log_2(a+b)c", false).ends_with(&format!("<m:e>{}</m:e></m:func>{}", r("(a+b)"), r("c"))));
        assert!(made("\\lim_{x \\to 0} f(x)", true).contains("<m:func><m:fName><m:limLow>"));
        assert!(made("\\lim_{x \\to 0} f(x)", false).contains("<m:func><m:fName><m:sSub>"));
        assert!(made("\\operatorname*{argmin}_\\theta L(\\theta)", true).contains("<m:limLow>"));
    }

    #[test]
    fn brackets_matrices_and_lines() {
        assert!(made("\\left( \\frac{a}{b} \\right]", false).starts_with("<m:d><m:dPr><m:begChr m:val=\"(\"/><m:endChr m:val=\"]\"/></m:dPr><m:e>"));
        assert!(made("\\left. x \\right|_{0}", false).contains("<m:begChr m:val=\"\"/><m:endChr m:val=\"|\"/>"));
        assert!(made("P\\left(A \\middle| B\\right)", false).contains("<m:sepChr m:val=\"|\"/>"));
        let matrix = made("\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}", true);
        assert_eq!((matrix.matches("<m:mr>").count(), matrix.matches("<m:mc>").count()), (2, 2));
        let cases = made("f(x) = \\begin{cases} 1 & \\text{if } x > 0 \\\\ 0 & \\text{否则} \\end{cases}", true);
        assert!(cases.contains("<m:begChr m:val=\"{\"/><m:endChr m:val=\"\"/>") && cases.contains("<m:rPr><m:nor/></m:rPr><m:t>否则</m:t>") && cases.contains("<m:t>if </m:t>"), "{cases}");
        let lines = made("\\begin{aligned} a &= b \\\\[4pt] &= c \\end{aligned}", true);
        assert_eq!(lines, format!("<m:eqArr><m:e>{}</m:e><m:e>{}</m:e></m:eqArr>", r("a&amp;=b"), r("&amp;=c")));
        // One line has nothing to be aligned with, and two without an environment are two.
        assert_eq!(made("\\begin{aligned} a &= b \\end{aligned}", true), r("a=b"));
        assert_eq!(made("a \\\\ b", true), format!("<m:eqArr><m:e>{}</m:e><m:e>{}</m:e></m:eqArr>", r("a"), r("b")));
    }

    #[test]
    fn what_is_not_known_is_said() {
        for (tex, wrong) in [("\\ce{H2O}", "\\ce"), ("\\frac{a}{b", "}"), ("\\left( a", "\\left"), ("a^b^c", "^"), ("a & b", "&"), ("\\begin{tikz}x\\end{tikz}", "\\begin{tikz}"), ("x}", "}"), ("x^", "{"), ("\\", "\\")] {
            assert_eq!(equation(tex, true, "").unwrap_err(), wrong, "{tex}");
        }
        assert!(equation("", true, "").is_err());
        // However deep, it ends.
        assert!(equation(&"{".repeat(100_000), true, "").is_err() && equation(&"\\sqrt".repeat(100_000), true, "").is_err() && equation(&"\\hat{".repeat(50_000), true, "").is_err());
    }

    #[test]
    fn formulas_as_they_are_written_by_the_models() {
        for tex in WRITTEN {
            for display in [true, false] { made(tex, display); }
        }
    }

    #[test]
    fn formulas_of_a_text_are_held_and_nothing_else() {
        let held = |text: &str| {
            let mut held = Held::default();
            let out = held.hold(text);
            let said: Vec<String> = held.written.iter().map(|(said, _)| said.clone()).collect();
            // What was taken out goes back as it was.
            assert_eq!(out.chars().map(|c| held.written.get((c as u32).wrapping_sub(FIRST) as usize).map_or(c.to_string(), |(said, _)| said.clone())).collect::<String>(), text);
            said
        };
        assert_eq!(held("where $E_b$ and\n$$\na = b\n$$\nand $E_b$ or \\(y\\)"), ["$E_b$", "$$\na = b\n$$", "\\(y\\)"]);
        assert_eq!(held("from $5 to $10, with $a*b$ or $\\text{if $c$}$"), ["$a*b$", "$\\text{if $c$}$"]);
        assert_eq!(held("\\[\nx^2\n\\]"), ["\\[\nx^2\n\\]"]);
        for none in ["`$x$` is code", "```sh\necho $A $B\n```", "from $5 and $10 a day", "US$5 million and EUR$ too", "价格从$5元涨到了9$左右", "\\$x$", "see \\[1\\] there", "$$100 a day\n\nand $$ more"] {
            assert!(held(none).is_empty(), "{none}");
        }
        assert_eq!(held("$\\text{if it is so}$ $a b$ $\\sin x$ $速度 = 1$"), ["$\\text{if it is so}$", "$a b$", "$\\sin x$", "$速度 = 1$"]);
        // The file's own stay its words.
        let mut beside = Held::beside("the file has $a_1$");
        assert_eq!(beside.hold("the file has $a_1$ and $b$"), "the file has $a_1$ and \u{FA000}");
    }
}
