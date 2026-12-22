//! A manuscript as a LaTeX project: `main.tex`, the cited papers as `references.bib` and the pictures in `figures/`,
//! in one zip that Overleaf and journals take as it is. It is laid out as the manuscript's `typeset::Layout` says:
//! `article` (`ctexart` for Chinese) set as the Word files are, or a publisher's own class.
//!
//! What a person goes on with is LaTeX as one would write it: `\citep` with the manuscript's own keys and a `.bib`,
//! figures and tables that float with captions and labels, formulas as they were typed. The numbers a legend was
//! typed with stay: a counter is set where LaTeX would number otherwise (`Writer::numbered`), so `Figure 2` in the
//! text still names the figure under `Figure 2`.
//!
//! The document is for pdfLaTeX, and for XeLaTeX as soon as it holds letters pdfLaTeX has no fonts for (Chinese,
//! Cyrillic); a sign that has a command (`α`, `≤`, `–`) is written as the command (`SIGNS`), which both take.

use crate::cite::{self, Style};
use crate::docx::Picture;
use crate::export;
use crate::manuscript::{self, Manuscript, Section};
use crate::markdown::{self, Align, Marker, Marks, Merge, Part};
use crate::model::Paper;
use crate::omml::Held;
use crate::store::Store;
use crate::typeset::Layout;
use anyhow::Result;
use std::collections::{BTreeSet, HashMap};

mod written;
pub(crate) use written::numbers;
pub use written::{Piece, from_markdown};
pub(crate) use written::has as loaded;

/// The files' names in the zip.
pub const MAIN: &str = "main.tex";
pub const REFERENCES: &str = "references.bib";

/// A manuscript written as a LaTeX project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub tex: String,
    /// Empty when nothing is cited.
    pub bib: String,
    /// The pictures it shows, by their paths in the project.
    pub pictures: Vec<(String, Vec<u8>)>,
    /// The addresses of the pictures that could not be read, or are of a kind LaTeX does not take (WebP).
    pub left_out: Vec<String>,
    /// Citations with a key nothing has: they stand as they are written.
    pub unknown: usize,
    /// Whether it needs XeLaTeX.
    pub xelatex: bool,
    /// Where the lines of a manuscript written in LaTeX went (`Project::place`).
    pub pieces: Vec<Piece>,
    /// The class and the styles that came with the `.tex` file it was made of, by their paths in the project.
    pub support: Vec<(String, Vec<u8>)>,
}

impl Project {
    /// The project as one zip.
    pub fn zip(&self) -> Vec<u8> {
        let mut files: Vec<(&str, &[u8])> = vec![(MAIN, self.tex.as_bytes())];
        if !self.bib.is_empty() { files.push((REFERENCES, self.bib.as_bytes())) }
        files.extend(self.pictures.iter().chain(&self.support).map(|(path, bytes)| (path.as_str(), bytes.as_slice())));
        manuscript::stored_zip(&files)
    }
}

impl Store {
    /// The manuscript as a LaTeX project (`Project`), cited in the form nearest to `style`: by numbers, raised numbers,
    /// or authors and years. How an entry of the list reads is the BibTeX style's, not the CSL file's.
    pub fn manuscript_latex(&self, manuscript: &Manuscript, style: &Style) -> Result<Project> {
        let (papers, trash, kept) = (self.papers_with_inbox()?, self.list_trash()?, self.cite_keys()?);
        let index = cite::Index::new(&papers, trash.iter().map(|entry| &entry.paper), &kept);
        let pictures = manuscript::pictures_used(manuscript).into_iter().map(|address| {
            let read = std::fs::read(self.root().join(address.replace('/', std::path::MAIN_SEPARATOR_STR))).ok().and_then(|bytes| Picture::read(bytes).ok());
            (address, read)
        }).collect();
        Ok(match manuscript.format {
            manuscript::Format::Tex => written::project(manuscript, &index, style, pictures, self.tex_support(&manuscript.id)),
            manuscript::Format::Markdown => project(manuscript, &index, style, pictures),
        })
    }
}

/// How a document cites, as LaTeX's packages tell the ways apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Numbers,
    Raised,
    Authors,
}

impl Form {
    fn of(style: &Style) -> Form {
        match style {
            Style::AuthorYear => Form::Authors,
            Style::Numeric => Form::Numbers,
            Style::Csl(_) => {
                let sentence = cite::sample(style).sentence;
                if sentence.looks.iter().any(|(_, look)| look.sup) { Form::Raised } else if sentence.text.contains("2024") { Form::Authors } else { Form::Numbers }
            }
        }
    }
}

/// Words that look alike, as a line of the manuscript has them, its Markdown gone.
type Words = Vec<(String, Marks)>;

/// What is on its way into the document while its text is written.
struct Writer<'a> {
    index: &'a cite::Index<'a>,
    format: cite::Formatter,
    held: Held,
    layout: Layout,
    /// The text is Chinese or Japanese: its quotation marks and dots are letters of its own.
    eastern: bool,
    cite: &'static str,
    pictures: HashMap<String, Option<Picture>>,
    /// The packages the text turned out to need, by their names.
    needs: BTreeSet<&'static str>,
    /// The papers cited, once each, in order.
    cited: Vec<String>,
    unknown: usize,
    /// The pictures shown, by where they stand in the library.
    shown: Vec<String>,
    /// The numbers LaTeX gives the next figure and the next table.
    next: [usize; 2],
    labels: BTreeSet<String>,
    /// What is written goes on being written by the person (`from_markdown`): a figure keeps its place in the library, and
    /// LaTeX counts, not the legends.
    kept: bool,
}

fn project(manuscript: &Manuscript, index: &cite::Index, style: &Style, pictures: HashMap<String, Option<Picture>>) -> Project {
    let mut held = Held::default();
    let mut manuscript = manuscript.clone();
    manuscript.title = held.hold(&manuscript.title);
    for section in &mut manuscript.sections { (section.name, section.body) = (held.hold(&section.name), held.hold(&section.body)) }
    let layout = Layout::from_key(&manuscript.layout);
    let texts: Vec<&str> = manuscript.sections.iter().map(|section| section.body.as_str()).collect();
    let format = cite::Formatter::new(&texts, index, style, &manuscript.language);
    let eastern = matches!(manuscript.language.as_str(), "zh" | "ja");
    let mut writer = Writer { index, format, held, layout, eastern, cite: if layout == Layout::Ieee { "\\cite" } else { "\\citep" }, pictures, needs: BTreeSet::new(), cited: vec![], unknown: 0, shown: vec![], next: [1, 1], labels: BTreeSet::new(), kept: false };
    let body = writer.document(&manuscript);
    let papers: Vec<(&str, &Paper)> = writer.cited.iter().filter_map(|id| Some((index.key(id)?, index.paper(id)?))).collect();
    let bib = if papers.is_empty() { String::new() } else { export::bibtex_typeset(&papers, &|text| escape(text, false)) };
    let xelatex = manuscript.language == "zh" || body.chars().chain(bib.chars()).any(unusual);
    let tex = format!("{}\n\\begin{{document}}\n{body}{}\n\\end{{document}}\n", preamble(&manuscript, &writer.needs, Form::of(style), xelatex, body.chars().chain(bib.chars()).any(eastern_letter), &bib), if bib.is_empty() { String::new() } else { format!("\n\\bibliography{{{}}}\n", REFERENCES.trim_end_matches(".bib")) });
    let left_out = writer.pictures.iter().filter(|(_, picture)| picture.is_none()).map(|(address, _)| address.clone()).collect::<BTreeSet<_>>().into_iter().collect();
    let pictures = writer.shown.iter().filter_map(|address| Some((placed(address, writer.pictures.get(address)?.as_ref()?), writer.pictures.get(address)?.as_ref()?.bytes.clone()))).collect();
    Project { tex, bib, pictures, left_out, unknown: writer.unknown, xelatex, pieces: vec![], support: vec![] }
}

/// Where a picture stands in the project: under its name in the library, with the ending its bytes are of.
fn placed(address: &str, picture: &Picture) -> String {
    let name = address.rsplit('/').next().unwrap_or(address);
    let stem: String = name.rsplit_once('.').map_or(name, |(stem, _)| stem).chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
    format!("figures/{stem}.{}", picture.kind)
}

// ---- the preamble

