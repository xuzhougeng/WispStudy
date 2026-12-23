//! A PDF written with the translations the reader has kept (对照译文, 保存译文). Its paragraphs are not those of
//! `passages`: a table's cells are not parted, one broken over a column is two, and the text is without signs. They are
//! what `pdftext::page_paragraphs` makes of a page's marks, so they are made here once more of the same marks, each with
//! the glyphs it stands in; one that does not come out the same, words and place, is not guessed at and stays.
//!
//! A translation knows nothing of what stood raised, slanted or as a formula: the reader sends plain words, and leaves
//! raised numbers out. Where the translation has such a word as the original has it, it is set as the original sets it
//! (`dressed`).

use super::*;
use crate::inplace::Kept;

/// A paragraph of a page as the reader has it, with what it is made of here. `apart`: its words stand where they stand
/// for a reason, the cells of a table or the labels of a figure. `whole`: all of it is the page's own.
struct Own { found: Found, apart: bool, whole: bool }

pub(in crate::inplace) fn write<'a>(data: Vec<u8>, passages: &[translation::Passage], said: &dyn Fn(usize) -> Option<&'a str>, both: bool, ground: Ground) -> Result<Kept> {
    let said: Vec<Option<&str>> = (0..passages.len()).map(|at| said(at).map(str::trim).filter(|said| !said.is_empty())).collect();
    let (doc, pages) = opened(data)?;
    let mut own: Vec<Vec<Own>> = pages.iter().enumerate().map(|(at, page)| paragraphs(at, page)).collect();
    let mut out = Kept::default();
    let (mut set, mut done) = (vec![], vec![]);
    for (nth, (wanted, said)) in passages.iter().zip(&said).enumerate() {
        let Some(said) = *said else { out.left += 1; continue };
        // What says the same in both languages (a name, an address) stays as it is set.
        if same(said, &wanted.text) { continue }
        let here = own.get_mut(wanted.page.wrapping_sub(1)).and_then(|own| {
            let at = own.iter().position(|one| one.found.paragraph.text.trim() == wanted.text && one.found.paragraph.rect.iter().zip(wanted.rect).all(|(a, b)| (a - b).abs() < 0.5))?;
            Some(own.swap_remove(at))
        });
        let Some(one) = here.filter(|one| one.whole && !one.apart) else { out.unplaced.push(nth); continue };
        let passage = passage(&pages, &one.found, wanted.heading, false);
        done.push(Put { passage: set.len(), said: said.to_string(), text: dressed(&pages, &passage, said) });
        set.push(passage);
    }
    if out.left == passages.len() { bail!("这篇还没有译好的段落，没有可保存的译文。") }
    if done.is_empty() { bail!("译好的段落在这个 PDF 的页面上都找不到原来的位置，写不成保留版式的 PDF。") }
    let text: String = done.iter().flat_map(|put| [put.said.as_str(), "\n"]).collect();
    let to = crate::glossary::text_language(&text, "en");
    out.written = File { doc, pages, passages: set }.set(done, both, to, ground)?;
    Ok(out)
}

