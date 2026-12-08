//! 被引: the works that cite a paper, and how many there are, as a citation index knows them. Several indexes can
//! say it (`Source`), each asked the same two things: the paper as it holds it, by DOI or PMID (`Source::work`), and a
//! page of the works citing it (`Source::citing`). `cited_by` asks them in turn and the first that answers is the one
//! shown, the others' failures said beside it, so one index out of service, out of its free allowance or not knowing
//! the paper leaves the others. Every later page is asked of the index that gave the first (`Work::source`).
//!
//! Each counts what it has read of the world's reference lists, and they differ: OpenAlex is near Crossref and below
//! Google Scholar, Semantic Scholar a little over OpenAlex, Europe PMC holds the life sciences alone and counts
//! perhaps a sixth of OpenAlex for a paper read outside them. So a count is always said with the index it is of.
//! None is asked with a key or the asker's address (Europe PMC is told the contact address of 设置 › 网络 when there is
//! one, as for its searches, `sources::identified`); a caller shares the free allowance of its network's address.
//!
//! A work is said as a reference list would write it (`Citing::entry`), so it is known among a library's papers as an
//! entry of a list is (`reflist::Shelf`) and taken in as one. The fetching is the caller's (`sources::Fetch`).

use crate::lookup::encode;
use crate::model::{Paper, normalize_doi, strip_markup};
use crate::reflist::{Entry, Shelf};
use crate::sources::Fetch;
use serde_json::Value;

/// The most works one page may hold: OpenAlex's most, the smallest of the indexes'.
pub const MOST: usize = 200;
/// The works a page holds when nothing else is asked.
pub const PAGE: usize = 50;

/// A citation index that says who cites a paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    OpenAlex,
    EuropePmc,
    SemanticScholar,
}

impl Source {
    /// In the order they are asked: OpenAlex knows most and sorts; Europe PMC is steady but holds the life sciences
    /// alone; Semantic Scholar refuses most requests without a key (HTTP 429), so it is the last resort.
    pub const ALL: [Source; 3] = [Source::OpenAlex, Source::EuropePmc, Source::SemanticScholar];
    pub const KEYS: [&str; 3] = ["openalex", "europepmc", "semanticscholar"];

