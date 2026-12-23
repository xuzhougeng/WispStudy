use super::*;
use crate::manuscript::{Manuscript, Section};

fn manuscript(language: &str, preamble: &str, bodies: &[(&str, u8, &str)]) -> Manuscript {
    let sections = bodies.iter().enumerate().map(|(n, (name, level, body))| Section { id: format!("S{n}"), name: name.to_string(), level: *level, body: body.to_string(), format: Format::Tex, ..Default::default() }).collect();
    Manuscript { id: "M".into(), language: language.into(), format: Format::Tex, preamble: preamble.into(), sections, ..Default::default() }
}

/// One section read by itself.
fn md(body: &str) -> String {
    let made = manuscript("en", "", &[("Results", 1, body)]);
    read("S0", body, &Numbers::of(&made), &[]).md
}

#[test]
fn words_and_what_they_wear() {
    assert_eq!(md("Roots of \\textit{Oryza sativa} grow \\textbf{fast}, not \\emph{\\textbf{slow}}."), "Roots of *Oryza sativa* grow **fast**, not ***slow***.");
    assert_eq!(md("{\\bfseries Bold} here, {\\it then} not"), "**Bold** here, *then* not");
    assert_eq!(md("One line\ngoes on\nin the next.\n\nA new paragraph.\n\n\nAnother."), "One line goes on in the next.\n\nA new paragraph.\n\nAnother.");
    assert_eq!(md("50\\% of A\\&B, gene\\_name, \\$5, \\#1 at 25~\\textdegree C"), "50% of A&B, gene\\_name, \\$5, #1 at 25 °C");
    assert_eq!(md("``Quoted'' text --- and 1--2 {`}a{'}"), "“Quoted” text — and 1–2 ‘a’");
    assert_eq!(md("M\\\"uller, Garc\\'{\\i}a, \\v{S}koda, Fran\\c{c}ois, \\O rsted, na\\\"{\\i}ve"), "Müller, García, Škoda, François, Ørsted, naïve");
    assert_eq!(md("H\\textsubscript{2}O and 10\\textsuperscript{3}"), "H~2~O and 10^3^");
    assert_eq!(md("\\ce{H2O}, \\ce{Ca^2+}, \\ce{SO4^2-}, \\ce{Na+}"), "H~2~O, Ca^2+^, SO~4~^2−^, Na^+^");
    assert_eq!(md("\\SI{5}{\\micro\\metre}, \\qty{2.5e-3}{\\mol\\per\\litre}, \\num{1e6}, \\si{\\kilo\\gram\\per\\square\\metre}"), "5 µm, 2.5 × 10⁻³ mol L⁻¹, 10⁶, kg m⁻²".replace("10⁶", "1 × 10⁶"));
    assert_eq!(md("a % a comment\nb\n% whole line\n\nc"), "a b\n\nc");
    assert_eq!(md("See \\href{https://x.org/a_b}{the page} or \\url{https://x.org/a_b}."), "See [the page](https://x.org/a_b) or https://x.org/a_b.");
    assert_eq!(md("2024. A year begins this.\n\n- not a list\n\n* nor this"), "2024\\. A year begins this.\n\n\\- not a list\n\n\\* nor this");
    assert_eq!(md("\\textcolor{red}{Red} and \\underline{under} and \\texttt{gene_x}"), "[Red]{color=red} and [under]{.underline} and `gene_x`");
    assert_eq!(md("Words\\footnote{A note.} go on."), "Words (A note.) go on.");
    // A text being typed is read as far as it goes.
    for broken in ["\\textbf{open", "\\begin{figure}\nx", "$x", "\\", "\\cite{", "\\section{", "}", "{", "\\begin{", "\\item", "\\textcolor{red", "\\verb", "&", "\\multicolumn{2}", "\\SI{3}", "\\caption["] {
        md(broken);
        lines(broken);
        heads(broken, 1);
        pictures(broken);
        cites(broken);
    }
}