/// Everything before the text: the class, the pages and the packages, each on a line a person can change.
fn preamble(manuscript: &Manuscript, needs: &BTreeSet<&'static str>, form: Form, xelatex: bool, eastern: bool, bib: &str) -> String {
    let (layout, language) = (Layout::from_key(&manuscript.layout), manuscript.language.as_str());
    let chinese = language == "zh";
    let mut out = vec![format!("% !TEX program = {}", if xelatex { "xelatex" } else { "pdflatex" })];
    out.push(format!("% {} {MAIN}{}", if xelatex { "xelatex" } else { "pdflatex" }, if bib.is_empty() { String::new() } else { format!(", bibtex main, then twice more; or: latexmk {} {MAIN}", if xelatex { "-xelatex" } else { "-pdf" }) }));
    let class = match layout {
        Layout::Elsevier => "\\documentclass[review,12pt]{elsarticle}",
        Layout::Ieee => "\\documentclass[journal]{IEEEtran}",
        Layout::Manuscript if chinese => "\\documentclass[UTF8,a4paper,zihao=-4]{ctexart}",
        Layout::Manuscript => "\\documentclass[a4paper,12pt]{article}",
        Layout::Reading if chinese => "\\documentclass[UTF8,a4paper,zihao=5]{ctexart}",
        Layout::Reading => "\\documentclass[a4paper,11pt]{article}",
        Layout::Columns if chinese => "\\documentclass[UTF8,a4paper,zihao=5,twocolumn]{ctexart}",
        Layout::Columns => "\\documentclass[a4paper,10pt,twocolumn]{article}",
    };
    out.push(class.to_string());
    let class_of_its_own = matches!(layout, Layout::Elsevier | Layout::Ieee);
    out.push("\\usepackage{amsmath,amssymb}".into());
    out.push("\\usepackage{iftex}\n\\ifPDFTeX\n  \\usepackage[T1]{fontenc}\n  \\usepackage[utf8]{inputenc}".into());
    if !class_of_its_own { out.push("  \\usepackage{mathptmx}".into()) }
    out.push("\\else\n  \\usepackage{fontspec}\n  \\setmainfont{texgyretermes-regular.otf}[BoldFont=texgyretermes-bold.otf,ItalicFont=texgyretermes-italic.otf,BoldItalicFont=texgyretermes-bolditalic.otf]\n\\fi".into());
    if eastern && (!chinese || class_of_its_own) { out.push(format!("\\usepackage[UTF8{}]{{ctex}}", if chinese { ",heading=false" } else { ",scheme=plain" })) }
    if let Some(name) = match language { "de" => Some("ngerman"), "fr" => Some("french"), "es" => Some("spanish"), _ => None } { out.push(format!("\\usepackage[{name}]{{babel}}")) }
    match layout {
        Layout::Manuscript => {
            out.push("\\usepackage[margin=2.54cm]{geometry}\n\\usepackage{setspace}".into());
            // Chinese stands at one and a half lines, its paragraphs indented; English at two, a line's space between them.
            out.push(if chinese { "\\onehalfspacing".into() } else { "\\doublespacing\n\\setlength{\\parindent}{0pt}\n\\setlength{\\parskip}{12pt}".into() });
        }
        Layout::Reading => out.push("\\usepackage[margin=2.54cm]{geometry}\n\\usepackage{setspace}\n\\setstretch{1.15}".into()),
        Layout::Columns => out.push("\\usepackage[margin=1.7cm,columnsep=0.7cm]{geometry}".into()),
        Layout::Elsevier | Layout::Ieee => {}
    }
    if layout.submitted() { out.push("\\usepackage{lineno}".into()) }
    // A Chinese class puts the section's name at the head of each page, which a manuscript has not.
    if chinese && !class_of_its_own { out.push("\\pagestyle{plain}".into()) }
    if !class_of_its_own { out.push("\\usepackage{authblk}\n\\usepackage[font=small,labelfont=bf]{caption}".into()) }
    // The class leaves no space between a table's caption and its first rule.
    if layout == Layout::Elsevier { out.push("\\usepackage[skip=6pt]{caption}".into()) }
    if matches!(language, "zh" | "ja") && !class_of_its_own { out.push("\\renewcommand{\\Authsep}{，}\n\\renewcommand{\\Authand}{，}\n\\renewcommand{\\Authands}{，}".into()) }
    out.extend(needs.iter().map(|package| match *package {
        "ulem" => "\\usepackage[normalem]{ulem}".to_string(),
        "mhchem" => "\\usepackage[version=4]{mhchem}".to_string(),
        package => format!("\\usepackage{{{package}}}"),
    }));
    if !bib.is_empty() {
        // GB/T 7714 has styles of its own, which a manuscript in Chinese is listed by as well.
        let national = chinese || manuscript.cite_style.contains("7714");
        out.push(match (layout, form) {
            (Layout::Ieee, _) => "\\usepackage{cite}\n\\bibliographystyle{IEEEtran}",
            (Layout::Elsevier, Form::Authors) => "\\biboptions{authoryear,round}\n\\bibliographystyle{elsarticle-harv}",
            (Layout::Elsevier, Form::Raised) => "\\biboptions{super,sort&compress}\n\\bibliographystyle{elsarticle-num}",
            (Layout::Elsevier, Form::Numbers) => "\\biboptions{numbers,sort&compress}\n\\bibliographystyle{elsarticle-num}",
            (_, Form::Authors) if national => "\\usepackage{gbt7714}\n\\bibliographystyle{gbt7714-author-year}",
            (_, Form::Raised) if national => "\\usepackage[sort&compress]{gbt7714}\n\\bibliographystyle{gbt7714-numerical}",
            (_, Form::Numbers) if national => "\\usepackage[sort&compress]{gbt7714}\n\\bibliographystyle{gbt7714-numerical}\n\\citestyle{numbers}",
            (_, Form::Authors) => "\\usepackage[authoryear,round]{natbib}\n\\bibliographystyle{plainnat}",
            (_, Form::Raised) => "\\usepackage[super,sort&compress]{natbib}\n\\bibliographystyle{unsrtnat}",
            (_, Form::Numbers) => "\\usepackage[numbers,sort&compress]{natbib}\n\\bibliographystyle{unsrtnat}",
        }.into());
    }
    out.push("\\usepackage[hidelinks]{hyperref}".into());
    // Headings read as they are written; a class that numbers them does so unless they are numbered by hand.
    if !class_of_its_own || manuscript.sections.iter().any(|section| typed_number(&section.name)) { out.push("\\setcounter{secnumdepth}{0}".into()) }
    out.join("\n") + "\n"
}

/// Whether a heading was given its number by hand: `1. Introduction`, `2 方法`, `一、绪论`, `第一章`.
fn typed_number(name: &str) -> bool {
    let name = name.trim();
    let digits = name.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    if digits.len() < name.len() && name.starts_with(|c: char| c.is_ascii_digit()) { return digits.starts_with([' ', '、', '\u{3000}']) || name[..name.len() - digits.len()].ends_with('.') }
    let count = |c: char| "一二三四五六七八九十".contains(c);
    let counted = name.trim_start_matches('第').trim_start_matches(count);
    counted.len() < name.trim_start_matches('第').len() && counted.starts_with(['、', '章', '节', '．'])
}

/// Whether a section stands unnumbered also in a class that numbers the rest: what follows the paper itself.
pub(crate) fn beside_the_paper(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    ["acknowledg", "funding", "data availab", "code availab", "availability", "conflict", "competing", "declaration", "author contrib", "credit author", "ethic", "supplement", "abbreviation", "致谢", "基金", "数据可用", "利益冲突", "作者贡献", "伦理"].iter().any(|start| name.starts_with(start)) || manuscript::reference_list(&name)
}

// ---- the text

