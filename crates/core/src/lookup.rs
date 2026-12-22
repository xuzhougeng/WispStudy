//! Metadata by identifier: where to ask (Crossref for a DOI, Europe PMC for
//! a PMID or as a second opinion) and how to read the answers. The HTTP
//! requests themselves are made by the app.

use crate::model::{Paper, normalize_doi, normalize_pmid, strip_markup, valid_doi};
use serde_json::Value;

/// What a person typed into 通过 DOI / PMID 添加.
#[derive(Clone, Debug, PartialEq)]
pub enum Identifier {
    Doi(String),
    Pmid(String),
}

impl Identifier {
    /// The web page for this number. A question mark or hash in a DOI belongs to the path.
    pub fn page_url(&self) -> String {
        match self {
            Self::Doi(doi) => format!("https://doi.org/{}", encode(doi)),
            Self::Pmid(pmid) => format!("https://pubmed.ncbi.nlm.nih.gov/{pmid}/"),
        }
    }
}

/// Recognise a DOI (bare, labelled or as a link) or a PMID (digits, labelled or as a link).
pub fn parse_identifier(value: &str) -> Option<Identifier> {
    let doi = normalize_doi(value);
    if !doi.is_empty() && valid_doi(&doi) { return Some(Identifier::Doi(doi)) }
    let pmid = normalize_pmid(value);
    (!pmid.is_empty() && pmid.len() <= 9 && pmid.bytes().all(|b| b.is_ascii_digit())).then_some(Identifier::Pmid(pmid))
}

/// Every DOI and PMID of a pasted list, each once and in the order written, and the words that are neither. A line
/// is one identifier ("PMID: 32939066"), or several apart by spaces; the Chinese comma, semicolon and 、 part them too.
pub fn parse_identifiers(text: &str) -> (Vec<Identifier>, Vec<String>) {
    let (mut found, mut unknown) = (vec![], vec![]);
    // ponytail: "a,b" without a space stays one word, since a DOI may hold a comma or a semicolon itself; the lookup
    // then says that it found nothing under it. Split there too if pasted CSV rows turn out to be common.
    for line in text.split(['\n', '\r', '，', '；', '、']).map(str::trim).filter(|line| !line.is_empty()) {
        let words: Vec<&str> = if parse_identifier(line).is_some() { vec![line] } else { line.split_whitespace().collect() };
        // A label apart from its number ("PMID: 32939066" after another identifier) is read with the word after it.
        let mut label = "";
        for word in words {
            match parse_identifier(format!("{label} {word}").trim()) {
                Some(id) if found.contains(&id) => {}
                Some(id) => found.push(id),
                None if matches!(word.trim_end_matches([':', '：']).to_lowercase().as_str(), "doi" | "pmid") => {
                    label = word;
                    continue;
                }
                None => unknown.push(word.to_string()),
            }
            label = "";
        }
    }
    (found, unknown)
}

pub(crate) fn encode(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
    }
    out
}

pub fn crossref_url(doi: &str) -> String {
    format!("https://api.crossref.org/works/{}", encode(doi))
}

pub fn europepmc_url(id: &Identifier) -> String {
    let query = match id {
        Identifier::Doi(doi) => format!("DOI:\"{doi}\""),
        Identifier::Pmid(pmid) => format!("EXT_ID:{pmid} AND SRC:MED"),
    };
    format!("https://www.ebi.ac.uk/europepmc/webservices/rest/search?query={}&resultType=core&format=json&pageSize=1", encode(&query).replace('/', "%2F"))
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn first(v: &Value) -> String {
    v.as_array().and_then(|a| a.first()).map(text).unwrap_or_default()
}

/// A Crossref `/works/{doi}` response.
pub fn crossref_paper(body: &Value) -> Option<Paper> {
    crossref_work(body.get("message")?)
}

/// One Crossref work record. A journal has a DOI and a record of its own (`10.1073/pnas`), which is no paper.
pub fn crossref_work(work: &Value) -> Option<Paper> {
    if work["type"] == "journal" { return None }
    let title = strip_markup(&first(&work["title"]));
    if title.is_empty() { return None }
    let authors: Vec<String> = work["author"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    let (family, given) = (text(&a["family"]), text(&a["given"]));
                    let name = if family.is_empty() { text(&a["name"]) } else if given.is_empty() { family } else { format!("{family}, {given}") };
                    (!name.is_empty()).then_some(name)
                })
                .collect()
        })
        .unwrap_or_default();
    let year = ["published-print", "published-online", "published", "issued", "posted", "created"]
        .iter()
        .find_map(|key| work[key]["date-parts"][0][0].as_i64())
        .map(|y| y as i32)
        .filter(|y| (1800..=2200).contains(y));
    let kind = text(&work["type"]);
    let mut journal = strip_markup(&first(&work["container-title"]));
    if journal.is_empty() && kind == "posted-content" {
        journal = text(&work["institution"][0]["name"]);
        if journal.is_empty() { journal = text(&work["publisher"]) }
    }
    Some(Paper {
        title,
        authors: authors.join("; "),
        journal,
        volume: text(&work["volume"]),
        issue: text(&work["issue"]),
        // An article without pages has its number in the journal instead.
        pages: crate::model::clean_pages(&Some(text(&work["page"])).filter(|pages| !pages.is_empty()).unwrap_or_else(|| text(&work["article-number"]))),
        year,
        doi: normalize_doi(&text(&work["DOI"])),
        url: text(&work["URL"]),
        abstract_text: strip_markup(&text(&work["abstract"])).trim_start_matches("Abstract ").to_string(),
        publication_status: if kind == "posted-content" { "preprint" } else { "published" }.into(),
        source: "Crossref".into(),
        notice: crate::retraction::of_work(work).into(),
        ..Default::default()
    })
}

