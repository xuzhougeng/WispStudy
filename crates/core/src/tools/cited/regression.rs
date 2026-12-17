//! Synthetic manuscript and local/offline sources. No live library or provider.
use super::evidence;
use super::tests::call;
use crate::model::{Paper, new_id};
use crate::store::Store;
use crate::tools::tests::{no_download, offline};
use crate::{libraries, tools};
use serde_json::{Value, json};
use std::path::PathBuf;

struct Fixture {
    root: PathBuf,
    store: Store,
    paper: String,
    section: String,
    draft: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).ok();
    }
}

impl Fixture {
    fn new(body: &str) -> Self {
        let root = std::env::temp_dir().join(new_id("wisp-cited-test"));
        let info = libraries::create(&root, "Evidence", "", "green").unwrap();
        let mut store = Store::open(&info.dir).unwrap();
        let paper = store
            .add_paper(Paper {
                title: "Cell type divergence across grasses".into(),
                authors: "Test, A".into(),
                year: Some(2024),
                doi: "10.1234/sample".into(),
                abstract_text: "This study describes root development.".into(),
                ..Default::default()
            })
            .unwrap()
            .id;
        let draft = store.create_manuscript("A review", "en").unwrap();
        let section = draft.sections[0].id.clone();
        store.save_section_body(&section, body).unwrap();
        Self { root, store, paper, section, draft: draft.id }
    }

    fn pages(&mut self, pages: &[&str], kind: &str) -> String {
        let path = self.root.join(format!("{kind}.pdf"));
        std::fs::write(&path, crate::fulltext::text_pdf(pages)).unwrap();
        let file = self.store.import_file(&self.paper, &path, kind).unwrap();
        self.store.save_fulltext_pages(&file.id, &Ok(pages.iter().map(|s| s.to_string()).collect())).unwrap();
        file.id
    }

    fn read(&self) -> Value {
        call(&self.root, "read_manuscript_citations", json!({"resume":true})).unwrap()
    }

    fn save(&self, rev: &Value, results: Value) -> Result<Value, String> {
        call(&self.root, "record_citation_checks", json!({"manuscript":self.draft,"revision":rev,"results":results}))
    }

    fn auto(&self, rev: &Value, results: Value) -> Result<Value, String> {
        call(&self.root, "record_citation_checks", json!({"manuscript":self.draft,"revision":rev,"results":results,"deferInvalid":true}))
    }
}

#[test]
fn affiliations_and_powers_are_not_references() {
    assert_eq!(evidence::typed("Anna Lee^1,2^, John Wu^1^.\n\n^1^ University\n^2^ Equal contributions", "Front matter"), 0);
    assert_eq!(evidence::typed("Root area/base diameter^2^ and A~px~/D~px~^2^. See results^7^ or [42].", "Methods"), 2);
    assert_eq!(evidence::typed("As described [17].", "Front matter"), 1);
    assert!(!crate::fulltext::garbled("中文和数字 1234 Αβγ".repeat(50).chars()));
    assert!(crate::fulltext::garbled("x\u{1}\u{2}".repeat(40).chars()));
}

#[test]
fn page_matches_restore_short_ids_and_distinguish_secondhand_numbers() {
    let mut f = Fixture::new(
        "Genes Solyc06g074910 and MYB were induced [@Test2024].\n\nThe FX399 construct was used [@Test2024].\n\nSamples (GSE215074) were collected [@Test2024].\n\nSVB homologs were enriched [@Test2024].\n\nSolanaceae (30–50 Ma) [@Test2024].",
    );
    f.pages(
        &[
            "bioRxiv preprint\nMYB TF Solyc06g074910\nFig. 4d. Green denotes shared increases.",
            "FX399 was used.",
            "GSE215074",
            "SVBs were detected.",
            "Table 3\nSolanaceae (crown) 30.4 (26.3-34.0)\nSolanaceae (stem) 49.2 (46.2-53.7)",
            "Bell et al. [89] estimated the Solanaceae stem node at 59 Ma. Our estimates differ from these earlier studies.",
            "The Solanaceae tree was analysed with software v. 3.1.2 [101,102] and 95% of samples.",
        ],
        "fulltext",
    );
    let read = f.read();
    for (i, key) in ["Solyc06g074910", "FX399", "GSE215074", "SVB", "Solanaceae"].iter().enumerate() {
        let source = &read["citations"][i]["cites"][0];
        assert!(source["versionWarning"].is_string(), "{read}");
        assert!(source["matches"].as_array().unwrap().iter().any(|item| item["term"] == *key && item["page"] == i + 1), "{source}");
    }
    let matches = &read["citations"][4]["cites"][0]["matches"];
    assert_eq!(matches[0]["page"], 5);
    assert!(matches.as_array().unwrap().iter().any(|v| v["page"] == 6 && v["possibleSecondary"] == true), "{matches}");
}

