//! 网页（附 PDF）: a folder to hand to someone who has neither this app nor the library, a page to open in a browser
//! and beside it copies of the PDFs it cites. A click on where something is from opens the PDF at the page, with the
//! sentence marked in the copy; the person's own file is never touched.
//!
//! Two pages are made on this: the questions and notes of a paper (`note`), and slides (`slides`). Both say what
//! they cite to `Spots`, which finds the sentence on the page, keeps what is to be marked and gives the address.
//!
//! An address in a browser goes to a page (`file.pdf#page=5`) and no further, which is why the sentence is marked in
//! the copy. The page loads nothing from the network: its style and its few lines of script stand in it, formulas
//! are MathML, pictures are in it as data. The PDFs have plain names (`1-Zhang2024.pdf`): a folder goes through zip
//! files and chat programs that spoil others.

pub mod html;
pub mod note;
pub mod slides;

use crate::annotation::{Annotation, Kind};
use crate::libraries::LibraryInfo;
use crate::model::{Paper, PaperFile};
use crate::pdftext;
use crate::store::Store;
use anyhow::{Context, Result, bail};
use hayro_interpret::InterpreterCache;
use hayro_interpret::hayro_syntax::Pdf;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The folder of the PDFs, beside the page.
const PAPERS: &str = "papers";
/// How many pages of a file are read for a sentence that is not where it was said to be.
const READ_PAGES: usize = 300;

/// What became of a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// It is marked in the copy.
    Marked,
    /// The page was named without a sentence.
    Page,
    /// The sentence is not on the page as it was written: a scan, or words of the model's own.
    Missing,
}

/// A place in a paper that the page leads to.
#[derive(Clone, Debug)]
pub struct Spot {
    /// Which of `Spots::copies`; none for a paper without a PDF.
    pub copy: Option<usize>,
    /// From 1; 0 for none.
    pub page: usize,
    pub quote: String,
    pub found: Found,
}

/// A paper the page cites.
#[derive(Debug)]
pub struct Cited {
    library: String,
    id: String,
    /// None once it is gone from its library.
    pub paper: Option<Paper>,
    /// Its title as the conversation has it, for one that is gone.
    pub title: String,
    /// Its main PDF among the copies.
    pub copy: Option<usize>,
    pub spots: Vec<Spot>,
}

impl Cited {
    /// `Zhang et al., 2024`.
    pub fn short(&self) -> String {
        self.paper.as_ref().map(Paper::citation).filter(|short| !short.is_empty()).unwrap_or_else(|| self.title.chars().take(40).collect())
    }
}

/// What a page's words are: its text and the box of each glyph, as `fulltext::find_quote` takes them.
type Glyphs = (Vec<String>, Vec<[f32; 4]>);

/// A PDF that goes with the page.
struct Copy {
    file: String,
    name: String,
    data: Vec<u8>,
    pdf: Option<Pdf>,
    read: HashMap<usize, Glyphs>,
    marks: Vec<Annotation>,
}

impl Copy {
    fn pages(&self) -> usize {
        self.pdf.as_ref().map_or(0, |pdf| pdf.pages().len())
    }