/// The first hit of a Europe PMC search response.
pub fn europepmc_paper(body: &Value) -> Option<Paper> {
    europepmc_hit(body["resultList"]["result"].as_array()?.first()?)
}

/// One Europe PMC search hit.
pub fn europepmc_hit(hit: &Value) -> Option<Paper> {
    let title = strip_markup(&text(&hit["title"])).trim_end_matches('.').to_string();
    if title.is_empty() { return None }
    // Europe PMC writes a name as `Harris CR`: the family name first and initials after it, which a reader of names would take
    // for a given name and the family name CR. With the name's parts it is kept as `Harris, Charles R`; else the comma is put in.
    let named = |a: &Value| {
        let (family, given) = (text(&a["lastName"]), text(&a["firstName"]));
        let given = if given.is_empty() { text(&a["initials"]) } else { given };
        if family.is_empty() { Some(text(&a["fullName"])).filter(|name| !name.is_empty()).unwrap_or_else(|| text(&a["collectiveName"])) } else if given.is_empty() { family } else { format!("{family}, {given}") }
    };
    let mut authors: Vec<String> = hit["authorList"]["author"].as_array().map(|list| list.iter().map(named).filter(|n| !n.is_empty()).collect()).unwrap_or_default();
    if authors.is_empty() {
        authors = text(&hit["authorString"]).trim_end_matches('.').split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    }
    let authors: Vec<String> = crate::model::family_first(&authors.join("; ")).split("; ").filter(|name| !name.is_empty()).map(str::to_string).collect();
    let preprint = text(&hit["source"]) == "PPR" || text(&hit["pubTypeList"]["pubType"][0]).to_lowercase().contains("preprint");
    let mut journal = text(&hit["journalInfo"]["journal"]["title"]);
    if journal.is_empty() { journal = text(&hit["journalTitle"]) }
    if journal.is_empty() { journal = text(&hit["bookOrReportDetails"]["publisher"]) }
    Some(Paper {
        title,
        authors: authors.join("; "),
        journal,
        // The full record keeps them under `journalInfo`, the short one beside the title.
        volume: Some(text(&hit["journalInfo"]["volume"])).filter(|v| !v.is_empty()).unwrap_or_else(|| text(&hit["journalVolume"])),
        issue: Some(text(&hit["journalInfo"]["issue"])).filter(|v| !v.is_empty()).unwrap_or_else(|| text(&hit["issue"])),
        pages: crate::model::clean_pages(&text(&hit["pageInfo"])),
        year: text(&hit["pubYear"]).parse().ok().filter(|y| (1800..=2200).contains(y)),
        doi: normalize_doi(&text(&hit["doi"])),
        pmid: text(&hit["pmid"]),
        abstract_text: strip_markup(&text(&hit["abstractText"])),
        publication_status: if preprint { "preprint" } else { "published" }.into(),
        source: "Europe PMC".into(),
        ..Default::default()
    })
}