#[test]
fn anchored_source_and_new_results_are_distinct() {
    let mut f = Fixture::new("Our mutants resembled rcpg [@Test2024]; the other finding was reported [@Other2023].");
    f.pages(&["RCPG regulates detachment of cells in the root cap."], "fulltext");
    let r = f.read();
    assert!(!r["citations"][0]["cites"][0]["focus"].as_str().unwrap().contains("other finding"));
    let incomplete = json!([{"n":1,"verdict":"supported","evidence":[{"source":1,"page":1,"quote":"RCPG regulates detachment"}]}]);
    assert!(f.save(&r["revision"], incomplete).is_err());
}

#[test]
fn results_are_atomic_resumable_and_invalidated_by_edits() {
    let mut f = Fixture::new("Roots were studied [@Test2024].\n\nGrowth decreased [@Test2024].");
    let r = f.read();
    assert_eq!(r["sentences"], 2);
    let rev = &r["revision"];
    let one = json!({"n":1,"verdict":"supported","evidence":[{"source":1,"page":0,"quote":"root development"}]});
    let mut second =
        json!({"n":2,"verdict":"partial","reason":"Growth was not measured","evidence":[{"source":1,"page":0,"quote":"wrong quote"}]});
    assert!(f.save(rev, json!([one, second])).is_err());
    assert!(f.save(rev, json!([one, one])).is_err());
    assert_eq!(f.read()["progress"]["checked"], 0);
    let partial = f.save(rev, json!([one])).unwrap();
    assert_eq!(partial["citations"][0]["n"], 2);
    assert_eq!(f.read()["progress"]["basis"]["abstract"], 1);
    second["evidence"][0]["quote"] = json!("root development");
    assert!(f.save(rev, json!([second])).is_err());
    second["verdict"] = json!("uncertain");
    let pending = f.save(rev, json!([second])).unwrap();
    assert_eq!(pending["progress"]["pendingReview"], json!([2]));
    assert!(pending["nextAction"].as_str().unwrap().contains("reviewed=true"));
    assert_eq!(pending["citations"][0]["review"]["verdict"], "uncertain");
    second["reviewed"] = json!(true);
    let done = f.save(rev, json!([second])).unwrap();
    assert_eq!(done["progress"]["counts"]["uncertain"], 1);
    assert_eq!(done["progress"]["checked"], 2);
    assert_eq!(done["citations"], json!([]));
    assert!(done.get("nextAction").is_none());
    f.store.save_section_body(&f.section, "Changed [@Test2024].\n\nGrowth decreased [@Test2024].").unwrap();
    assert!(f.save(rev, json!([one])).is_err());
    let new = f.read();
    assert_eq!(new["progress"]["remaining"], json!([1]));
    assert_eq!(new["progress"]["checked"], 1);
}

#[test]
fn discretionary_pdf_hyphens_are_layout_but_signs_case_and_visible_hyphens_matter() {
    let mut f = Fixture::new("Root tissue [@Test2024].");
    f.pages(&["Root ex\u{ad}\npression of ABC-1 decreased by −1.5 units."], "fulltext");
    let rev = &f.read()["revision"];
    let check = |quote: &str| f.save(rev, json!([{"n":1,"verdict":"supported","evidence":[{"source":1,"page":1,"quote":quote}]}]));
    for wrong in ["ABC1 decreased", "Abc-1 decreased", "decreased by 1.5", "decreased by −15", "decreased by −1.6"] {
        assert!(check(wrong).is_err(), "{wrong}");
    }
    assert_eq!(check("Root expression of ABC-1 decreased by −1.5 units.").unwrap()["progress"]["checked"], 1);
}

