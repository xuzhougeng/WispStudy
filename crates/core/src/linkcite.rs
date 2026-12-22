//! A manuscript's citations typed by hand made its own, by rule (the tool `link_citations`). A manuscript made of a
//! Word file without a reference manager's fields keeps its citations as the file's words: `[12]`, `[2, 4–6]`, a
//! raised `^61–63^`, `(Zhang et al., 2024)` (`manuscript::TypedCites`). What they name is said by the file's own
//! list, read from the Word file kept beside the manuscript (`restyle::inspect`): `[12]` is its twelfth entry. What
//! an entry is, is a paper of the library or not: `entry_is` says so only when it is sure. A citation all of whose
//! entries are surely papers becomes `[@Key; @Key]` where it stands, and nothing else of its sentence changes; any
//! other stays the words it was, with why (`Left`). Nothing is guessed: an entry no rule settles, and a citation by
//! author and year that more than one entry answers to, are for whoever reads them (`/linkcites`, the person).
//!
//! The list itself is left alone, wherever it stands: it is the person's to take out once they have looked. What
//! is said about it instead is how the citations and the list now agree (`Tally`): of the entries the text cites,
//! which are the manuscript's citations now and which not yet, and which entries nothing cites.

use crate::manuscript::Manuscript;
use crate::model::{Paper, author_names, normalize_doi, title_key};
use crate::restyle::{self, Entry, Inspected};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

/// Why an entry of the list is not a paper a citation can be linked to.
#[derive(Clone, Debug, PartialEq)]
pub enum Unsure {
    /// The library holds no paper the entry names (`import_docx_references` takes it in).
    Missing,
    /// The library holds one whose title the entry has, and the rest of it says otherwise: the paper's title.
    Doubtful(String),
}

/// The library's paper an entry of the list surely is. A DOI or a PMID the entry names settles it; a title the entry
/// says settles it only with the paper's first author named in the entry too (`named`) and a year a year apart at
/// most (a preprint and its paper, an issue's year and the year it came online). `restyle::inspect` found the paper
/// (`Entry::paper`) by DOI, PMID or a title of 16 letters or more (8 in Chinese); a shorter title (`Making RISC`)
/// is a paper of the library here when the first author and the very year are the entry's too, and no other paper is.
pub fn entry_is<'a>(entry: &Entry, papers: &'a [Paper]) -> Result<&'a Paper, Unsure> {
    if entry.origin != restyle::LIBRARY || entry.paper.is_empty() { return short_title(entry, papers).ok_or(Unsure::Missing) }
    let paper = papers.iter().find(|paper| paper.id == entry.paper).ok_or(Unsure::Missing)?;
    let said = entry.text.to_lowercase();
    let doi = normalize_doi(&paper.doi);
    if !doi.is_empty() && said.contains(&doi) { return Ok(paper) }
    let pmid = paper.pmid.trim();
    if !pmid.is_empty() && said.split(|c: char| !c.is_ascii_digit()).any(|digits| digits == pmid) && said.contains("pmid") { return Ok(paper) }
    let years = paper.year.is_none_or(|year| (year - 1..=year + 1).any(|year| entry.text.contains(&year.to_string())));
    if named(entry, paper) && years { Ok(paper) } else { Err(Unsure::Doubtful(paper.title.clone())) }
}

/// The one paper of the library whose title, too short for `restyle::inspect` to go by, the entry says, with its
/// first author and its year.
fn short_title<'a>(entry: &Entry, papers: &'a [Paper]) -> Option<&'a Paper> {
    let said = title_key(&entry.text);
    let mut found = papers.iter().filter(|paper| {
        let title = title_key(&paper.title);
        title.chars().count() >= 6 && said.contains(&title) && paper.year.is_some_and(|year| entry.text.contains(&year.to_string())) && !author_names(&paper.authors).is_empty() && named(entry, paper)
    });
    let one = found.next()?;
    found.next().is_none().then_some(one)
}