/// Fill what `paper` leaves blank from a second source.
pub fn merge_lookup(mut paper: Paper, extra: Paper) -> Paper {
    fn fill(target: &mut String, value: String) {
        if target.is_empty() { *target = value }
    }
    fill(&mut paper.title, extra.title);
    fill(&mut paper.authors, extra.authors);
    // Volume, issue and pages are of the journal the paper names: another source's are taken only when it names the same one, or none.
    if paper.journal.is_empty() || extra.journal.is_empty() || crate::model::title_key(&paper.journal) == crate::model::title_key(&extra.journal) {
        fill(&mut paper.volume, extra.volume);
        fill(&mut paper.issue, extra.issue);
        fill(&mut paper.pages, extra.pages);
    }
    fill(&mut paper.journal, extra.journal);
    fill(&mut paper.doi, extra.doi);
    fill(&mut paper.pmid, extra.pmid);
    fill(&mut paper.url, extra.url);
    fill(&mut paper.abstract_text, extra.abstract_text);
    if paper.year.is_none() { paper.year = extra.year }
    if paper.publication_status.is_empty() || paper.publication_status == "unknown" { paper.publication_status = extra.publication_status }
    paper
}

/// The paper behind a DOI or PMID: Crossref first for a DOI, completed by
/// Europe PMC (abstract, PMID); Europe PMC alone for a PMID. An answer of
/// 404 is "not known here"; any other failure is said when nothing was found.
pub fn find(id: &Identifier, fetch: crate::sources::Fetch) -> Result<Paper, String> {
    let mut notes = vec![];
    let mut ask = |url: &str, name: &str| match fetch(url).map(|body| serde_json::from_str::<Value>(&body)) {
        Ok(Ok(body)) => Some(body),
        Ok(Err(err)) => {
            notes.push(format!("{name}：无法解析返回内容：{err}"));
            None
        }
        Err(err) if err.contains("404") => None,
        Err(err) => {
            notes.push(format!("{name}：{err}"));
            None
        }
    };
    let mut paper = match id {
        Identifier::Doi(doi) => ask(&crossref_url(doi), "Crossref").and_then(|body| crossref_paper(&body)),
        Identifier::Pmid(_) => None,
    };
    if let Some(extra) = ask(&europepmc_url(id), "Europe PMC").and_then(|body| europepmc_paper(&body)) {
        paper = Some(match paper {
            Some(found) => merge_lookup(found, extra),
            None => extra,
        });
    }
    paper.ok_or_else(|| if notes.is_empty() { NOT_FOUND.to_string() } else { crate::sources::reasons(&notes) })
}

/// The stretch of a text a DOI can run over: up to a space, a quote or a
/// bracket. Round brackets belong to it while they close
/// (`10.1016/S0092-8674(00)81683-9`); one that closes nothing, or is not
/// closed, is the text's own.
fn doi_run(text: &str) -> &str {
    let mut open = vec![];
    let mut end = text.len();
    for (at, c) in text.char_indices() {
        let closes_nothing = c == ')' && open.pop().is_none();
        if closes_nothing || c.is_whitespace() || "\"<>[]{}，。；".contains(c) {
            end = at;
            break;
        }
        if c == '(' { open.push(at) }
    }
    &text[..open.first().map_or(end, |at| end.min(*at))]
}

/// What `find` says when the databases answered and know no paper by the number; any other error is one of asking them.
pub const NOT_FOUND: &str = "没有找到这个编号对应的文献，请检查后重试，或改用手动录入。";

/// The DOI in a run of it, without what an address puts after it for the article's supplement
/// (`doi:10.1073/pnas.2622116123/-/DCSupplemental`, PNAS and the journals HighWire hosted).
fn doi_of_run(run: &str) -> Option<String> {
    let mut doi = normalize_doi(run);
    if let Some(at) = doi.find("/-/dc") { doi.truncate(at) }
    // Something must follow the slash, and a registrant number precede it.
    (valid_doi(&doi) && doi.split_once('/').is_some_and(|(_, suffix)| suffix.len() >= 3)).then_some(doi)
}