    pub fn key(self) -> &'static str {
        match self {
            Source::OpenAlex => "openalex",
            Source::EuropePmc => "europepmc",
            Source::SemanticScholar => "semanticscholar",
        }
    }

    pub fn from_key(key: &str) -> Option<Source> {
        Source::ALL.into_iter().find(|source| source.key() == key.trim().to_lowercase())
    }

    /// The name it is shown by.
    pub fn name(self) -> &'static str {
        match self {
            Source::OpenAlex => "OpenAlex",
            Source::EuropePmc => "Europe PMC",
            Source::SemanticScholar => "Semantic Scholar",
        }
    }

    /// Whether it lists the citing works in the order asked; the others list them as they keep them.
    pub fn sorts(self) -> bool {
        self == Source::OpenAlex
    }

    /// What to ask it about a paper: by its DOI, else its PMID. None for a paper with neither.
    pub fn work_url(self, paper: &Paper) -> Option<String> {
        let (doi, pmid) = (normalize_doi(&paper.doi), paper.pmid.trim().to_string());
        if doi.is_empty() && pmid.is_empty() { return None }
        Some(match self {
            Source::OpenAlex => format!("https://api.openalex.org/works/{}?select=id,cited_by_count", if doi.is_empty() { format!("pmid:{}", encode(&pmid)) } else { format!("doi:{}", encode(&doi)) }),
            Source::EuropePmc => {
                let query = if doi.is_empty() { format!("EXT_ID:{pmid} AND SRC:MED") } else { format!("DOI:\"{doi}\"") };
                format!("https://www.ebi.ac.uk/europepmc/webservices/rest/search?query={}&resultType=lite&format=json&pageSize=1", encode(&query))
            }
            Source::SemanticScholar => format!("https://api.semanticscholar.org/graph/v1/paper/{}?fields=paperId,citationCount", if doi.is_empty() { format!("PMID:{}", encode(&pmid)) } else { format!("DOI:{}", encode(&doi)) }),
        })
    }

    /// Its reply about a paper.
    pub fn read_work(self, reply: &Value) -> Option<Work> {
        let (id, cited) = match self {
            Source::OpenAlex => {
                let id = reply["id"].as_str()?.rsplit('/').next()?.to_string();
                (id.starts_with('W').then_some(id)?, reply["cited_by_count"].as_u64())
            }
            // A record of Europe PMC is known by where it is kept and its number there: MED for PubMed, PPR for a preprint.
            Source::EuropePmc => {
                let record = reply["resultList"]["result"].get(0)?;
                (format!("{}/{}", record["source"].as_str()?, record["id"].as_str()?), record["citedByCount"].as_u64())
            }
            Source::SemanticScholar => (reply["paperId"].as_str().filter(|id| !id.is_empty())?.to_string(), reply["citationCount"].as_u64()),
        };
        Some(Work { source: self, id, cited: cited.unwrap_or(0) })
    }

    /// What to ask it for the works citing `work`: page `page` (from 1) of `per`, in `order` where it sorts.
    pub fn citing_url(self, work: &str, order: Order, page: usize, per: usize) -> String {
        let (page, per) = (page.max(1), per.clamp(1, MOST));
        match self {
            Source::OpenAlex => format!("https://api.openalex.org/works?filter=cites:{}&sort={}&per-page={per}&page={page}&select=id,doi,display_name,publication_year,cited_by_count,authorships,primary_location,ids", encode(work), order.sort()),
            Source::EuropePmc => format!("https://www.ebi.ac.uk/europepmc/webservices/rest/{work}/citations?page={page}&pageSize={per}&format=json"),
            Source::SemanticScholar => format!("https://api.semanticscholar.org/graph/v1/paper/{}/citations?fields=title,year,venue,authors,externalIds,citationCount&offset={}&limit={per}", encode(work), (page - 1) * per),
        }
    }

    /// Its reply with the works citing a paper. `cited` is the paper's count, for an index whose list says no total.
    pub fn read_citing(self, reply: &Value, cited: u64) -> Page {
        let words = |value: &Value| strip_markup(value.as_str().unwrap_or("")).split_whitespace().collect::<Vec<_>>().join(" ");
        let year = |value: &Value| value.as_i64().or_else(|| value.as_str()?.trim().parse().ok()).and_then(|year| i32::try_from(year).ok());
        let names = |names: Vec<&str>| names.into_iter().map(|name| name.trim().trim_end_matches('.').trim().to_string()).filter(|name| !name.is_empty()).collect::<Vec<_>>();
        match self {
            Source::OpenAlex => Page {
                total: reply["meta"]["count"].as_u64().unwrap_or(0),
                citing: reply["results"].as_array().into_iter().flatten().map(|work| Citing {
                    title: words(&work["display_name"]),
                    authors: names(work["authorships"].as_array().into_iter().flatten().filter_map(|a| a["author"]["display_name"].as_str().or_else(|| a["raw_author_name"].as_str())).collect()),
                    year: year(&work["publication_year"]),
                    journal: words(&work["primary_location"]["source"]["display_name"]),
                    doi: work["doi"].as_str().map(normalize_doi).unwrap_or_default(),
                    pmid: work["ids"]["pmid"].as_str().map(|pmid| pmid.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()).unwrap_or_default(),
                    cited: work["cited_by_count"].as_u64().unwrap_or(0),
                }).collect(),
            },
            Source::EuropePmc => Page {
                total: reply["hitCount"].as_u64().unwrap_or(0),
                citing: reply["citationList"]["citation"].as_array().into_iter().flatten().map(|work| Citing {
                    title: words(&work["title"]),
                    authors: names(work["authorString"].as_str().unwrap_or("").split(", ").collect()),
                    year: year(&work["pubYear"]),
                    journal: words(&work["journalAbbreviation"]),
                    // It writes no DOI here; a PubMed record's number is its PMID.
                    doi: String::new(),
                    pmid: if work["source"].as_str() == Some("MED") { work["id"].as_str().unwrap_or("").to_string() } else { String::new() },
                    cited: work["citedByCount"].as_u64().unwrap_or(0),
                }).collect(),
            },
            Source::SemanticScholar => Page {
                total: cited,
                citing: reply["data"].as_array().into_iter().flatten().map(|row| &row["citingPaper"]).filter(|work| work["title"].is_string()).map(|work| Citing {
                    title: words(&work["title"]),
                    authors: names(work["authors"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect()),
                    year: year(&work["year"]),
                    journal: words(&work["venue"]),
                    doi: work["externalIds"]["DOI"].as_str().map(normalize_doi).unwrap_or_default(),
                    pmid: work["externalIds"]["PubMed"].as_str().unwrap_or("").to_string(),
                    cited: work["citationCount"].as_u64().unwrap_or(0),
                }).collect(),
            },
        }
    }

    fn ask(self, url: &str, fetch: Fetch) -> Result<Value, String> {
        let body = fetch(url).map_err(|error| if error.contains("404") { self.unknown() } else { format!("{}：{error}", self.name()) })?;
        let reply: Value = serde_json::from_str(&body).map_err(|_| format!("{}：回复读不出来。", self.name()))?;
        // Semantic Scholar says a refusal in a reply of its own.
        if let Some(said) = reply["error"].as_str().or_else(|| reply["message"].as_str()).filter(|_| self == Source::SemanticScholar) {
            return Err(if said.contains("not found") { self.unknown() } else { format!("{}：{said}", self.name()) });
        }
        Ok(reply)
    }

    fn unknown(self) -> String {
        format!("{} 里没有这篇文献。", self.name())
    }

    /// The paper as it holds it; sends the paper's DOI or PMID.
    pub fn work(self, paper: &Paper, fetch: Fetch) -> Result<Work, String> {
        let Some(url) = self.work_url(paper) else { return Err(NO_NUMBER.into()) };
        self.read_work(&self.ask(&url, fetch)?).ok_or_else(|| self.unknown())
    }

    /// A page of the works citing `work`, which must be one of its own.
    pub fn citing(self, work: &Work, order: Order, page: usize, per: usize, fetch: Fetch) -> Result<Page, String> {
        debug_assert_eq!(work.source, self);
        Ok(self.read_citing(&self.ask(&self.citing_url(&work.id, order, page, per), fetch)?, work.cited))
    }
}