/// Whether a letter is Chinese, Japanese or Korean, or a sign of theirs.
fn eastern_letter(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Whether a character that is still there once the signs are commands asks for XeLaTeX.
fn unusual(c: char) -> bool {
    c as u32 > 0x17F
}

/// Signs as LaTeX's commands: in words, where empty says it is one of mathematics', and in a formula.
const SIGNS: &[(char, &str, &str)] = &[
    ('±', "\\textpm", "\\pm"), ('×', "\\texttimes", "\\times"), ('÷', "\\textdiv", "\\div"), ('°', "\\textdegree", "^{\\circ}"), ('·', "\\textperiodcentered", "\\cdot"),
    ('µ', "\\textmu", "\\mu"), ('μ', "\\textmu", "\\mu"), ('−', "\\textminus", "-"), ('…', "\\ldots", "\\ldots"), ('•', "\\textbullet", "\\bullet"),
    ('†', "\\textdagger", "\\dagger"), ('‡', "\\textdaggerdbl", "\\ddagger"), ('§', "\\S", "\\S"), ('¶', "\\P", "\\P"), ('©', "\\textcopyright", "\\copyright"),
    ('®', "\\textregistered", "\\circledR"), ('™', "\\texttrademark", "^{\\mathrm{TM}}"), ('€', "\\texteuro", "\\text{\\texteuro}"), ('‰', "\\textperthousand", "\\text{\\textperthousand}"), ('℃', "\\textdegree{}C", "^{\\circ}\\mathrm{C}"),
    ('½', "\\textonehalf", "\\tfrac{1}{2}"), ('¼', "\\textonequarter", "\\tfrac{1}{4}"), ('¾', "\\textthreequarters", "\\tfrac{3}{4}"),
    ('≤', "", "\\le"), ('≥', "", "\\ge"), ('⩽', "", "\\leqslant"), ('⩾', "", "\\geqslant"), ('≠', "", "\\ne"), ('≈', "", "\\approx"), ('≡', "", "\\equiv"), ('≅', "", "\\cong"), ('≲', "", "\\lesssim"), ('≳', "", "\\gtrsim"),
    ('∼', "", "\\sim"), ('≪', "", "\\ll"), ('≫', "", "\\gg"), ('∝', "", "\\propto"), ('∞', "", "\\infty"), ('∂', "", "\\partial"), ('∇', "", "\\nabla"),
    ('∑', "", "\\sum"), ('∏', "", "\\prod"), ('∫', "", "\\int"), ('√', "", "\\surd"), ('∈', "", "\\in"), ('∉', "", "\\notin"), ('∩', "", "\\cap"), ('∪', "", "\\cup"),
    ('⊂', "", "\\subset"), ('⊆', "", "\\subseteq"), ('∅', "", "\\emptyset"), ('∀', "", "\\forall"), ('∃', "", "\\exists"), ('⊥', "", "\\perp"), ('∥', "", "\\parallel"), ('⋅', "", "\\cdot"), ('∙', "", "\\bullet"),
    ('→', "", "\\rightarrow"), ('←', "", "\\leftarrow"), ('↑', "", "\\uparrow"), ('↓', "", "\\downarrow"), ('↔', "", "\\leftrightarrow"), ('⇒', "", "\\Rightarrow"), ('⇔', "", "\\Leftrightarrow"), ('⇌', "", "\\rightleftharpoons"),
    ('′', "", "'"), ('″', "", "''"), ('∆', "", "\\Delta"), ('Ω', "", "\\Omega"), ('ℓ', "", "\\ell"), ('⟨', "", "\\langle"), ('⟩', "", "\\rangle"), ('△', "", "\\triangle"), ('▲', "", "\\blacktriangle"),
    ('★', "", "\\bigstar"), ('✓', "", "\\checkmark"), ('□', "", "\\square"), ('■', "", "\\blacksquare"), ('○', "", "\\bigcirc"), ('●', "", "\\bullet"),
    ('ϕ', "", "\\phi"), ('ϵ', "", "\\epsilon"), ('ϑ', "", "\\vartheta"), ('ς', "", "\\varsigma"), ('ο', "", "o"),
    // Signs that only space, join or quote.
    ('\u{a0}', "~", "~"), ('\u{2009}', "\\,", "\\,"), ('\u{202f}', "\\,", "\\,"), ('\u{2010}', "-", "-"), ('\u{2011}', "-", "-"), ('–', "--", "-"), ('—', "---", "-"),
    ('‘', "`", "`"), ('’', "'", "'"), ('“', "``", "``"), ('”', "''", "''"), ('„', "\\quotedblbase", "\""),
];

/// The Greek letters by the names of their commands, from α and from Α on; those that look like Latin ones by those.
const SMALL: [&str; 25] = ["\\alpha", "\\beta", "\\gamma", "\\delta", "\\varepsilon", "\\zeta", "\\eta", "\\theta", "\\iota", "\\kappa", "\\lambda", "\\mu", "\\nu", "\\xi", "o", "\\pi", "\\rho", "\\varsigma", "\\sigma", "\\tau", "\\upsilon", "\\varphi", "\\chi", "\\psi", "\\omega"];
const LARGE: [&str; 25] = ["\\mathrm{A}", "\\mathrm{B}", "\\Gamma", "\\Delta", "\\mathrm{E}", "\\mathrm{Z}", "\\mathrm{H}", "\\Theta", "\\mathrm{I}", "\\mathrm{K}", "\\Lambda", "\\mathrm{M}", "\\mathrm{N}", "\\Xi", "\\mathrm{O}", "\\Pi", "\\mathrm{P}", "", "\\Sigma", "\\mathrm{T}", "\\Upsilon", "\\Phi", "\\mathrm{X}", "\\Psi", "\\Omega"];

/// A sign's command in words and in a formula; none for a letter that stands for itself.
fn sign(c: char) -> Option<(&'static str, &'static str)> {
    if let Some((_, words, formula)) = SIGNS.iter().find(|(sign, ..)| *sign == c) { return Some((words, formula)) }
    let greek = match c as u32 { n @ 0x3B1..=0x3C9 => SMALL[(n - 0x3B1) as usize], n @ 0x391..=0x3A9 => LARGE[(n - 0x391) as usize], _ => return None };
    (!greek.is_empty()).then_some(("", greek))
}

/// Words with every character LaTeX reads as something else written so that it prints. In a text of the East
/// (`eastern`) the quotation marks, dots and dashes it shares with the West are its own letters and stay.
fn escape(text: &str, eastern: bool) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let chars: Vec<char> = text.chars().collect();
    let mut n = 0;
    while n < chars.len() {
        let c = chars[n];
        n += 1;
        match c {
            '\\' => out.push_str("\\textbackslash{}"),
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => out.extend(['\\', c]),
            '~' => out.push_str("\\textasciitilde{}"),
            '^' => out.push_str("\\textasciicircum{}"),
            '<' => out.push_str("\\textless{}"),
            '>' => out.push_str("\\textgreater{}"),
            '|' => out.push_str("\\textbar{}"),
            '"' => out.push_str("\\textquotedbl{}"),
            '`' => out.push_str("\\textasciigrave{}"),
            // Two hyphens would be a dash.
            '-' if out.ends_with('-') && n >= 2 && chars[n - 2] == '-' => out.push_str("{}-"),
            '\u{200b}'..='\u{200f}' | '\u{feff}' | '\u{ad}' | '\u{2060}' => {}
            '\u{2002}'..='\u{2008}' | '\u{200a}' => out.push(' '),
            '‘' | '’' | '“' | '”' | '…' | '—' | '·' if eastern => out.push(c),
            _ => {
                // Raised and lowered figures that follow one another are one stretch.
                if let Some((command, first)) = shifted(c) {
                    let mut words = first.to_string();
                    while let Some((_, next)) = chars.get(n).and_then(|&c| shifted(c)).filter(|(other, _)| *other == command) {
                        words.push(next);
                        n += 1;
                    }
                    out.push_str(&format!("{command}{{{words}}}"));
                    continue;
                }
                match sign(c) {
                    Some(("", formula)) => out.push_str(&format!("\\ensuremath{{{formula}}}")),
                    Some((words, _)) => {
                        out.push_str(words);
                        if words.starts_with('\\') && !words.contains('}') && words.ends_with(|c: char| c.is_ascii_alphabetic()) { out.push_str("{}") }
                    }
                    None => out.push(c),
                }
            }
        }
    }
    out
}

/// A character Unicode raises or lowers, by the command that does and the character on the line.
fn shifted(c: char) -> Option<(&'static str, char)> {
    let raised = match c { '¹' => '1', '²' => '2', '³' => '3', '⁰' => '0', '⁴'..='⁹' => char::from_digit(c as u32 - 0x2070, 10)?, '⁺' => '+', '⁻' => '-', 'ⁿ' => 'n', _ => '\0' };
    if raised != '\0' { return Some(("\\textsuperscript", raised)) }
    let lowered = match c { '₀'..='₉' => char::from_digit(c as u32 - 0x2080, 10)?, '₊' => '+', '₋' => '-', _ => return None };
    Some(("\\textsubscript", lowered))
}

