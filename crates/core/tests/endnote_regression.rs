//! All fixtures are synthetic. Check the saved package and database independently of restyle.
use wisp_core::{cite::Style, docx, manuscript, model, restyle, store::Store};

fn inspect(bytes: &[u8]) -> restyle::Inspected {
    restyle::inspect(bytes, &[], &[], None).unwrap()
}

fn assert_sources(view: &restyle::Inspected, expected: &[&str]) {
    let mut actual = Vec::new();
    for group in &view.citations {
        assert_eq!(group.kind, "field");
        assert!(group.problem.is_empty(), "{:?}", group.problem);
        for item in &group.cites {
            let entry = view.entries.iter().find(|e| e.id == item.id).unwrap();
            let doi = entry.record.as_ref().unwrap()["DOI"].as_str().unwrap();
            actual.push(doi.strip_prefix("10.5555/wisp-fixture-").unwrap());
        }
    }
    assert_eq!(actual.as_slice(), expected);
}

#[test]
fn zero_does_not_identify_a_work() {
    let view = inspect(include_bytes!("fixtures/endnote/01-zero.docx"));
    assert_sources(&view, &["a", "b", "a"]);
    assert_eq!(view.entries.len(), 2);
}

#[test]
fn nul_after_complete_xml_is_not_a_cut() {
    for bytes in [
        &include_bytes!("fixtures/endnote/02-nul.docx")[..],
        &include_bytes!("fixtures/endnote/03-clean.docx")[..],
    ] {
        assert_sources(&inspect(bytes), &["a", "b"]);
        assert!(restyle::unreadable_fields(bytes).unwrap().is_empty());
    }
}

#[test]
fn missing_closing_tag_remains_a_cut() {
    let bytes = include_bytes!("fixtures/endnote/04-truncated.docx");
    assert_eq!(restyle::unreadable_fields(bytes).unwrap().len(), 1);
    assert!(
        inspect(bytes)
            .citations
            .iter()
            .any(|c| c.problem.contains(restyle::CUT))
    );
}

fn check_export(bytes: &[u8], expected: &[&str], records: usize, table: usize) {
    let draft =
        manuscript::from_word_file(bytes, &docx::read(bytes).unwrap(), "fixture.docx", None);
    let root = std::env::temp_dir().join(model::new_id("endnote-regression"));
    let mut store = Store::in_memory(&root).unwrap();
    let doc = store
        .import_manuscript(&draft, "docx", "fixture.docx", Some(bytes))
        .unwrap();
    let (word, _) = store
        .manuscript_word_for_endnote(&doc, &[], "Test", Style::Numeric)
        .unwrap();
    let rows = store
        .manuscript_endnote_records(&doc, Style::Numeric)
        .unwrap();
    assert_eq!(rows.len(), records, "missing or duplicated library records");
    let view = inspect(&word.bytes);
    assert_sources(&view, expected);
    assert_eq!(
        view.citations.iter().filter(|c| c.place == "table").count(),
        table
    );
    assert_eq!(view.entries.len(), records);
    assert_eq!(view.list.as_ref().map(|r| r.len()), Some(records));
    // The bibliography and the .enl export must identify the same sources.
    for entry in &view.entries {
        let doi = entry.record.as_ref().unwrap()["DOI"].as_str().unwrap();
        assert_eq!(rows.iter().filter(|(_, xml)| xml.contains(doi)).count(), 1);
    }
    drop(store);
    let _ = std::fs::remove_file(root.join("manuscripts").join(format!("{}.docx", doc.id)));
    let _ = std::fs::remove_dir(root.join("manuscripts"));
    let _ = std::fs::remove_dir(root);
}

#[test]
fn shared_and_table_only_records_survive() {
    check_export(
        include_bytes!("fixtures/endnote/05-table.docx"),
        &["a", "a", "b", "c"],
        3,
        2,
    );
}