/// A name's letters as lists and records all write them: accents dropped (`Várallyay`, `Varallyay`), and of the
/// letters only the consonants, since a record may have lost an accented vowel altogether (`Roussin-L\u{fffd}veill\u{fffd}e`).
fn skeleton(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization as _;
    text.nfkd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).filter(char::is_ascii_alphabetic).map(|c| c.to_ascii_lowercase()).filter(|c| !"aeiouy".contains(*c)).collect()
}

/// Whether the entry names the paper's first author: by the consonants of the family name for one that has three or
/// more of them, as a word of the entry for a short one (`Li`, `Wu`), as written for one in Chinese.
fn named(entry: &Entry, paper: &Paper) -> bool {
    let Some((family, _)) = author_names(&paper.authors).into_iter().next() else { return true };
    let bones = skeleton(&family);
    if bones.chars().count() >= 3 { return skeleton(&entry.text).contains(&bones) }
    let family = title_key(&family);
    if family.is_empty() { return false }
    if !family.is_ascii() { return title_key(&entry.text).contains(&family) }
    use unicode_normalization::UnicodeNormalization as _;
    let words: String = entry.text.nfkd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).collect::<String>().to_lowercase();
    words.split(|c: char| !c.is_alphanumeric()).any(|word| word == family)
}

/// A typed citation that stays as written.
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    /// Which of the manuscript's sections, by its place.
    pub section: usize,
    pub text: String,
    pub why: String,
}

/// How the manuscript's citations and the file's list agree, once the typed ones are linked: the entries by their
/// numbers (their place in the list, from one).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub entries: usize,
    /// Entries the manuscript's citations name now, by their paper.
    pub linked: Vec<usize>,
    /// Entries a typed citation still names, and that no citation of the manuscript does.
    pub typed: Vec<usize>,
    /// Entries nothing in the text cites.
    pub uncited: Vec<usize>,
}

/// What linking does to a manuscript.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Linking {
    /// The sections that change, by their place, with their new text.
    pub bodies: Vec<(usize, String)>,
    /// The typed citations made the manuscript's.
    pub places: usize,
    /// The papers they name.
    pub papers: BTreeSet<String>,
    pub left: Vec<Left>,
    /// The entries a typed citation names that are no paper of the library yet, by their place in the list.
    pub missing: Vec<usize>,
    /// Those that have a paper of the library that does not answer to them surely: the place, and the paper's title.
    pub doubtful: Vec<(usize, String)>,
    /// The entries of the list that are surely no paper of the library, cited or not, and that taking the list in
    /// adds (`restyle::coming`): an entry whose title a paper of the library has is that paper to an import, and
    /// adds nothing.
    pub unheld: usize,
    /// Of those, the ones that come in only if Crossref finds them by their words (`restyle::Coming::Searched`).
    pub unfound: usize,
    /// The entries no paper of the library that plainly are no work to look up (unpublished data, a personal
    /// communication): taking the list in leaves them out, and a typed citation of one stays as typed.
    pub no_works: usize,
    pub tally: Tally,
}

/// One typed citation of a section: where it stands, the entries it names (by their place in the list), or why it
/// stays as written whatever the entries are.
struct Typed {
    range: Range<usize>,
    raised: bool,
    entries: Result<Vec<usize>, String>,
}

