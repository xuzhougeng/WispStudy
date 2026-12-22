//! A manuscript written in LaTeX (`manuscript::Format::Tex`) as a project: its sections as they were typed, under the
//! title and in the layout every manuscript has, with the packages its commands ask for. What is changed is what LaTeX
//! could not take: a picture's place, a citation written another way, a sign with no command (`α`). No line is added to
//! or taken from a text, so a fault LaTeX tells of by the line of `main.tex` is one of a section's (`Project::place`).

use super::*;
use crate::manuscript::Format;
use crate::tex;

/// Where a stretch of `main.tex` came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Its first line in the file, from 1 on, and how many it has.
    pub line: usize,
    pub lines: usize,
    /// The section it is of; none for the manuscript's own preamble.
    pub section: Option<String>,
    /// How many lines of that text stand before it.
    pub before: usize,
}

impl Project {
    /// The section (none: the preamble) and the line in its text, from 0 on, that a line of `main.tex` was written as.
    pub fn place(&self, line: usize) -> Option<(Option<&str>, usize)> {
        let piece = self.pieces.iter().find(|piece| (piece.line..piece.line + piece.lines).contains(&line))?;
        Some((piece.section.as_deref(), piece.before + line - piece.line))
    }
}

/// Whether a section stands without a number in the PDF.
fn unnumbered(sections: &[Section], at: usize) -> bool {
    let section = &sections[at];
    section.bare || (section.kind == "abstract" && section.level == 1) || beside_the_paper(&section.name)
}

/// The number the PDF gives each section and, after it, each heading written in its text, in order; empty for one that
/// has none before it either. One without a number (`\section*`, the abstract) is named by the one it stands under.
pub(crate) fn numbers(manuscript: &Manuscript) -> Vec<Vec<String>> {
    let sections = &manuscript.sections;
    // Levels below the third have no number in the usual classes.
    let mut counts = [0usize; 3];
    let mut said = String::new();
    let mut count = |level: u8, numbered: bool| {
        let depth = level.clamp(1, 5) as usize;
        if numbered && depth <= 3 {
            counts[depth - 1] += 1;
            counts[depth..].fill(0);
            said = counts[..depth].iter().map(usize::to_string).collect::<Vec<_>>().join(".");
        }
        said.clone()
    };
    (0..sections.len()).map(|at| {
        let section = &sections[at];
        let mut out = vec![count(section.level, manuscript::written_under(sections, at) && !unnumbered(sections, at))];
        out.extend(tex::written_heads(&section.body).into_iter().map(|(level, starred)| count(level, !starred)));
        out
    }).collect()
}

/// The names of the commands and of the surroundings a text uses.
fn used(texts: &[&str]) -> BTreeSet<String> {
    texts.iter().flat_map(|text| tex::used(text)).collect()
}

/// The packages the commands of a text come from, each a line for the preamble, by the names that ask for it. A
/// surrounding's name stands as it does in `\begin{…}`.
const PACKAGES: &[(&str, &[&str])] = &[
    ("\\usepackage{graphicx}", &["\\includegraphics", "\\resizebox", "\\scalebox", "\\rotatebox", "\\reflectbox"]),
    ("\\usepackage{booktabs}", &["\\toprule", "\\midrule", "\\bottomrule", "\\cmidrule", "\\addlinespace"]),
    ("\\usepackage{array}", &["\\newcolumntype", "\\arraybackslash"]),
    ("\\usepackage{multirow}", &["\\multirow"]),
    ("\\usepackage{makecell}", &["\\makecell", "\\thead", "\\Xhline"]),
    ("\\usepackage{longtable}", &["longtable"]),
    ("\\usepackage{tabularx}", &["tabularx"]),
    ("\\usepackage{tabulary}", &["tabulary"]),
    ("\\usepackage{threeparttable}", &["threeparttable", "tablenotes"]),
    ("\\usepackage[table]{xcolor}", &["\\rowcolor", "\\cellcolor", "\\columncolor", "\\rowcolors"]),
    ("\\usepackage{xcolor}", &["\\textcolor", "\\color", "\\colorbox", "\\fcolorbox", "\\definecolor", "\\hl"]),
    ("\\usepackage[normalem]{ulem}", &["\\uline", "\\sout", "\\xout", "\\uwave"]),
    ("\\usepackage{soul}", &["\\hl", "\\st", "\\ul"]),
    ("\\usepackage[version=4]{mhchem}", &["\\ce"]),
    ("\\usepackage{siunitx}", &["\\SI", "\\si", "\\num", "\\qty", "\\unit", "\\ang", "\\SIrange", "\\qtyrange", "\\numrange", "\\sisetup"]),
    ("\\usepackage{bm}", &["\\bm"]),
    ("\\usepackage{mathtools}", &["\\coloneqq", "\\DeclarePairedDelimiter", "dcases"]),
    ("\\usepackage{mathrsfs}", &["\\mathscr"]),
    ("\\usepackage{dsfont}", &["\\mathds"]),
    ("\\usepackage{cancel}", &["\\cancel", "\\bcancel"]),
    ("\\usepackage{pifont}", &["\\ding"]),
    ("\\usepackage{gensymb}", &["\\degree", "\\celsius"]),
    ("\\usepackage{placeins}", &["\\FloatBarrier"]),
    ("\\usepackage{wrapfig}", &["wrapfigure", "wraptable"]),
    ("\\usepackage{subcaption}", &["subfigure", "subtable", "\\subcaptionbox"]),
    ("\\usepackage{subfig}", &["\\subfloat"]),
    ("\\usepackage{rotating}", &["sidewaysfigure", "sidewaystable"]),
    ("\\usepackage{pdflscape}", &["landscape"]),
    ("\\usepackage{adjustbox}", &["adjustbox", "\\adjustbox"]),
    ("\\usepackage{multicol}", &["multicols"]),
    ("\\usepackage{listings}", &["lstlisting", "\\lstset", "\\lstinline"]),
    ("\\usepackage{fancyvrb}", &["Verbatim"]),
    ("\\usepackage{verbatim}", &["comment"]),
    ("\\usepackage{algorithm}", &["algorithm"]),
    ("\\usepackage{algpseudocode}", &["\\State", "\\Require", "\\Function"]),
    ("\\usepackage{algorithmic}", &["\\STATE", "\\REQUIRE"]),
    ("\\usepackage{tikz}", &["tikzpicture", "\\tikz", "\\usetikzlibrary"]),
    ("\\usepackage{pgfplots}", &["\\addplot"]),
    ("\\usepackage{setspace}", &["\\setstretch", "\\onehalfspacing", "\\doublespacing", "\\singlespacing"]),
];