/// A formula's TeX with the signs typed in it as letters written as commands, and words of other scripts as text.
fn formula(tex: &str) -> String {
    let mut out = String::with_capacity(tex.len());
    let mut words = false;
    for c in tex.chars() {
        let eastern = eastern_letter(c);
        if eastern != words { out.push_str(if eastern { "\\text{" } else { "}" }) }
        words = eastern;
        match sign(c).filter(|_| !eastern) {
            Some((_, command)) => {
                out.push_str(command);
                if command.starts_with('\\') { out.push(' ') }
            }
            None => out.push(c),
        }
    }
    if words { out.push('}') }
    out.trim().to_string()
}

/// A formula that stands alone: its own surroundings when its TeX opens them, lines of it gathered.
fn display(tex: &str) -> String {
    let tex = formula(tex);
    if ["align", "gather", "equation", "multline", "eqnarray", "flalign", "alignat"].iter().any(|name| tex.starts_with(&format!("\\begin{{{name}"))) && !tex.starts_with("\\begin{gathered") && !tex.starts_with("\\begin{aligned") { return tex }
    if tex.contains("\\\\") && !tex.contains("\\begin{") { return format!("\\[\n\\begin{{gathered}}\n{tex}\n\\end{{gathered}}\n\\]") }
    format!("\\[\n{tex}\n\\]")
}

/// `words` without their first `bytes`, and without the blank after those.
fn from(words: &Words, mut bytes: usize) -> Words {
    let mut out = Words::new();
    for (text, marks) in words {
        let cut = bytes.min(text.len());
        bytes -= cut;
        let rest = if out.is_empty() { text[cut..].trim_start() } else { &text[cut..] };
        if !rest.is_empty() { out.push((rest.to_string(), marks.clone())) }
    }
    out
}

fn plain(words: &Words) -> String {
    words.iter().map(|(text, _)| text.as_str()).collect()
}

/// The words of a line, those that look the same together.
fn words_of(body: &str, line: &markdown::Line) -> Words {
    let mut out = Words::new();
    for piece in line.pieces.iter().filter(|piece| piece.part != Part::Syntax) {
        let text = &body[piece.range.clone()];
        match out.last_mut() {
            Some((words, marks)) if *marks == piece.marks => words.push_str(text),
            _ => out.push((text.to_string(), piece.marks.clone())),
        }
    }
    out
}

/// How long an item's own mark is, at the start of its words: the indent, the bullet or the number, a task's box.
fn item_mark(text: &str) -> usize {
    let rest = text.trim_start();
    let digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = if digits.len() < rest.len() { digits.trim_start_matches(['.', ')']) } else { rest.trim_start_matches(|c: char| !c.is_whitespace()) }.trim_start();
    let rest = ["[ ] ", "[x] ", "[X] "].iter().find_map(|mark| rest.strip_prefix(mark)).unwrap_or(rest);
    text.len() - rest.len()
}

/// A line that says the keywords: what follows the label.
fn keywords(text: &str) -> Option<&str> {
    let (head, rest) = text.split_once([':', '：'])?;
    ["keywords", "key words", "keyword", "index terms", "关键词", "关键字"].contains(&head.trim().trim_matches('*').to_lowercase().as_str()).then(|| rest.trim_matches(['*', ' ']))
}

const HEADINGS: [&str; 5] = ["section", "subsection", "subsubsection", "paragraph", "subparagraph"];

