//! What the commands of LaTeX that stand for letters and signs say: `\alpha` in words, `\ss`, `\'e`, `\ce{H2O}`,
//! `\SI{5}{\micro\metre}`; and which commands say nothing at all.

use unicode_normalization::UnicodeNormalization;

/// The sign a command of letters stands for in words.
pub fn named(name: &str) -> Option<&'static str> {
    Some(match name {
        "ldots" | "dots" | "textellipsis" => "…", "textendash" => "–", "textemdash" => "—", "textasciitilde" => "~", "textasciicircum" => "^", "textbackslash" => "\\", "textless" => "<", "textgreater" => ">", "textbar" => "|",
        "textquotedbl" => "\"", "textasciigrave" => "`", "textquotesingle" => "'", "textquoteleft" => "‘", "textquoteright" => "’", "textquotedblleft" => "“", "textquotedblright" => "”", "quotedblbase" => "„", "guillemotleft" => "«", "guillemotright" => "»",
        "ss" => "ß", "o" => "ø", "O" => "Ø", "l" => "ł", "L" => "Ł", "ae" => "æ", "AE" => "Æ", "oe" => "œ", "OE" => "Œ", "aa" => "å", "AA" => "Å", "i" => "ı", "j" => "ȷ", "dh" => "ð", "th" => "þ", "ng" => "ŋ",
        "S" | "textsection" => "§", "P" | "textparagraph" => "¶", "dag" | "textdagger" => "†", "ddag" | "textdaggerdbl" => "‡", "copyright" | "textcopyright" => "©", "textregistered" => "®", "texttrademark" => "™", "pounds" | "textsterling" => "£", "texteuro" | "euro" => "€", "textyen" => "¥",
        "textdegree" | "degree" => "°", "celsius" | "textcelsius" => "°C", "textmu" | "micro" | "textmugreek" => "µ", "textpm" => "±", "texttimes" => "×", "textdiv" => "÷", "textminus" => "−", "textperiodcentered" => "·", "textbullet" => "•", "textperthousand" | "perthousand" => "‰", "textohm" | "ohm" => "Ω",
        "textonehalf" => "½", "textonequarter" => "¼", "textthreequarters" => "¾", "textsubscriptone" => "₁", "textonesuperior" => "¹", "texttwosuperior" => "²", "textthreesuperior" => "³", "textrightarrow" => "→", "textleftarrow" => "←", "textuparrow" => "↑", "textdownarrow" => "↓",
        "LaTeX" => "LaTeX", "TeX" => "TeX", "LaTeXe" => "LaTeX2ε", "XeLaTeX" => "XeLaTeX", "BibTeX" => "BibTeX", "today" => "", "checkmark" => "✓", "slash" => "/", "lbrack" => "[", "rbrack" => "]", "textunderscore" => "_", "textbraceleft" => "{", "textbraceright" => "}", "eg" => "e.g.", "ie" => "i.e.",
        "textalpha" => "α", "textbeta" => "β", "textgamma" => "γ", "textdelta" => "δ", "textkappa" => "κ", "textlambda" => "λ", "textomega" => "ω",
        _ => return None,
    })
}

/// The mark an accent command puts on the letter after it.
pub fn accent(name: &str) -> Option<char> {
    Some(match name {
        "`" => '\u{300}', "'" => '\u{301}', "^" => '\u{302}', "~" => '\u{303}', "=" => '\u{304}', "u" => '\u{306}', "." => '\u{307}', "\"" => '\u{308}', "r" => '\u{30a}', "H" => '\u{30b}', "v" => '\u{30c}', "d" => '\u{323}', "c" => '\u{327}', "k" => '\u{328}', "b" => '\u{331}',
        _ => return None,
    })
}

/// A letter with an accent on it, in one character where there is one.
pub fn accented(letter: &str, accent: char) -> String {
    let letter = match letter.trim() { "\\i" => "i", "\\j" => "j", other => other };
    let mut chars = letter.chars();
    let Some(first) = chars.next() else { return String::new() };
    [first, accent].into_iter().nfc().chain(chars).collect()
}