/// The names of the packages a line loads, when it is one `\usepackage` and nothing else.
fn loads(line: &str) -> Option<Vec<&str>> {
    let rest = line.trim().strip_prefix("\\usepackage")?.trim_start();
    let rest = if rest.starts_with('[') { &rest[rest.find(']')? + 1..] } else { rest };
    let inner = rest.trim_start().strip_prefix('{')?;
    let (names, after) = inner.split_once('}')?;
    if !(after.trim().is_empty() || after.trim_start().starts_with('%')) { return None }
    Some(names.split(',').map(str::trim).filter(|name| !name.is_empty()).collect())
}

/// Whether a preamble loads a package or is of a class.
pub(crate) fn has(preamble: &str, package: &str) -> bool {
    tex::uncommented(preamble).split(['{', '}', ',']).any(|name| name.trim() == package)
}

/// The commands of biblatex as natbib's, for a manuscript whose own preamble does not load it.
const BIBLATEX: &[(&str, &str)] = &[("\\parencite", "\\citep"), ("\\Parencite", "\\Citep"), ("\\textcite", "\\citet"), ("\\Textcite", "\\Citet"), ("\\autocite", "\\citep"), ("\\Autocite", "\\Citep"), ("\\footcite", "\\citep"), ("\\supercite", "\\citep"), ("\\citedate", "\\citeyear")];

struct Text<'a> {
    index: &'a cite::Index<'a>,
    eastern: bool,
    ieee: bool,
    /// The manuscript's own preamble loads biblatex.
    biblatex: bool,
    pictures: HashMap<String, Option<Picture>>,
    cited: Vec<String>,
    unknown: usize,
    shown: Vec<String>,
}