#[test]
fn same_doi_with_and_without_record_number_is_one_work() {
    check_export(
        include_bytes!("fixtures/endnote/06-mixed.docx"),
        &["a", "a", "c"],
        2,
        1,
    );
}

#[test]
fn no_body_citations_is_still_a_manuscript_with_citations() {
    check_export(include_bytes!("fixtures/endnote/07-only-table.docx"), &["b"], 1, 1);
}

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn sample(doi: &str, db: &str, year: usize, extra: &str) -> String {
    format!(r#"<EndNote><Cite><Author>Li</Author><Year>{year}</Year><RecNum>40168994</RecNum><record><rec-number>40168994</rec-number><foreign-keys><key app="EN" db-id="{db}">40168994</key></foreign-keys><ref-type name="Journal Article">17</ref-type><contributors><authors><author>Li, M.</author></authors></contributors><titles><title>根系 &amp; water {doi}</title><secondary-title>Plant Cell</secondary-title></titles>{extra}<dates><year>{year}</year></dates><electronic-resource-num>10.5555/{doi}</electronic-resource-num></record></Cite></EndNote>"#)
}

fn binary(xml: &str, deleted: bool) -> String {
    let data = wisp_core::ai::base64(format!("{xml}\0").as_bytes());
    let start = format!(r#"<w:r><w:fldChar w:fldCharType="begin" w:fldLock="1"><w:fldData xml:space="preserve">{data}</w:fldData></w:fldChar></w:r>"#);
    let end = r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    let field = format!(r#"{start}<w:r><w:instrText> ADDIN EN.CITE </w:instrText></w:r>{start}<w:r><w:instrText> ADDIN EN.CITE.DATA </w:instrText></w:r>{end}<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>[1]</w:t></w:r>{end}"#);
    if deleted {
        format!(r#"<w:del w:id="10" w:author="Editor">{}</w:del>"#, field.replace("w:instrText", "w:delInstrText").replace("w:t>", "w:delText>"))
    } else { field }
}

fn package(body: &str) -> Vec<u8> {
    let mut zip = docx::Zip::read(include_bytes!("fixtures/endnote/03-clean.docx")).unwrap();
    zip.set("word/document.xml", format!(r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>Introduction</w:t></w:r></w:p><w:p><w:r><w:t>Test </w:t></w:r>{body}<w:r><w:t>.</w:t></w:r></w:p></w:body></w:document>"#).as_bytes());
    zip.write()
}

fn draft(bytes: &[u8]) -> manuscript::Draft {
    manuscript::from_word_file(bytes, &docx::read(bytes).unwrap(), "sample.docx", None)
}

#[test]
fn snapshots_are_independent_in_both_import_orders() {
    let old = package(&binary(&sample("x", "one", 2024, ""), false));
    let new = package(&binary(&sample("x", "two", 2025, "<pages>e501</pages><volume>15</volume>"), false));
    for files in [[&old, &new], [&new, &old]] {
        let root = std::env::temp_dir().join(model::new_id("en-versions"));
        let mut store = Store::in_memory(&root).unwrap();
        let docs = files.map(|bytes| store.import_manuscript(&draft(bytes), "docx", "sample.docx", Some(bytes)).unwrap());
        assert_eq!(store.papers_with_inbox().unwrap().len(), 1);
        for (doc, bytes) in docs.iter().zip(files) {
            let (word, _) = store.manuscript_word_for_endnote(doc, &[], "Test", Style::Numeric).unwrap();
            let record = &word.endnote_records[0].1;
            assert_eq!(record.contains("<pages>e501</pages>"), bytes == &new);
            assert_eq!(record.contains("<volume>15</volume>"), bytes == &new);
            assert_eq!(record.contains("<year>2025</year>"), bytes == &new);
            assert_eq!(word.endnote_records.len(), 1);
            let source = store.manuscript_source(&doc.id).unwrap().unwrap();
            assert_eq!(&std::fs::read(store.source_file(&source)).unwrap(), bytes);
            assert_eq!(source.cited.endnote.values().next().unwrap().number, 40168994);
            let visible = docx::read(&word.bytes).unwrap().paragraphs;
            assert!(visible.iter().any(|p| p.text.contains(if bytes == &new { "2025" } else { "2024" })));
        }
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn collisions_and_deletions_share_a_dense_companion_mapping() {
    let first = sample("x", "one", 2024, "<accession-num>40168994</accession-num>");
    let second = sample("y", "two", 2025, "");
    let history = sample("x", "one", 2024, "<pages>e501</pages>");
    let bytes = package(&format!("{}<w:r><w:t> and </w:t></w:r>{}{}", binary(&first, false), binary(&second, false), binary(&history, true)));
    let imported = draft(&bytes);
    let health = &imported.endnote_health;
    assert_eq!((health.large_numbers.len(), health.deleted, health.short_read_risk), (2, 1, 3));
    let root = std::env::temp_dir().join(model::new_id("en-mapping"));
    let mut store = Store::in_memory(&root).unwrap();
    let doc = store.import_manuscript(&imported, "docx", "sample.docx", Some(&bytes)).unwrap();
    let (word, _) = store.manuscript_word_for_endnote(&doc, &[], "Test", Style::Numeric).unwrap();
    assert!(word.endnote_warnings.is_empty(), "{:?}", word.endnote_warnings);
    let path = root.join("sample.enl");
    wisp_core::endnote::library(&path, &word.endnote_records).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    let ids: Vec<(i64, String, String, String)> = db.prepare("SELECT id, electronic_resource_number, pages, accession_number FROM enl_refs ORDER BY id").unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().collect::<Result<_, _>>().unwrap();
    assert_eq!(ids, [(1, "10.5555/x".into(), "e501".into(), "40168994".into()), (2, "10.5555/y".into(), "".into(), "".into())]);
    let xml = docx::Zip::read(&word.bytes).unwrap().text("word/document.xml").unwrap();
    let parsed = roxmltree::Document::parse(&xml).unwrap();
    let revision = parsed.descendants().find(|n| n.has_tag_name((W, "del"))).unwrap();
    assert_eq!(revision.attribute((W, "author")), Some("Editor"));
    let copies: Vec<_> = revision.descendants().filter(|n| n.has_tag_name((W, "fldData"))).map(|n| n.text().unwrap()).collect();
    assert_eq!(copies.len(), 2);
    assert_eq!(copies[0], copies[1]);
    assert!(copies[0].ends_with('\n'));
    let inner = String::from_utf8(wisp_core::imagegen::unbase64(copies[0]).unwrap()).unwrap();
    assert!(inner.contains("<RecNum>1</RecNum>") && inner.contains(&word.endnote_records[0].1));
    assert!(inner.ends_with("</EndNote>\0"));
    assert!(xml.contains("w:fldLock=\"1\"") && xml.contains("<w:delText>[1]</w:delText>"));
    drop(db);
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn field_health_includes_notes_and_distinguishes_broken_from_absent() {
    let mut zip = docx::Zip::read(&package("")).unwrap();
    let field = binary(&sample("z", "one", 2024, ""), false);
    for name in ["footnotes", "endnotes", "header1"] {
        zip.set(&format!("word/{name}.xml"), format!(r#"<w:{name} xmlns:w="{W}"><w:p>{field}</w:p></w:{name}>"#).as_bytes());
    }
    let health = wisp_core::endnote::health(&zip.write());
    assert_eq!((health.groups, health.short_read_risk), (3, 3));
    let broken = draft(&package(&binary("<EndNote><Cite>", false)));
    assert!(!broken.endnote_health.issues.is_empty());
    assert!(broken.endnote_health.issues[0].contains("word/document.xml"));
    assert_eq!(draft(&package("")).endnote_health, Default::default());
}