#[test]
fn one_bad_quote_defers_only_its_sentence_and_a_corrected_review_can_pass() {
    let mut f = Fixture::new("Root development [@Test2024].\n\nRoot growth [@Test2024].\n\nRoot tissue [@Test2024].");
    f.pages(&["The authors analysed root growth."], "fulltext");
    let read = f.read();
    let rev = &read["revision"];
    let mut bad = json!({"n":1,"verdict":"supported","evidence":[{"source":1,"page":1,"quote":"root development"}]});
    let good = json!({"n":2,"verdict":"supported","evidence":[{"source":1,"page":1,"quote":"root growth"}]});
    let batch = json!([bad, good]);
    assert!(f.save(rev, batch.clone()).unwrap_err().contains("第 1 页"));
    assert_eq!(f.read()["progress"]["remaining"], json!([1, 2, 3]));
    let next = f.auto(rev, batch).unwrap();
    assert_eq!(next["deferred"], json!([1]));
    assert_eq!(next["progress"]["checked"], 1);
    assert_eq!(next["progress"]["counts"]["supported"], 1);
    assert_eq!(next["progress"]["pendingReview"], json!([1]));
    assert_eq!(next["citations"][0]["n"], 3);
    let review = &next["citations"][1]["review"];
    assert_eq!(review["validationFailed"], true);
    assert_eq!(review["evidence"], json!([]));
    assert!(review["reason"].as_str().unwrap().contains("来源 1"));
    assert!(review["reason"].as_str().unwrap().contains("page=0"));
    // A repeated first batch cannot finish a review or invalidate a good result.
    let replay = f.auto(rev, json!([bad,{"n":2,"verdict":"supported"}])).unwrap();
    assert_eq!(replay["progress"], next["progress"]);
    bad["reviewed"] = json!(true);
    bad["reason"] = json!("Verified the abstract.");
    bad["evidence"][0]["page"] = json!(0);
    let corrected = f.auto(rev, json!([bad])).unwrap();
    assert_eq!(corrected["progress"]["counts"]["supported"], 2);
    assert_eq!(corrected["progress"]["basis"]["abstract"], 1);
    assert_eq!(corrected["progress"]["needsAttention"], json!([]));
    assert_eq!(corrected["progress"]["pendingReview"], json!([]));
}

#[test]
fn a_five_source_citation_retains_only_valid_quotes_and_is_not_counted_on_failed_review() {
    let mut f = Fixture::new("Root tissue [@One2024; @Two2024; @Test2024; @Four2024; @Five2024].");
    for author in ["One", "Two", "Four", "Five"] {
        f.store
            .add_paper(Paper {
                title: format!("Root tissue {author}"),
                authors: format!("{author}, A"),
                year: Some(2024),
                abstract_text: format!("Results for tissue {author}."),
                ..Default::default()
            })
            .unwrap();
    }
    let read = f.read();
    let rev = &read["revision"];
    assert_eq!(read["citations"][0]["cites"].as_array().unwrap().len(), 5);
    let mut first = json!({"n":1,"verdict":"supported","evidence":[{"source":3,"page":0,"quote":"root development"}]});
    let pending = f.auto(rev, json!([first])).unwrap();
    let review = &pending["citations"][0]["review"];
    assert_eq!(review["uncheckedSources"], json!([1, 2, 4, 5]));
    assert_eq!(review["evidence"][0]["cite"], "@Test2024");
    assert_eq!(pending["progress"]["finishedReadable"], false);
    first["reviewed"] = json!(true);
    first["reason"] = json!("Re-read the abstracts");
    first["evidence"] = json!([{"source":1,"page":0,"quote":"Results for tissue One"},{"source":4,"page":0,"quote":"wrong quote"}]);
    let done = f.auto(rev, json!([first])).unwrap();
    let p = &done["progress"];
    assert_eq!(p["finishedReadable"], true);
    assert_eq!(p["complete"], false);
    assert_eq!(p["needsAttention"], json!([1]));
    assert_eq!(p["checked"], 0);
    assert_eq!(p["counts"]["supported"], 0);
    assert_eq!(p["counts"]["uncertain"], 0);
    assert_eq!(p["issues"][0]["needsAttention"], true);
    assert_eq!(f.read()["citations"], json!([]));
    let details = call(&f.root, "read_manuscript_citations", json!({"details":true})).unwrap();
    let saved = &details["citations"][0]["saved"];
    assert_eq!(saved["evidence"].as_array().unwrap().len(), 2);
    assert_eq!(saved["uncheckedSources"], json!([2, 4, 5]));
    assert!(!saved.to_string().contains("wrong quote"));
    assert_eq!(saved["reviewed"], false);
    let fixed = f.save(rev, json!([{"n":1,"verdict":"uncertain","reviewed":true,"reason":"Insufficient evidence"}])).unwrap();
    assert_eq!(fixed["progress"]["needsAttention"], json!([]));
    assert_eq!(fixed["progress"]["counts"]["uncertain"], 1);
}