impl Text<'_> {
    /// A text as LaTeX can take it, line for line.
    fn set(&mut self, text: &str) -> String {
        let mut edits: Vec<(std::ops::Range<usize>, String)> = vec![];
        let (groups, unknown) = cite::known_groups(text, self.index);
        self.unknown += unknown;
        for (range, papers) in groups {
            let keys: Vec<&str> = papers.iter().filter_map(|id| self.index.key(id)).collect();
            edits.push((range.clone(), self.cite(&text[range], &keys, &papers)));
            for id in papers { if !self.cited.contains(&id) { self.cited.push(id) } }
        }
        for picture in tex::pictures(text) {
            let whole = text[..picture.place.start].rfind("\\includegraphics").unwrap_or(picture.place.start)..text[picture.place.end..].find('}').map_or(picture.place.end, |n| picture.place.end + n + 1);
            // One the person gives by a path of their own, or that LaTeX itself brings (`example-image`), is theirs to have there.
            let Some(held) = self.pictures.get(&picture.address) else { continue };
            match held {
                Some(held) => {
                    edits.push((picture.place, placed(&picture.address, held)));
                    if !self.shown.contains(&picture.address) { self.shown.push(picture.address) }
                }
                None => edits.push((whole, format!("\\fbox{{\\texttt{{{}}}}}", escape(picture.address.rsplit('/').next().unwrap_or(""), false)))),
            }
        }
        // The list of references is put at the end, from the library.
        for command in ["\\bibliography{", "\\printbibliography", "\\addbibresource{"] {
            for (at, _) in text.match_indices(command) {
                let end = if command.ends_with('{') { text[at..].find('}').map_or(text.len(), |n| at + n + 1) } else { at + command.len() };
                if !text[at..end].contains('\n') { edits.push((at..end, String::new())) }
            }
        }
        for line in tex::lines(text) {
            for piece in line.pieces.iter().filter(|piece| piece.part == Part::Text && !piece.marks.code && !piece.cite) {
                for (at, c) in text[piece.range.clone()].char_indices().filter(|(_, c)| !c.is_ascii()) {
                    let at = piece.range.start + at;
                    if let Some(said) = self.sign(c, piece.marks.math, text[at + c.len_utf8()..].starts_with(|c: char| c.is_alphabetic())) { edits.push((at..at + c.len_utf8(), said)) }
                }
            }
        }
        edits.sort_by_key(|(range, _)| (range.start, std::cmp::Reverse(range.end)));
        let (mut out, mut at) = (String::with_capacity(text.len()), 0);
        for (range, said) in edits {
            if range.start < at { continue }
            out.push_str(&text[at..range.start]);
            out.push_str(&said);
            at = range.end;
        }
        out + &text[at..]
    }

    /// A sign as its command, in words or in a formula; `joined` to a letter after it, a blank ends the command.
    fn sign(&self, c: char, math: bool, joined: bool) -> Option<String> {
        if math {
            if let Some((command, on)) = shifted(c) { return Some(format!("{}{{{on}}}", if command.ends_with("superscript") { "^" } else { "_" })) }
            return sign(c).map(|(_, formula)| if joined && formula.ends_with(|c: char| c.is_ascii_alphabetic()) { format!("{formula} ") } else { formula.to_string() });
        }
        // The quotation marks and dashes both fonts have; in a text of the East, its own.
        if matches!(c, '‘' | '’' | '“' | '”' | '—' | '–' | '…' | '·') { return None }
        let said = escape(&c.to_string(), self.eastern);
        (said != c.to_string()).then_some(said)
    }

    fn cite(&self, written: &str, keys: &[&str], papers: &[String]) -> String {
        let list = keys.join(",");
        if !written.starts_with('\\') { return format!("{}{{{list}}}", if self.ieee { "\\cite" } else if self.biblatex { "\\autocite" } else { "\\citep" }) }
        let open = written.rfind('{').unwrap_or(written.len());
        let name = &written[..written.find(['[', '{', '*']).unwrap_or(open)].trim();
        // IEEE's class cites by numbers alone: the authors a sentence names are written out.
        if self.ieee {
            let who = || papers.iter().filter_map(|id| self.index.paper(id)).map(|paper| escape(&cite::who(paper), false)).collect::<Vec<_>>().join("; ");
            return match tex::reads(written) {
                tex::Cite::Named => format!("{}~\\cite{{{list}}}", who()),
                tex::Cite::Author => who(),
                tex::Cite::Unsaid => format!("\\nocite{{{list}}}"),
                _ => format!("\\cite{{{list}}}"),
            };
        }
        let now = BIBLATEX.iter().find(|(theirs, _)| !self.biblatex && theirs == name).map_or(*name, |(_, ours)| ours);
        // Two notes of an empty first (`[][p. 5]`) and the star stay as written.
        format!("{now}{}{{{list}}}", &written[name.len()..open])
    }
}

