//! demo_paper <data folder> <library name> <article.pdf>
//!
//! The seed example marks only the first paper of its first library; the demo's paper is a
//! sample article typeset for the demo (../article/typeset.swift), so it is added here as the
//! window would hold it: a record, the PDF with its text by page, two highlights, an underline
//! and a sticky note, and a conversation about it for 历史.
use wisp_core::annotation::Kind;
use wisp_core::model::Paper;
use wisp_core::store::Store;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, library, pdf] = args.as_slice() else { anyhow::bail!("usage: demo_paper <data folder> <library name> <article.pdf>") };
    let pdf = std::path::PathBuf::from(pdf);
    let info = wisp_core::libraries::list(std::path::Path::new(root)).into_iter().find(|l| &l.name == library).ok_or_else(|| anyhow::anyhow!("no library named {library}"))?;
    let mut store = Store::open(&info.dir)?;
    let paper = Paper {
        title: "Cell Identity Along a Model Root Tip: A Sample Single-Cell Atlas".into(),
        authors: "Wisp Study Demo Team".into(),
        year: Some(2026),
        journal: "Wisp Study Demo".into(),
        abstract_text: "Roots grow from a small group of stem cells at their tip. In this sample article we describe how an atlas of cell identities can be read from single-cell transcriptomes. We profiled 8,412 cells from root tips and grouped them into nine cell types. Each type was recognised by a short list of marker genes. The quiescent centre formed the smallest cluster, with 96 cells.".into(),
        tags: vec!["单细胞".into(), "示例".into()],
        notes: "演示用的示例文章：数字是虚构的，只用来展示应用。\n表 1 的九类细胞可以和 Zhang 2019 的图谱对照。".into(),
        reading: "skimmed".into(),
        starred: true,
        source: "示例数据".into(),
        added_at: "2026-11-12T08:00:00.000Z".into(),
        ..Default::default()
    };
    let paper = store.add_paper(paper)?;
    let file = store.import_file(&paper.id, &pdf, "fulltext")?;
    let text = wisp_core::fulltext::file_pages(&pdf);
    store.save_fulltext_pages(&file.id, &text)?;
    let pages = wisp_core::pdftext::file_marks(std::fs::read(&pdf)?).ok_or_else(|| anyhow::anyhow!("the article gives no glyphs"))?;
    let mut mark = |page: usize, kind: Kind, quote: &str, note: &str| -> anyhow::Result<()> {
        let glyphs: Vec<String> = pages[page - 1].iter().map(|m| m.text.clone()).collect();
        let Some((range, _)) = wisp_core::fulltext::find_quote(&glyphs, &[], quote) else { anyhow::bail!("not on page {page}: {quote}") };
        let stretch = &pages[page - 1][range];
        let added = store.add_pdf_annotation(&paper.id, &file.id, page, kind, &wisp_core::pdftext::marks_text(stretch), &wisp_core::pdftext::mark_boxes(stretch))?;
        if !note.is_empty() { store.update_pdf_annotation_note(&file.id, &added.id, note)?; }
        Ok(())
    };
    mark(1, Kind::Highlight, "We profiled 8,412 cells from root tips and grouped them into nine cell types.", "细胞数和表 1 的合计对得上。")?;
    mark(2, Kind::Underline, "Root tips were digested in cellulase and macerozyme for 90 minutes at 22 °C", "")?;
    mark(4, Kind::Highlight, "Re-clustering the stem-cell niche separated these cells from their neighbouring initials.", "静止中心要单独再聚一次类。")?;
    store.add_pdf_shape(&paper.id, &file.id, 3, Kind::Note, [430., 300., 430., 300.], "根冠的细胞最多，和图 1 一致")?;
    conversation(&mut store, &paper.id, &[
        ("这篇文章用的是什么测序方法？", "用的是基于液滴的单细胞转录组测序：每个样本大约一万个原生质体建库，每个细胞测约五万条读段（第 2 页，2.1 节）。"),
        ("原生质体的酶解时间为什么要控制？", "文中说酶解时间长了活细胞的比例会下降，所以控制在 90 分钟；对酶解有反应的基因也在聚类前去掉了，免得它们自成一类。"),
    ])?;
    println!("added {} with {} pages", paper.id, pages.len());
    Ok(())
}

/// A conversation as the window keeps one, about a paper.
fn conversation(store: &mut Store, about: &str, said: &[(&str, &str)]) -> anyhow::Result<()> {
    use wisp_core::ai::{Said, Transcript};
    let items = said.iter().flat_map(|(question, answer)| [Said::User { text: question.to_string(), images: vec![], files: vec![], prompt: String::new() }, Said::Answer { text: answer.to_string() }]).collect();
    let mut conversation = wisp_core::store::Conversation { paper_id: about.into(), transcript: Transcript { items, ..Default::default() }, ..Default::default() };
    store.save_conversation(&mut conversation)?;
    Ok(())
}