#[test]
fn automatic_saves_still_reject_stale_or_malformed_batches_atomically() {
    let f = Fixture::new("Root tissue [@Test2024].\n\nRoot development [@Test2024].");
    let good = json!({"n":1,"verdict":"supported","evidence":[{"source":1,"page":0,"quote":"root development"}]});
    let rev = &f.read()["revision"];
    assert!(f.auto(&json!("stale"), json!([good])).is_err());
    for invalid in [
        good.clone(),
        json!({"n":3,"verdict":"supported"}),
        json!({"n":2,"verdict":"invented"}),
        json!({"n":2,"verdict":"supported","reviewed":true,"reason":"premature"}),
        json!({"n":2,"verdict":"supported","evidence":[{"source":9,"page":0,"quote":"root development"}]}),
    ] {
        assert!(f.auto(rev, json!([good, invalid])).is_err());
    }
    assert_eq!(f.read()["progress"]["remaining"], json!([1, 2]));
}

#[test]
fn version_lookup_rejects_other_dois_and_keeps_the_local_record() {
    let mut f = Fixture::new("Localized new domains [@Test2024].");
    let check = |doi: &str| {
        tools::call(
            &f.root,
            "check_published_abstract",
            &json!({"paperId":f.paper}),
            &|_| {
                Ok(json!({"message":{"DOI":doi,"type":"journal-article","title":["Cell type divergence across grasses"],"abstract":"Novel domains in fast evolving cells."}}).to_string())
            },
            &no_download,
        )
    };
    assert!(check("10.1234/other").is_err());
    assert_eq!(check("10.1234/sample").unwrap()["basis"], "publishedAbstract");
    let done = f
        .save(
            &f.read()["revision"],
            json!([{"n":1,"verdict":"supported","evidence":[{"source":1,"quote":"Novel domains","page":0,"published":true}]}]),
        )
        .unwrap();
    assert_eq!(done["progress"]["basis"]["publishedAbstract"], 1);
    let mut paper = f.store.get_paper(&f.paper).unwrap();
    assert_eq!(paper.abstract_text, "This study describes root development.");
    paper.abstract_text.clear();
    f.store.save_paper(&mut paper).unwrap();
    let cached = f.read();
    assert_eq!(cached["abstracts"][0]["published"], true);
    assert_eq!(cached["abstracts"][0]["text"], "Novel domains in fast evolving cells.");
    assert_eq!(cached["progress"]["remaining"], json!([1]));
    f.store.db.execute("DELETE FROM papers WHERE id=?1", [&f.paper]).unwrap();
    assert_eq!(f.store.db.query_row("SELECT count(*) FROM citation_abstracts", [], |r| r.get::<_, usize>(0)).unwrap(), 0);
}

#[test]
fn evidence_page_and_supplement_are_scoped_to_the_cited_paper() {
    let mut f = Fixture::new("The TF Solyc06g074910 was induced [@Test2024].");
    f.pages(&["Fig. 4. A list of genes in the outermost layer."], "fulltext");
    let sup = f.pages(&["Solyc06g074910 increased."], "supplement");
    let r = f.read();
    assert_eq!(r["citations"][0]["cites"][0]["matches"][0]["resourceId"], sup);
    let draw = |_: &std::path::Path, at: &[usize]| {
        assert_eq!(at, &[0]);
        Ok((vec![vec![1, 2, 3]], 1))
    };
    let page = tools::call_with(
        &f.root,
        "inspect_citation_page",
        &json!({"paperId":f.paper,"resourceId":sup,"page":1}),
        &offline,
        &no_download,
        tools::Reach { draw: Some(&draw), ..Default::default() },
    )
    .unwrap();
    assert_eq!(page["image"]["data"], "AQID");
    let proof =
        |id: &str| json!([{"n":1,"verdict":"supported","evidence":[{"source":1,"resourceId":id,"page":1,"quote":"Solyc06g074910 increased."}]}]);
    assert!(f.save(&r["revision"], proof("different")).is_err());
    assert_eq!(f.save(&r["revision"], proof(&sup)).unwrap()["progress"]["basis"]["supplement"], 1);
}