#[test]
fn what_a_person_defines_is_put_in() {
    let made = manuscript("en", "\\newcommand{\\At}{\\textit{Arabidopsis thaliana}}\n\\newcommand{\\pair}[2]{#1--#2}\n\\newcommand{\\R}{\\mathbb{R}}\n\\DeclareMathOperator{\\sgn}{sgn}\n\\newtheorem{claim}{Claim}", &[("A", 1, "\\At{} and \\pair{a}{b}, $x \\in \\R$, $\\sgn x$.\n\n\\begin{claim}\nIt holds.\n\\end{claim}")]);
    assert_eq!(read("S0", &made.sections[0].body, &Numbers::of(&made), &[]).md, "*Arabidopsis thaliana* and a–b, $x \\in \\mathbb{R}$, $\\operatorname{sgn} x$.\n\n**Claim 1.** It holds.");
    // One that says itself ends.
    let round = manuscript("en", "\\newcommand{\\a}{\\a\\a}", &[("A", 1, "\\a $\\a$")]);
    read("S0", &round.sections[0].body, &Numbers::of(&round), &[]);
}

#[test]
fn lists_tables_and_formulas() {
    assert_eq!(md("\\begin{itemize}\n  \\item One\n  \\item Two\n    \\begin{enumerate}\n      \\item a\n      \\item b\n    \\end{enumerate}\n  \\item[Three] words\n\\end{itemize}\nAfter."), "- One\n- Two\n   1. a\n   2. b\n- **Three** words\n\nAfter.");
    let table = "\\begin{table}[htbp]\n\\centering\n\\caption{Yields \\label{tab:y}}\n\\begin{tabular}{lcr}\n\\toprule\n\\multirow{2}{*}{Group} & \\multicolumn{2}{c}{Yield} \\\\\n\\cmidrule(lr){2-3}\n & 2023 & 2024 \\\\\n\\midrule\nA|B & 1 & 2 \\\\\n\\bottomrule\n\\end{tabular}\n\\end{table}\nTable~\\ref{tab:y} says so.";
    assert_eq!(md(table), "Table 1. Yields\n\n| Group | Yield | < |\n|---|:---:|---:|\n| ^ | 2023 | 2024 |\n| A\\|B | 1 | 2 |\n\nTable 1 says so.");
    // The table is one to the app's own reader, its merged cells too.
    let text = md(table);
    let rows: Vec<&str> = text.lines().skip(2).collect();
    let (markdown::Block::Table { spans, .. }, used) = markdown::pipe_table(&rows).unwrap() else { panic!() };
    assert!(markdown::has_merged(&spans) && used == 4);
    let long = "\\begin{longtable}{ll}\n\\caption{L}\\\\\n\\toprule a & b \\\\ \\midrule\n\\endfirsthead\n\\toprule a & b \\\\ \\midrule\n\\endhead\n1 & 2 \\\\\n\\end{longtable}";
    assert_eq!(md(long), "| a | b |\n|---|---|\n| 1 | 2 |");
    let math = "Mass $E = mc^2$ and\n\\begin{equation}\\label{eq:a}\na = b\n\\end{equation}\nwith\n\\begin{align}\nx &= 1 \\label{eq:x}\\\\\ny &= 2 \\nonumber\\\\\nz &= 3\n\\end{align}\nas in \\eqref{eq:a} and \\eqref{eq:x}. \\[ q \\]";
    assert_eq!(md(math), "Mass $E = mc^2$ and\n\n$$a = b \\tag{1}$$\n\nwith\n\n$$\\begin{aligned}x &= 1 \\\\ y &= 2 \\\\ z &= 3\\end{aligned} \\tag{2–3}$$\n\nas in (1) and (2).\n\n$$q$$");
    assert_eq!(md("\\begin{verbatim}\na_b % c\n\\end{verbatim}"), "```\na_b % c\n```");
    assert_eq!(md("\\begin{quote}\nOne.\n\nTwo.\n\\end{quote}"), "> One.\n\n> Two.");
    assert_eq!(md("\\begin{theorem}[Main]\\label{t}\nIt holds.\n\\end{theorem}\n\\begin{proof}\nClear.\n\\end{proof}\nBy \\autoref{t}."), "**Theorem 1 (Main).** It holds.\n\n*Proof.* Clear. ∎\n\nBy Theorem 1.");
}