/// The commands that set something and say nothing, by how many arguments they take.
pub fn silent(name: &str) -> Option<usize> {
    Some(match name {
        "centering" | "raggedright" | "raggedleft" | "noindent" | "indent" | "clearpage" | "cleardoublepage" | "newpage" | "pagebreak" | "nopagebreak" | "linenumbers" | "nolinenumbers" | "maketitle" | "tableofcontents" | "listoffigures" | "listoftables" | "appendix" | "onecolumn" | "twocolumn" | "balance" | "FloatBarrier" | "sloppy" | "fussy"
        | "tiny" | "scriptsize" | "footnotesize" | "small" | "normalsize" | "large" | "Large" | "LARGE" | "huge" | "Huge" | "normalfont" | "rmfamily" | "sffamily" | "mdseries" | "upshape" | "scshape" | "rm" | "sf" | "sc" | "boldmath" | "bigskip" | "medskip" | "smallskip" | "vfill" | "hline" | "toprule" | "midrule" | "bottomrule" | "addlinespace"
        | "footnotemark" | "protect" | "relax" | "singlespacing" | "onehalfspacing" | "doublespacing" | "printbibliography" | "qed" | "qedhere" | "left" | "right" | "frontmatter" | "mainmatter" | "backmatter" | "allowbreak" | "null" | "strut" | "hfil" | "dotfill" | "hrulefill" | "ignorespaces" | "par*" => 0,
        "vspace" | "vskip" | "pagestyle" | "thispagestyle" | "pagenumbering" | "bibliography" | "bibliographystyle" | "addbibresource" | "citestyle" | "input" | "include" | "usepackage" | "documentclass" | "phantom" | "hphantom" | "vphantom" | "index" | "glossary" | "hyphenation" | "graphicspath" | "newcounter" | "stepcounter" | "refstepcounter" | "bibitem"
        | "stretch" | "enlargethispage" | "pdfbookmark" | "phantomsection" | "cmidrule" | "cline" | "theoremstyle" | "FloatPlacement" | "lstset" | "captionsetup" | "sisetup" | "hypersetup" | "geometry" | "linespread" | "allowdisplaybreaks" => 1,
        "setlength" | "addtolength" | "setcounter" | "addtocounter" | "addcontentsline*" | "rule" | "definecolor*" | "numberwithin" | "fontsize" | "raisebox*" => 2,
        "addcontentsline" | "definecolor" | "markboth*" => 3,
        _ => return None,
    })
}

/// A chemical formula of mhchem in the Markdown the app draws: `H2O` with its 2 lowered, `Ca^2+` with its charge raised.
pub fn chemistry(said: &str) -> String {
    let chars: Vec<char> = said.replace("<=>", "⇌").replace("->", "→").replace("<-", "←").chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let run = |from: usize, fits: &dyn Fn(char) -> bool| chars[from..].iter().take_while(|c| fits(**c)).collect::<String>();
    while i < chars.len() {
        let (c, before) = (chars[i], i.checked_sub(1).map(|n| chars[n]));
        let held = before.is_some_and(|b| b.is_alphabetic() || b == ')' || b == ']' || b == '}');
        if c == '^' || c == '_' {
            let braced = chars.get(i + 1) == Some(&'{');
            let words = if braced { run(i + 2, &|c| c != '}') } else { run(i + 1, &|c| c.is_ascii_digit() || c == '+' || c == '-') };
            i += 1 + words.chars().count() + if braced { 2 } else { 0 };
            let words = words.replace('-', "−");
            if !words.is_empty() { if c == '^' { out.push_str(&format!("^{words}^")) } else { out.push_str(&markdown_low(&words, &out)) } }
        } else if c.is_ascii_digit() && held {
            let words = run(i, &|c| c.is_ascii_digit());
            i += words.len();
            let low = markdown_low(&words, &out);
            out.push_str(&low);
        } else if matches!(c, '+' | '-') && before.is_some_and(|b| b.is_alphanumeric() || b == ')' || b == ']') && chars.get(i + 1).is_none_or(|c| c.is_whitespace()) {
            // The charge at the end of an ion.
            out.push_str(if c == '+' { "^+^" } else { "^−^" });
            i += 1;
        } else {
            if !matches!(c, '{' | '}' | '$') { out.push(c) }
            i += 1;
        }
    }
    out
}

fn markdown_low(words: &str, before: &str) -> String {
    if before.ends_with(|c: char| c.is_alphabetic() || ")]*}^".contains(c)) && words.len() <= 12 { format!("~{words}~") } else { crate::markdown::lowered(words).unwrap_or_else(|| words.to_string()) }
}