/// The DOI that begins at `start` of a text in lower case, and where it ends there. One a line break cut in two
/// (`10.1073/pnas.⏎2622116123`) is read whole: its first half may be a DOI too, the journal's own.
fn doi_at(lower: &str, start: usize) -> Option<(String, usize)> {
    let run = doi_run(&lower[start..]);
    let end = start + run.len();
    let cut = doi_of_run(run).map(|doi| (doi, end));
    if !run.ends_with(['.', '/', '-', '_']) { return cut }
    let Some(next) = lower[end..].trim_start_matches([' ', '\t', '\r']).strip_prefix('\n').map(|line| line.trim_start_matches([' ', '\t'])) else { return cut };
    let more = doi_run(next);
    if !more.starts_with(|c: char| c.is_ascii_alphanumeric()) || !more.contains(|c: char| c.is_ascii_digit()) { return cut }
    let Some(whole) = doi_of_run(&format!("{run}{more}")) else { return cut };
    // A full stop may as well end a sentence: then the DOI goes on where what stands before the stop has no number
    // of an article in it, or where the text has the whole of it in one piece somewhere.
    let goes_on = !run.ends_with('.')
        || run.split_once('/').is_some_and(|(_, suffix)| !suffix.contains(|c: char| c.is_ascii_digit()))
        || lower.match_indices(&whole).any(|(at, _)| doi_of_run(doi_run(&lower[at..])).as_ref() == Some(&whole));
    if goes_on { Some((whole, lower.len() - next.len() + more.len())) } else { cut }
}

/// The first DOI printed in a text (the first page of a PDF, usually).
pub fn find_doi(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    lower.match_indices("10.").find_map(|(start, _)| doi_at(&lower, start)).map(|(doi, _)| doi)
}

/// Every DOI in `text`, each once, in the order they first come (`find_doi` gives the first).
pub fn find_dois(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut found: Vec<String> = vec![];
    let mut from = 0;
    while let Some(at) = lower[from..].find("10.") {
        let start = from + at;
        from = start + 3;
        if let Some((doi, end)) = doi_at(&lower, start) {
            if !found.contains(&doi) { found.push(doi) }
            from = end;
        }
    }
    found
}

/// How many of the DOIs a PDF prints are asked about before it is left unrecognised.
const DOIS_ASKED: usize = 3;

/// The share of a record's title that has to stand together on the pages for the record to be theirs. Measured with
/// `pdf_probe` (`docs/dev/debugging.md`).
const TITLE_SHOWN: f32 = 0.75;

/// A title of fewer letters is there whole or not at all: most words of "The dawn of spatial omics" are in any paper on omics.
const SHORT_TITLE: usize = 30;

/// What the first pages of a PDF say it is (`recognise`).
#[derive(Clone, Debug, Default)]
pub struct Recognised {
    /// The database's record of the paper, which the pages bear out (`is_of`).
    pub paper: Option<Paper>,
    /// Without a record: the first DOI printed that no answer spoke against (no database knows it, or none was reached).
    pub doi: Option<String>,
}

/// The letters and digits of a text in lower case, nothing between them: a line break or a hyphen in a title is no difference.
fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// How much of `title` stands together somewhere in `text`: 1 when all of it does, letter for letter; else the share
/// of its words (by their letters) found in the one stretch, somewhat longer than the title, that has most of them.
/// A word lost to a symbol or an index set apart takes its own share only; words of up to three letters count for
/// nothing, as they are found inside others.
pub fn title_shown(title: &str, text: &str) -> f32 {
    let title = strip_markup(title);
    let (whole, page) = (letters(&title), letters(text));
    if whole.is_empty() { return 0. }
    if page.contains(&whole) { return 1. }
    if whole.chars().count() < SHORT_TITLE && whole.is_ascii() { return 0. }
    // Chinese has no spaces between words: there, two characters are a word.
    let mut words: Vec<String> = vec![];
    for word in title.split(|c: char| !c.is_alphanumeric()).map(letters).filter(|word| !word.is_empty()) {
        let chars: Vec<char> = word.chars().collect();
        if word.is_ascii() || chars.iter().all(|c| (*c as u32) < 0x2e80) { if chars.len() > 3 { words.push(word) } } else { words.extend(chars.chunks(2).map(|pair| pair.iter().collect::<String>())) }
    }
    let all: usize = words.iter().map(String::len).sum();
    if all == 0 { return 0. }
    let reach = whole.len() * 3 / 2 + 20;
    // Every place a word of the title stands at, in the order of the page; a stretch begins at one of them.
    let mut places: Vec<(usize, usize)> = words.iter().enumerate().flat_map(|(n, word)| page.match_indices(word.as_str()).map(move |(at, _)| (at, n))).collect();
    places.sort_unstable();
    let mut best = 0;
    for (from, &(start, _)) in places.iter().enumerate() {
        let mut seen = vec![false; words.len()];
        for &(at, n) in places[from..].iter().take_while(|(at, _)| *at < start + reach) {
            if at + words[n].len() <= start + reach { seen[n] = true }
        }
        best = best.max(seen.iter().zip(&words).filter(|(seen, _)| **seen).map(|(_, word)| word.len()).sum());
    }
    best as f32 / all as f32
}