impl Writer<'_> {
    /// Words as LaTeX: the citations as commands, the formulas as they were typed, what is set apart in its command.
    fn words(&mut self, words: &Words) -> String {
        let mut out = String::new();
        for (text, marks) in words { out.push_str(&self.marked(text, marks)) }
        out
    }

    fn marked(&mut self, text: &str, marks: &Marks) -> String {
        if let Some(address) = marks.link.as_deref() {
            let address = address.replace('\\', "").replace('%', "\\%").replace('#', "\\#");
            return if text == marks.link.as_deref().unwrap_or("") { format!("\\url{{{address}}}") } else { format!("\\href{{{address}}}{{{}}}", self.marked(text, &Marks { link: None, ..marks.clone() })) };
        }
        let (groups, unknown) = if marks.code { (vec![], 0) } else { cite::known_groups(text, self.index) };
        self.unknown += unknown;
        let (mut out, mut at) = (String::new(), 0);
        for (range, papers) in groups {
            out.push_str(&self.lined(&text[at..range.start], marks));
            let keys: Vec<&str> = papers.iter().filter_map(|id| self.index.key(id)).collect();
            out.push_str(&format!("{}{{{}}}", self.cite, keys.join(",")));
            for id in papers { if !self.cited.contains(&id) { self.cited.push(id) } }
            at = range.end;
        }
        out.push_str(&self.lined(&text[at..], marks));
        if out.trim().is_empty() { return out }
        // A command takes the words, not the blanks beside them.
        let (lead, end) = (out.len() - out.trim_start().len(), out.trim_end().len());
        let mut inner = out[lead..end].to_string();
        for (on, command) in [(marks.code, "\\texttt"), (marks.sup, "\\textsuperscript"), (marks.sub, "\\textsubscript"), (marks.italic, "\\textit"), (marks.bold, "\\textbf")] {
            if on { inner = format!("{command}{{{inner}}}") }
        }
        if let Some(rgb) = marks.color.as_deref().and_then(crate::tint::ink) {
            self.needs.insert("xcolor");
            inner = format!("\\textcolor[HTML]{{{rgb:06X}}}{{{inner}}}");
        }
        format!("{}{inner}{}", &out[..lead], &out[end..])
    }

    /// Words without citations: their lines (under them, through them) break with them, and go round no command.
    fn lined(&mut self, text: &str, marks: &Marks) -> String {
        let mut out = String::new();
        let mut run = String::new();
        for c in text.chars() {
            let Some((_, found)) = self.held.get(c) else {
                run.push(c);
                continue;
            };
            out.push_str(&escape(&std::mem::take(&mut run), self.eastern));
            let tex = if found.display { display(&found.tex) } else { format!("${}$", formula(&found.tex)) };
            if found.tex.contains("\\ce{") { self.needs.insert("mhchem"); }
            out.push_str(&tex);
        }
        out.push_str(&escape(&run, self.eastern));
        if out.trim().is_empty() || !(marks.strike || marks.underline) { return out }
        self.needs.insert("ulem");
        let (lead, end) = (out.len() - out.trim_start().len(), out.trim_end().len());
        let mut inner = out[lead..end].to_string();
        for (on, command) in [(marks.underline, "\\uline"), (marks.strike, "\\sout")] { if on { inner = format!("{command}{{{inner}}}") } }
        format!("{}{inner}{}", &out[..lead], &out[end..])
    }

    fn said(&mut self, text: &str) -> String {
        self.marked(text, &Marks::default())
    }

    /// A line with its Markdown read: a species in italics in a title.
    fn inline(&mut self, text: &str) -> String {
        let words = markdown::lines(text).first().map(|line| words_of(text, line)).unwrap_or_default();
        self.words(&words).trim().to_string()
    }

    /// What stands between `\begin{document}` and the reference list.
    fn document(&mut self, manuscript: &Manuscript) -> String {
        let sections = &manuscript.sections;
        let shown: Vec<usize> = (0..sections.len()).filter(|&at| manuscript::written_under(sections, at)).collect();
        let front = manuscript::front_of(sections);
        // The abstract, where a class has a place for it: the first section after the title page that is one.
        let abstracted = shown.iter().copied().filter(|&at| Some(at) != front).take(1).find(|&at| sections[at].kind == "abstract" && !sections[at].bare && manuscript::under(sections, at).len() == 1);
        let (summary, mut terms) = abstracted.map(|at| self.summary(&sections[at])).unwrap_or_default();
        let title = self.inline(manuscript.shown_title());
        let mut out = self.opening(&title, front.map(|at| &sections[at]), &summary, &mut terms, abstracted.map(|at| sections[at].name.trim()));
        for at in shown {
            if Some(at) == front || Some(at) == abstracted { continue }
            let section = &sections[at];
            if section.bare { out.push('\n') } else { out.push_str(&self.heading(section.level, &section.name, false)) }
            out.push_str(self.body(&section.body, section.level).trim_start());
        }
        out
    }

    fn heading(&mut self, level: u8, name: &str, plain: bool) -> String {
        let command = HEADINGS[(level.max(1) as usize - 1).min(HEADINGS.len() - 1)];
        let star = if plain || beside_the_paper(name) { "*" } else { "" };
        format!("\n\\{command}{star}{{{}}}\n\n", self.inline(name.trim()))
    }

    /// An abstract's text, and the keywords a line of it says.
    fn summary(&mut self, section: &Section) -> (String, Vec<String>) {
        let (mut text, mut terms) = (vec![], vec![]);
        for line in section.body.lines() {
            match keywords(line) {
                Some(said) => terms = split_terms(said),
                None => text.push(line),
            }
        }
        (self.body(&text.join("\n"), section.level), terms)
    }

    /// The title, the authors, the abstract and the keywords, as the class has them.
    fn opening(&mut self, title: &str, front: Option<&Section>, summary: &str, terms: &mut Vec<String>, name: Option<&str>) -> String {
        let text = front.map(|section| section.body.trim().to_string()).unwrap_or_default();
        let lines = markdown::lines(&text);
        let said: Vec<String> = lines.iter().map(|line| markdown::plain_line(&text, line)).collect();
        let parts = manuscript::title_parts(&said.iter().map(String::as_str).collect::<Vec<_>>()).map(|(_, front)| front);
        // A title page written in a way of its own: its lines as they are, the first that of the authors.
        let mut loose: Vec<String> = vec![];
        if parts.is_none() {
            for (line, said) in lines.iter().zip(&said).filter(|(_, said)| !said.trim().is_empty()) {
                if let Some(found) = keywords(said) { *terms = split_terms(found) } else { let words = words_of(&text, line); loose.push(self.words(&words).trim().to_string()) }
            }
        }
        let parts = parts.unwrap_or_default();
        let mut others = vec![];
        for line in &parts.others {
            match keywords(line) {
                Some(found) => *terms = split_terms(found),
                None => others.push(self.said(line)),
            }
        }
        let places: Vec<String> = parts.places.iter().map(|place| self.said(place)).collect();
        let correspondence = parts.correspondence.as_deref().map(|line| self.said(line));
        let terms: Vec<String> = terms.iter().map(|term| self.said(term)).collect();
        let mut out = vec![];
        match self.layout {
            Layout::Elsevier => {
                out.push("\\begin{frontmatter}\n".to_string());
                out.push(format!("\\title{{{title}}}\n"));
                for author in &parts.authors {
                    let places: Vec<String> = author.places.iter().map(usize::to_string).collect();
                    out.push(format!("\\author{}{{{}{}}}", if places.is_empty() { String::new() } else { format!("[{}]", places.join(",")) }, self.said(&author.name), if author.starred { "\\corref{cor1}" } else { "" }));
                }
                if let Some(first) = loose.first() { out.push(format!("\\author{{{first}}}")) }
                out.extend(places.iter().enumerate().map(|(n, place)| format!("\\affiliation[{}]{{op={{}},organization={{{place}}}}}", n + 1)));
                out.extend(loose.iter().skip(1).map(|line| format!("\\affiliation{{op={{}},organization={{{line}}}}}")));
                if let Some(line) = correspondence { out.push(format!("\\cortext[cor1]{{{line}}}")) }
                if !summary.is_empty() { out.push(format!("\n\\begin{{abstract}}\n{}\n\\end{{abstract}}", summary.trim())) }
                if !terms.is_empty() { out.push(format!("\n\\begin{{keyword}}\n{}\n\\end{{keyword}}", terms.join(" \\sep "))) }
                out.push("\n\\end{frontmatter}\n\n\\linenumbers\n".into());
            }
            Layout::Ieee => {
                let mut notes: Vec<String> = parts.places.iter().enumerate().map(|(n, _)| {
                    let here: Vec<String> = parts.authors.iter().filter(|author| author.places.contains(&(n + 1))).map(|author| self.said(&author.name)).collect();
                    let are = if here.len() > 1 { "are" } else { "is" };
                    if self.eastern { format!("{}：{}", here.join("、"), places[n]) } else { format!("{} {are} with {}{}", listed(&here), places[n], if places[n].ends_with('.') { "" } else { "." }) }
                }).collect();
                notes.extend(loose.iter().skip(1).cloned());
                notes.extend(correspondence);
                let names: Vec<String> = if parts.authors.is_empty() { loose.first().cloned().into_iter().collect() } else { parts.authors.iter().map(|author| self.said(&author.name)).collect() };
                let names = if self.eastern { names.join("，") } else { listed(&names) };
                out.push(format!("\\title{{{title}}}\n\\author{{{names}{}}}\n\\maketitle", notes.iter().map(|note| format!("%\n\\thanks{{{note}}}")).collect::<String>()));
                if !summary.is_empty() { out.push(format!("\n\\begin{{abstract}}\n{}\n\\end{{abstract}}", summary.trim())) }
                if !terms.is_empty() { out.push(format!("\n\\begin{{IEEEkeywords}}\n{}\n\\end{{IEEEkeywords}}", terms.join(", "))) }
            }
            _ => {
                out.push(format!("\\title{{{title}}}"));
                for author in &parts.authors {
                    let mut marks: Vec<String> = author.places.iter().map(usize::to_string).collect();
                    if author.starred { marks.push("*".into()) }
                    out.push(format!("\\author{}{{{}}}", if marks.is_empty() { String::new() } else { format!("[{}]", marks.join(",")) }, self.said(&author.name)));
                }
                out.extend(places.iter().enumerate().map(|(n, place)| format!("\\affil[{}]{{{place}}}", n + 1)));
                if let Some(line) = correspondence { out.push(format!("\\affil[*]{{{line}}}")) }
                if let Some(first) = loose.first() { out.push(format!("\\author{{{first}}}")) }
                out.extend(loose.iter().skip(1).map(|line| format!("\\affil{{{line}}}")));
                if parts.authors.is_empty() && loose.is_empty() { out.push("\\author{}".into()) }
                out.push("\\date{}\n\\maketitle".into());
                out.extend(others.iter().map(|line| format!("\n{line}")));
                if self.layout == Layout::Manuscript {
                    // The title page is a page of its own; the lines are numbered from the paper's first.
                    if front.is_some() { out.push("\\clearpage".into()) }
                    out.push("\\linenumbers".into());
                }
                if let Some(name) = name.filter(|_| !summary.is_empty()) {
                    // In a manuscript the abstract is a section like the rest, as in its Word file.
                    out.push(if self.layout == Layout::Manuscript { format!("\n\\section*{{{}}}\n\n{}", self.said(name), summary.trim()) } else { format!("\n\\begin{{abstract}}\n{}\n\\end{{abstract}}", summary.trim()) });
                }
                if !terms.is_empty() { out.push(format!("\n\\noindent\\textbf{{{}}}{}", if self.eastern { "关键词：" } else { "Keywords:" }, if self.eastern { terms.join("；") } else { format!(" {}", terms.join(", ")) })) }
            }
        }
        out.join("\n") + "\n"
    }

    /// The text of a section, whose heading is of `level`.
    fn body(&mut self, text: &str, level: u8) -> String {
        let text = text.trim();
        let lines = markdown::lines(text);
        let written: Vec<&str> = lines.iter().map(|line| &text[line.range.clone()]).collect();
        let blank = |at: usize| written[at].trim().is_empty();
        let next = |at: usize| (at + 1..lines.len()).find(|&k| !blank(k));
        let mut out: Vec<String> = vec![];
        let mut caption: Option<Words> = None;
        let mut at = 0;
        while at < lines.len() {
            let line = &lines[at];
            if blank(at) || line.rule {
                at += 1;
                continue;
            }
            if line.code {
                let to = (at..lines.len()).find(|&k| !lines[k].code).unwrap_or(lines.len());
                // Its fences are syntax, and so is nothing else in it.
                let code: Vec<&str> = (at..to).filter(|&k| !lines[k].pieces.iter().any(|piece| piece.part == Part::Syntax)).map(|k| written[k]).collect();
                out.push(format!("\\begin{{verbatim}}\n{}\n\\end{{verbatim}}", code.join("\n").replace("\\end{verbatim}", "\\end {verbatim}")));
                at = to;
                continue;
            }
            let rows = manuscript::table_rows(&lines, &written, at);
            if rows > 0 && let Some(table) = self.table(&written[at..at + rows], caption.take()) {
                out.push(table);
                at += rows;
                continue;
            }
            let words = words_of(text, line);
            if let Some(address) = &line.picture {
                let address = text[address.clone()].to_string();
                let below = manuscript::legend_under(text, &lines, &written, at);
                let legend = below.map_or(words, |k| words_of(text, &lines[k]));
                out.push(self.figure(&address, legend));
                at = below.unwrap_or(at) + 1;
                continue;
            }
            if line.heading > 0 && line.quote == 0 {
                out.push(self.heading(manuscript::heading_down(line.heading) + level, plain(&words).trim(), false).trim().to_string());
            } else if line.item.is_some() {
                let to = (at..lines.len()).find(|&k| lines[k].item.is_none()).unwrap_or(lines.len());
                out.push(self.list(text, &lines[at..to], &written[at..to]));
                at = to;
                continue;
            } else if line.quote > 0 {
                let to = (at..lines.len()).find(|&k| lines[k].quote == 0).unwrap_or(lines.len());
                let said: Vec<String> = (at..to).map(|k| self.words(&words_of(text, &lines[k])).trim().to_string()).filter(|said| !said.is_empty()).collect();
                out.push(format!("\\begin{{quote}}\n{}\n\\end{{quote}}", said.join("\n\n")));
                at = to;
                continue;
            } else if manuscript::legend_label(&plain(&words)).is_some() && next(at).is_some_and(|k| manuscript::table_rows(&lines, &written, k) > 0) {
                caption = Some(words);
            } else {
                let said = self.words(&words);
                out.push(said.trim().to_string());
            }
            at += 1;
        }
        out.join("\n\n") + "\n"
    }

    /// Items that follow one another, one deeper than the one before it a list within its item.
    fn list(&mut self, text: &str, lines: &[markdown::Line], written: &[&str]) -> String {
        let mut out = vec![];
        // Each list that is open: how far in its items stand, whether it counts, and the number of its next item.
        let mut open: Vec<(usize, bool, u32)> = vec![];
        let end = |counts: bool| if counts { "\\end{enumerate}" } else { "\\end{itemize}" };
        for (line, raw) in lines.iter().zip(written) {
            let indent: usize = raw.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum();
            let counts = matches!(line.item, Some(Marker::Number(_)));
            while open.last().is_some_and(|last| last.0 > indent || (last.0 == indent && last.1 != counts)) {
                if let Some((_, counts, _)) = open.pop() { out.push(end(counts).to_string()) }
            }
            // LaTeX goes four deep.
            if open.last().is_none_or(|last| last.0 < indent) && open.len() < 4 {
                out.push(if counts { "\\begin{enumerate}".into() } else { "\\begin{itemize}".to_string() });
                open.push((indent, counts, 1));
            }
            let words = words_of(text, line);
            let said = self.words(&from(&words, item_mark(&plain(&words))));
            let mark = match line.item {
                Some(Marker::Number(n)) => {
                    let due = open.last().map_or(1, |last| last.2);
                    if let Some(last) = open.last_mut() { last.2 = n + 1 }
                    if n == due { String::new() } else { format!("[{n}.]") }
                }
                Some(Marker::Todo(done)) => format!("[$\\{}$]", if done { "boxtimes" } else { "square" }),
                _ => String::new(),
            };
            // A bracket that opens the words would be read as the item's mark.
            out.push(format!("\\item{mark} {}{}", if said.starts_with('[') { "{}" } else { "" }, said.trim()));
        }
        out.extend(open.iter().rev().map(|(_, counts, _)| end(*counts).to_string()));
        out.join("\n")
    }

    /// A caption with its label, and what sets its number to the one it was typed with: commands before it, and after.
    fn numbered(&mut self, words: &Words, table: bool) -> (String, String, String) {
        let (kind, which) = if table { ("table", 1) } else { ("figure", 0) };
        let typed = plain(words);
        let Some((label, number, at)) = manuscript::legend_label(&typed) else {
            self.next[which] += 1;
            return (String::new(), format!("\\caption{{{}}}", self.words(words).trim()), String::new());
        };
        let said = self.words(&from(words, at));
        if self.kept {
            let name = format!("{}:{}", if table { "tab" } else { "fig" }, number.to_lowercase());
            return (String::new(), format!("\\caption{{{}}}\n\\label{{{name}}}", said.trim()), String::new());
        }
        let usual = matches!(label, "Figure" | "Fig." | "图") && !table || matches!(label, "Table" | "表") && table;
        let (before, after) = match number.parse::<usize>().ok().filter(|_| usual) {
            Some(n) => {
                let set = if n == self.next[which] || n == 0 { String::new() } else { format!("\\setcounter{{{kind}}}{{{}}}\n", n - 1) };
                self.next[which] = n + 1;
                (set, String::new())
            }
            // `Table S1`: its own name and number, and it is not counted.
            None => {
                let name = if usual { String::new() } else { format!("\\renewcommand{{\\{kind}name}}{{{}}}\n", label.replace("Fig.", "Figure")) };
                (format!("{name}\\renewcommand{{\\the{kind}}}{{{number}}}\n"), format!("\n\\addtocounter{{{kind}}}{{-1}}"))
            }
        };
        let name = format!("{}:{}", if table { "tab" } else { "fig" }, number.to_lowercase());
        let label = if self.labels.insert(name.clone()) { format!("\n\\label{{{name}}}") } else { String::new() };
        (before, format!("\\caption{{{}}}{label}", said.trim()), after)
    }

    fn figure(&mut self, address: &str, legend: Words) -> String {
        if self.kept {
            let at = manuscript::legend_label(&plain(&legend)).map_or(0, |(_, _, at)| at);
            let caption = self.words(&from(&legend, at));
            return crate::tex::figure(caption.trim(), address);
        }
        let read = self.pictures.get(address).and_then(Option::as_ref).map(|picture| (placed(address, picture), picture.width, picture.height));
        let Some((path, width, height)) = read else {
            // Nothing to show: its legend stays, where a person will look for it.
            let said = self.words(&legend);
            return format!("% The picture {address} is not here: it could not be read, or is of a kind LaTeX does not take.\n{}", said.trim());
        };
        if !self.shown.iter().any(|shown| shown == address) { self.shown.push(address.to_string()) }
        self.needs.insert("graphicx");
        let wide = self.layout.spreads_picture(width, height);
        // At 96 pixels to the inch, as a Word file sets it, and never wider than its place nor as tall as the page.
        let (inches, room) = (width.max(1) as f32 / 96., if !self.layout.columns() { 6.2 } else if wide { 7. } else { 3.4 });
        let set = if inches >= room { "width=\\linewidth".to_string() } else { format!("width={inches:.2}in") };
        let tall = inches.min(room) * height as f32 / width.max(1) as f32 > 8.;
        let set = if tall { format!("{set},height=0.85\\textheight,keepaspectratio") } else { set };
        let star = if wide { "*" } else { "" };
        let (before, caption, after) = if legend.iter().all(|(text, _)| text.trim().is_empty()) { Default::default() } else { self.numbered(&legend, false) };
        let caption = if caption.is_empty() { caption } else { format!("\n{caption}") };
        format!("\\begin{{figure{star}}}[{}]\n\\centering\n{before}\\includegraphics[{set}]{{{path}}}{caption}{after}\n\\end{{figure{star}}}", if wide { "t" } else { "htbp" })
    }

    /// The lines of a table as one of three rules, its columns as wide as their words, or wrapped where all of them
    /// have no room; without a caption it stands where it is written, with one it floats.
    fn table(&mut self, written: &[&str], caption: Option<Words>) -> Option<String> {
        let (markdown::Block::Table { aligns, rows, spans }, _) = markdown::pipe_table(written)? else { return None };
        self.needs.extend(["booktabs", "array"]);
        let columns = rows.iter().map(Vec::len).max()?;
        let heads = markdown::head_rows(&spans);
        // By the words a reader sees: a citation is shorter than its key and quotation.
        let widths: Vec<Vec<usize>> = rows.iter().map(|row| row.iter().map(|cell| self.format.apply(&cell.text, self.index).split('\n').map(markdown::width).max().unwrap_or(0)).collect()).collect();
        let shared = markdown::shared_widths(&widths, &spans);
        let natural: Vec<usize> = (0..columns).map(|c| shared.iter().filter_map(|row| row.get(c)).copied().max().unwrap_or(0).max(1)).collect();
        let wide = self.layout.spreads(&natural);
        let room = if wide { self.layout.letters().1 } else { self.layout.letters().0 };
        // A column gives way only when all of them have no room, the widest first, or when a cell has lines of its own.
        let broken: Vec<bool> = (0..columns).map(|c| rows.iter().any(|row| row.get(c).is_some_and(|cell| cell.text.contains('\n')))).collect();
        let mut held: Vec<Option<usize>> = natural.iter().zip(&broken).map(|(&n, &broken)| broken.then_some(n)).collect();
        let free = room.saturating_sub(3 * columns);
        let mut shrunk = false;
        if natural.iter().sum::<usize>() > free {
            let mut order: Vec<usize> = (0..columns).collect();
            order.sort_by_key(|&c| natural[c]);
            let mut left = free;
            for (n, &c) in order.iter().enumerate() {
                let share = left / (columns - n);
                let takes = natural[c].min(share.max(8));
                if takes < natural[c] { held[c] = Some(takes) }
                left = left.saturating_sub(takes);
            }
            // Too many columns for the page at any width: the table is set as wide as it is and drawn smaller.
            shrunk = natural.iter().zip(&held).map(|(&n, held)| held.unwrap_or(n)).sum::<usize>() > free;
        }
        let part = |letters: usize| format!("p{{{:.3}\\linewidth}}", letters as f32 / room as f32 * 0.96);
        let set: Vec<String> = (0..columns).map(|c| {
            let side = aligns.get(c).copied().unwrap_or(Align::Left);
            match held[c] {
                Some(letters) => format!(">{{\\{}\\arraybackslash}}{}", match side { Align::Left => "raggedright", Align::Center => "centering", Align::Right => "raggedleft" }, part(letters)),
                None => match side { Align::Left => "l", Align::Center => "c", Align::Right => "r" }.into(),
            }
        }).collect();
        let mut made: Vec<String> = vec![];
        let mut height = 0;
        for (r, row) in rows.iter().enumerate() {
            // The heads and the titles are bold as a whole.
            let strong = r < heads || markdown::is_title(&spans[r]);
            let mut cells = vec![];
            for (c, &span) in spans[r].iter().enumerate() {
                if span == Merge::Within { continue }
                let mut words: Words = vec![];
                if let (Merge::Own { .. }, Some(cell)) = (span, row.get(c)) {
                    for (range, marks) in cell.spans() { words.push((cell.text[range].to_string(), Marks { bold: marks.bold && !strong, ..marks.clone() })) }
                }
                let mut said = self.words(&words).trim().replace('\n', if held[c].is_some() && span.cols() == 1 { "\\newline " } else { " " });
                if strong && !said.is_empty() { said = format!("\\textbf{{{said}}}") }
                if let Merge::Own { rows, .. } = span && rows > 1 {
                    self.needs.insert("multirow");
                    said = format!("\\multirow{{{rows}}}{{{}}}{{{said}}}", if held[c].is_some() && span.cols() == 1 { "=" } else { "*" });
                }
                if span.cols() > 1 {
                    // A cell over several columns that says more than they hold is wrapped over them.
                    let over: usize = (c..c + span.cols()).map(|c| held.get(c).copied().flatten().unwrap_or(natural.get(c).copied().unwrap_or(1)) + 2).sum();
                    let side = match markdown::side(&aligns, &spans, r, c) { Align::Left => "l", Align::Center => "c", Align::Right => "r" };
                    said = format!("\\multicolumn{{{}}}{{{}}}{{{said}}}", span.cols(), if widths[r].get(c).copied().unwrap_or(0) > over { part(over.min(room)) } else { side.into() });
                }
                cells.push(said);
            }
            height += (0..columns).map(|c| widths[r].get(c).copied().unwrap_or(0).div_ceil(held[c].unwrap_or(usize::MAX).max(1))).max().unwrap_or(1).max(1);
            // A bracket or a star at the start of a row would be read by the end of the row before it.
            let guard = if cells.first().is_some_and(|cell| cell.starts_with(['[', '*'])) { "{}" } else { "" };
            let mut line = format!("{guard}{} \\\\", cells.join(" & "));
            if r + 1 == heads { line.push_str("\n\\midrule") } else if r + 1 < heads {
                // Under each cell of the head that ends here over several columns.
                for (c, &span) in spans[r].iter().enumerate() {
                    if matches!(span, Merge::Own { cols: 2.., rows: 1 } | Merge::Under { cols: 2.., last: true }) { line.push_str(&format!("\n\\cmidrule(lr){{{}-{}}}", c + 1, c + span.cols())) }
                }
            }
            made.push(line);
        }
        let set = set.concat();
        let (before, caption, after) = caption.map(|words| self.numbered(&words, true)).unwrap_or_default();
        // One that is longer than a page goes on over the next, which only a table in one column does.
        if height > 40 && !shrunk {
            self.needs.insert("longtable");
            let (head, rest) = made.split_at(heads);
            let title = if caption.is_empty() { String::new() } else { format!("{caption}\\\\\n") };
            let long = format!("{{{before}\\begin{{longtable}}{{{set}}}\n{title}\\toprule\n{}\n\\endfirsthead\n\\toprule\n{0}\n\\endhead\n\\bottomrule\n\\endlastfoot\n{}\n\\end{{longtable}}{after}}}", head.join("\n"), rest.join("\n"));
            return Some(if self.layout.columns() { format!("\\onecolumn\n{long}\n\\twocolumn") } else { long });
        }
        let inner = format!("\\begin{{tabular}}{{{set}}}\n\\toprule\n{}\n\\bottomrule\n\\end{{tabular}}", made.join("\n"));
        let inner = if shrunk {
            self.needs.insert("graphicx");
            format!("\\resizebox{{\\linewidth}}{{!}}{{%\n{inner}}}")
        } else { inner };
        if caption.is_empty() && !wide { return Some(format!("\\begin{{center}}\n{inner}\n\\end{{center}}")) }
        let star = if wide { "*" } else { "" };
        let caption = if caption.is_empty() { caption } else { format!("{caption}{after}\n") };
        Some(format!("\\begin{{table{star}}}[{}]\n\\centering\n{before}{caption}{inner}\n\\end{{table{star}}}", if wide { "t" } else { "htbp" }))
    }
}