/// The typed citations of one paragraph of a section, by number or by author and year as the file cites.
fn typed_in(paragraph: &str, entries: &[Entry], by_name: bool) -> Vec<Typed> {
    let place = |id: &str| entries.iter().position(|entry| entry.id == id);
    if !by_name {
        return restyle::typed_numbers(paragraph)
            .into_iter()
            .map(|(range, numbers, raised)| {
                let found: Result<Vec<usize>, String> = numbers.iter().map(|number| entries.iter().position(|entry| entry.number == *number).ok_or_else(|| format!("参考文献表里没有第 {number} 条"))).collect();
                Typed { range, raised, entries: found }
            })
            // A raised number the list has no entry of is a footnote or a power, not a citation.
            .filter(|typed| !typed.raised || typed.entries.is_ok())
            .collect();
    }
    restyle::author_year(paragraph, 0, entries)
        .into_iter()
        .map(|found| {
            let entries = if !found.problem.is_empty() {
                Err(found.problem.clone())
            } else if found.cites.iter().any(|cite| cite.narrative) {
                Err("作者名写在句子里，换成引用会把作者再说一遍".to_string())
            } else if found.cites.iter().any(|cite| !cite.locator.is_empty()) {
                Err("带着页码".to_string())
            } else {
                found.cites.iter().map(|cite| place(&cite.id).ok_or_else(|| "参考文献表里没有这一条".to_string())).collect()
            };
            Typed { range: found.range, raised: false, entries }
        })
        .collect()
}

/// The paragraphs of a section's text with where each begins.
fn paragraphs(body: &str) -> Vec<(usize, &str)> {
    let mut out = vec![];
    let mut at = 0;
    for paragraph in body.split("\n\n") {
        out.push((at, paragraph));
        at += paragraph.len() + 2;
    }
    out
}