#[test]
fn figures_are_numbered_through_the_manuscript() {
    let figure = |n: usize| format!("\\begin{{figure}}[htbp]\n\\centering\n\\includegraphics[width=\\linewidth]{{figures/G{n}.png}}\n\\caption{{Roots of \\textit{{Oryza}} {n}.}}\n\\label{{fig:g{n}}}\n\\end{{figure}}");
    let made = manuscript("en", "", &[("Introduction", 1, "See \\cref{fig:g2} and Section~\\ref{sec:m}."), ("Methods", 1, &format!("\\label{{sec:m}}{}\n\nText.", figure(1))), ("Plants", 2, &format!("{}\n\\subsubsection{{Soil}}\\label{{sec:s}}\nIn \\ref{{sec:s}}.", figure(2)))]);
    let numbers = Numbers::of(&made);
    let said = |n: usize| read(&format!("S{n}"), &made.sections[n].body, &numbers, &[]).md;
    assert_eq!(said(0), "See Figure 2 and Section 2.");
    assert_eq!(said(1), "![Figure 1. Roots of *Oryza* 1.](figures/G1.png)\n\nText.");
    assert_eq!(said(2), "![Figure 2. Roots of *Oryza* 2.](figures/G2.png)\n\n## Soil\n\nIn 2.1.1.");
    assert_eq!(manuscript::pictures_used(&made), ["figures/G1.png", "figures/G2.png"]);
    assert_eq!(manuscript::contents(&made.sections).iter().map(|entry| entry.number.as_str()).collect::<Vec<_>>(), ["1", "2", "2.1", "2.1.1"]);
    let shown = made.sections[1].pictures();
    assert_eq!((shown[0].caption.as_str(), &made.sections[1].body[shown[0].place.clone()]), ("Roots of \\textit{Oryza} 1.", "figures/G1.png"));
    // Several pictures under one caption, each with its own.
    let two = "\\begin{figure}\n\\begin{subfigure}{0.5\\textwidth}\\includegraphics{a.png}\\caption{Left}\\end{subfigure}\n\\begin{subfigure}{0.5\\textwidth}\\includegraphics{b.png}\\caption{Right}\\end{subfigure}\n\\caption{Both.}\n\\end{figure}";
    assert_eq!(md(two), "![Left](a.png)\n\n![Right](b.png)\n\nFigure 1. Both.");
    let chinese = manuscript("zh", "", &[("结果", 1, &figure(1)), ("讨论", 1, "见\\autoref{fig:g1}。")]);
    let numbers = Numbers::of(&chinese);
    assert_eq!(read("S0", &chinese.sections[0].body, &numbers, &[]).md, "![图 1 Roots of *Oryza* 1.](figures/G1.png)");
    assert_eq!(read("S1", &chinese.sections[1].body, &numbers, &[]).md, "见图 1。");
}

#[test]
fn what_is_said_is_found_in_the_text() {
    let body = "Roots of \\textbf{maize} grow \\citep{Zhang2024} in $\\alpha$ soil.\n\nA \\textit{second} one.";
    let place = body.find("\\citep").unwrap()..body.find("}").map(|_| body.find("2024}").unwrap() + 5).unwrap();
    let made = manuscript("en", "", &[("R", 1, body)]);
    let read = read("S0", body, &Numbers::of(&made), &[(place.clone(), "(Zhang et al., 2024)".into())]);
    assert_eq!(read.md, "Roots of **maize** grow (Zhang et al., 2024) in $\\alpha$ soil.\n\nA *second* one.");
    let at = |words: &str| { let at = read.md.find(words).unwrap(); at..at + words.len() };
    assert_eq!(&body[read.source(at("maize")).unwrap()], "maize");
    assert_eq!(read.source(at("Zhang et al.")).unwrap(), place);
    assert_eq!(&body[read.source(at("one.")).unwrap()], "one.");
    let grow = body.find("grow").unwrap();
    assert_eq!(&read.md[read.said(grow..grow + 4).unwrap()], "grow");
    assert_eq!(read.said(place).map(|at| read.md[at].to_string()).unwrap(), "(Zhang et al., 2024)");
}