/// Whether a database's record is of the paper whose first pages these are, by its title. Not by its authors: a group
/// cites its own papers, whose authors are these again.
pub fn is_of(paper: &Paper, text: &str) -> bool {
    // What a publisher puts before the title of a paper taken back is not on the pages as they were printed.
    let title = paper.title.trim_start_matches("RETRACTED ARTICLE:").trim_start_matches("RETRACTED:");
    title_shown(title, text) >= TITLE_SHOWN
}

/// The record of an EPUB: what the book says of itself (`own`), or a database's, by the DOI it gives or those of its first
/// pages, when that record's title is the book's. The DOIs in a book are as often of the works it cites.
pub fn recognise_book(own: Option<Paper>, pages: &[String], fetch: crate::sources::Fetch) -> Option<Paper> {
    let Some(own) = own else { return recognise(pages, fetch).paper };
    let printed = find_dois(&pages.iter().take(2).cloned().collect::<Vec<_>>().join("\n"));
    let dois = std::iter::once(own.doi.clone()).filter(|doi| !doi.is_empty()).chain(printed.into_iter().filter(|doi| !doi.eq_ignore_ascii_case(&own.doi)));
    for doi in dois.take(DOIS_ASKED) {
        match find(&Identifier::Doi(doi), fetch) {
            // The one title within the other: a subtitle is as often in one of the two only.
            Ok(paper) if is_of(&paper, &own.title) || title_shown(&own.title, &paper.title) >= TITLE_SHOWN => return Some(paper),
            Ok(_) => {}
            Err(why) if why != NOT_FOUND => break,
            Err(_) => {}
        }
    }
    Some(own)
}