/// The paragraphs of a page as `pdftext::page_paragraphs` gives them, each with the glyphs of its lines.
fn paragraphs(at: usize, page: &Page) -> Vec<Own> {
    // The glyphs the marks are of: both are read in the order the page draws them, a mark standing on the page (an
    // annotation) having none here.
    let mut next = 0;
    let glyphs: Vec<Option<usize>> = page.marks.iter().map(|mark| {
        while page.glyphs.get(next).is_some_and(|glyph| glyph.text.is_none() || !glyph.upright) { next += 1 }
        let glyph = page.glyphs.get(next).filter(|glyph| (glyph.x0 - mark.x0).abs() < 0.1 && (glyph.y - mark.y).abs() < 0.1 && glyph.text.as_deref() == Some(&mark.text));
        glyph.map(|_| { next += 1; next - 1 })
    }).collect();
    let numbers = pdftext::line_numbers(&page.marks);
    let numbered: HashSet<usize> = glyphs.iter().zip(&numbers).filter(|(_, number)| **number).filter_map(|(glyph, _)| *glyph).collect();
    let (marks, glyphs): (Vec<Mark>, Vec<Option<usize>>) = page.marks.iter().cloned().zip(glyphs).zip(&numbers).filter(|(_, number)| !**number).map(|(pair, _)| pair).unzip();
    let walls = walls(page);
    let figures = figures(page, &marks);
    let shown = |glyph: &usize| { let glyph = &page.glyphs[*glyph]; glyph.upright && glyph.text.as_ref().is_none_or(|text| !text.trim().is_empty()) };
    let untold = |glyph: usize| page.glyphs.get(glyph).is_some_and(|glyph| glyph.upright && glyph.text.is_none());
    pdftext::paragraphs_of(&marks, None).into_iter().map(|(paragraph, lines)| {
        let (mut gaps, mut whole) = (0, true);
        let lines: Vec<Vec<usize>> = lines.into_iter().filter_map(|line| {
            let words: Vec<usize> = line.filter(|at| !marks[*at].text.trim().is_empty()).collect();
            // Behind a bullet or a number there is a gap too.
            gaps += words.windows(2).enumerate().filter(|(nth, two)| *nth >= 3 && parted(&walls, &marks[two[0]], &marks[two[1]])).count();
            whole &= words.iter().all(|at| glyphs[*at].is_some());
            let (mut first, mut last) = (words.iter().find_map(|at| glyphs[*at])?, words.iter().rev().find_map(|at| glyphs[*at])?);
            // Letters whose font does not say what they are go with the words they stand among.
            let along = |a: usize, b: usize| !pdftext::starts_line(&mark(&page.glyphs[a]), &mark(&page.glyphs[b]));
            while first > 0 && untold(first - 1) && along(first - 1, first) { first -= 1 }
            while untold(last + 1) && along(last, last + 1) { last += 1 }
            Some((first..=last).filter(shown).filter(|at| !numbered.contains(at)).collect())
        }).collect();
        let table = gaps >= 2 && gaps * 3 >= lines.len();
        let labels = names(&paragraph.text, lines.len()) && inside(&figures, paragraph.rect);
        Own { apart: table || labels, whole: whole && !lines.is_empty(), found: Found { page: at, paragraph, lines } }
    }).collect()
}

/// Whether what stands in a figure names something in it: a line by itself (at a bar, over a panel), or names one under
/// another, running text having more than two words to a line. The reader has only the longer ones of a figure's words
/// as paragraphs: with those set, one figure would speak two languages.
fn names(text: &str, lines: usize) -> bool {
    lines < 2 || text.split_whitespace().count() + text.chars().filter(|c| structure::is_cjk(*c)).count() / 3 < lines * 3
}

/// A bit of the original: as the reader sent it, and as it is set.
struct Bit { plain: String, set: String, special: bool }

/// Dashes that are one another's to a reader, and to a model writing a number again.
fn dash(c: char) -> char { if matches!(c, '−' | '–' | '‐' | '‑' | '⁻') { '-' } else { c } }

fn level(text: &str) -> Vec<char> { text.chars().map(dash).collect() }

/// A translation of plain words as it is set (`run`): what it has word for word of the original's raised and lowered
/// letters, its formulas and its slanted names is set as they are. A word the original sets two ways, or that stands
/// more often in the translation, says nothing of which is meant and stays plain.
fn dressed(pages: &[Page], passage: &Passage, said: &str) -> String {
    let nodes = nodes(pages, &passage.parts, &mut vec![]);
    let bits = bits(pages, passage, &nodes);
    // Words with what is special in them, and those without, by what the reader sent of them.
    let mut words: HashMap<Vec<char>, Vec<(String, bool)>> = HashMap::new();
    let mut open: Vec<&Bit> = vec![];
    for at in 0..=bits.len() {
        let holds = |at: usize| bits.get(at).is_some_and(|bit| bit.special || bit.plain.chars().all(|c| c.is_alphanumeric() && !structure::is_cjk(c)));
        if holds(at) { open.push(&bits[at]); continue }
        if open.is_empty() { continue }
        let word: String = open.iter().map(|bit| bit.plain.as_str()).collect();
        words.entry(level(&word)).or_default().push((open.iter().map(|bit| bit.set.as_str()).collect(), open.iter().any(|bit| bit.special)));
        open.clear();
    }
    let said: Vec<char> = said.chars().filter(|c| !c.is_control() || c.is_whitespace()).collect();
    let flat: Vec<char> = said.iter().map(|c| dash(*c)).collect();
    let mut set: Vec<Option<String>> = said.iter().map(|c| Some(c.to_string())).collect();
    let mut words: Vec<(Vec<char>, Vec<(String, bool)>)> = words.into_iter().filter(|(word, ways)| word.len() >= 2 && ways[0].1 && ways.iter().all(|way| way.0 == ways[0].0)).collect();
    words.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    for (word, ways) in &words {
        let places: Vec<usize> = places(&flat, word).into_iter().filter(|at| (*at..at + word.len()).all(|at| set[at].as_ref().is_some_and(|set| set.chars().count() == 1))).collect();
        if places.len() > ways.len() { continue }
        for at in places {
            for one in &mut set[at..at + word.len()] { *one = None }
            set[at] = Some(ways[0].0.clone());
        }
    }
    let base = passage.line.base();
    let mut looks = vec![base; said.len()];
    let whole = level(&bits.iter().map(|bit| bit.plain.as_str()).collect::<String>());
    let mut slanted: HashMap<Vec<char>, (usize, usize)> = HashMap::new();
    for node in &nodes {
        let Node::Text(look, text) = node else { continue };
        let text = text.trim_matches(|c: char| !c.is_alphanumeric());
        if *look != base && text.chars().filter(|c| c.is_alphabetic()).count() >= 3 { slanted.entry(level(text)).or_insert((*look, 0)).1 += 1 }
    }
    for (text, (look, count)) in slanted {
        if places(&whole, &text).len() != count { continue }
        for at in places(&flat, &text) { looks[at..at + text.len()].fill(look) }
    }
    let mut out = String::new();
    let mut now = None;
    for (set, look) in set.iter().zip(looks) {
        let Some(set) = set else { continue };
        if now != Some(look) { out.push_str(&run(look, "")); now = Some(look) }
        out.push_str(set);
    }
    out
}