#[test]
fn citations_are_commands() {
    let text = "A \\citep[see][p. 5]{Zhang2024, Li2019} b \\citet{Wang2020} % \\cite{No}\n\\begin{verbatim}\\cite{No}\\end{verbatim} \\nocite{*} \\citestyle{x} [@Old2001]";
    let found = cites(text);
    assert_eq!(found.iter().map(|cited| (cited.reads, cited.keys.iter().map(|key| &text[key.clone()]).collect::<Vec<_>>())).collect::<Vec<_>>(), [(Cite::Beside, vec!["Zhang2024", "Li2019"]), (Cite::Named, vec!["Wang2020"])]);
    assert_eq!(crate::cite::keys_in(text).into_iter().map(|key| &text[key]).collect::<Vec<_>>(), ["Zhang2024", "Li2019", "Wang2020", "Old2001"]);
    assert!(is_cite("\\citep{A}") && is_cite("[@A]") && !is_cite("\\citep{A} b") && !is_cite("\\textbf{A}"));
}

#[test]
fn citations_read_as_their_commands_say() {
    use crate::cite::{Formatter, Index, Style, named};
    let paper = |id: &str, authors: &str, year| crate::model::Paper { id: id.into(), authors: authors.into(), title: "T".into(), year: Some(year), ..Default::default() };
    let papers = [paper("a", "Zhang, Wei; Li, Qiang; Wang, Fang", 2024), paper("b", "Smith, John", 2019)];
    let index = Index::new(&papers, [], &Default::default());
    let text = "\\citet{Zhang2024} said so \\citep{Smith2019,Zhang2024}; \\citeauthor{Smith2019} in \\citeyear{Smith2019}.\\nocite{Smith2019}";
    let said = |style: Style| Formatter::new(&[text], &index, &style, "en").apply(text, &index);
    assert_eq!(said(Style::AuthorYear), "Zhang et al. (2024) said so (Smith, 2019; Zhang et al., 2024); Smith in (2019).");
    assert_eq!(said(Style::Numeric), "Zhang et al. [1] said so [1, 2]; Smith in [2].");
    // The same through Markdown, which the other files are made from.
    let made = manuscript("en", "", &[("R", 1, text)]);
    let through = as_markdown(&made, Some(&|key| named(&index, key)));
    assert_eq!(through.sections[0].body, "Zhang et al. [-@Zhang2024] said so [@Smith2019; @Zhang2024]; Smith in [-@Smith2019].");
    let body = through.sections[0].body.as_str();
    assert_eq!(Formatter::new(&[body], &index, &Style::AuthorYear, "en").apply(body, &index), "Zhang et al. (2024) said so (Smith, 2019; Zhang et al., 2024); Smith in (2019).");
}

#[test]
fn the_editor_draws_it_as_it_reads() {
    let text = "\\subsection{Soil \\textbf{x}}\nRoots of \\textbf{maize} \\citep{A}\n\\begin{itemize}\n\\item One\n\\end{itemize}\n\\begin{equation}\na\n\\end{equation}\n% note\n\\includegraphics{figures/G.png}";
    let lines = lines(text);
    // The pieces of a line cover it, in order.
    for line in &lines {
        let mut at = line.range.start;
        for piece in &line.pieces { assert_eq!(piece.range.start, at, "{:?}", &text[line.range.clone()]); at = piece.range.end }
        assert_eq!(at, line.range.end, "{:?}", &text[line.range.clone()]);
    }
    let shown = |n: usize| lines[n].pieces.iter().filter(|piece| piece.part == Part::Text).map(|piece| &text[piece.range.clone()]).collect::<String>();
    assert_eq!((lines[0].heading, shown(0).as_str()), (2, "Soil x"));
    assert_eq!(shown(1), "Roots of maize \\citep{A}");
    assert!(lines[1].pieces.iter().any(|piece| piece.cite && &text[piece.range.clone()] == "\\citep{A}"));
    assert!(lines[1].pieces.iter().any(|piece| piece.marks.bold && &text[piece.range.clone()] == "maize"));
    assert!(lines[2].quiet && lines[3].item == Some(Marker::Bullet) && lines[4].quiet);
    assert!(lines[5].code && lines[6].code && lines[7].code && !lines[8].code && lines[8].quiet);
    assert_eq!(lines[9].picture.clone().map(|at| &text[at]), Some("figures/G.png"));
    assert!(lines[1].joined && !lines[0].joined);
}