/// The paper a PDF is, by the DOIs its first two pages print, each asked about in turn (`DOIS_ASKED` at the most)
/// until a record is of these pages (`is_of`): a DOI there may be another work's (one cited, the journal's own, one
/// read wrong), and its record would go into the library as this paper's.
pub fn recognise(pages: &[String], fetch: crate::sources::Fetch) -> Recognised {
    let text = pages.iter().take(2).cloned().collect::<Vec<_>>().join("\n");
    let mut left = None;
    for doi in find_dois(&text).into_iter().take(DOIS_ASKED) {
        match find(&Identifier::Doi(doi.clone()), fetch) {
            Ok(paper) if is_of(&paper, &text) => return Recognised { paper: Some(paper), doi: None },
            Ok(_) => {}
            Err(why) => {
                left.get_or_insert(doi);
                // Nobody was reached: the next DOI would wait as long for the same.
                if why != NOT_FOUND { break }
            }
        }
    }
    Recognised { paper: None, doi: left }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_doi_in_a_text_once() {
        let text = "见 https://doi.org/10.1038/s41586-020-2649-2 和 doi:10.1126/science.abc1234。再提一次 10.1038/S41586-020-2649-2，以及价格 10.5 元。";
        assert_eq!(find_dois(text), vec!["10.1038/s41586-020-2649-2".to_string(), "10.1126/science.abc1234".to_string()]);
        assert!(find_dois("没有编号").is_empty());
    }

    #[test]
    fn identifier_pages_keep_the_whole_number() {
        assert_eq!(Identifier::Doi("10.18653/v1/n19-1423".into()).page_url(), "https://doi.org/10.18653/v1/n19-1423");
        assert_eq!(Identifier::Doi("10.1000/a?b#c".into()).page_url(), "https://doi.org/10.1000/a%3Fb%23c");
        assert_eq!(Identifier::Pmid("32939066".into()).page_url(), "https://pubmed.ncbi.nlm.nih.gov/32939066/");
    }

    #[test]
    fn a_pubmed_link_is_read_without_its_query_or_fragment() {
        let (found, unknown) = parse_identifiers("https://pubmed.ncbi.nlm.nih.gov/32939066/?dopt=Abstract 12345\nhttps://www.ncbi.nlm.nih.gov/pubmed/67890#abstract");
        assert_eq!(found, vec![Identifier::Pmid("32939066".into()), Identifier::Pmid("12345".into()), Identifier::Pmid("67890".into())]);
        assert!(unknown.is_empty(), "{unknown:?}");
        // A search page names no paper, and only a link has a query.
        assert_eq!(parse_identifier("https://pubmed.ncbi.nlm.nih.gov/?term=32939066"), None);
        assert_eq!(parse_identifier("32939066?text"), None);
    }

    #[test]
    fn identifiers() {
        assert_eq!(parse_identifier(" https://doi.org/10.1038/S41586-020-2649-2 "), Some(Identifier::Doi("10.1038/s41586-020-2649-2".into())));
        assert_eq!(parse_identifier("PMID: 32939066"), Some(Identifier::Pmid("32939066".into())));
        assert_eq!(parse_identifier("32939066"), Some(Identifier::Pmid("32939066".into())));
        assert_eq!(parse_identifier("hello"), None);
        let (found, unknown) = parse_identifiers("https://doi.org/10.1000/A, 10.1000/b\tPMID: 32939066\n\n10.1000/a；doi:10.1002/(sici)1097-4571(199009)41:6<391::aid-asi1>3.0.co;2-9\nhello 32939066");
        assert_eq!(found, vec![Identifier::Doi("10.1000/a".into()), Identifier::Doi("10.1000/b".into()), Identifier::Pmid("32939066".into()), Identifier::Doi("10.1002/(sici)1097-4571(199009)41:6<391::aid-asi1>3.0.co;2-9".into())]);
        assert_eq!(unknown, vec!["hello"]);
        assert_eq!(crossref_url("10.1000/a b"), "https://api.crossref.org/works/10.1000/a%20b");
        assert!(europepmc_url(&Identifier::Pmid("1".into())).contains("EXT_ID%3A1%20AND%20SRC%3AMED"));
    }

    #[test]
    fn crossref() {
        let body = json!({"message": {
            "title": ["Array programming with <i>NumPy</i>"], "DOI": "10.1038/S41586-020-2649-2", "type": "journal-article",
            "author": [{"given": "Charles R.", "family": "Harris"}, {"name": "The NumPy Team"}],
            "container-title": ["Nature"], "issued": {"date-parts": [[2020, 9, 16]]}, "volume": "585", "issue": "7825", "page": "357-362",
            "abstract": "<jats:title>Abstract</jats:title><jats:p>Arrays are &amp; will be.</jats:p>", "URL": "https://doi.org/10.1038/s41586-020-2649-2"
        }});
        let p = crossref_paper(&body).unwrap();
        assert_eq!(p.title, "Array programming with NumPy");
        assert_eq!(p.authors, "Harris, Charles R.; The NumPy Team");
        assert_eq!((p.journal.as_str(), p.year, p.doi.as_str()), ("Nature", Some(2020), "10.1038/s41586-020-2649-2"));
        assert_eq!(p.abstract_text, "Arrays are & will be.");
        assert_eq!(p.publication_status, "published");
        assert_eq!((p.volume.as_str(), p.issue.as_str(), p.pages.as_str()), ("585", "7825", "357-362"));
        // Without pages, the article's number.
        let numbered = crossref_paper(&json!({"message": {"title": ["T"], "volume": 12, "article-number": "e1234"}})).unwrap();
        assert_eq!((numbered.volume.as_str(), numbered.issue.as_str(), numbered.pages.as_str()), ("12", "", "e1234"));
        assert!(crossref_paper(&json!({"message": {}})).is_none());
        // What Crossref has under 10.1073/pnas: the journal.
        assert!(crossref_paper(&json!({"message": {"title": ["Proceedings of the National Academy of Sciences"], "DOI": "10.1073/pnas", "type": "journal"}})).is_none());
    }

    #[test]
    fn europepmc_and_merge() {
        let body = json!({"resultList": {"result": [{
            "title": "Array programming with NumPy.", "authorString": "Harris CR, Millman KJ.", "pubYear": "2020",
            "journalInfo": {"journal": {"title": "Nature"}, "volume": "585", "issue": "7825"}, "pageInfo": "357-362", "doi": "10.1038/s41586-020-2649-2", "pmid": "32939066", "abstractText": "Text."
        }]}});
        let p = europepmc_paper(&body).unwrap();
        // Names written family name first get their comma, so the family name is not taken for CR.
        assert_eq!((p.title.as_str(), p.authors.as_str(), p.pmid.as_str()), ("Array programming with NumPy", "Harris, CR; Millman, KJ", "32939066"));
        // Europe PMC writes a title's italics as entities, which are no part of the title.
        let escaped = europepmc_hit(&json!({"title": "Transcriptional dynamics in adult &lt;i&gt;Drosophila&lt;/i&gt; neurons."})).unwrap();
        assert_eq!(escaped.title, "Transcriptional dynamics in adult Drosophila neurons");
        assert_eq!(p.citation(), "Harris and Millman, 2020");
        assert_eq!((p.volume.as_str(), p.issue.as_str(), p.pages.as_str()), ("585", "7825", "357-362"));
        // The short record keeps them beside the title.
        let short = europepmc_hit(&json!({"title": "T", "journalTitle": "Nature", "journalVolume": "585", "issue": "7825", "pageInfo": "357-62"})).unwrap();
        assert_eq!((short.volume.as_str(), short.issue.as_str(), short.pages.as_str()), ("585", "7825", "357-362"));
        // With the parts of each name, those are kept; a group is named as it is.
        let listed = json!({"title": "T", "authorString": "Harris CR, de Melo AV.", "authorList": {"author": [
            {"fullName": "Harris CR", "firstName": "Charles R", "lastName": "Harris", "initials": "CR"},
            {"fullName": "de Melo AV", "lastName": "de Melo", "initials": "AV"},
            {"fullName": "Marín-Sanz M"},
            {"collectiveName": "NumPy Team"},
        ]}});
        assert_eq!(europepmc_hit(&listed).unwrap().authors, "Harris, Charles R; de Melo, AV; Marín-Sanz, M; NumPy Team");
        let merged = merge_lookup(Paper { title: "T".into(), doi: "10.1038/s41586-020-2649-2".into(), ..Default::default() }, p);
        assert_eq!((merged.title.as_str(), merged.pmid.as_str(), merged.year), ("T", "32939066", Some(2020)));
        assert_eq!((merged.journal.as_str(), merged.volume.as_str(), merged.pages.as_str()), ("Nature", "585", "357-362"));
        // Another journal's volume and pages are not this one's.
        let other = merge_lookup(Paper { title: "T".into(), journal: "bioRxiv".into(), ..Default::default() }, short);
        assert_eq!((other.journal.as_str(), other.volume.as_str(), other.pages.as_str()), ("bioRxiv", "", ""));
        assert!(europepmc_paper(&json!({"resultList": {"result": []}})).is_none());
    }

    #[test]
    fn doi_in_text() {
        assert_eq!(find_doi("Nature 585 (2020). https://doi.org/10.1038/s41586-020-2649-2\nmore"), Some("10.1038/s41586-020-2649-2".into()));
        assert_eq!(find_doi("version 10.2 of 10.5 items"), None);
        // Brackets that close are the DOI's own (old Elsevier ones); the text's are not.
        assert_eq!(find_doi("Cell 100, 57 (doi:10.1016/S0092-8674(00)81683-9) 2000"), Some("10.1016/s0092-8674(00)81683-9".into()));
        assert_eq!(find_doi("see 10.1038/s41586-020-2649-2(Fig. 1"), Some("10.1038/s41586-020-2649-2".into()));
    }

    #[test]
    fn doi_of_a_supplement_address_and_over_a_line_break() {
        let whole = Some("10.1073/pnas.2622116123".to_string());
        // As the first page of a PNAS paper has it: the supplement's address, before the DOI at the foot.
        let page = "supporting information online at\nhttps://www.pnas.org/lookup/suppl/doi:10.1073/pnas.\n2622116123/-/DCSupplemental.\nPublished December 7, 2026.";
        assert_eq!(find_doi(page), whole);
        assert_eq!(find_doi(&page.replace("pnas.\n", "pnas.")), whole);
        assert_eq!(find_doi(&page.replace('\n', " \r\n ")), whole);
        assert_eq!(find_dois(&format!("{page}\nhttps://doi.org/10.1073/pnas.2622116123 1 of 12")), vec!["10.1073/pnas.2622116123"]);
        assert_eq!(find_dois("Zenodo. https://doi.org/10.5281/\nzenodo.18828033. Deposited; 10.1038/s41586-\n020-2649-2"), vec!["10.5281/zenodo.18828033", "10.1038/s41586-020-2649-2"]);
        // A full stop that ends the sentence is not the DOI's, unless the whole DOI stands elsewhere.
        assert_eq!(find_doi("doi:10.1126/science.abc1234.\n2020 The Authors"), Some("10.1126/science.abc1234".into()));
        assert_eq!(find_doi("doi:10.1016/j.cell.2020.\n01.001\nhttps://doi.org/10.1016/j.cell.2020.01.001"), Some("10.1016/j.cell.2020.01.001".into()));
        assert_eq!(find_doi("doi:10.1126/science.abc1234\n2020 The Authors"), Some("10.1126/science.abc1234".into()));
    }

    #[test]
    fn a_title_is_found_on_its_pages_and_not_on_anothers() {
        let page = "EVOLUTION OPEN ACCESS\nRepeated divergence of 13- and 17-year cicada life cy-\ncles\nthrough nonidentical genomic changes\nYoshifumi Arakia,b";
        assert_eq!(title_shown("Repeated divergence of 13- and 17-year cicada life cycles through <i>nonidentical</i> genomic changes", page), 1.);
        // A symbol the page's text lost costs its own word only.
        assert!(title_shown("Repeated divergence of β-type and 17-year cicada life cycles through nonidentical genomic changes", page) >= TITLE_SHOWN);
        assert!(title_shown("Independent divergence of 13- and 17-yr periodical cicadas through three parallel changes", page) < TITLE_SHOWN);
        // A short title is there whole or not at all.
        assert_eq!(title_shown("The dawn of spatial omics", "the spatial transcriptomics of the day"), 0.);
        assert!(title_shown("水稻根系单细胞转录组图谱的构建与分析", "植物学报\n水稻根系单细胞转录\n组图谱的构建和分析") >= TITLE_SHOWN);
        assert_eq!(title_shown("水稻根系单细胞转录组图谱的构建", "小麦抗病基因的克隆"), 0.);
        let taken_back = Paper { title: "RETRACTED ARTICLE: Cicada life cycles".into(), ..Default::default() };
        assert!(is_of(&taken_back, "Cicada life\ncycles"));
    }

    #[test]
    fn a_pdf_is_the_paper_whose_title_it_shows() {
        let asked = std::cell::RefCell::new(vec![]);
        let fetch = |url: &str| -> Result<String, String> {
            if !url.contains("crossref") { return Err("404".into()) }
            asked.borrow_mut().push(url.rsplit("works/").next().unwrap_or("").to_string());
            let title = if url.contains("cited") { "Another work that this one cites at its beginning" } else if url.contains("own") { "Repeated divergence of cicada life cycles" } else { return Err("404".into()) };
            Ok(json!({"message": {"title": [title], "type": "journal-article"}}).to_string())
        };
        let pages = |dois: &str| vec![format!("Repeated divergence of\ncicada life cycles\n{dois}")];
        // The first DOI printed is of a work it cites: the next is asked about.
        let found = recognise(&pages("10.1000/cited.1 10.1000/own.1"), &fetch);
        assert_eq!(found.paper.unwrap().title, "Repeated divergence of cicada life cycles");
        assert_eq!(*asked.borrow(), ["10.1000/cited.1", "10.1000/own.1"]);
        // Another work's record is not taken, nor its DOI; one no database knows is kept as printed.
        let found = recognise(&pages("10.1000/cited.1"), &fetch);
        assert!(found.paper.is_none() && found.doi.is_none());
        let found = recognise(&pages("10.1000/cited.1 10.3969/j.issn.1"), &fetch);
        assert_eq!((found.paper.is_none(), found.doi.as_deref()), (true, Some("10.3969/j.issn.1")));
        // Without a network one DOI is asked about, not all.
        asked.borrow_mut().clear();
        let tries = std::cell::Cell::new(0);
        let found = recognise(&pages("10.1000/own.1 10.1000/own.2"), &|_: &str| { tries.set(tries.get() + 1); Err("连不上".to_string()) });
        assert_eq!((found.doi.as_deref(), tries.get()), (Some("10.1000/own.1"), 2));
    }

    #[test]
    fn a_book_keeps_its_own_record_unless_a_doi_is_the_books() {
        let fetch = |url: &str| -> Result<String, String> {
            if !url.contains("crossref") { return Err("404".into()) }
            let title = if url.contains("cited") { "Another work that this one cites at its beginning" } else { "Roots and Water in Dry Soil: A Field Guide" };
            Ok(json!({"message": {"title": [title], "type": "book", "publisher": "Press"}}).to_string())
        };
        let own = |doi: &str| Some(Paper { title: "Roots and Water in Dry Soil".into(), doi: doi.into(), authors: "Ann Lee".into(), ..Default::default() });
        // A work cited on the first page is not the book.
        assert_eq!(recognise_book(own(""), &["see 10.1000/cited.1".to_string()], &fetch).unwrap().authors, "Ann Lee");
        // The subtitle the file leaves out makes no other book of it.
        assert_eq!(recognise_book(own("10.1000/own.1"), &[], &fetch).unwrap().title, "Roots and Water in Dry Soil: A Field Guide");
        assert_eq!(recognise_book(own("10.1000/own.1"), &[], &|_: &str| Err("连不上".to_string())).unwrap().authors, "Ann Lee");
        assert!(recognise_book(None, &[], &fetch).is_none());
    }
}