/// Said of a paper no index can be asked about.
pub const NO_NUMBER: &str = "这篇文献没有 DOI 或 PMID，没法查被引。";

/// Which of the citing works come first, where the index sorts (`Source::sorts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Order {
    /// Those cited most themselves: where the paper's ideas went furthest.
    #[default]
    Cited,
    /// The newest: what is being done with it now.
    Newest,
}

impl Order {
    pub const KEYS: [&str; 2] = ["cited", "newest"];

    pub fn key(self) -> &'static str {
        match self {
            Order::Cited => "cited",
            Order::Newest => "newest",
        }
    }

    pub fn from_key(key: &str) -> Option<Order> {
        match key.trim() {
            "cited" => Some(Order::Cited),
            "newest" => Some(Order::Newest),
            _ => None,
        }
    }

    fn sort(self) -> &'static str {
        match self {
            Order::Cited => "cited_by_count:desc",
            Order::Newest => "publication_date:desc",
        }
    }
}

/// A paper as an index holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    pub source: Source,
    /// Its id there: OpenAlex's `W2919115771`, Europe PMC's `MED/26017442`, Semantic Scholar's hash.
    pub id: String,
    /// How many works the index knows to cite it.
    pub cited: u64,
}

/// A work that cites the paper.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Citing {
    pub title: String,
    /// Every author by the name the index shows, in their order.
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub journal: String,
    /// Bare and in lower case, as `normalize_doi` makes it; empty when it has none or the index does not say it.
    pub doi: String,
    pub pmid: String,
    /// How many works cite this one in turn.
    pub cited: u64,
}