#[test]
fn words_are_dressed_and_undressed() {
    let text = "Roots grow fast.";
    let (range, said, sel) = wrap(text, 6..11, "textbf");
    let mut now = text.to_string();
    now.replace_range(range, &said);
    assert_eq!((now.as_str(), &now[sel.clone()]), ("Roots \\textbf{grow} fast.", "grow"));
    let (range, said, sel) = wrap(&now, sel, "textbf");
    now.replace_range(range, &said);
    assert_eq!((now.as_str(), &now[sel]), (text, "grow"));
    assert_eq!(continued("  \\item One", 11), Some(("  \\item ".into(), false, 0)));
    assert_eq!(continued("\\item ", 6), Some(("\\item ".into(), true, 0)));
    assert_eq!(continued("One", 3), None);
}

#[test]
fn a_manuscript_in_latex_is_kept_and_cut_as_one() {
    let mut store = crate::store::Store::in_memory(std::path::Path::new(".")).unwrap();
    let made = store.create_piece("T", "en").unwrap();
    store.set_manuscript_format(&made.id, Format::Tex).unwrap();
    store.set_manuscript_preamble(&made.id, "\\newcommand{\\x}{y}").unwrap();
    let section = made.sections[0].id.clone();
    let body = "Before.\n\n\\section{Methods}\n\nAfter \\citep{A}.";
    store.save_section_body(&section, body).unwrap();
    let kept = store.manuscript(&made.id).unwrap().unwrap();
    assert_eq!((kept.format, kept.preamble.as_str(), kept.sections[0].format), (Format::Tex, "\\newcommand{\\x}{y}", Format::Tex));
    // Written in, it keeps what it is written in.
    assert!(store.set_manuscript_format(&made.id, Format::Markdown).is_err());
    let at = body.find("\\section").unwrap();
    let cut = store.split_section(&section, at..at + "\\section{Methods}".len(), manuscript::Cut::Subheading).unwrap();
    assert_eq!((cut.name.as_str(), cut.kind.as_str(), cut.level, cut.body.as_str()), ("Methods", "methods", 2, "After \\citep{A}."));
    let merged = store.merge_section(&cut.id).unwrap();
    assert_eq!(merged.section.body, "Before.\n\n\\subsection{Methods}\n\nAfter \\citep{A}.");
}

#[test]
fn what_is_put_in_is_latex() {
    assert_eq!(commanded("A [@Zhang2024, p. 5] b [@Li2019; @Wang2020] and Li [-@Li2019] \\citep{Old}."), "A \\citep[p.~5]{Zhang2024} b \\citep{Li2019,Wang2020} and Li \\citeyearpar{Li2019} \\citep{Old}.");
    for kind in [manuscript::Starter::Plain, manuscript::Starter::Grouped, manuscript::Starter::Titled] { for language in ["zh", "en"] {
        let table = starter(kind, language);
        assert!(table.starts_with("\\begin{table}") && table.contains("\\label{tab:}") && !table.contains("ensuremath"), "{table}");
        assert_eq!(table.contains("\\multicolumn"), kind != manuscript::Starter::Plain);
    } }
}