    fn glyphs(&mut self, index: usize) -> Option<&Glyphs> {
        if !self.read.contains_key(&index) {
            let pdf = self.pdf.as_ref()?;
            // A file that is broken in one place still gives its other pages.
            let marks = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let cache = InterpreterCache::new();
                pdf.pages().get(index).map(|page| pdftext::page_marks(page, &cache))
            })).ok().flatten().unwrap_or_default();
            let boxes = marks.iter().map(pdftext::mark_box).collect();
            self.read.insert(index, (marks.into_iter().map(|mark| mark.text).collect(), boxes));
        }
        self.read.get(&index)
    }

    /// Where a sentence stands: the page (from 1) and a box for each of its lines. The page it is said to be on
    /// first, then its neighbours, then the rest; the whole sentence anywhere is better than its beginning here.
    fn find(&mut self, page: usize, quote: &str) -> Option<(usize, Vec<[f32; 4]>)> {
        let count = self.pages();
        let said = page.checked_sub(1).filter(|at| *at < count);
        let mut order: Vec<usize> = said.into_iter().flat_map(|at| [Some(at), at.checked_sub(1), Some(at + 1)]).flatten().filter(|at| *at < count).collect();
        order.extend((0..count.min(READ_PAGES)).filter(|at| said.is_none_or(|said| at.abs_diff(said) > 1)));
        let mut part = None;
        for index in order {
            let Some((texts, boxes)) = self.glyphs(index) else { continue };
            let Some((range, whole)) = crate::fulltext::find_quote(texts, boxes, quote) else { continue };
            let lines = crate::fulltext::line_boxes(&boxes[range]);
            if whole { return Some((index + 1, lines)) }
            if part.is_none() { part = Some((index + 1, lines)) }
        }
        part
    }

    fn mark(&mut self, kind: Kind, page: usize, boxes: Vec<[f32; 4]>, quote: &str) {
        if boxes.is_empty() || self.marks.iter().any(|mark| mark.kind == kind && mark.page == page && mark.boxes == boxes) { return }
        let now = crate::time::now_iso();
        self.marks.push(Annotation {
            id: format!("cited-{}", self.marks.len() + 1), paper_id: String::new(), resource_id: self.file.clone(), page, kind, quote: quote.to_string(), boxes,
            note: String::new(), color: if kind == Kind::Box { "red".into() } else { "yellow".into() }, style: None, picture: String::new(), place: None, created_at: now.clone(), updated_at: now,
        });
    }
}

/// Which file of a paper a place is in.
#[derive(Clone, Copy, Debug)]
pub enum Which<'a> {
    Main,
    /// Its n-th attachment that is a PDF, from 1: the `S2` of a citation.
    Attachment(usize),
    /// By its id.
    File(&'a str),
}

/// What a page cites, as it is written.
pub struct Spots<'a> {
    store: &'a Store,
    info: &'a LibraryInfo,
    others: HashMap<String, Option<Store>>,
    pub cited: Vec<Cited>,
    copies: Vec<Copy>,
}

impl<'a> Spots<'a> {
    pub fn new(store: &'a Store, info: &'a LibraryInfo) -> Self {
        Spots { store, info, others: HashMap::new(), cited: vec![], copies: vec![] }
    }

    /// A paper, by its library (empty for the one at hand) and its id: which of `cited` it is.
    pub fn paper(&mut self, library: &str, id: &str, title: &str) -> usize {
        let library = if library == self.info.id { "" } else { library };
        if let Some(at) = self.cited.iter().position(|cited| cited.library == library && cited.id == id) { return at }
        if !library.is_empty() && !self.others.contains_key(library) {
            // A library a conversation read on the shelf stands beside this one.
            let store = self.info.dir.parent().and_then(|root| crate::libraries::list(root).into_iter().find(|info| info.id == library)).and_then(|info| Store::open(&info.dir).ok());
            self.others.insert(library.to_string(), store);
        }
        let paper = self.store_of(library).and_then(|store| store.get_paper(id).ok());
        let title = paper.as_ref().map_or(title.to_string(), |paper| paper.title.clone());
        self.cited.push(Cited { library: library.to_string(), id: id.to_string(), paper, title, copy: None, spots: vec![] });
        let at = self.cited.len() - 1;
        self.cited[at].copy = self.copy(at, Which::Main);
        at
    }

    fn store_of(&self, library: &str) -> Option<&Store> {
        if library.is_empty() { Some(self.store) } else { self.others.get(library)?.as_ref() }
    }