const UNITS: &[(&str, &str)] = &[
    ("metre", "m"), ("meter", "m"), ("gram", "g"), ("kilogram", "kg"), ("second", "s"), ("ampere", "A"), ("kelvin", "K"), ("mole", "mol"), ("candela", "cd"), ("litre", "L"), ("liter", "L"), ("minute", "min"), ("hour", "h"), ("day", "d"), ("percent", "%"),
    ("celsius", "°C"), ("degreeCelsius", "°C"), ("degree", "°"), ("arcminute", "′"), ("arcsecond", "″"), ("hertz", "Hz"), ("newton", "N"), ("pascal", "Pa"), ("joule", "J"), ("watt", "W"), ("coulomb", "C"), ("volt", "V"), ("ohm", "Ω"), ("farad", "F"), ("tesla", "T"), ("siemens", "S"), ("lumen", "lm"), ("lux", "lx"), ("becquerel", "Bq"), ("gray", "Gy"), ("sievert", "Sv"), ("katal", "kat"),
    ("bar", "bar"), ("dalton", "Da"), ("electronvolt", "eV"), ("angstrom", "Å"), ("tonne", "t"), ("hectare", "ha"), ("decibel", "dB"), ("molar", "M"), ("Molar", "M"), ("bp", "bp"), ("byte", "B"), ("radian", "rad"), ("steradian", "sr"), ("weber", "Wb"), ("henry", "H"),
    ("pico", "p"), ("nano", "n"), ("micro", "µ"), ("milli", "m"), ("centi", "c"), ("deci", "d"), ("kilo", "k"), ("mega", "M"), ("giga", "G"), ("tera", "T"), ("femto", "f"), ("hecto", "h"),
    ("um", "µm"), ("nm", "nm"), ("mm", "mm"), ("cm", "cm"), ("km", "km"), ("m", "m"), ("ug", "µg"), ("mg", "mg"), ("ng", "ng"), ("kg", "kg"), ("g", "g"), ("ul", "µL"), ("uL", "µL"), ("ml", "mL"), ("mL", "mL"), ("l", "L"), ("L", "L"), ("s", "s"), ("ms", "ms"), ("us", "µs"), ("h", "h"), ("min", "min"), ("K", "K"), ("kDa", "kDa"), ("Hz", "Hz"), ("kHz", "kHz"), ("MHz", "MHz"), ("GHz", "GHz"), ("V", "V"), ("mV", "mV"), ("W", "W"), ("J", "J"), ("kJ", "kJ"), ("Pa", "Pa"), ("kPa", "kPa"), ("MPa", "MPa"), ("mol", "mol"), ("mmol", "mmol"), ("umol", "µmol"), ("nmol", "nmol"),
];
const PREFIXES: [&str; 12] = ["pico", "nano", "micro", "milli", "centi", "deci", "kilo", "mega", "giga", "tera", "femto", "hecto"];

/// A unit of siunitx as it prints: `\micro\metre\per\second` is `µm s⁻¹`.
fn unit(said: &str) -> String {
    let mut out: Vec<String> = vec![];
    let mut rest = said.trim();
    let (mut per, mut joined, mut power) = (false, false, 1);
    while !rest.is_empty() {
        if let Some((name, end)) = super::scan::command(rest, 0) {
            rest = rest[end..].trim_start();
            match name {
                "per" => per = true,
                "square" => power = 2,
                "cubic" => power = 3,
                "squared" | "cubed" => if let Some(last) = out.last_mut() { last.push(if name == "squared" { '²' } else { '³' }) },
                "," | " " | ";" | "cdot" => {}
                name => {
                    let sign = UNITS.iter().find(|(known, _)| *known == name).map_or(name, |(_, sign)| sign);
                    let raise = match (per, power) { (false, 1) => "", (false, 2) => "²", (false, _) => "³", (true, 1) => "⁻¹", (true, 2) => "⁻²", (true, _) => "⁻³" };
                    if joined { if let Some(last) = out.last_mut() { last.push_str(sign) } } else { out.push(sign.to_string()) }
                    joined = PREFIXES.contains(&name);
                    if !joined {
                        if let Some(last) = out.last_mut() { last.push_str(raise) }
                        (per, power) = (false, 1);
                    }
                }
            }
            continue;
        }
        // Written by hand: `m.s^{-1}`, `\%` went above.
        let to = rest.find('\\').filter(|at| *at > 0).unwrap_or(rest.len());
        let mut words = String::new();
        let mut raised = false;
        for c in rest[..to].chars() {
            match c {
                '^' => raised = true,
                '{' | '$' => {}
                '}' => raised = false,
                '.' | '~' => { raised = false; words.push(' ') }
                c if raised && (c.is_ascii_digit() || c == '-' || c == '+') => words.push(crate::markdown::raised_char(c).unwrap_or(c)),
                c => { raised = false; words.push(c) }
            }
        }
        out.push(words.trim().to_string());
        rest = &rest[to..];
    }
    out.join(" ")
}

/// A number as siunitx prints it: `2.5e-3` is `2.5 × 10⁻³`.
fn number(said: &str) -> String {
    let said = said.trim().replace("+-", " ± ").replace("\\pm", " ± ");
    match said.split_once(['e', 'E']) {
        Some((head, power)) if power.trim_start_matches(['-', '+']).chars().all(|c| c.is_ascii_digit()) && !power.is_empty() => {
            let power: String = power.trim_start_matches('+').chars().map(|c| crate::markdown::raised_char(c).unwrap_or(c)).collect();
            if head.is_empty() { format!("10{power}") } else { format!("{head} × 10{power}") }
        }
        _ => said.split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

/// What a command of siunitx says.
pub fn quantity(name: &str, args: &[String]) -> String {
    let arg = |n: usize| args.get(n).map_or("", String::as_str);
    let with = |number: String, said: &str| {
        let unit = unit(said);
        // A degree of an angle stands against its number.
        format!("{number}{}{unit}", if unit.is_empty() || unit == "°" { "" } else { " " })
    };
    match name {
        "SI" | "qty" => with(number(arg(0)), arg(1)),
        "si" | "unit" => unit(arg(0)),
        "ang" => format!("{}°", arg(0).trim_end_matches(';')),
        "SIrange" | "qtyrange" => format!("{}–{}", number(arg(0)), with(number(arg(1)), arg(2))),
        "numrange" => format!("{}–{}", number(arg(0)), number(arg(1))),
        _ => number(arg(0)),
    }
}
