//! Pictures for an agent outside the window (`tools::LOOK`): a figure of the 图片库 as it was kept, and a page of a
//! paper's PDF drawn (`Reach::draw`, which `wisp_net` lends). The picture is the result's `image`, which MCP hands
//! over as an image of the reply (`mcp::handle`) and `wisp` prints as it is. A library's assistant in the window has
//! `view_figure` (`tools::VIEW_FIGURE`), whose picture the window sends as the user's (`chat_run::FIGURE_SEEN`).

use super::{Draw, number, text};
use crate::libraries::LibraryInfo;
use crate::model::PaperFile;
use crate::openlink;
use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::path::Path;

/// The key of a result that holds a picture: `{"mimeType": …, "data": base64}`.
pub const IMAGE: &str = "image";

/// What a kept picture is, by its name; one a model cannot take is refused.
fn media_type(path: &Path) -> Result<&'static str> {
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    Ok(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => bail!("这张图是 {extension} 文件，不能作为图片交给模型。"),
    })
}

fn with_picture(mut out: Value, bytes: &[u8], media_type: &str) -> Value {
    out[IMAGE] = json!({"mimeType": media_type, "data": crate::ai::base64(bytes)});
    out
}

pub(super) fn view_figure(store: &mut Store, info: &LibraryInfo, args: &Value) -> Result<Value> {
    let id = text(args, "figure")?.trim();
    if id.is_empty() { bail!("请给出图的 ID（list_figures 列出的 id）。") }
    let figures = store.list_figures()?;
    // By its id, or by the address a manuscript shows it at (`![legend](address)`).
    let figure = figures.iter().find(|f| f.id == id || f.local_path == id.trim_start_matches('<').trim_end_matches('>')).ok_or_else(|| anyhow!("图片库里没有 {id} 这张图；用 list_figures 查 ID。"))?;
    let path = store.figure_path(figure);
    let kind = media_type(&path)?;
    let bytes = std::fs::read(&path).with_context(|| format!("这张图的文件读不出来：{}", path.display()))?;
    let paper = (!figure.paper_id.is_empty()).then(|| store.get_paper(&figure.paper_id).ok()).flatten();
    // Whether view_page can show the page the figure is on.
    let pdf = paper.as_ref().is_some_and(|p| pdf_of(store, &p.id, "").is_ok());
    let out = json!({
        "library": info.id, "id": figure.id, "label": figure.label, "legend": figure.legend, "notes": figure.notes, "tags": figure.tags,
        "paper": paper.map(|p| json!({"id": p.id, "title": p.title, "authors": p.short_authors(), "year": p.year, "pdf": pdf})),
        "page": (figure.page > 0).then_some(figure.page), "width": figure.width, "height": figure.height,
        "link": openlink::figure(&info.id, &figure.id),
    });
    Ok(with_picture(out, &bytes, kind))
}

/// The PDF a page is drawn from: the file asked for, else the paper's first full text that is one.
fn pdf_of(store: &Store, paper: &str, resource: &str) -> Result<PaperFile> {
    let files = store.paper_files(paper)?;
    let is_pdf = |file: &PaperFile| file.format.eq_ignore_ascii_case("pdf");
    if !resource.is_empty() {
        let file = files.into_iter().find(|f| f.id == resource).ok_or_else(|| anyhow!("这篇文献没有 {resource} 这个附件。"))?;
        if !is_pdf(&file) { bail!("附件「{}」不是 PDF，画不出页面。", file.title) }
        return Ok(file);
    }
    files.into_iter().find(|f| f.kind == "fulltext" && is_pdf(f)).ok_or_else(|| anyhow!("这篇文献没有 PDF 全文。"))
}

pub(super) fn view_page(store: &mut Store, info: &LibraryInfo, args: &Value, draw: Option<Draw>) -> Result<Value> {
    let paper = store.get_paper(text(args, "paperId")?)?;
    let page = number(args, "page", 1, usize::MAX)?.max(1);
    let file = pdf_of(store, &paper.id, text(args, "resourceId")?.trim())?;
    let draw = draw.ok_or_else(|| anyhow!("此运行环境不能画出 PDF 的页面；请使用 wisp 命令或 wisp mcp。"))?;
    let (mut drawn, pages) = draw(&store.file_path(&file), &[page - 1]).map_err(|why| anyhow!("第 {page} 页画不出来：{why}"))?;
    if page > pages && pages > 0 { bail!("这份 PDF 只有 {pages} 页。") }
    let picture = drawn.pop().ok_or_else(|| anyhow!("第 {page} 页画不出来。"))?;
    let out = json!({
        "library": info.id, "paperId": paper.id, "title": paper.title, "resourceId": file.id, "page": page, "pages": pages,
        "link": openlink::paper(&info.id, &paper.id, Some(page)),
    });
    Ok(with_picture(out, &picture, "image/jpeg"))
}

/// `read_layout`: a PDF's pages as a phone reads them, its figures, and where its text cites and names them
/// (`pagemap`). The entries of its reference list say which paper of the library each is.
pub(super) fn read_layout(store: &mut Store, args: &Value) -> Result<Value> {
    let paper = store.get_paper(text(args, "paperId")?)?;
    let file = pdf_of(store, &paper.id, text(args, "resourceId")?.trim())?;
    let path = store.file_path(&file);
    let bytes = std::fs::read(&path).with_context(|| format!("这个 PDF 读不出来：{}", path.display()))?;
    let map = crate::pagemap::read(bytes, crate::pagemap::PAGES).ok_or_else(|| anyhow!("无法解析这个 PDF。"))?;
    let held = crate::reflist::holding(&map.cited.entries, &store.list_papers()?);
    let mut out = map.json(&held);
    out["paperId"] = json!(paper.id);
    out["resourceId"] = json!(file.id);
    Ok(out)
}

/// `read_book`: an EPUB, or another file of running text (`flowing`), as a phone draws it (`epub::Book::json`), the file asked for, else the paper's first full text
/// that is an EPUB, any EPUB of it, or what else of it is read so.
pub(super) fn read_book(store: &mut Store, args: &Value) -> Result<Value> {
    let paper = store.get_paper(text(args, "paperId")?)?;
    let (files, resource) = (store.paper_files(&paper.id)?, text(args, "resourceId")?.trim());
    let is_book = |file: &&PaperFile| crate::flowing::flows(&file.format);
    let file = if resource.is_empty() {
        let epub = |f: &&PaperFile| f.format == crate::epub::EXTENSION;
        files.iter().find(|f| f.kind == "fulltext" && epub(f)).or_else(|| files.iter().find(epub)).or_else(|| files.iter().find(|f| f.kind == "fulltext" && is_book(f))).or_else(|| files.iter().find(is_book)).ok_or_else(|| anyhow!("这篇文献没有 EPUB 或其他文字文件。"))?
    } else {
        let file = files.iter().find(|f| f.id == resource).ok_or_else(|| anyhow!("这篇文献没有 {resource} 这个附件。"))?;
        if !is_book(&file) { bail!("附件「{}」是 PDF 或不能读成正文的文件。", file.title) }
        file
    };
    let mut out = crate::flowing::open(&store.file_path(file))?.json();
    out["paperId"] = json!(paper.id);
    out["resourceId"] = json!(file.id);
    Ok(out)
}