#[test]
fn the_assistant_is_told_it_is_latex_and_nothing_else_changes() {
    use crate::compose::{Asked, note};
    let mut made = manuscript("en", "\\newcommand{\\x}{y}", &[("Results", 1, "A \\textbf{b} c.")]);
    let say = |made: &Manuscript| note(&Asked { manuscript: made, showing: "", quoted: false, beside: None });
    let told = say(&made);
    assert!(told.contains("\\citep{Key}") && told.contains("\\% \\& \\_ \\#") && told.contains("\\newcommand{\\x}{y}") && told.contains("3 词") && !told.contains("| 组别 |") && told.contains("- 只做用户要求的范围"), "{told}");
    made.format = Format::Markdown;
    assert!(say(&made).contains("| 组别 |") && !say(&made).contains("LaTeX"));
}

#[test]
fn a_manuscript_in_latex_goes_into_the_other_files_as_words() {
    let made = manuscript("en", "", &[("Results", 1, "Roots \\textbf{grow} \\citep{A2024}.\n\n\\subsection{Soil}\n50\\% loam.")]);
    assert_eq!(manuscript::markdown(&made), "# 未命名稿件\n\n## Results\n\nRoots **grow** [@A2024].\n\n### Soil\n\n50% loam.\n");
    assert_eq!(manuscript::plain_sections(&made).trim(), "Results\n\nRoots grow [@A2024].\n\nSoil\n\n50% loam.");
}

#[test]
fn a_figure_put_in_has_a_label_a_person_can_type() {
    let label = |caption: &str, address: &str| super::figure(caption, address).split("\\label{").nth(1).unwrap().split('}').next().unwrap().to_string();
    assert_eq!(label("Number of cells in each cluster.", "figures/G-1-0232771e0f0811be.jpg"), "fig:number-of-cells");
    assert_eq!(label("各群的细胞数 A B C", "figures/G-1-0232771e0f0811be.jpg"), "fig:0811be");
    assert_eq!(label("", "figures/a.png"), "fig:a");
}