/// The project of a manuscript written in LaTeX.
pub(super) fn project(manuscript: &Manuscript, index: &cite::Index, style: &Style, pictures: HashMap<String, Option<Picture>>, support: Vec<(String, Vec<u8>)>) -> Project {
    let sections = &manuscript.sections;
    let layout = Layout::from_key(&manuscript.layout);
    let eastern = matches!(manuscript.language.as_str(), "zh" | "ja");
    let (own, page) = manuscript.preamble.split_once("\\begin{document}").unwrap_or((&manuscript.preamble, ""));
    let own = own.trim_end();
    let whole = tex::uncommented(own).contains("\\documentclass");
    let class = |name: &str| if whole { has(own, name) } else { matches!((name, layout), ("IEEEtran", Layout::Ieee) | ("elsarticle", Layout::Elsevier)) };
    let biblatex = has(own, "biblatex");
    let ieee = class("IEEEtran") && !has(own, "natbib") && !biblatex;
    // The title page as a document written elsewhere has it (`tex::file`), after `\\begin{document}` in the preamble.
    let page = page.split("\\end{document}").next().unwrap_or("");
    let page = if whole { page } else { "" };
    // The package `cite` has numbers alone, as IEEE's class.
    let by_number = ieee || (whole && has(own, "cite") && !has(own, "natbib") && !biblatex);
    let mut text = Text { index, eastern, ieee: by_number, biblatex, pictures, cited: vec![], unknown: 0, shown: vec![] };

    // The text first: what it asks for goes before it.
    let shown: Vec<usize> = (0..sections.len()).filter(|&at| manuscript::written_under(sections, at)).collect();
    let front = manuscript::front_of(sections).filter(|_| !whole);
    let abstracted = shown.iter().copied().filter(|&at| Some(at) != front).take(1).find(|&at| sections[at].kind == "abstract" && !sections[at].bare && manuscript::under(sections, at).len() == 1);
    let mut terms = vec![];
    let summary = abstracted.map(|at| {
        // The line of keywords goes where the class has them; an empty one keeps its place.
        let kept: Vec<String> = sections[at].body.split('\n').map(|line| match keywords(&tex::plain(line)) {
            Some(said) => { terms = split_terms(said); String::new() }
            None => line.to_string(),
        }).collect();
        text.set(&kept.join("\n"))
    }).unwrap_or_default();
    let title = if manuscript.title.contains(['\\', '$']) { text.set(manuscript.shown_title()) } else { written_line(manuscript.shown_title(), eastern) };
    let named = tex::uncommented(own);
    let mut out = String::new();
    let mut pieces: Vec<Piece> = vec![];
    let put = |pieces: &mut Vec<Piece>, out: &mut String, section: Option<&Section>, words: &str, body: &str| {
        // The blank lines a text begins with are not its first.
        let lead = body.len() - body.trim_start().len();
        pieces.push(Piece { line: out.matches('\n').count() + 1, lines: words.matches('\n').count() + 1, section: section.map(|section| section.id.clone()), before: body[..lead].matches('\n').count() });
        out.push_str(words);
    };
    let keywords = |terms: &[String]| if terms.is_empty() { String::new() } else { format!("\n\\noindent\\textbf{{{}}}{}\n", if eastern { "关键词：" } else { "Keywords: " }, escape(&terms.join(if eastern { "；" } else { ", " }), eastern)) };
    // The abstract goes where the document has its place: on the title page, or before the text begins (MDPI's class).
    let mut filled_own: Option<Filled> = None;
    if !page.trim().is_empty() {
        let lead = page.len() - page.trim_start().len();
        let above = manuscript.preamble[..manuscript.preamble.len() - manuscript.preamble.split_once("\\begin{document}").map_or(0, |(_, page)| page.len()) + lead].matches('\n').count();
        let page = text.set(page.trim());
        let place = tex::file::abstract_in(&page);
        let said = summary.trim();
        let filled = match (&place, tex::file::abstract_in(own)) {
            (None, Some(place)) if !said.is_empty() => {
                filled_own = Some(Filled::new(own, Some(place), said));
                Filled::new(&page, None, "")
            }
            _ => Filled::new(&page, place.clone(), said),
        };
        let base = out.matches('\n').count();
        for (line, lines, abstracts, before) in &filled.parts {
            let (section, before) = match abstracted.filter(|_| *abstracts) {
                Some(at) => { let body = &sections[at].body; (Some(sections[at].id.clone()), body[..body.len() - body.trim_start().len()].matches('\n').count()) }
                None => (None, above + before),
            };
            pieces.push(Piece { line: base + line + 1, lines: *lines, section, before });
        }
        out.push_str(&filled.text);
        out.push('\n');
        if let Some(at) = abstracted.filter(|_| place.is_none() && filled_own.is_none() && !said.is_empty()) {
            out.push_str("\n\\begin{abstract}\n");
            put(&mut pieces, &mut out, Some(&sections[at]), said, &sections[at].body);
            out.push_str("\n\\end{abstract}\n");
        }
        out.push_str(&keywords(&terms));
    } else if whole {
        if !named.contains("\\title") { out.push_str(&format!("\\title{{{title}}}\n")) }
        if !named.contains("\\author") { out.push_str("\\author{}\n") }
        out.push_str("\\maketitle\n");
        if let Some(at) = abstracted {
            out.push_str("\n\\begin{abstract}\n");
            put(&mut pieces, &mut out, Some(&sections[at]), summary.trim(), &sections[at].body);
            out.push_str("\n\\end{abstract}\n");
            out.push_str(&keywords(&terms));
        }
    } else {
        let mut writer = bare_writer(index, style, manuscript, layout, eastern);
        // The title page is read for its authors and their places, which are words.
        let page = front.map(|at| Section { body: tex::aside(&sections[at].body).md, format: Format::Markdown, ..sections[at].clone() });
        let mut opening = writer.opening(&title, page.as_ref(), summary.trim(), &mut terms, abstracted.map(|at| sections[at].name.trim()));
        // The authors the person wrote in the preamble, in the class's own way.
        if front.is_none() && named.contains("\\author") { opening = opening.lines().filter(|line| *line != "\\author{}").collect::<Vec<_>>().join("\n") + "\n" }
        if named.contains("\\title{") { opening = opening.replacen(&format!("\\title{{{title}}}"), "%", 1) }
        if named.contains("\\date{") { opening = opening.replacen("\\date{}\n", "", 1) }
        if let Some((at, start)) = abstracted.filter(|_| !summary.trim().is_empty()).and_then(|at| Some((at, opening.rfind(summary.trim())?))) {
            out.push_str(&opening[..start]);
            put(&mut pieces, &mut out, Some(&sections[at]), summary.trim(), &sections[at].body);
            out.push_str(&opening[start + summary.trim().len()..]);
        } else { out.push_str(&opening) }
    }
    for at in shown.iter().copied().filter(|at| Some(*at) != front && Some(*at) != abstracted) {
        let section = &sections[at];
        if section.bare { out.push('\n') } else {
            let name = section.name.trim();
            let name = if name.contains(['\\', '$']) { text.set(name) } else { written_line(name, eastern) };
            out.push_str(&format!("\n\\{}{}{{{name}}}\n\n", HEADINGS[(section.level.max(1) as usize - 1).min(4)], if unnumbered(sections, at) { "*" } else { "" }));
        }
        let words = text.set(section.body.trim());
        if words.is_empty() { continue }
        put(&mut pieces, &mut out, Some(section), &words, &section.body);
        out.push('\n');
    }

    let papers: Vec<(&str, &Paper)> = text.cited.iter().filter_map(|id| Some((index.key(id)?, index.paper(id)?))).collect();
    let bib = if papers.is_empty() { String::new() } else { export::bibtex_typeset(&papers, &|text| escape(text, false)) };
    let xelatex = manuscript.language == "zh" || (whole && ["fontspec", "xeCJK", "unicode-math"].iter().any(|package| has(own, package)) && !named.contains("\\ifdefined")) || tex::uncommented(&out).chars().chain(tex::uncommented(own).chars()).chain(bib.chars()).any(|c| unusual(c) && !matches!(c, '‘' | '’' | '“' | '”' | '—' | '–' | '…'));
    let cites = !bib.is_empty() || text.unknown > 0;
    let texts: Vec<&str> = sections.iter().map(|section| section.body.as_str()).chain([own, page]).collect();
    let used = used(&texts);
    // A style named in the text or the preamble is the person's own; some classes name one themselves.
    let styled = used.contains("\\bibliographystyle") || (whole && (["revtex", "aastex"].iter().any(|class| named.contains(&format!("{{{class}"))) || support.iter().any(|(_, bytes)| tex::uncommented(&String::from_utf8_lossy(bytes)).contains("\\bibliographystyle{"))));
    // natbib is asked for by its commands: with `\\cite` alone a document does without.
    let by_name = tex::used(&out).iter().any(|name| (name.starts_with("\\cite") || name.starts_with("\\Cite")) && name != "\\cite");
    let ours = if whole { vec![] } else { preamble(manuscript, &BTreeSet::new(), Form::of(style), xelatex, out.chars().chain(own.chars()).any(eastern_letter), if cites { "x" } else { "" }).lines().map(str::to_string).collect::<Vec<_>>() };
    let before = filled_own.as_ref().map_or(own, |filled| &filled.text);
    let (head, own_first, own_lines) = arranged(ours, before, &used, &texts, Wants { whole, cites, by_name, styled, biblatex, ieee, elsevier: class("elsarticle"), eastern, form: Form::of(style) });
    let shift = head.matches('\n').count() + 1;
    let mut all = head;
    all.push_str("\\begin{document}\n");
    for piece in &mut pieces { piece.line += shift }
    match &filled_own {
        Some(filled) => for (line, lines, abstracts, before) in filled.parts.iter().rev() {
            pieces.insert(0, Piece { line: own_first + line, lines: *lines, section: abstracted.filter(|_| *abstracts).map(|at| sections[at].id.clone()), before: *before })
        },
        None if own_lines > 0 => pieces.insert(0, Piece { line: own_first, lines: own_lines, section: None, before: 0 }),
        None => {}
    }
    all.push_str(&out);
    if !bib.is_empty() { all.push_str(&if biblatex { "\n\\printbibliography\n".to_string() } else { format!("\n\\bibliography{{{}}}\n", REFERENCES.trim_end_matches(".bib")) }) }
    all.push_str("\n\\end{document}\n");
    let left_out = text.pictures.iter().filter(|(_, picture)| picture.is_none()).map(|(address, _)| address.clone()).collect::<BTreeSet<_>>().into_iter().collect();
    let pictures = text.shown.iter().filter_map(|address| Some((placed(address, text.pictures.get(address)?.as_ref()?), text.pictures.get(address)?.as_ref()?.bytes.clone()))).collect();
    Project { tex: all, bib, pictures, left_out, unknown: text.unknown, xelatex, pieces, support }
}