#[test]
fn garbled_cached_text_falls_back_to_abstract_and_can_be_reprocessed() {
    let mut f = Fixture::new("The protein SUR1 is active [@Test2024].");
    let id = f.pages(&["Readable text."], "fulltext");
    f.store.save_fulltext_pages(&id, &Ok(vec!["x\u{1}\u{2}".repeat(50)])).unwrap();
    let r = f.read();
    assert_eq!(r["works"]["fullText"], 0);
    assert_eq!(r["works"]["abstract"], 1);
    assert_eq!(r["unchecked"]["unreadable"][0]["n"], json!([1]));
}

#[test]
fn a_real_quote_about_the_wrong_id_does_not_finish_the_check() {
    let mut f = Fixture::new("We deposited GSE215074 [@Test2024].");
    f.pages(&["The adjusted P value was 0.05. The accession is GSE215074."], "fulltext");
    let r = f.read();
    let mut item = json!({"n":1,"verdict":"supported","evidence":[{"source":1,"page":1,"quote":"The adjusted P value was 0.05."}]});
    let pending = f.save(&r["revision"], json!([item])).unwrap();
    assert_eq!(pending["progress"]["checked"], 0);
    assert_eq!(pending["citations"][0]["review"]["reviewFor"][0]["source"], 1);
    item["reviewed"] = json!(true);
    item["reason"] = json!("The accession matches.");
    item["evidence"][0]["quote"] = json!("The accession is GSE215074.");
    let done = f.save(&r["revision"], json!([item])).unwrap();
    assert_eq!(done["progress"]["counts"]["supported"], 1);
    assert!(evidence::review_for("Other research", &["Bell et al. found this earlier."]).is_some());
    assert!(evidence::review_for("Dated 30–50 Ma", &["The plant family."]).is_some());
    assert!(evidence::review_for("Dated 30–50 Ma", &["The estimate is 59 Ma (49–68 Ma)."]).is_some());
    assert!(evidence::review_for("Dated 30–50 Ma", &["Between 30 and 50 Ma."]).is_none());
    assert!(evidence::review_for("Deposited GSE215074", &["GSE2150741"]).is_some());
}

#[test]
fn spreadsheet_evidence_must_be_on_the_named_row_and_sheet() {
    let mut f = Fixture::new("Expression of Solyc06g074910 increased [@Test2024].");
    f.pages(&["The data are in Supplementary Table 1."], "fulltext");
    let path = f.root.join("Supplementary.csv");
    std::fs::write(&path, "Gene,Direction\nSolyc06g074910,up\nAnother,down\n").unwrap();
    let id = f.store.import_file(&f.paper, &path, "supplement").unwrap().id;
    let r = f.read();
    assert_eq!(r["citations"][0]["cites"][0]["supplements"][0]["resourceId"], id);
    let proof = |sheet: usize, page: usize| json!([{"n":1,"verdict":"supported","evidence":[{"source":1,"resourceId":id,"sheet":sheet,"page":page,"quote":"Solyc06g074910 up"}]}]);
    assert!(f.save(&r["revision"], proof(1, 3)).is_err());
    assert!(f.save(&r["revision"], proof(2, 2)).is_err());
    assert_eq!(f.save(&r["revision"], proof(1, 2)).unwrap()["progress"]["basis"]["table"], 1);
}

#[test]
fn focusses_on_the_comparison_before_marked_up_figure_references() {
    let mut f = Fixture::new(
        "Our samples showed a phenotype, resembling defective *rcpg* mutants ([Extended Data Figs. 6g,]{color=#0070c0} [h; Supplementary Table S13]{color=#0070c0})[@Test2024].",
    );
    f.pages(&["RCPG controls detachment."], "fulltext");
    let r = f.read();
    let source = &r["citations"][0]["cites"][0];
    assert_eq!(source["focus"], "resembling defective *rcpg* mutants");
    assert_eq!(source["matches"][0]["term"], "rcpg");
}

#[test]
fn a_long_review_reduces_context_without_dropping_sources() {
    let sources = (1..=15)
        .map(|i| json!({"source":i, "paperId":format!("P-{i}"), "candidates":vec![json!({"text":"anchor","context":"x".repeat(1200)});6]}))
        .collect::<Vec<_>>();
    let mut row = json!({"n":39,"cites":sources});
    evidence::fit(&mut row, &mut [], 52_000);
    assert!(row.to_string().len() < 52_000);
    assert_eq!(row["cites"].as_array().unwrap().len(), 15);
    assert_eq!(row["cites"][14]["candidates"][0]["text"], "anchor");
    assert!(row["evidenceNote"].is_string());
}