    /// The copy of a file of a paper; none when it has no such PDF.
    fn copy(&mut self, at: usize, which: Which) -> Option<usize> {
        let cited = &self.cited[at];
        let paper = cited.paper.as_ref()?;
        let store = self.store_of(&cited.library)?;
        let pdf = |file: &PaperFile| file.format.eq_ignore_ascii_case("pdf");
        let files = store.paper_files(&cited.id).ok()?;
        let (file, suffix) = match which {
            Which::Main => (files.into_iter().find(|file| file.kind == "fulltext" && pdf(file))?, String::new()),
            Which::Attachment(n) => (files.into_iter().filter(|file| file.kind != "fulltext" && pdf(file)).nth(n.checked_sub(1)?)?, format!("-S{n}")),
            Which::File(id) => {
                let main = files.iter().find(|file| file.kind == "fulltext" && pdf(file)).map(|file| file.id.clone());
                let n = files.iter().filter(|file| file.kind != "fulltext" && pdf(file)).position(|file| file.id == id);
                let suffix = match n { Some(n) => format!("-S{}", n + 1), None if main.as_deref() == Some(id) => String::new(), None => "-file".into() };
                (files.into_iter().find(|file| file.id == id && pdf(file))?, suffix)
            }
        };
        if let Some(known) = self.copies.iter().position(|copy| copy.file == file.id) { return Some(known) }
        let data = std::fs::read(store.file_path(&file)).ok()?;
        let key: String = crate::cite::base_key(paper).chars().filter(char::is_ascii_alphanumeric).collect();
        let mut name = format!("{}-{}{suffix}.pdf", at + 1, if key.is_empty() { "paper" } else { &key });
        if self.copies.iter().any(|copy| copy.name == name) { name = format!("{}-{name}", self.copies.len() + 1) }
        let pdf = { let data = data.clone(); std::panic::catch_unwind(move || Pdf::new(data).ok()).ok().flatten() };
        self.copies.push(Copy { file: file.id, name, data, pdf, read: HashMap::new(), marks: vec![] });
        Some(self.copies.len() - 1)
    }

    /// A place in a paper (`at` of `cited`): the sentence is looked for, and marked where it is. Which of its `spots`.
    pub fn spot(&mut self, at: usize, which: Which, page: usize, quote: &str) -> usize {
        let quote = quote.split_whitespace().collect::<Vec<_>>().join(" ");
        let copy = self.copy(at, which);
        if let Some(known) = self.cited[at].spots.iter().position(|spot| spot.copy == copy && spot.quote == quote && (!quote.is_empty() || spot.page == page)) { return known }
        let mut spot = Spot { copy, page, quote, found: Found::Page };
        if let Some(copy) = copy.map(|copy| &mut self.copies[copy]) {
            if copy.pages() > 0 && spot.page > copy.pages() { spot.page = 0 }
            if !spot.quote.is_empty() {
                spot.found = match copy.find(spot.page, &spot.quote) {
                    Some((page, boxes)) => {
                        spot.page = page;
                        copy.mark(Kind::Highlight, page, boxes, &spot.quote);
                        Found::Marked
                    }
                    None => Found::Missing,
                };
            }
        }
        self.cited[at].spots.push(spot);
        self.cited[at].spots.len() - 1
    }

    /// A figure of a paper: its page, with a box around it when it is known where it stands.
    pub fn figure(&mut self, at: usize, which: Which, page: usize, bbox: Option<[f32; 4]>) -> Option<String> {
        let copy = self.copy(at, which)?;
        let held = &mut self.copies[copy];
        let page = if held.pages() > 0 && page > held.pages() { 0 } else { page };
        if let Some([left, top, right, bottom]) = bbox.filter(|_| page > 0) { held.mark(Kind::Box, page, vec![[left - 3., top - 3., right + 3., bottom + 3.]], "") }
        Some(address(&held.name, page))
    }

    /// Where a click on a spot leads.
    pub fn href(&self, at: usize, spot: usize) -> Option<String> {
        let spot = self.cited.get(at)?.spots.get(spot)?;
        Some(address(&self.copies[spot.copy?].name, spot.page))
    }

    /// The main PDF of a paper.
    pub fn main(&self, at: usize) -> Option<String> {
        Some(address(&self.copies[self.cited.get(at)?.copy?].name, 0))
    }