/// A text of the preamble with the abstract in its place there (`tex::file::abstract_in`), and what its lines are: the
/// first of each stretch (from 0 on), how many, whether they are the abstract's, and how many lines of the text itself
/// stand before them.
struct Filled {
    text: String,
    parts: Vec<(usize, usize, bool, usize)>,
}

impl Filled {
    fn new(text: &str, place: Option<std::ops::Range<usize>>, said: &str) -> Filled {
        let lines = |text: &str| text.matches('\n').count();
        let Some(place) = place.filter(|_| !said.is_empty()) else { return Filled { text: text.to_string(), parts: vec![(0, lines(text) + 1, false, 0)] } };
        let (head, tail) = (format!("{}\n", text[..place.start].trim_end_matches('\n')), format!("\n{}", text[place.end..].trim_start_matches('\n')));
        let (first, long) = (lines(&head), lines(said) + 1);
        // Where the line after the abstract stands in the text without it.
        let after = lines(text) + 1 - lines(&tail);
        Filled { parts: vec![(0, first, false, 0), (first, long, true, 0), (first + long, lines(&tail), false, after)], text: head + said + &tail }
    }
}

struct Wants {
    whole: bool,
    cites: bool,
    /// Citations are written by natbib's commands.
    by_name: bool,
    styled: bool,
    biblatex: bool,
    ieee: bool,
    elsevier: bool,
    eastern: bool,
    form: Form,
}