/// Names one after another as English lists them.
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [first @ .., last] => format!("{}, and {last}", first.join(", ")),
    }
}

/// The keywords of a line, one by one.
fn split_terms(line: &str) -> Vec<String> {
    let by: &[char] = if line.contains([';', '；']) { &[';', '；'] } else { &[',', '，', '、'] };
    line.split(by).map(|term| term.trim().trim_end_matches(['.', '。']).to_string()).filter(|term| !term.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typeset::LAYOUTS;

    const DRAFT: &str = "# Loss of 20% in *Oryza*

Wei Zhang, Anna Müller

Wei Zhang: Lab A, Hangzhou

Anna Müller: Lab B, Cologne

Correspondence: Anna Müller, a_m@x.org

Keywords: ethylene; soil

## Abstract

Roots stop at ≥ 0.1 μM.

## Introduction

Roots stop [@Zhang2024; @Miller2022], not [@Nobody1999]. A gene_name & 5% of $k_1 = α$ at 25 °C.

- One
  1. Two
- [Three]

```
50% \\end{verbatim}
```

## Results

Figure 3. Nothing is over this one.

Table 2. Yields [@Zhang2024].

| Group | Yield | < |
|:---|---:|---:|
| ^ | 2023 | 2024 |
| Panel A | < | < |
| [a] | 1 | 2 |

Table S1. More.

| a | b |
|---|---|
| 1 | 2 |

Table 3. The next.

| a | b |
|---|---|
| 1 | 2 |

## Acknowledgements

Thanks.
";

    /// The draft in a library that holds what it cites, in a layout.
    fn made(draft: &str, layout: Layout, style: Style) -> Project {
        let dir = std::env::temp_dir();
        let mut store = Store::in_memory(&dir).unwrap();
        store.import_papers(crate::import::parse_bibtex("@article{Zhang2024, title={Ethylene & {R}oots at 5%}, author={Zhang, Wei and Li, Na}, journal={Science}, year={2024}, pages={276--280}, doi={10.1000/a_1}}\n@article{Miller2022, title={Root hairs}, author={Miller, Anna}, journal={Plant Cell}, year={2022}}")).unwrap();
        let read = manuscript::from_markdown(draft, "draft.md");
        let id = store.import_manuscript(&read, "markdown", "draft.md", None).unwrap().id;
        store.set_manuscript_layout(&id, layout.key()).unwrap();
        store.manuscript_latex(&store.manuscript(&id).unwrap().unwrap(), &style).unwrap()
    }

    #[test]
    fn a_manuscript_is_written_as_latex_with_its_citations_tables_and_numbers() {
        let project = made(DRAFT, Layout::Manuscript, Style::Numeric);
        let has = |text: &str| assert!(project.tex.contains(text), "{text}\n---\n{}", project.tex);
        has("\\documentclass[a4paper,12pt]{article}");
        has("\\title{Loss of 20\\% in \\textit{Oryza}}");
        has("\\author[1]{Wei Zhang}\n\\author[2,*]{Anna Müller}\n\\affil[1]{Lab A, Hangzhou}\n\\affil[2]{Lab B, Cologne}\n\\affil[*]{Correspondence: Anna Müller, a\\_m@x.org}");
        has("\\textbf{Keywords:} ethylene, soil");
        has("Roots stop at \\ensuremath{\\ge} 0.1 \\textmu{}M.");
        has("Roots stop \\citep{Zhang2024,Miller2022}, not [@Nobody1999]. A gene\\_name \\& 5\\% of $k_1 = \\alpha$ at 25 \\textdegree{}C.");
        has("\\begin{itemize}\n\\item One\n\\begin{enumerate}\n\\item Two\n\\end{enumerate}\n\\item {}[Three]\n\\end{itemize}");
        // What is in code cannot end it.
        has("\\begin{verbatim}\n50% \\end {verbatim}\n\\end{verbatim}");
        // The numbers are the typed ones: set where LaTeX would count otherwise, and only there.
        has("\\centering\n\\setcounter{table}{1}\n\\caption{Yields \\citep{Zhang2024}.}\n\\label{tab:2}\n\\begin{tabular}{lrr}");
        has("\\multirow{2}{*}{\\textbf{Group}} & \\multicolumn{2}{c}{\\textbf{Yield}} \\\\\n\\cmidrule(lr){2-3}\n & \\textbf{2023} & \\textbf{2024} \\\\\n\\midrule\n\\multicolumn{3}{l}{\\textbf{Panel A}} \\\\\n{}[a] & 1 & 2 \\\\");
        has("\\renewcommand{\\thetable}{S1}\n\\caption{More.}\n\\label{tab:s1}\n\\addtocounter{table}{-1}");
        has("\\centering\n\\caption{The next.}\n\\label{tab:3}");
        has("Figure 3. Nothing is over this one.");
        has("\\section*{Acknowledgements}");
        has("\\bibliographystyle{unsrtnat}");
        assert!(project.bib.contains("@article{Zhang2024,\n  title = {{Ethylene \\& ") && project.bib.contains("pages = {276--280}") && project.bib.contains("doi = {10.1000/a_1}"), "{}", project.bib);
        assert_eq!((project.unknown, project.xelatex, project.left_out.len()), (1, false, 0));
        // The zip holds both files whole.
        let zip = project.zip();
        assert!(zip.starts_with(b"PK") && zip.windows(project.tex.len()).any(|part| part == project.tex.as_bytes()) && zip.windows(14).any(|name| name == b"references.bib"));
    }

    #[test]
    fn a_layout_is_a_class_and_everything_opened_is_closed() {
        for (layout, key, ..) in LAYOUTS {
            let tex = made(DRAFT, layout, Style::AuthorYear).tex;
            let class = match layout { Layout::Elsevier => "{elsarticle}", Layout::Ieee => "{IEEEtran}", _ => "{article}" };
            assert!(tex.lines().any(|line| line.starts_with("\\documentclass") && line.ends_with(class)), "{key}");
            assert_eq!(tex.contains("\\linenumbers"), layout.submitted(), "{key}");
            assert_eq!(tex.contains("\\cite{Zhang2024,Miller2022}"), layout == Layout::Ieee, "{key}");
            let mut open = vec![];
            for (at, _) in tex.match_indices('\\') {
                if let Some(name) = tex[at..].strip_prefix("\\begin{").and_then(|rest| rest.split('}').next()) { open.push(name) }
                if let Some(name) = tex[at..].strip_prefix("\\end{").and_then(|rest| rest.split('}').next()) { assert_eq!(open.pop(), Some(name), "{key}") }
            }
            assert!(open.is_empty(), "{key}: {open:?}");
        }
    }

    #[test]
    fn chinese_is_set_by_ctex_and_keeps_its_own_signs() {
        let draft = "# 根系\n\n## 1 引言\n\n根“停止”生长——见 [@Zhang2024]，浓度 ≥ 1%。\n\n## 结果\n\n表 1. 产量。\n\n| 组 | 值 |\n|---|---|\n| 甲 | 1 |\n";
        let project = made(draft, Layout::Reading, Style::Numeric);
        for text in ["\\documentclass[UTF8,a4paper,zihao=5]{ctexart}", "根“停止”生长——见 \\citep{Zhang2024}，浓度 \\ensuremath{\\ge} 1\\%。", "\\caption{产量。}", "gbt7714-numerical"] { assert!(project.tex.contains(text), "{text}\n{}", project.tex) }
        assert!(project.xelatex);
        // Numbered by hand: a class of its own does not number the headings again.
        assert!(made(draft, Layout::Ieee, Style::Numeric).tex.contains("\\setcounter{secnumdepth}{0}"));
        assert!(!made(DRAFT, Layout::Ieee, Style::Numeric).tex.contains("secnumdepth"));
    }

    #[test]
    fn a_wide_or_a_long_table_has_the_room_it_needs() {
        let words = "a long account of what was done to these plants and why";
        let wide = format!("# T\n\n## Results\n\nTable 1. Wide.\n\n| a | b | c |\n|---|---|---|\n| {words} | {words} | 1 |\n");
        let tex = made(&wide, Layout::Columns, Style::Numeric).tex;
        assert!(tex.contains("\\begin{table*}[t]") && tex.contains("\\raggedright\\arraybackslash}p{"), "{tex}");
        let tex = made(&wide, Layout::Reading, Style::Numeric).tex;
        assert!(tex.contains("\\begin{table}[htbp]") && !tex.contains("resizebox"), "{tex}");
        let long = format!("# T\n\n## Results\n\nTable 1. Long.\n\n| a | b |\n|---|---|\n{}", "| 1 | 2 |\n".repeat(60));
        let tex = made(&long, Layout::Reading, Style::Numeric).tex;
        assert!(tex.contains("\\usepackage{longtable}") && tex.contains("\\endfirsthead") && !tex.contains("\\begin{table}"), "{tex}");
        let many = format!("# T\n\n## Results\n\n|{}\n|{}\n|{}\n", " head |".repeat(24), "---|".repeat(24), " 123456 |".repeat(24));
        assert!(made(&many, Layout::Reading, Style::Numeric).tex.contains("\\resizebox{\\linewidth}{!}{%"));
    }

    #[test]
    fn signs_are_commands_in_words_and_in_formulas() {
        assert_eq!(escape("a_b ~ 10⁻³ β–γ \\x", false), "a\\_b \\textasciitilde{} 10\\textsuperscript{-3} \\ensuremath{\\beta}--\\ensuremath{\\gamma} \\textbackslash{}x");
        assert_eq!(formula("α ≤ 速率"), "\\alpha  \\le  \\text{速率}");
        assert_eq!((display("a \\\\ b"), display("\\begin{align} a \\end{align}")), ("\\[\n\\begin{gathered}\na \\\\ b\n\\end{gathered}\n\\]".into(), "\\begin{align} a \\end{align}".into()));
        assert!([typed_number("1. Introduction"), typed_number("2 方法"), typed_number("一、绪论"), typed_number("第三章 结果")].iter().all(|typed| *typed));
        assert!(![typed_number("Results"), typed_number("3D models"), typed_number("一种方法")].iter().any(|typed| *typed));
    }
}