impl Citing {
    /// The authors on one line: the first three, then 「et al.」.
    pub fn authors_short(&self) -> String {
        let mut said = self.authors.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        if self.authors.len() > 3 { said.push_str(" et al.") }
        said
    }

    /// The work as a reference list would write it: authors, title, journal, year.
    pub fn text(&self) -> String {
        let mut parts: Vec<String> = vec![];
        if !self.authors.is_empty() { parts.push(self.authors_short().trim_end_matches('.').to_string()) }
        if !self.title.is_empty() { parts.push(self.title.trim_end_matches('.').to_string()) }
        let place = [self.journal.clone(), self.year.map(|year| year.to_string()).unwrap_or_default()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ");
        if !place.is_empty() { parts.push(place) }
        let mut text = parts.join(". ");
        if !text.is_empty() { text.push('.') }
        text
    }

    /// The work as an entry of a reference list, to be known among a library's papers and taken in as one.
    pub fn entry(&self) -> Entry {
        Entry { text: self.text(), doi: self.doi.clone(), ..Default::default() }
    }
}

/// One page of the works that cite a paper.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// How many works the index lists in all: near `Work::cited`, which some count apart.
    pub total: u64,
    pub citing: Vec<Citing>,
}

/// What `cited_by` found: the paper in the index that answered, a page of its citing works (none when none was
/// asked for), and why the indexes asked before it did not answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub work: Work,
    pub page: Option<Page>,
    pub passed: Vec<String>,
}

/// Who cites `paper`, asked of `sources` in turn: the first that knows the paper and lists its citing works answers.
/// `per` of 0 asks for the count alone. The error says what each index said.
pub fn cited_by(paper: &Paper, sources: &[Source], order: Order, page: usize, per: usize, fetch: Fetch) -> Result<Found, String> {
    if sources.iter().all(|source| source.work_url(paper).is_none()) { return Err(NO_NUMBER.into()) }
    let mut passed = vec![];
    for &source in sources {
        let asked = source.work(paper, fetch).and_then(|work| {
            if per == 0 || work.cited == 0 { return Ok((work, None)) }
            let page = source.citing(&work, order, page, per, fetch)?;
            Ok((work, Some(page)))
        });
        match asked {
            Ok((work, page)) => return Ok(Found { work, page, passed }),
            Err(error) => passed.push(error),
        }
    }
    Err(passed.join(""))
}

impl Citing {
    /// The work as a record of a library: what the index said of it, nothing made up. Its abstract is not among it;
    /// 补全 or a lookup by its DOI brings that.
    pub fn paper(&self, source: Source) -> Paper {
        Paper {
            title: self.title.clone(),
            authors: self.authors.join("; "),
            year: self.year,
            journal: self.journal.clone(),
            doi: self.doi.clone(),
            pmid: self.pmid.clone(),
            source: source.name().to_string(),
            ..Default::default()
        }
    }
}

/// The record a library made of the works citing `cited` starts with: the paper itself, what the index knows of it,
/// so that 引文图 there draws who cites it. Only what tells which paper it is goes with it; nothing of the library
/// it is in (its tags, notes, fields, files, decisions).
pub fn cited_copy(cited: &Paper) -> Paper {
    Paper {
        title: cited.title.clone(),
        doi: cited.doi.clone(),
        pmid: cited.pmid.clone(),
        authors: cited.authors.clone(),
        year: cited.year,
        journal: cited.journal.clone(),
        volume: cited.volume.clone(),
        issue: cited.issue.clone(),
        pages: cited.pages.clone(),
        publication_status: cited.publication_status.clone(),
        url: cited.url.clone(),
        abstract_text: cited.abstract_text.clone(),
        source: cited.source.clone(),
        ..Default::default()
    }
}

/// The name a library of the works citing `cited` is given when the person gives none: 「引用：」 and its title, cut
/// to what a library's name may hold.
pub fn library_name(cited: &Paper) -> String {
    let title: String = cited.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = title.chars().take(40).collect();
    format!("引用：{short}{}", if title.chars().count() > 40 { "…" } else { "" })
}