/// The lines before the text: the layout's (`ours`), the packages the text uses, the person's own; where theirs begin
/// (from 1 on) and how many they are. A package both load is loaded once, where ours is and as they load it: loaded
/// after with other options it would be an error, before what the layout does with it a missing one.
fn arranged(ours: Vec<String>, own: &str, used: &BTreeSet<String>, texts: &[&str], wants: Wants) -> (String, usize, usize) {
    let mut own_lines: Vec<String> = if own.trim().is_empty() { vec![] } else { own.split('\n').map(str::to_string).collect() };
    // After every package of the preamble that may load it: hyperref last but for cleveref.
    let last = ours.iter().position(|line| line.contains("{hyperref}")).unwrap_or(ours.len());
    let mut lines = ours;
    // Headings have the numbers a text in LaTeX refers to them by.
    let numbered_by_hand = texts.is_empty();
    if !numbered_by_hand { lines.retain(|line| line != "\\setcounter{secnumdepth}{0}") }
    let mut more: Vec<String> = vec![];
    let mut asked: HashMap<String, String> = HashMap::from([("\\usepackage{amsthm}".to_string(), "proof".to_string())]);
    for (line, names) in PACKAGES {
        if !names.iter().any(|name| used.contains(*name)) { continue }
        let package = loads(line).and_then(|names| names.first().copied()).unwrap_or("");
        let there = lines.iter().any(|line| loads(line).is_some_and(|names| names.contains(&package))) || more.iter().any(|line| loads(line).is_some_and(|names| names.contains(&package)));
        if there || (wants.whole && has(own, package)) { continue }
        more.push(line.to_string());
        // The class, or another package, may have what is asked for under the same name (`algorithm2e` its `algorithm`).
        if wants.whole && let Some(name) = names.iter().find(|name| used.contains(**name)) { asked.insert(line.to_string(), name.trim_start_matches('\\').to_string()); }
    }
    if texts.iter().any(|text| text.contains("}[H]")) && !has(own, "float") { more.push("\\usepackage{float}".into()) }
    if texts.iter().any(|text| ["itemize", "enumerate", "description"].iter().any(|list| text.contains(&format!("\\begin{{{list}}}[")))) && !(wants.whole && has(own, "enumitem")) { more.push("\\usepackage{enumitem}".into()) }
    let defined = tex::theorems_in(texts);
    let statements: Vec<&(&str, &str, &str)> = tex::THEOREMS.iter().filter(|(name, ..)| used.contains(*name) && !defined.iter().any(|known| known == name)).collect();
    if (!statements.is_empty() || used.contains("proof") || used.contains("\\theoremstyle")) && !(wants.whole && has(own, "amsthm")) {
        // The class has a proof of its own, which the package would define again.
        if wants.ieee { more.push("\\let\\proof\\relax\\let\\endproof\\relax".into()) }
        more.push("\\usepackage{amsthm}".into());
    }
    if wants.whole {
        // All of it is the person's; only what is not there is added, before what they define.
        if wants.cites && wants.by_name && !(wants.biblatex || wants.ieee || wants.elsevier) && !["natbib", "gbt7714", "cite", "apacite", "chapterbib"].iter().any(|package| has(own, package)) && !used_natbib(own) { more.push(if wants.form == Form::Authors { "\\usepackage[authoryear,round]{natbib}".into() } else { "\\usepackage[numbers,sort&compress]{natbib}".into() }) }
        if wants.cites && !wants.styled && !wants.biblatex && !has(own, "gbt7714") { more.push(format!("\\bibliographystyle{{{}}}", if wants.ieee { "IEEEtran" } else if wants.elsevier { "elsarticle-num" } else if wants.form == Form::Authors { "plainnat" } else { "unsrtnat" })) }
        if wants.biblatex && !own.contains("\\addbibresource") { more.push(format!("\\addbibresource{{{REFERENCES}}}")) }
    } else {
        // `cite` and natbib's settings give way to the person's biblatex or style.
        if wants.biblatex { lines.retain(|line| !["{natbib}", "{gbt7714}", "{cite}", "\\bibliographystyle", "\\citestyle", "\\biboptions"].iter().any(|word| line.contains(word))) }
        if wants.biblatex && !own.contains("\\addbibresource") { more.push(format!("\\addbibresource{{{REFERENCES}}}")) }
        if wants.styled { lines.retain(|line| !line.starts_with("\\bibliographystyle")) }
    }
    if (used.contains("\\cref") || used.contains("\\Cref")) && !(wants.whole && has(own, "cleveref")) { more.push("\\usepackage[capitalise,noabbrev]{cleveref}".into()) }
    for (name, english, chinese) in &statements { more.push(format!("\\newtheorem{{{name}}}{{{}}}", if wants.eastern { chinese } else { english })) }

    // hyperref comes before cleveref and the statements, and after the rest.
    let late = |line: &String| line.contains("{cleveref}") || line.starts_with("\\newtheorem");
    let (after, before): (Vec<String>, Vec<String>) = more.into_iter().partition(late);
    if wants.whole {
        // The person's class line is theirs and comes first: what is added stands after the last line.
        let count = own_lines.len();
        let mut out = own_lines.join("\n");
        out.push('\n');
        // Only what the class and its packages have not brought, which nothing but TeX can tell.
        for line in before.iter().chain(&after) {
            let unless = |test: &str, name: &str, line: &str, there: bool| if there { format!("\\csname @{test}\\endcsname{{{name}}}{{}}{{{line}}}") } else { format!("\\csname @{test}\\endcsname{{{name}}}{{{line}}}{{}}") };
            let mut said = line.clone();
            if let Some(name) = asked.get(line) { said = unless("ifundefined", name, &said, false) }
            if let Some(package) = loads(line).and_then(|names| names.first().copied()) { said = unless("ifpackageloaded", package, &said, true) }
            if let Some(name) = line.strip_prefix("\\newtheorem{").and_then(|rest| rest.split('}').next()) { said = unless("ifundefined", name, &said, false) }
            out.push_str(&said);
            out.push('\n');
        }
        return (out, 1, count);
    }
    let at = lines.iter().position(|line| line.contains("{hyperref}")).unwrap_or(last.min(lines.len()));
    lines.splice(at..at, before);
    lines.extend(after);
    for line in &mut lines {
        let Some(names) = loads(line).map(|names| names.into_iter().map(str::to_string).collect::<Vec<_>>()) else { continue };
        let mut theirs = vec![];
        for mine in &mut own_lines {
            let Some(loaded) = loads(mine) else { continue };
            if loaded.iter().any(|name| names.iter().any(|ours| ours == name)) {
                theirs.push(mine.trim().to_string());
                *mine = "%".into();
            }
        }
        if theirs.is_empty() { continue }
        let left: Vec<&str> = names.iter().map(String::as_str).filter(|name| !theirs.iter().any(|line| loads(line).is_some_and(|names| names.contains(name)))).collect();
        if !left.is_empty() { theirs.insert(0, format!("\\usepackage{{{}}}", left.join(","))) }
        *line = theirs.join("\n");
    }
    let mut out = lines.join("\n");
    out.push('\n');
    let count = own_lines.len();
    let first = out.matches('\n').count() + 1;
    if count > 0 { out.push_str(&own_lines.join("\n")); out.push('\n') }
    (out, first, count)
}