    /// Put the folder where it is to stand: `page` as an HTML file of its name, the PDFs beside it. It is made under
    /// another name first, so a failure leaves nothing half done, and nothing is written over.
    pub fn write(&self, folder: &Path, page: &str) -> Result<Value> {
        let name = folder.file_name().map(|name| name.to_string_lossy().to_string()).filter(|name| !name.is_empty()).context("请选择新文件夹的名字和位置。")?;
        if folder.exists() { bail!("{} 已存在，不会覆盖。请换一个名字。", folder.display()) }
        let parent = folder.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        if !parent.is_dir() { bail!("导出目录不存在：{}", parent.display()) }
        let part = parent.join(format!(".{}.part", crate::model::new_id("web")));
        let file = format!("{name}.html");
        let mut plain = vec![];
        let made = (|| -> Result<()> {
            std::fs::create_dir(&part).with_context(|| format!("无法创建文件夹 {}", folder.display()))?;
            if !self.copies.is_empty() { std::fs::create_dir(part.join(PAPERS))? }
            for copy in &self.copies {
                let marked = if copy.marks.is_empty() { None } else {
                    match crate::annotpdf::marked(&copy.data, &copy.marks) {
                        Ok(marked) => Some(marked.bytes),
                        // One that may not be written anew (a password, a broken structure) goes as it is.
                        Err(_) => { plain.push(copy.name.clone()); None }
                    }
                };
                std::fs::write(part.join(PAPERS).join(&copy.name), marked.as_ref().unwrap_or(&copy.data)).with_context(|| format!("无法写入 {}", copy.name))?;
            }
            std::fs::write(part.join(&file), page).with_context(|| format!("无法写入 {file}"))?;
            std::fs::rename(&part, folder).with_context(|| format!("无法写入 {}", folder.display()))
        })();
        if let Err(err) = made {
            let _ = std::fs::remove_dir_all(&part);
            return Err(err)
        }
        let spots = || self.cited.iter().flat_map(|cited| &cited.spots);
        Ok(json!({
            "path": folder, "page": folder.join(&file), "pdfs": self.copies.len(),
            "marked": spots().filter(|spot| spot.found == Found::Marked).count(),
            "notFound": spots().filter(|spot| spot.found == Found::Missing).count(),
            "withoutPdf": self.cited.iter().filter(|cited| cited.copy.is_none()).count(),
            "unmarkedPdfs": plain,
        }))
    }
}

/// `papers/1-Zhang2024.pdf#page=5`; a name has only letters that stand as they are in an address.
fn address(name: &str, page: usize) -> String {
    if page > 0 { format!("{PAPERS}/{name}#page={page}") } else { format!("{PAPERS}/{name}") }
}