/// Where a word stands in a text, not as a part of a longer one (`10-` is not in `10-20`).
fn places(text: &[char], word: &[char]) -> Vec<usize> {
    let letter = |c: Option<&char>| c.is_some_and(|c| (c.is_alphanumeric() || script(*c).is_some()) && !structure::is_cjk(*c));
    let (mut out, mut at) = (vec![], 0);
    while !word.is_empty() && at + word.len() <= text.len() {
        let end = at + word.len();
        if text[at..end] == *word && !(letter(word.first()) && at > 0 && letter(text.get(at - 1))) && !letter(text.get(end)) {
            out.push(at);
            at = end;
        } else { at += 1 }
    }
    out
}

/// What the reader sent of letters set after one another, each with whether it stands raised: raised numbers that cite
/// are left out, by the rule of `pdftext::line_of`, which asks anew at every letter. So `10⁻⁴` was sent as `10⁻`.
fn sent(letters: &[(String, bool)], mut before: Option<char>) -> Vec<String> {
    let mut out = vec![];
    while out.len() < letters.len() {
        let at = out.len();
        let end = (at..letters.len()).find(|n| !letters[*n].1).unwrap_or(letters.len());
        let run: String = letters[at..end].iter().map(|(text, _)| text.as_str()).collect();
        let cites = run.chars().any(|c| c.is_ascii_digit()) && run.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '-' | '–' | ' '));
        if cites && before.is_none_or(|c| !c.is_ascii_digit()) { out.resize(end, String::new()); continue }
        before = letters[at].0.trim_end().chars().last().or(before);
        out.push(letters[at].0.clone());
    }
    out
}