/// The paper of a library each work is.
pub fn holding(citing: &[Citing], papers: &[Paper]) -> Vec<Option<String>> {
    let shelf = Shelf::of(papers);
    citing.iter().map(|work| {
        let by_pmid = (!work.pmid.is_empty()).then(|| papers.iter().find(|paper| paper.pmid.trim() == work.pmid)).flatten();
        by_pmid.map(|paper| paper.id.clone()).or_else(|| shelf.holds(&work.entry()))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn openalex() -> Value {
        json!({"meta": {"count": 108043}, "results": [
            {"id": "https://openalex.org/W2899283552", "doi": "https://doi.org/10.1016/J.JCP.2018.10.045", "display_name": "Physics-informed neural networks: A deep learning <i>framework</i>", "publication_year": 2018, "cited_by_count": 29545,
             "authorships": [{"author": {"display_name": "Maziar Raissi"}}, {"author": {"display_name": "Paris Perdikaris"}}, {"author": {"display_name": "George Em Karniadakis"}}, {"author": {"display_name": "A. Fourth"}}],
             "primary_location": {"source": {"display_name": "Journal of Computational Physics"}}, "ids": {"pmid": "https://pubmed.ncbi.nlm.nih.gov/31234567"}},
            {"id": "https://openalex.org/W1", "doi": null, "display_name": "A preprint", "publication_year": null, "cited_by_count": 0, "authorships": [], "primary_location": null, "ids": {}}
        ]})
    }

    fn paper(doi: &str, pmid: &str) -> Paper {
        Paper { doi: doi.into(), pmid: pmid.into(), ..Default::default() }
    }

    #[test]
    fn a_paper_is_asked_for_by_its_doi_else_its_pmid() {
        assert_eq!(Source::OpenAlex.work_url(&paper("https://doi.org/10.1038/Nature14539", "1")).unwrap(), "https://api.openalex.org/works/doi:10.1038/nature14539?select=id,cited_by_count");
        assert_eq!(Source::OpenAlex.work_url(&paper("", "25327196")).unwrap(), "https://api.openalex.org/works/pmid:25327196?select=id,cited_by_count");
        assert_eq!(Source::EuropePmc.work_url(&paper("10.1038/nature14539", "")).unwrap(), "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query=DOI%3A%2210.1038/nature14539%22&resultType=lite&format=json&pageSize=1");
        assert!(Source::EuropePmc.work_url(&paper("", "26017442")).unwrap().contains("query=EXT_ID%3A26017442%20AND%20SRC%3AMED"));
        assert_eq!(Source::SemanticScholar.work_url(&paper("10.1038/nature14539", "")).unwrap(), "https://api.semanticscholar.org/graph/v1/paper/DOI:10.1038/nature14539?fields=paperId,citationCount");
        assert!(Source::ALL.iter().all(|source| source.work_url(&paper("", "")).is_none()));
        assert_eq!(Source::KEYS.map(|key| Source::from_key(key).unwrap().key()), Source::KEYS);
    }

    #[test]
    fn each_index_says_the_paper_its_own_way() {
        assert_eq!(Source::OpenAlex.read_work(&json!({"id": "https://openalex.org/W2919115771", "cited_by_count": 113522})), Some(Work { source: Source::OpenAlex, id: "W2919115771".into(), cited: 113522 }));
        assert_eq!(Source::OpenAlex.read_work(&json!({"error": "x"})), None);
        let europe = json!({"resultList": {"result": [{"id": "26017442", "source": "MED", "pmid": "26017442", "citedByCount": 19644}]}});
        assert_eq!(Source::EuropePmc.read_work(&europe), Some(Work { source: Source::EuropePmc, id: "MED/26017442".into(), cited: 19644 }));
        assert_eq!(Source::EuropePmc.read_work(&json!({"resultList": {"result": []}})), None);
        assert_eq!(Source::SemanticScholar.read_work(&json!({"paperId": "d860", "citationCount": 23496})).map(|work| (work.id, work.cited)), Some(("d860".into(), 23496)));
    }

    #[test]
    fn the_citing_works_are_asked_a_page_at_a_time() {
        assert_eq!(Source::OpenAlex.citing_url("W2", Order::Cited, 1, 50), "https://api.openalex.org/works?filter=cites:W2&sort=cited_by_count:desc&per-page=50&page=1&select=id,doi,display_name,publication_year,cited_by_count,authorships,primary_location,ids");
        assert!(Source::OpenAlex.citing_url("W2", Order::Newest, 3, 999).contains("sort=publication_date:desc&per-page=200&page=3"));
        assert_eq!(Source::EuropePmc.citing_url("MED/26017442", Order::Newest, 2, 20), "https://www.ebi.ac.uk/europepmc/webservices/rest/MED/26017442/citations?page=2&pageSize=20&format=json");
        assert!(Source::SemanticScholar.citing_url("d860", Order::Cited, 3, 20).ends_with("/paper/d860/citations?fields=title,year,venue,authors,externalIds,citationCount&offset=40&limit=20"));
        assert_eq!(Order::KEYS.map(|key| Order::from_key(key).unwrap().key()), Order::KEYS);
    }

    #[test]
    fn a_citing_work_is_read_from_each_index_and_written_as_an_entry() {
        let page = Source::OpenAlex.read_citing(&openalex(), 0);
        assert_eq!(page.total, 108043);
        let first = &page.citing[0];
        assert_eq!(first.title, "Physics-informed neural networks: A deep learning framework");
        assert_eq!((first.doi.as_str(), first.pmid.as_str(), first.year, first.cited), ("10.1016/j.jcp.2018.10.045", "31234567", Some(2018), 29545));
        assert_eq!(first.text(), "Maziar Raissi, Paris Perdikaris, George Em Karniadakis et al. Physics-informed neural networks: A deep learning framework. Journal of Computational Physics, 2018.");
        assert_eq!(page.citing[1].text(), "A preprint.");
        let europe = json!({"hitCount": 19344, "citationList": {"citation": [
            {"source": "MED", "id": "42878764", "title": "Artificial Intelligence in Proteomics.", "authorString": "Basse K, Szeitz B, Suits F, Horvatovich P.", "journalAbbreviation": "Methods Mol Biol", "pubYear": 2027, "citedByCount": 0},
            {"source": "PPR", "id": "PPR1", "title": "A preprint", "authorString": "", "pubYear": "2026", "citedByCount": 2},
        ]}});
        let page = Source::EuropePmc.read_citing(&europe, 0);
        assert_eq!(page.total, 19344);
        assert_eq!(page.citing[0].authors, ["Basse K", "Szeitz B", "Suits F", "Horvatovich P"]);
        assert_eq!((page.citing[0].pmid.as_str(), page.citing[0].year, page.citing[1].pmid.as_str(), page.citing[1].year), ("42878764", Some(2027), "", Some(2026)));
        assert_eq!(page.citing[0].text(), "Basse K, Szeitz B, Suits F et al. Artificial Intelligence in Proteomics. Methods Mol Biol, 2027.");
        let scholar = json!({"offset": 0, "data": [
            {"citingPaper": {"paperId": "a", "title": "Deep nets", "year": 2020, "venue": "NeurIPS", "authors": [{"name": "Ada Lovelace"}], "externalIds": {"DOI": "10.5/X", "PubMed": "77"}, "citationCount": 5}},
            {"citingPaper": {"paperId": null, "title": null}},
        ]});
        let page = Source::SemanticScholar.read_citing(&scholar, 23496);
        assert_eq!((page.total, page.citing.len()), (23496, 1));
        assert_eq!((page.citing[0].doi.as_str(), page.citing[0].pmid.as_str(), page.citing[0].journal.as_str()), ("10.5/x", "77", "NeurIPS"));
    }

    #[test]
    fn a_citing_work_is_known_in_the_library_by_doi_pmid_or_title() {
        let page = Source::OpenAlex.read_citing(&openalex(), 0);
        let held = |paper: Paper| holding(&page.citing, &[Paper { id: "p".into(), ..paper }]);
        assert_eq!(held(Paper { doi: "10.1016/j.jcp.2018.10.045".into(), title: "x".into(), ..Default::default() }), [Some("p".into()), None]);
        assert_eq!(held(Paper { pmid: "31234567".into(), title: "x".into(), ..Default::default() }), [Some("p".into()), None]);
        assert_eq!(held(Paper { title: "Physics-informed neural networks: a deep learning framework".into(), ..Default::default() }), [Some("p".into()), None]);
        assert_eq!(held(Paper { title: "Something else entirely, at length".into(), ..Default::default() }), [None, None]);
    }

    #[test]
    fn a_citing_work_becomes_a_record_and_the_cited_paper_a_bare_copy() {
        let work = &Source::OpenAlex.read_citing(&openalex(), 0).citing[0];
        let paper = work.paper(Source::OpenAlex);
        assert_eq!((paper.authors.as_str(), paper.source.as_str(), paper.doi.as_str(), paper.year), ("Maziar Raissi; Paris Perdikaris; George Em Karniadakis; A. Fourth", "OpenAlex", "10.1016/j.jcp.2018.10.045", Some(2018)));
        let cited = Paper { id: "P1".into(), title: "Array programming with NumPy".into(), doi: "10.1038/x".into(), tags: vec!["mine".into()], notes: "n".into(), starred: true, screening: "included".into(), ..Default::default() };
        let copy = cited_copy(&cited);
        assert_eq!((copy.id.as_str(), copy.title.as_str(), copy.doi.as_str(), copy.tags.len(), copy.notes.as_str(), copy.starred, copy.screening.as_str()), ("", "Array programming with NumPy", "10.1038/x", 0, "", false, ""));
        assert_eq!(library_name(&cited), "引用：Array programming with NumPy");
        assert_eq!(library_name(&Paper { title: "a ".repeat(30), ..Default::default() }).chars().count(), "引用：".chars().count() + 41);
    }

    #[test]
    fn an_index_that_does_not_answer_passes_to_the_next() {
        let doi = paper("10.1/x", "");
        // OpenAlex is out of its allowance, Europe PMC does not know the paper, Semantic Scholar answers.
        let fetch = |url: &str| -> Result<String, String> {
            if url.contains("openalex") { return Err("api.openalex.org 返回 HTTP 429。".into()) }
            if url.contains("europepmc") { return Ok(json!({"hitCount": 0, "resultList": {"result": []}}).to_string()) }
            if url.contains("/citations?") { return Ok(json!({"data": [{"citingPaper": {"title": "One", "authors": []}}]}).to_string()) }
            Ok(json!({"paperId": "s1", "citationCount": 1}).to_string())
        };
        let found = cited_by(&doi, &Source::ALL, Order::Cited, 1, 20, &fetch).unwrap();
        assert_eq!((found.work.source, found.work.cited), (Source::SemanticScholar, 1));
        assert_eq!(found.page.unwrap().citing[0].title, "One");
        assert_eq!(found.passed, ["OpenAlex：api.openalex.org 返回 HTTP 429。", "Europe PMC 里没有这篇文献。"]);
        // A count alone asks for no list; a paper cited by none asks for none either.
        let asked = std::cell::Cell::new(0);
        let counting = |_: &str| { asked.set(asked.get() + 1); Ok(json!({"id": "https://openalex.org/W1", "cited_by_count": 0}).to_string()) };
        assert_eq!(cited_by(&doi, &Source::ALL, Order::Cited, 1, 20, &counting).unwrap().page, None);
        assert_eq!(asked.get(), 1);
        // When none answers, each says why; a paper none can be asked about asks none.
        let none = |url: &str| -> Result<String, String> { if url.contains("semanticscholar") { Ok(json!({"error": "Paper with id DOI:10.1/x not found"}).to_string()) } else { Err("HTTP 404".into()) } };
        assert_eq!(cited_by(&doi, &Source::ALL, Order::Cited, 1, 20, &none).unwrap_err(), "OpenAlex 里没有这篇文献。Europe PMC 里没有这篇文献。Semantic Scholar 里没有这篇文献。");
        assert_eq!(cited_by(&paper("", ""), &Source::ALL, Order::Cited, 1, 20, &|_| unreachable!()).unwrap_err(), NO_NUMBER);
    }
}