#[test]
fn a_file_is_taken_apart_as_its_class_has_it() {
    use super::file::{Cut, take};
    let none = std::path::Path::new("/nowhere");
    let taken = |text: &str| take(text.as_bytes(), none);
    let shape = |text: &str| taken(text).text.into_iter().map(|piece| match piece { Cut::Heading { level, name } => format!("{level} {name}"), Cut::Text(text) => text }).filter(|text| !text.is_empty()).collect::<Vec<_>>();
    // Elsevier's front matter, Springer's command, MDPI's abstract before the text.
    let elsevier = taken("\\documentclass{elsarticle}\n\\begin{document}\n\\begin{frontmatter}\n\\title{T}\n\\author[a]{A}\n\\begin{abstract}\nOne\ntwo.\n\\end{abstract}\n\\begin{keyword}x\\end{keyword}\n\\end{frontmatter}\n\\linenumbers\n\\section{Intro}\nText.\n\\end{document}\nleft");
    assert_eq!((elsevier.title.as_str(), elsevier.summary.as_deref()), ("T", Some("One two.")));
    assert!(elsevier.file.preamble.ends_with("\\begin{abstract}\n\\end{abstract}\n\\begin{keyword}x\\end{keyword}\n\\end{frontmatter}\n\\linenumbers"), "{}", elsevier.file.preamble);
    let springer = taken("\\documentclass[sn-nature]{sn-jnl}\n\\begin{document}\n\\title[Short]{Long \\textit{Oryza}}\n\\author*[1]{\\fnm{A}}\\email{a@b.c}\n\\affil*[1]{\\orgname{X}}\n\\abstract{\\textbf{Aim:} it.}\n\\keywords{a, b}\n\\maketitle\nNo heading here.\n\\section{Results}\nx\n\\end{document}");
    assert_eq!((springer.title.as_str(), springer.summary.as_deref()), ("Long Oryza", Some("\\textbf{Aim:} it.")));
    assert!(springer.file.preamble.contains("\\abstract{}") && springer.file.preamble.ends_with("\\maketitle"));
    assert_eq!(shape("\\begin{document}\\maketitle\nNo heading here.\n\\section{Results}\nx\n\\end{document}"), ["No heading here.", "1 Results", "x"]);
    let mdpi = taken("\\documentclass{mdpi}\n\\renewcommand{\\abstract}{x}\n\\Title{M}\n\\abstract{Said.}\n\\begin{document}\n\\section{A}\nx\n\\end{document}");
    assert_eq!((mdpi.title.as_str(), mdpi.summary.as_deref()), ("M", Some("Said.")));
    // Headings of a comment or a listing are none; a starred one among numbered ones stays where it is, and all starred are cut.
    assert_eq!(shape("% \\section{Old}\n\\section{A \\& B}\nx\n\\begin{verbatim}\n\\section{no}\n\\end{verbatim}\n\\section*{Aside}\ny\n\\subsection{C $\\alpha$}\nz\n\\section*{Acknowledgements}\nThanks."), ["1 A & B", "% \\section{Old}\nx\n\\begin{verbatim}\n\\section{no}\n\\end{verbatim}\n\\section*{Aside}\ny", "2 C $\\alpha$", "z", "1 Acknowledgements", "Thanks."]);
    let bare = taken("\\documentclass{article}\\begin{document}\\section*{A}x\\section*{B}y\\end{document}");
    assert!(bare.file.preamble.contains("\\setcounter{secnumdepth}{0}") && bare.text.iter().filter(|piece| matches!(piece, Cut::Heading { .. })).count() == 2);
    // A piece of a document has no preamble of its own; what it puts in and is not there is said.
    let piece = taken("\\section{A}\n\\input{gone}\n\\cite{x}");
    assert_eq!((piece.file.preamble.as_str(), piece.file.missing, piece.file.unknown), ("", vec!["gone".to_string()], vec!["x".to_string()]));
    // biblatex reads the library's list; an old Chinese file is read as what it is.
    let latex = taken("\\documentclass{article}\\usepackage[style=authoryear]{biblatex}\\addbibresource{a.bib}\\begin{document}\\section{A}x\\printbibliography[title=R]\\end{document}");
    assert!(latex.file.preamble.contains("\\addbibresource{references.bib}") && !latex.file.preamble.contains("{a.bib}") && latex.file.authors);
    // What a manuscript in Chinese is exported with (`latex::project`) is read back as it cites.
    let chinese = |style: &str| taken(&format!("\\documentclass{{ctexart}}\\usepackage{{gbt7714}}\\bibliographystyle{{{style}}}\\begin{{document}}\\section{{A}}x\\end{{document}}")).file.authors;
    assert!(chinese("gbt7714-author-year") && !chinese("gbt7714-numerical"));
    let (gbk, ..) = encoding_rs::GBK.encode("\\section{引言}根向下生长，\n吸收水分。");
    let old = take(&gbk, none);
    assert!(matches!(&old.text[1..], [Cut::Heading { name, .. }, Cut::Text(text)] if name == "引言" && text == "根向下生长，吸收水分。"));
    assert!(matches!(&take(b"Caf\xe9 M\xfcller", none).text[..], [Cut::Text(text)] if text == "Caf\u{e9} M\u{fc}ller"));
}

#[test]
fn lines_of_a_paragraph_are_one_and_what_is_set_by_lines_stays() {
    use super::file::unwrapped;
    assert_eq!(unwrapped("One\n  goes on\n\n\n\nNew % note\nnot joined\n\\label{a}\nafter \\emph{it}\n\\textbf{too}."), "One goes on\n\nNew % note\nnot joined\n\\label{a}\nafter \\emph{it} \\textbf{too}.");
    assert_eq!(unwrapped("根向下，\n吸水。\n“深”根\nWOX5\n물을\n찾는다"), "根向下，吸水。“深”根 WOX5 물을 찾는다");
    assert_eq!(unwrapped("He said “no”\n“yes”"), "He said “no” “yes”");
    let set = "Here\n\\begin{align}\n  a &= b \\\\\n  c &= d\n\\end{align}\nthen\n\\[\n  x\n\\]\n$$\ny\n$$\nend";
    assert_eq!(unwrapped(set), set);
    assert_eq!(unwrapped("\\begin{itemize}\n\\tightlist\n\\item\n  One thing\n  or two\n\\item Next\n\\end{itemize}"), "\\begin{itemize}\n\\tightlist\n\\item One thing or two\n\\item Next\n\\end{itemize}");
}