/// Whether a preamble takes natbib with its class (`\usepackage` is not the only way in).
fn used_natbib(own: &str) -> bool {
    ["\\setcitestyle", "\\bibpunct", "\\biboptions"].iter().any(|command| own.contains(command))
}

/// A name or a title typed as words, its Markdown read as in every manuscript.
fn written_line(text: &str, eastern: bool) -> String {
    let (index, style) = (cite::Index::new(&[], [], &Default::default()), Style::Numeric);
    bare_writer(&index, &style, &Manuscript::default(), Layout::Reading, eastern).inline(text)
}

fn bare_writer<'a>(index: &'a cite::Index<'a>, style: &Style, manuscript: &Manuscript, layout: Layout, eastern: bool) -> Writer<'a> {
    Writer { index, format: cite::Formatter::new(&[], index, style, &manuscript.language), held: Held::default(), layout, eastern, cite: "\\citep", pictures: HashMap::new(), needs: BTreeSet::new(), cited: vec![], unknown: 0, shown: vec![], next: [1, 1], labels: BTreeSet::new(), kept: true }
}

/// A text of Markdown as LaTeX to stand in a section `level` deep: what the assistant wrote, a table or a figure of the
/// library, the text of another manuscript. Its citations name the papers by the keys they are written with.
pub fn from_markdown(text: &str, level: u8, eastern: bool) -> String {
    let index = cite::Index::new(&[], [], &Default::default());
    let mut writer = bare_writer(&index, &Style::Numeric, &Manuscript::default(), Layout::Reading, eastern);
    let text = writer.held.hold(text);
    tex::commanded(writer.body(&text, level.max(1)).trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(preamble: &str, layout: Layout, style: Style, language: &str, bodies: &[(&str, &str, u8, &str)]) -> Project {
        let sections = bodies.iter().enumerate().map(|(n, (name, kind, level, body))| Section { id: format!("S{n}"), name: name.to_string(), kind: kind.to_string(), level: *level, body: body.to_string(), format: Format::Tex, bare: name.is_empty(), ..Default::default() }).collect();
        let manuscript = Manuscript { title: "Loss of *Oryza*".into(), language: language.into(), format: Format::Tex, preamble: preamble.into(), layout: layout.key().into(), sections, ..Default::default() };
        let papers = [crate::model::Paper { id: "a".into(), authors: "Zhang, Wei; Li, Qiang; Wang, Fang".into(), title: "Rice".into(), year: Some(2024), ..Default::default() }];
        let index = cite::Index::new(&papers, [], &Default::default());
        let png = Picture { kind: "png", bytes: vec![1], width: 8, height: 4 };
        project(&manuscript, &index, &style, HashMap::from([("figures/G 1.png".to_string(), Some(png)), ("figures/gone.png".to_string(), None)]), vec![])
    }

    /// The line of `main.tex` some words stand on, and where that is in the text they were written in.
    fn found<'a>(project: &'a Project, words: &str) -> Option<(Option<&'a str>, usize)> {
        project.place(project.tex[..project.tex.find(words).unwrap()].matches('\n').count() + 1)
    }

    #[test]
    fn a_text_goes_in_as_it_was_typed_and_a_line_is_found_again() {
        let results = "First α line.\n\n\\begin{figure}[H]\n\\includegraphics[width=\\linewidth]{figures/G 1.png}\n\\caption{Roots \\citep[see][]{zhang2024}}\n\\end{figure}\n% α stays\n\\includegraphics{figures/gone.png}\n$β ≥ 1$ and \\parencite{Zhang2024} [@Zhang2024] \\cite{Nobody}.\n\\bibliography{mine}";
        let project = made("\\newcommand{\\x}{y}\n\\usepackage[margin=1in]{geometry}\n\\broken", Layout::Manuscript, Style::AuthorYear, "en", &[("Abstract", "abstract", 1, "\nShort.\n\nKeywords: rice; roots"), ("Results", "results", 1, results), ("Acknowledgements", "other", 1, "Thanks.")]);
        let tex = &project.tex;
        for has in ["First \\ensuremath{\\alpha} line.", "{figures/G-1.png}", "\\citep[see][]{Zhang2024}", "% α stays", "\\fbox{\\texttt{gone.png}}", "$\\beta \\ge 1$", "and \\citep{Zhang2024} \\citep{Zhang2024} \\cite{Nobody}", "\\section{Results}", "\\section*{Acknowledgements}", "\\usepackage{graphicx}", "\\usepackage{float}", "\\bibliography{references}", "\\title{Loss of \\textit{Oryza}}", "\\textbf{Keywords:} rice, roots"] { assert!(tex.contains(has), "{has}\n{tex}") }
        assert!(!tex.contains("secnumdepth") && !tex.contains("{mine}"));
        // The person's options stand where the layout loads the package.
        assert_eq!(tex.matches("geometry").count(), 1);
        assert!(tex.find("[margin=1in]{geometry}").unwrap() < tex.find("\\doublespacing").unwrap());
        assert_eq!((project.unknown, project.pictures.len(), project.left_out.len(), project.xelatex), (1, 1, 1, false));
        assert_eq!(found(&project, "\\broken"), Some((None, 2)));
        assert_eq!(found(&project, "Short."), Some((Some("S0"), 1)));
        assert_eq!(found(&project, "\\caption{Roots"), Some((Some("S1"), 4)));
        assert_eq!(found(&project, "Thanks."), Some((Some("S2"), 0)));
        assert_eq!(project.place(1), None);
    }

    #[test]
    fn a_preamble_of_its_own_is_the_whole_of_it() {
        let own = "\\documentclass{article}\n\\usepackage{graphicx}\n\\title{Mine}\n\\author{Me}\n\\begin{document}";
        let project = made(own, Layout::Manuscript, Style::Numeric, "en", &[("Results", "results", 1, "See \\citet{Zhang2024}.\n\\includegraphics{figures/G 1.png} \\ce{H2O}\n\\begin{theorem}A.\\end{theorem}")]);
        assert!(project.tex.starts_with("\\documentclass{article}\n\\usepackage{graphicx}\n\\title{Mine}\n\\author{Me}\n"), "{}", project.tex);
        for has in ["\\usepackage[version=4]{mhchem}", "\\usepackage[numbers,sort&compress]{natbib}", "\\bibliographystyle{unsrtnat}", "\\newtheorem{theorem}{Theorem}", "\\maketitle"] { assert!(project.tex.contains(has), "{has}\n{}", project.tex) }
        assert!(!project.tex.contains("Loss of") && project.tex.matches("graphicx").count() == 1 && project.tex.matches("\\begin{document}").count() == 1);
        assert_eq!(found(&project, "\\ce{H2O}"), Some((Some("S0"), 1)));
        // With biblatex the list is its own.
        let project = made("\\documentclass{article}\n\\usepackage{biblatex}", Layout::Manuscript, Style::Numeric, "en", &[("Results", "results", 1, "\\parencite{Zhang2024}")]);
        assert!(project.tex.contains("\\parencite{Zhang2024}") && project.tex.contains("\\addbibresource{references.bib}") && project.tex.contains("\\printbibliography") && !project.tex.contains("natbib"), "{}", project.tex);
    }

    #[test]
    fn a_class_of_numbers_has_the_authors_written_out() {
        let project = made("", Layout::Ieee, Style::Numeric, "en", &[("Results", "results", 1, "\\citet{Zhang2024} and \\citep{Zhang2024}. \\begin{proof}x\\end{proof}")]);
        assert!(project.tex.contains("Zhang et al.~\\cite{Zhang2024} and \\cite{Zhang2024}.") && project.tex.contains("\\let\\proof\\relax"), "{}", project.tex);
    }

    #[test]
    fn sections_have_the_numbers_the_pdf_gives_them() {
        let section = |name: &str, kind: &str, level, body: &str| Section { name: name.into(), kind: kind.into(), level, body: body.into(), format: Format::Tex, ..Default::default() };
        let manuscript = Manuscript { sections: vec![section("Abstract", "abstract", 1, "x"), section("Introduction", "introduction", 1, "x"), section("Empty", "other", 1, ""), section("Methods", "methods", 1, "\\subsection*{A}\n\\subsection{B}\n\\subsubsection{C}\n\\paragraph{D}"), section("Funding", "other", 1, "x")], ..Default::default() };
        assert_eq!(numbers(&manuscript), [vec![""], vec!["1"], vec!["1"], vec!["2", "2", "2.1", "2.1.1", "2.1.1"], vec!["2.1.1"]]);
    }

    #[test]
    fn markdown_goes_in_as_latex() {
        let text = "## Soil\n\nRoots of *Oryza* grew by 20% [@Zhang2024; @Li2019] at α.\n\n- One\n- Two\n\n![Figure 2. Roots.](figures/G1.png)\n\nTable 1. Yields\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n$$E = mc^2$$";
        let said = from_markdown(text, 1, false);
        for has in ["\\subsection{Soil}", "\\textit{Oryza} grew by 20\\% \\citep{Zhang2024,Li2019} at \\ensuremath{\\alpha}.", "\\item One", "\\includegraphics[width=\\linewidth]{figures/G1.png}\n\\caption{Roots.}\n\\label{fig:G1}", "\\caption{Yields}", "\\toprule", "E = mc^2"] { assert!(said.contains(has), "{has}\n{said}") }
        assert!(!said.contains("setcounter") && !said.contains("Figure 2"));
        // Read back, it says what it said.
        let back = tex::aside(&said).md;
        assert!(back.contains("Roots of *Oryza* grew by 20% [@Zhang2024; @Li2019] at $\\alpha$.") && back.contains("| 1 | 2 |"), "{back}");
    }
}