/// What linking the typed citations of `manuscript` does, its list being `inspected`'s (read from the Word file
/// it was made of, with the library's `papers`). `key` gives a paper's citation key by its id; `cites` the papers a
/// section's text cites, by id, for the tally.
pub fn link(manuscript: &Manuscript, inspected: &Inspected, papers: &[Paper], key: &dyn Fn(&str) -> Option<String>, cites: &dyn Fn(&str) -> Vec<String>) -> Linking {
    let entries = &inspected.entries;
    let is: Vec<Result<&Paper, Unsure>> = entries.iter().map(|entry| entry_is(entry, papers)).collect();
    // The file cites by author and year when every citation found in it does; by number otherwise.
    let by_name = !inspected.citations.is_empty() && inspected.citations.iter().all(|found| found.kind == "author-year");
    // The list's own paragraphs are not cited from, wherever they stand.
    let listed: HashSet<String> = entries.iter().map(|entry| entry.text.trim().to_string()).filter(|text| !text.is_empty()).collect();
    let mut out = Linking { tally: Tally { entries: entries.len(), ..Default::default() }, ..Default::default() };
    let (mut missing, mut doubtful): (BTreeSet<usize>, BTreeSet<usize>) = Default::default();
    let mut typed_after: BTreeSet<usize> = BTreeSet::new();
    let mut cited_papers: HashSet<String> = HashSet::new();
    let mut named_entries: BTreeSet<usize> = BTreeSet::new();
    for (n, section) in manuscript.sections.iter().enumerate() {
        let mut body = section.body.clone();
        if !crate::headings::opens_references(section.name.trim()) {
            let mut changes: Vec<(Range<usize>, String)> = vec![];
            for (at, paragraph) in paragraphs(&section.body) {
                if listed.contains(crate::markdown::plain(paragraph).trim()) { continue }
                for typed in typed_in(paragraph, entries, by_name) {
                    let words = paragraph[typed.range.clone()].to_string();
                    let range = at + typed.range.start..at + typed.range.end;
                    let found = typed.entries.and_then(|places| {
                        named_entries.extend(places.iter().copied());
                        let mut why: Vec<String> = vec![];
                        let mut ids: Vec<String> = vec![];
                        for place in &places {
                            let number = if entries[*place].number > 0 { entries[*place].number } else { place + 1 };
                            match &is[*place] {
                                Ok(paper) => {
                                    if !ids.contains(&paper.id) { ids.push(paper.id.clone()) }
                                }
                                Err(Unsure::Missing) => {
                                    missing.insert(*place);
                                    why.push(format!("第 {number} 条还不是文献库里的文献"));
                                }
                                Err(Unsure::Doubtful(title)) => {
                                    doubtful.insert(*place);
                                    why.push(format!("第 {number} 条和文献库里的《{title}》作者或年份对不上"));
                                }
                            }
                        }
                        if !why.is_empty() {
                            typed_after.extend(places.iter().copied());
                            return Err(why.join("；"));
                        }
                        let keys: Option<Vec<String>> = ids.iter().map(|id| key(id).map(|key| format!("@{key}"))).collect();
                        keys.map(|keys| (ids, keys)).ok_or_else(|| "文献库没有给出引用键".to_string())
                    });
                    match found {
                        Ok((ids, keys)) => {
                            let before = section.body[..range.start].chars().next_back();
                            // A raised number right after a word or a stop: the citation in its place is set off by a space.
                            let apart = typed.raised && before.is_some_and(|c| !c.is_whitespace() && !"([（［".contains(c));
                            changes.push((range, format!("{}[{}]", if apart { " " } else { "" }, keys.join("; "))));
                            out.places += 1;
                            out.papers.extend(ids);
                        }
                        Err(why) => out.left.push(Left { section: n, text: words, why }),
                    }
                }
            }
            for (range, written) in changes.into_iter().rev() { body.replace_range(range, &written) }
            if body != section.body { out.bodies.push((n, body.clone())) }
        }
        cited_papers.extend(cites(&body));
    }
    let coming: Vec<restyle::Coming> = entries.iter().zip(&is).filter(|(_, paper)| matches!(paper, Err(Unsure::Missing))).map(|(entry, _)| restyle::coming(entry)).collect();
    out.unheld = coming.iter().filter(|coming| **coming != restyle::Coming::Never).count();
    out.unfound = coming.iter().filter(|coming| **coming == restyle::Coming::Searched).count();
    out.no_works = coming.len() - out.unheld;
    out.missing = missing.into_iter().collect();
    out.doubtful = doubtful.into_iter().map(|place| (place, match &is[place] { Err(Unsure::Doubtful(title)) => title.clone(), _ => String::new() })).collect();
    // The entries as the manuscript cites them now.
    for (place, paper) in is.iter().enumerate() {
        let linked = paper.as_ref().is_ok_and(|paper| cited_papers.contains(&paper.id));
        if linked { out.tally.linked.push(place) } else if typed_after.contains(&place) || (named_entries.contains(&place) && !linked) { out.tally.typed.push(place) } else { out.tally.uncited.push(place) }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cite::{self, Found, Index};
    use crate::manuscript::{self, xml_escape};
    use crate::store::Store;

    /// A Word file: a title, an Introduction of `body`'s paragraphs (`^…^` raised), a References list of `list`.
    fn file(body: &[&str], list: &[&str]) -> Vec<u8> {
        let para = |style: &str, text: &str| {
            let style = if style.is_empty() { String::new() } else { format!("<w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr>") };
            let runs: String = text.split('^').enumerate().filter(|(_, part)| !part.is_empty()).map(|(n, part)| format!("<w:r>{}<w:t xml:space=\"preserve\">{}</w:t></w:r>", if n % 2 == 1 { "<w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr>" } else { "" }, xml_escape(part))).collect();
            format!("<w:p>{style}{runs}</w:p>")
        };
        let mut xml = para("Title", "Roots") + &para("Heading1", "Introduction");
        for text in body { xml.push_str(&para("", text)) }
        xml.push_str(&para("Heading1", "References"));
        for entry in list { xml.push_str(&para("", entry)) }
        manuscript::word_file(&xml, "en", Default::default())
    }

    const LIST: [&str; 6] = [
        "1. Zhang W, Li Q. Root hairs take up water from drying soil. Plant Journal. 2024;12:1-9.",
        "2. Li Q, Wang F. Soil structure shapes the growth of roots. Nature Plants. 2019;5:10-20.",
        "3. Wang F. Water moves through the soil to the root surface. Science. 2020;1:2-3.",
        "4. Chen L, Zhao Y. Lateral roots branch where water is found. New Phytologist. 2021;230:100-110.",
        "5. Sun H. Hydraulic signals travel from roots to shoots. Plant Cell. 2018;30:5-15.",
        "6. Zhou M, Xu J. Root caps sense the hardness of the soil. Current Biology. 2022;32:40-50.",
    ];

    /// The papers of `LIST` the library holds, by their place in it.
    fn papers(held: &[usize]) -> Vec<Paper> {
        let all = [("Root hairs take up water from drying soil", "Zhang, Wei; Li, Qiang", 2024), ("Soil structure shapes the growth of roots", "Li, Qiang; Wang, Fang", 2019), ("Water moves through the soil to the root surface", "Wang, Fang", 2020), ("Lateral roots branch where water is found", "Chen, Lin; Zhao, Yu", 2021), ("Hydraulic signals travel from roots to shoots", "Sun, Hui", 2018), ("Root caps sense the hardness of the soil", "Zhou, Min; Xu, Jie", 2022)];
        held.iter().map(|n| Paper { title: all[*n].0.into(), authors: all[*n].1.into(), year: Some(all[*n].2), journal: "Journal".into(), ..Default::default() }).collect()
    }

    /// A library holding `held`, and a manuscript made of a Word file of `body` over `list`: its id.
    fn library(body: &[&str], list: &[&str], held: Vec<Paper>) -> (Store, String) {
        let mut store = Store::in_memory(&std::env::temp_dir().join(crate::model::new_id("wisp-linkcite"))).unwrap();
        for paper in held { store.add_paper(paper).unwrap(); }
        let bytes = file(body, list);
        let draft = manuscript::from_word_file(&bytes, &crate::docx::read(&bytes).unwrap(), "roots.docx", None);
        let made = store.import_manuscript(&draft, "docx", "roots.docx", Some(&bytes)).unwrap();
        (store, made.id)
    }

    /// The first section's text, with each citation of the manuscript written as the titles' first words of its papers.
    fn said(store: &Store, id: &str) -> String {
        let manuscript = store.manuscript(id).unwrap().unwrap();
        let body = manuscript.sections[0].body.clone();
        let (papers, kept) = (store.papers_with_inbox().unwrap(), store.cite_keys().unwrap());
        let index = Index::new(&papers, [], &kept);
        let mut out = body.clone();
        let found = cite::find(&body, &index).into_iter().filter(|one| !one.old);
        let mut groups: Vec<(Range<usize>, Vec<String>)> = vec![];
        for one in found {
            let Found::Paper(paper) = &one.found else { continue };
            let word = papers.iter().find(|p| p.id == *paper).unwrap().title.split(' ').take(2).collect::<Vec<_>>().join(" ");
            match groups.iter_mut().find(|(group, _)| *group == one.group) {
                Some((_, words)) => words.push(word),
                None => groups.push((one.group.clone(), vec![word])),
            }
        }
        for (group, words) in groups.into_iter().rev() { out.replace_range(group, &format!("{{{}}}", words.join(" | "))) }
        out
    }

    #[test]
    fn numbers_become_the_papers_their_entries_are() {
        let (mut store, id) = library(&["Roots take up water [1]. Soil matters [2, 4–6], and so does water [3]."], &LIST, papers(&[0, 1, 2, 3, 4, 5]));
        let done = crate::compose::link_typed(&mut store, &id).unwrap();
        assert_eq!((done.linking.places, done.linking.papers.len(), done.undo.len()), (3, 6, 1));
        assert_eq!(said(&store, &id), "Roots take up water {Root hairs}. Soil matters {Soil structure | Lateral roots | Hydraulic signals | Root caps}, and so does water {Water moves}.");
        // Every entry of the list is cited now, by the manuscript's citations.
        assert_eq!(done.linking.tally, Tally { entries: 6, linked: vec![0, 1, 2, 3, 4, 5], typed: vec![], uncited: vec![] });
        // The list is left as it was.
        let manuscript = store.manuscript(&id).unwrap().unwrap();
        assert!(manuscript.sections.last().unwrap().body.contains("1. Zhang W, Li Q."));
        // Once more changes nothing.
        let again = crate::compose::link_typed(&mut store, &id).unwrap();
        assert_eq!((again.linking.places, again.linking.bodies.len(), again.undo.len()), (0, 0, 0));
        assert_eq!(again.linking.tally.linked.len(), 6);
        // What the section held before is kept, to go back to.
        let snapshots = store.snapshots(&manuscript.sections[0].id).unwrap();
        assert_eq!((snapshots[0].why.as_str(), snapshots[0].body.as_str()), ("link", "Roots take up water [1]. Soil matters [2, 4–6], and so does water [3]."));
    }

    #[test]
    fn a_raised_number_goes_whole_and_a_power_stays() {
        let (mut store, id) = library(&["The root axis^1^ grows 10^5^ cells, as AGO1^4^ does.^2,3^ It is 3 cm^2^, as AGO4/6/8/9^5^ found, at x^2^ and 2 m/s^2^."], &LIST, papers(&[0, 1, 2, 3, 4, 5]));
        assert!(store.manuscript(&id).unwrap().unwrap().sections[0].body.contains("axis^1^"));
        crate::compose::link_typed(&mut store, &id).unwrap();
        assert_eq!(said(&store, &id), "The root axis {Root hairs} grows 10^5^ cells, as AGO1 {Lateral roots} does. {Soil structure | Water moves} It is 3 cm^2^, as AGO4/6/8/9 {Hydraulic signals} found, at x^2^ and 2 m/s^2^.");
    }

    #[test]
    fn a_group_with_an_entry_not_held_stays_whole() {
        // The fifth paper is not in the library; the second is, under another first author.
        let mut held = papers(&[0, 1, 2, 3, 5]);
        held[1].authors = "Brown, Ann".into();
        let (mut store, id) = library(&["Roots take up water [1]. Soil matters [4–6] and [2]."], &LIST, held);
        let done = crate::compose::link_typed(&mut store, &id).unwrap();
        assert_eq!(said(&store, &id), "Roots take up water {Root hairs}. Soil matters [4–6] and [2].");
        assert_eq!(done.linking.left.iter().map(|left| (left.text.as_str(), left.why.as_str())).collect::<Vec<_>>(), [("[4–6]", "第 5 条还不是文献库里的文献"), ("[2]", "第 2 条和文献库里的《Soil structure shapes the growth of roots》作者或年份对不上")]);
        assert_eq!((done.linking.missing.clone(), done.linking.doubtful.len()), (vec![4], 1));
        assert_eq!(done.linking.tally, Tally { entries: 6, linked: vec![0], typed: vec![1, 3, 4, 5], uncited: vec![2] });
        // Taking the list in adds the fifth; the second is the library's paper to an import, and adds nothing.
        assert_eq!((done.linking.unheld, done.linking.unfound, done.linking.no_works), (1, 0, 0));
    }

    #[test]
    fn unpublished_data_is_not_counted_as_coming_in() {
        // As a real manuscript had it: the note said three entries would come in, and two did.
        let list = [&LIST[..], &["7. Wang L, Li H. Unpublished data.", "8. Somebody wrote about root tips once.", "9. Zhou M. Root tips in preparation of the soil. Plant Cell. 2020;32:1-9."]].concat();
        let (store, id) = library(&["Roots take up water [1]. Soil matters [5], and so do the data [7], a tip [8] and a cap [9]."], &list, papers(&[0, 1, 2, 3, 5]));
        let plan = crate::compose::planned(&store, &id).unwrap();
        // The fifth and the ninth are read from their words, the eighth only Crossref may find; the seventh is no work.
        assert_eq!((plan.linking.unheld, plan.linking.unfound, plan.linking.no_works), (3, 1, 1));
        assert_eq!(plan.linking.missing, vec![4, 6, 7, 8]);
        assert_eq!(plan.inspected.entries.iter().map(restyle::coming).collect::<Vec<_>>()[4..], [restyle::Coming::Read, restyle::Coming::Read, restyle::Coming::Never, restyle::Coming::Searched, restyle::Coming::Read]);
    }

    #[test]
    fn author_and_year_only_when_one_entry_answers() {
        let list = ["Li, Q., & Wang, F. (2019). Soil structure shapes the growth of roots. Nature Plants, 5, 10-20.", "Zhang, W. (2020). Root hairs take up water from drying soil. Plant Journal, 12, 1-9.", "Zhang, W. (2020). Root caps sense the hardness of the soil. Current Biology, 32, 40-50."];
        let mut held = papers(&[1, 0, 5]);
        for paper in &mut held { paper.year = Some(if paper.title.starts_with("Soil") { 2019 } else { 2020 }) }
        held[2].authors = "Zhang, Wei".into();
        let (mut store, id) = library(&["Roots take up water (Li & Wang, 2019), as was found (Zhang, 2020)."], &list, held);
        let done = crate::compose::link_typed(&mut store, &id).unwrap();
        assert_eq!(said(&store, &id), "Roots take up water {Soil structure}, as was found (Zhang, 2020).");
        assert!(done.linking.left[0].why.contains("不止一条"), "{:?}", done.linking.left);
    }

    #[test]
    fn names_are_compared_without_their_accents_and_a_short_title_with_its_author() {
        let list = ["1. Varallyay, E.; Havelda, Z. Plant virus-mediated induction of miR168 is associated with repression of ARGONAUTE1. EMBO J. 2010, 29, 3507-3519.", "2. Kawamata, T.; Tomari, Y. Making RISC. Trends Biochem. Sci. 2010, 35, 368-376.", "3. Roussin-Leveillee, C.; Moffett, P. ARGONAUTE5 represses age-dependent induction of flowering. Plant Cell Physiol. 2020, 61, 957-966."];
        let held = vec![
            Paper { title: "Plant virus‐mediated induction of miR168 is associated with repression of ARGONAUTE1".into(), authors: "Várallyay, Éva; Havelda, Zoltán".into(), year: Some(2010), ..Default::default() },
            Paper { title: "Making RISC".into(), authors: "Kawamata, Tomoko; Tomari, Yukihide".into(), year: Some(2010), ..Default::default() },
            Paper { title: "ARGONAUTE5 Represses Age-Dependent Induction of Flowering".into(), authors: "Roussin-L\u{fffd}veill\u{fffd}e, Charles; Moffett, Peter".into(), year: Some(2020), ..Default::default() },
        ];
        let (mut store, id) = library(&["Plants [1], RISC [2] and flowering [3]."], &list, held);
        let done = crate::compose::link_typed(&mut store, &id).unwrap();
        assert_eq!((done.linking.places, done.linking.left.len()), (3, 0), "{:?}", done.linking.left);
    }

    #[test]
    fn chinese_text_cites_english_papers() {
        let (mut store, id) = library(&["根毛从干燥的土壤里吸收水分［1］，土壤结构也有作用^2^。"], &LIST, papers(&[0, 1]));
        crate::compose::link_typed(&mut store, &id).unwrap();
        assert_eq!(said(&store, &id), "根毛从干燥的土壤里吸收水分{Root hairs}，土壤结构也有作用 {Soil structure}。");
    }

    #[test]
    fn a_manuscript_not_made_of_a_word_file_is_refused() {
        let mut store = Store::in_memory(&std::env::temp_dir().join(crate::model::new_id("wisp-linkcite"))).unwrap();
        let made = store.create_manuscript("Roots", "en").unwrap();
        assert!(crate::compose::link_typed(&mut store, &made.id).unwrap_err().to_string().contains("不是从 Word 文件导入的"));
    }
}