/// A folder of `name` in `parent` that is not there yet.
pub fn free(parent: &Path, name: &str) -> PathBuf {
    (1..).map(|n| parent.join(if n == 1 { name.to_string() } else { format!("{name} ({n})") })).find(|path| !path.exists()).unwrap_or_default()
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A link to a place in a PDF: `inner` is HTML, `what` is said over the PDF once it is open, `quote` when it is pointed at.
pub(crate) fn link(href: &str, inner: &str, class: &str, what: &str, quote: &str) -> String {
    let title = if quote.is_empty() { String::new() } else { format!(" title=\"{}\"", escape(quote)) };
    format!("<a class=\"{class} at\" href=\"{}\" target=\"_blank\" data-what=\"{}\"{title}>{inner}</a>", escape(href), escape(what))
}

/// The PDF beside the page: opened by a click on a link of `link`, closed by its button or Esc. On a narrow screen,
/// or with a key held, the link opens a tab as links do.
fn panel(en: bool) -> String {
    let (out, close) = if en { ("Open in a new tab", "Close") } else { ("在新标签页打开", "关闭") };
    format!("<aside id=\"pdf\" hidden><div class=\"bar\"><span class=\"what\"></span><a class=\"out\" target=\"_blank\">{out}</a><button type=\"button\" class=\"shut\" title=\"Esc\">{close}</button></div><div class=\"view\"></div></aside>")
}

const PANEL_STYLE: &str = "#pdf{position:fixed;top:0;right:0;bottom:0;width:var(--pdf,54vw);display:flex;flex-direction:column;background:#fff;border-left:1px solid var(--line);z-index:20}#pdf[hidden]{display:none}\
#pdf .bar{display:flex;align-items:center;gap:12px;padding:8px 12px;font:13px/1.5 var(--sans);color:var(--soft);background:var(--paper);border-bottom:1px solid var(--line)}#pdf .what{flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
#pdf .bar a{color:var(--accent)}#pdf .bar button{font:inherit;color:var(--ink);background:none;border:1px solid var(--line);border-radius:6px;padding:2px 10px;cursor:pointer}#pdf .view{flex:1;min-height:0}#pdf iframe{width:100%;height:100%;border:0;display:block}a.at.on{background:var(--mark)}@media print{#pdf{display:none}}";

/// `pdfShut()` closes it and says whether it was open; a page is told of either by the event `pdf`.
const PANEL_SCRIPT: &str = "(function(){var b=document.body,p=document.getElementById('pdf'),v=p.querySelector('.view');\
function told(){window.dispatchEvent(new Event('pdf'))}\
window.pdfShut=function(){if(p.hidden)return false;p.hidden=true;v.textContent='';b.classList.remove('beside');var o=document.querySelector('a.at.on');if(o){o.classList.remove('on');o.focus({preventScroll:true})}told();return true};\
p.querySelector('.shut').onclick=function(){pdfShut()};\
document.addEventListener('click',function(e){var a=e.target.closest&&e.target.closest('a.at');if(!a||e.button||e.metaKey||e.ctrlKey||e.shiftKey||innerWidth<900)return;e.preventDefault();\
var h=a.getAttribute('href').split('#'),f=document.createElement('iframe');f.src=h[0]+'#'+(h[1]?h[1]+'&':'')+'navpanes=0&view=FitH';v.textContent='';v.appendChild(f);\
p.querySelector('.what').textContent=a.getAttribute('data-what')+(a.title?'  “'+a.title+'”':'');p.querySelector('.out').href=a.href;var o=document.querySelector('a.at.on');if(o)o.classList.remove('on');a.classList.add('on');p.hidden=false;b.classList.add('beside');told()});\
document.addEventListener('keydown',function(e){if(e.key==='Escape'&&pdfShut()){e.preventDefault();e.stopImmediatePropagation()}},true)})();";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{Said, Source, Transcript};
    use crate::notes::{Questions, Selection};
    use crate::store::Conversation;

    struct Fixture { root: PathBuf, info: LibraryInfo, store: Store, paper: Paper, bare: Paper }

    /// A library with a paper that has a PDF of three pages and one that has none.
    fn fixture() -> Fixture {
        let root = std::env::temp_dir().join(crate::model::new_id("web-test"));
        let info = crate::libraries::create(&root, "根", "", "blue").unwrap();
        let mut store = Store::open(&info.dir).unwrap();
        let mut paper = Paper { id: crate::model::new_id("P"), title: "Stem cells & the <root>".into(), authors: "Zhang, Wei; Li, Na; Wang, Bo".into(), year: Some(2024), doi: "10.1000/x1".into(), notes: "A note on **WOX5**.".into(), ..Default::default() };
        let mut bare = Paper { id: crate::model::new_id("P"), title: "No file here".into(), authors: "Sun, Yi".into(), year: Some(2020), ..Default::default() };
        store.save_paper(&mut paper).unwrap();
        store.save_paper(&mut bare).unwrap();
        let pdf = root.join("given.pdf");
        std::fs::write(&pdf, crate::fulltext::text_pdf(&["Introduction to the root.", "Loss of WOX5 causes the stem\ncells to differentiate early.", "Growth was faster in the light."])).unwrap();
        store.import_file(&paper.id, &pdf, "fulltext").unwrap();
        Fixture { root, info, store, paper, bare }
    }

    fn call(root: &Path, args: Value) -> Result<Value, String> {
        crate::tools::call(root, "make_web_slides", &args, &|_| Err("offline".into()), &|_| Err("offline".into()))
    }

    fn marks(path: &Path) -> Vec<(usize, String)> {
        let doc = lopdf::Document::load(path).unwrap();
        doc.get_pages().into_iter().flat_map(|(n, id)| doc.get_page_annotations(id).unwrap_or_default().into_iter().filter_map(move |a| Some((n as usize, String::from_utf8_lossy(a.get(b"Subtype").ok()?.as_name().ok()?).to_string()))).collect::<Vec<_>>()).collect()
    }

    #[test]
    fn a_note_leads_to_the_marked_sentences_of_copies() {
        let mut f = fixture();
        let original = std::fs::read(f.store.file_path(&f.store.paper_files(&f.paper.id).unwrap()[0])).unwrap();
        let source = |label: &str, paper: &Paper| Source { label: label.into(), paper_id: paper.id.clone(), title: paper.title.clone(), ..Default::default() };
        let answer = "# 结论\n\n缺了 WOX5 会分化 [P1 p.2 \"Loss of WOX5 causes the stem cells to differentiate early.\"]，能量是 $E=mc^2$。\n\n| 组 | 依据 |\n|---|---|\n| 光 | 快 [P1 p.1 \"Growth was faster in the light.\"] |\n\n没有这句 [P1 p.3 \"Roots love <b>music</b> and dance.\"]；没有 PDF [P2 p.4]。<script>x</script>";
        let mut conversation = Conversation { paper_id: f.paper.id.clone(), transcript: Transcript { items: vec![
            Said::User { text: "WOX5 做什么？".into(), images: vec!["I1".into()], files: vec![], prompt: String::new() },
            Said::Answer { text: answer.into() },
            Said::User { text: "没有选的问题".into(), images: vec![], files: vec![], prompt: String::new() },
            Said::Answer { text: "不该出现".into() },
        ], sources: vec![source("P1", &f.paper), source("P2", &f.bare)], ..Default::default() }, ..Default::default() };
        f.store.save_conversation(&mut conversation).unwrap();
        f.store.save_conversation_image(&conversation.id, "I1", "image/png", &[1, 2, 3]).unwrap();
        let selection = Selection { paper_id: f.paper.id.clone(), include_notes: Some(true), conversations: vec![Questions { id: conversation.id.clone(), questions: vec![1] }] };
        let folder = f.root.join("给别人 v1.2");
        let done = note::export(&f.store, &f.info, &selection, "WOX5 <笔记>", &folder, false).unwrap();
        assert_eq!((done["pdfs"].as_u64(), done["marked"].as_u64(), done["notFound"].as_u64(), done["withoutPdf"].as_u64()), (Some(1), Some(2), Some(1), Some(1)));
        let html = std::fs::read_to_string(folder.join("给别人 v1.2.html")).unwrap();
        let file = "papers/1-Zhang2024.pdf";
        // The page the sentence is on, also where another was named; the table's cell keeps its link; nothing of the text is run.
        assert!(html.contains(&format!("href=\"{file}#page=2\"")) && html.contains(&format!("href=\"{file}#page=3\"")) && !html.contains(&format!("{file}#page=1\"")), "{html}");
        assert!(html.contains("<td>快 <a class=\"cite at\"") && html.contains("· p.3</a></td>") && html.contains("<math") && html.contains("data:image/png;base64,AQID"));
        assert!(!html.contains("<script>x") && !html.contains("<b>music") && html.contains("Roots love &lt;b&gt;music") && html.contains("没有逐字找到这句"));
        assert!(html.contains("WOX5 &lt;笔记&gt;") && html.contains("<strong>WOX5</strong>") && !html.contains("不该出现") && !html.contains("[P1") && html.contains("href=\"#paper-2\""));
        // The sentences are marked in the copy, and the library's file is as it was.
        assert_eq!(marks(&folder.join(file)), [(2, "Highlight".to_string()), (3, "Highlight".to_string())]);
        assert_eq!(std::fs::read(f.store.file_path(&f.store.paper_files(&f.paper.id).unwrap()[0])).unwrap(), original);
        // Nothing is written over, and a page with nothing on it is not written.
        assert!(note::export(&f.store, &f.info, &selection, "T", &folder, false).unwrap_err().to_string().contains("不会覆盖"));
        let nothing = Selection { paper_id: f.bare.id.clone(), include_notes: Some(true), conversations: vec![] };
        assert!(note::export(&f.store, &f.info, &nothing, "T", &f.root.join("none"), false).is_err() && !f.root.join("none").exists());
        assert!(std::fs::read_dir(&f.root).unwrap().all(|entry| !entry.unwrap().file_name().to_string_lossy().ends_with(".part")));
        assert_eq!(free(&f.root, "给别人 v1.2"), f.root.join("给别人 v1.2 (2)"));
        std::fs::remove_dir_all(&f.root).ok();
    }

    #[test]
    fn slides_lead_to_the_paper_in_every_look() {
        let mut f = fixture();
        let resource = f.store.paper_files(&f.paper.id).unwrap()[0].id.clone();
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x02\x80\x00\x00\x01\xe0\x08\x02\x00\x00\x00";
        let mut figure = crate::figure::Figure { paper_id: f.paper.id.clone(), resource_id: resource, page: 3, bbox: Some([80., 80., 300., 200.]), label: "Fig. 1".into(), legend: "Growth.".into(), ..Default::default() };
        f.store.add_figure(&mut figure, png).unwrap();
        let slides = json!([
            {"title": "背景"},
            {"title": "WOX5", "bullets": ["缺了它就分化 [p.2 \"Loss of WOX5 causes the stem cells to differentiate early.\"]", "  没有依据的一条", "找不到 [P1 p.1 \"Not a sentence of the paper at all.\"]", "保留 [1] 这样的括号"], "notes": "讲 <慢> 一点", "more": "**背景**：$x^2$ 见原文 [p.3 \"Growth was faster in the light.\"]，<i>不当标签</i>。"},
            {"title": "图", "figure": figure.id},
        ]);
        for (look, ..) in slides::LOOKS {
            let folder = f.root.join(look);
            let done = call(&f.root, json!({"paperId": f.paper.id, "slides": slides, "template": look, "output": folder})).unwrap();
            assert_eq!((done["slides"].as_u64(), done["pictures"].as_u64(), done["pointsLinked"].as_u64(), done["pointsWithoutSource"].as_u64()), (Some(4), Some(1), Some(2), Some(2)), "{done}");
            assert_eq!(done["quotesNotFound"][0]["slide"], 2);
            let html = std::fs::read_to_string(done["page"].as_str().unwrap()).unwrap();
            let file = "papers/1-Zhang2024.pdf";
            assert!(html.contains(&format!("data-look=\"{look}\"")) && html.contains(&format!("<a class=\"said at\" href=\"{file}#page=2\"")) && html.contains("保留 [1] 这样的括号") && html.contains("讲 &lt;慢&gt; 一点"));
            assert!(html.contains("class=\"pic at\"") && html.contains(&format!("href=\"{file}#page=3\"")) && !html.contains("[p.2"));
            assert!(html.contains("<strong>背景</strong>：<math") && html.contains(&format!("<a class=\"cite at\" href=\"{file}#page=3\"")) && html.contains("&lt;i&gt;不当标签"), "{html}");
            assert_eq!(marks(&folder.join(file)), [(2, "Highlight".to_string()), (3, "Highlight".to_string()), (3, "Square".to_string())]);
        }
        // The title page said once more is the title page, with what was to be said to it.
        let twice = call(&f.root, json!({"title": "WOX5 的作用", "slides": [{"title": "WOX5的作用", "notes": "开场白", "more": "先读这个"}, {"title": "a"}], "output": f.root.join("twice")})).unwrap();
        let html = std::fs::read_to_string(twice["page"].as_str().unwrap()).unwrap();
        assert!(twice["slides"] == 2 && html.contains("<div class=\"notes\">开场白</div><div class=\"more\">") && html.matches("<section").count() == 2);
        let wrong = call(&f.root, json!({"title": "T", "slides": [{"title": "a"}], "template": "neon", "output": f.root.join("no")})).unwrap_err();
        assert!(wrong.contains("neon") && !f.root.join("no").exists());
        std::fs::remove_dir_all(&f.root).ok();
    }
}