/// The original's words letter by letter, what the reader sent of each beside how it is set.
fn bits(pages: &[Page], passage: &Passage, nodes: &[Node]) -> Vec<Bit> {
    let before = |out: &[Bit]| out.iter().rev().find_map(|bit| bit.plain.trim_end().chars().last());
    // Which sign a raised minus was, which the letters set small do not say.
    let minus = passage.parts.iter().any(|part| part.glyphs.iter().any(|at| pages[part.page].glyphs[*at].text.as_deref() == Some("−")));
    let mut out: Vec<Bit> = vec![];
    let mut things = passage.things.iter();
    for node in nodes {
        match node {
            Node::Text(_, text) => {
                let chars: Vec<char> = text.chars().collect();
                let raised = |c: Option<&char>| c.and_then(|c| script(*c)).is_some_and(|(_, rise)| rise > 0.);
                // A comma between raised numbers is raised.
                let up: Vec<bool> = chars.iter().enumerate().map(|(at, c)| raised(Some(c)) || (*c == ',' && at > 0 && raised(chars.get(at - 1)) && raised(chars.get(at + 1)))).collect();
                let letters: Vec<(String, bool)> = chars.iter().zip(&up).map(|(c, up)| (if *c == '⁻' && minus { '−' } else { script(*c).map_or(*c, |(c, _)| c) }.to_string(), *up)).collect();
                let plain = sent(&letters, before(&out));
                out.extend(chars.iter().zip(&up).zip(plain).map(|((c, up), plain)| Bit { plain, set: c.to_string(), special: *up || script(*c).is_some() }));
            }
            Node::Atom(atom) => {
                let Some(thing) = things.next() else { continue };
                let letters: Vec<(String, bool)> = thing.glyphs.iter().map(|at| &pages[thing.page].glyphs[*at]).map(|glyph| (glyph.text.clone().unwrap_or_default(), glyph.size < thing.size * 0.82 && glyph.y < thing.y - thing.size * 0.12)).collect();
                out.push(Bit { plain: sent(&letters, before(&out)).concat(), set: atom.raw.clone(), special: true });
            }
            Node::Wrap { .. } => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of 300 by 400 points; `content` is shown in Times (`/F`) and its italic (`/I`).
    fn sheet(content: &str) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages = doc.new_object_id();
        let mut font = |name: &str| doc.add_object(dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => name, "Encoding" => "WinAnsiEncoding"});
        let (plain, italic) = (font("Times-Roman"), font("Times-Italic"));
        let content = doc.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
        let page = doc.add_object(dictionary! {"Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), 300.into(), 400.into()], "Contents" => content, "Resources" => dictionary! {"Font" => dictionary! {"F" => plain, "I" => italic}}});
        doc.objects.insert(pages, dictionary! {"Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1}.into());
        let catalog = doc.add_object(dictionary! {"Type" => "Catalog", "Pages" => pages});
        doc.trailer.set("Root", catalog);
        let mut out = vec![];
        doc.save_to(&mut out).unwrap();
        out
    }

    fn line(x: f32, y: f32, size: f32, text: &str) -> String { format!("BT /F {size} Tf 1 0 0 1 {x} {y} Tm ({text}) Tj ET\n") }

    fn text() -> String {
        [
            line(40., 370., 14., "Methods"),
            line(40., 340., 10., "Roots of the plants were grown in soil for ten"), line(40., 328., 10., "days and measured by hand in the field."),
            line(40., 300., 10., "y = ax + b"),
            line(40., 270., 10., "Seeds were kept in the dark for a week and"), line(40., 258., 10., "then sown in pots under white light."),
            line(145., 20., 9., "12"),
        ].concat()
    }

    fn read_as_the_reader(data: &[u8]) -> Vec<translation::Passage> { translation::passages(&pdftext::file_marks(data.to_vec()).unwrap()) }

    fn write<'a>(data: Vec<u8>, passages: &[translation::Passage], both: bool, said: &dyn Fn(usize) -> Option<&'a str>) -> Option<Result<Kept>> {
        // A machine without a font of the language has nothing to set it in.
        Fonts::new("de").ready("de").then(|| super::write(data, passages, said, both, &|_, _| None))
    }

    #[test]
    fn what_is_kept_goes_where_the_reader_shows_it_and_the_rest_stays() {
        let data = sheet(&text());
        let passages = read_as_the_reader(&data);
        assert_eq!(passages.iter().map(|one| &one.text[..5]).collect::<Vec<_>>(), ["Metho", "Roots", "Seeds"]);
        let said = [Some("Verfahren"), Some("Wurzeln wuchsen zehn Tage in Erde."), None];
        let Some(kept) = write(data.clone(), &passages, false, &|at| said[at]) else { return };
        let kept = kept.unwrap();
        assert_eq!((kept.left, kept.unplaced, kept.written.covered), (1, vec![], 0));
        let shown = pdftext::pages(kept.written.bytes.clone()).unwrap().remove(0);
        for there in ["Verfahren", "Wurzeln wuchsen zehn Tage in Erde.", "Seeds were kept", "y = ax + b", "12"] { assert!(shown.contains(there), "{there}: {shown}") }
        assert!(!shown.contains("Roots") && !shown.contains("Methods"), "{shown}");
        let place = |letter: &str| { let (_, pages) = opened(kept.written.bytes.clone()).unwrap(); let glyph = pages[0].glyphs.iter().find(|glyph| glyph.text.as_deref() == Some(letter)).unwrap().clone(); (glyph.x0, glyph.y) };
        assert!((place("V").0 - 40.).abs() < 1. && (place("V").1 - 30.).abs() < 1. && (place("W").1 - 60.).abs() < 1.);
        // Beside the original, on a page twice as wide.
        let kept = write(data, &passages, true, &|at| said[at]).unwrap().unwrap();
        let (_, pages) = opened(kept.written.bytes).unwrap();
        let find = |letter: &str| pages[0].glyphs.iter().filter(|glyph| glyph.text.as_deref() == Some(letter)).map(|glyph| glyph.x0.round()).collect::<Vec<_>>();
        assert_eq!((pages[0].size.0, find("M"), find("V"), find("S")), (600., vec![40.], vec![340.], vec![40., 340.]));
    }

    #[test]
    fn a_paragraph_that_is_not_the_same_on_the_page_is_not_guessed_at() {
        let data = sheet(&text());
        let mut passages = read_as_the_reader(&data);
        passages[0].rect[1] += 20.;
        passages[1].text.push('x');
        let Some(kept) = write(data.clone(), &passages, false, &|_| Some("Etwas anderes")) else { return };
        let kept = kept.unwrap();
        let shown = pdftext::pages(kept.written.bytes).unwrap().remove(0);
        assert_eq!((kept.left, kept.unplaced), (0, vec![0, 1]));
        assert!(shown.contains("Methods") && shown.contains("Roots of the plants") && !shown.contains("Seeds"), "{shown}");
        // Nothing said, or nothing with a place: no file.
        assert!(write(data.clone(), &passages, false, &|_| None).unwrap().is_err());
        assert!(write(data, &passages[..2], false, &|_| Some("Etwas anderes")).unwrap().is_err());
    }

    #[test]
    fn the_rows_of_a_table_stay() {
        let row = |y: f32, cells: [&str; 3]| cells.iter().zip([40., 120., 200.]).map(|(cell, x)| line(x, y, 10., cell)).collect::<String>();
        let table = [row(200., ["Plant height", "Control group", "Drought group"]), row(188., ["Root length", "twelve weeks", "seven weeks"]), row(176., ["Leaf area", "eleven weeks", "three weeks"])].concat();
        let data = sheet(&(text() + &table));
        let passages = read_as_the_reader(&data);
        assert!(passages.iter().any(|one| one.text.contains("Control group")), "{passages:?}");
        let Some(kept) = write(data, &passages, false, &|_| Some("Etwas anderes")) else { return };
        let kept = kept.unwrap();
        assert!(!kept.unplaced.is_empty());
        assert!(pdftext::pages(kept.written.bytes).unwrap()[0].contains("Control group"));
    }

    #[test]
    fn names_one_under_another_are_told_from_running_text() {
        // The species at the leaves of a tree, the genes beside a heat map; a legend set in a figure.
        assert!(names("C. tinctorius M. guttatus S. lycopersicum C. canephora O. sativa", 5) && names("RAD51B RAD51D XRCC2 RMI2 GMI1", 5) && names("气孔 叶肉 表皮", 3) && names("Regulation of cyclin-dependent protein kinase activity", 1));
        assert!(!names("The colour of each spot is the share of the cells that express the gene", 3) && !names("每个点的颜色是表达这个基因的细胞所占的比例，大小是平均表达量", 2));
    }

    #[test]
    fn a_word_the_translation_keeps_is_set_as_the_original_sets_it() {
        // `CO₂` and `10⁻⁴`, of which the reader sends `CO2` and `10-`, a name in italics, and a raised number that cites.
        let small = |x: f32, y: f32, text: &str| line(x, y, 6., text);
        let content = [
            line(40., 340., 10., "Air with CO"), small(90., 338., "2"), line(95.5, 340., 10., "at 10"), small(115.2, 344., "-4"), line(122.7, 340., 10., "of the"), "BT /I 10 Tf 1 0 0 1 148.2 340 Tm (Oryza sativa) Tj ET\n".into(), line(201.5, 340., 10., "fields"), small(223.7, 344., "12"),
            line(40., 328., 10., "was measured every day for a week by hand."),
        ].concat();
        let data = sheet(&content);
        let passages = read_as_the_reader(&data);
        assert_eq!(passages.len(), 1, "{passages:?}");
        assert!(passages[0].text.contains("CO2 at 10- of the Oryza sativa fields was"), "{}", passages[0].text);
        let (_, pages) = opened(data).unwrap();
        let own = paragraphs(0, &pages[0]).remove(0);
        let passage = passage(&pages, &own.found, false, false);
        assert_eq!(dressed(&pages, &passage, "水稻（Oryza sativa）田中 10− 的CO2。"), format!("{}水稻（{}Oryza sativa{}）田中 10⁻⁴ 的CO₂。", run(0, ""), run(ITALIC, ""), run(0, "")));
        // Said more often than it stands there, or within another word: which is meant is not known.
        assert_eq!(dressed(&pages, &passage, "CO2 与 CO2，XCO2，10-20"), format!("{}CO2 与 CO2，XCO2，10-20", run(0, "")));
    }
}
