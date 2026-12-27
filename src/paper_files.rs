//! What is done to a paper's files: an attachment picked, one taken off or put in another's place, its note,
//! a PDF made smaller, saved with its marks written in, read again, and the full texts that gave no text read
//! anew (`extract_missing`).

use crate::app::{Choose, Cmd, Library, Modal, Pick, Workspace};
use crate::i18n::t;
use gpui::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use wisp_core::model::*;
use wisp_core::fulltext;
use wisp_core::glance;
use wisp_core::store::Store;

/// Full texts read again at the same time (`extract_missing`), at most one per core.
const READ_WORKERS: usize = 4;

/// The least time between two readings of the library while its texts are being read (`Workspace::text_read`).
const READ_AGAIN: Duration = Duration::from_secs(1);

/// How the reading of a library's texts stands (`Workspace::extract_missing`). Reading a file, sorting its text into
/// parts and writing both are a worker's, on a connection of its own; the window's thread only hears that a file is
/// done, and reads the library again once for those that finish close together.
#[derive(Default)]
pub struct Reading {
    /// The library is being asked which of its files are yet to be read.
    looking: bool,
    /// Asked once more meanwhile (a file came in after the look began): it is looked at again when this look ends.
    again: bool,
    /// Texts were kept since the library was last read again, and a reading of it is on its way.
    due: bool,
    /// How long reading the library again took the last time. The next one waits ten times that, so that a large
    /// library whose texts are being read does not keep the window's thread at reading it.
    took: Duration,
    /// How far the look is with sorting again the texts older rules sorted (done, of how many), written by the
    /// connection that does it; none when no look is under way.
    sorting: Option<Arc<(AtomicUsize, AtomicUsize)>>,
    /// How many files were given to the workers since none was being read: `Library::extracting` is those of them
    /// still to do.
    queued: usize,
}

/// How often the window looks at how far the sorting is (`Reading::sorting`).
const SORTING_SEEN: Duration = Duration::from_millis(250);

/// What a library's texts are having done to them, for the sidebar and the line under the list to say.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextWork {
    /// Sorted again into parts, by the rules of this build.
    Sorting,
    /// Read off their files.
    Reading,
}

impl Library {
    /// What is being done to the library's texts and how far it is (done, of how many), while it takes long enough
    /// to be worth saying: sorting again, then reading the files not read yet.
    pub(crate) fn text_work(&self) -> Option<(TextWork, usize, usize)> {
        if let Some((done, total)) = self.texts.sorting.as_ref().map(|told| (told.0.load(Ordering::Relaxed), told.1.load(Ordering::Relaxed))).filter(|(_, total)| *total > 0) {
            return Some((TextWork::Sorting, done, total));
        }
        let left = self.extracting.len();
        // A file read again by hand is in `extracting` without having been queued.
        let total = self.texts.queued.max(left);
        (left > 0).then_some((TextWork::Reading, total - left, total))
    }
}

/// One file read and its text kept, sorted into parts, through the worker's own connection, opened where the worker
/// works and carried from one file to the next; none when the library cannot be opened.
fn read_and_keep(dir: &Path, store: Option<Store>, id: &str, path: &Path) -> Option<Store> {
    let mut store = match store {
        Some(store) => store,
        None => Store::open(dir).ok()?,
    };
    // What an earlier build kept of a file that cannot be read now stays (`fulltext::reread`).
    let pages = fulltext::reread(path, store.fulltext_pages(id).ok().flatten());
    let _ = store.save_fulltext_pages(id, &pages);
    Some(store)
}

impl Workspace {
    /// Files picked for a paper: as `kind` (`fulltext` or `supplement`), or, without one, the first PDF its main text
    /// when it has none yet and the rest attachments.
    pub(crate) fn pick_attachment(&mut self, paper_id: String, kind: Option<&'static str>, cx: &mut Context<Self>) {
        let picked = self.pick_paths(Pick::Attachment, Choose::Files, t("添加"), None, cx);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                this.update(cx, |this, cx| this.attach_files(&paper_id, kind, &paths, cx)).ok();
            }
        })
        .detach();
    }

    /// A drop on the empty PDF pane or 正文 PDF is the paper's main text. Only 附件／补充材料 takes other files.
    /// Turn down a mixed drop as a whole so nothing ends up in the wrong place.
    pub(crate) fn attach_dropped(&mut self, paper_id: &str, kind: &'static str, paths: &[PathBuf], cx: &mut Context<Self>) {
        if kind == "fulltext" && !paths.iter().all(|path| crate::open_file::is_pdf(path) || wisp_core::flowing::is_flowing(path)) {
            return self.fail(t("正文只接收 PDF、EPUB、Word（.docx）、Markdown、文本和网页文件。其他文件请拖到「信息」页的「附件／补充材料」。"), cx);
        }
        self.attach_files(paper_id, Some(kind), paths, cx)
    }

    /// The files at `paths` copied to the paper, as `pick_attachment` says. One that cannot be taken does not keep the
    /// others out, and is told of.
    fn attach_files(&mut self, paper_id: &str, kind: Option<&'static str>, paths: &[PathBuf], cx: &mut Context<Self>) {
        let (mut added, mut failed) = (0, vec![]);
        let kept = self.change(cx, |lib| {
            let mut has_fulltext = lib.files.iter().any(|f| f.paper_id == paper_id && f.kind == "fulltext");
            for path in paths {
                let book = wisp_core::epub::is_epub(path);
                if path.is_dir() && !book {
                    failed.push(tf!("「{}」是文件夹，请选里面的文件。", "“{}” is a folder; choose the files in it.", path.file_name().unwrap_or_default().to_string_lossy()));
                    continue;
                }
                let is_pdf = book || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
                // The first PDF or EPUB of a paper is its full text; the rest are supplements, a Word file among them, which
                // is what journals send supplements as: it is a main text when it is put there as one.
                let kind = kind.unwrap_or(if is_pdf && !has_fulltext { "fulltext" } else { "supplement" });
                match lib.store.import_file(paper_id, path, kind) {
                    Ok(_) => {
                        has_fulltext |= is_pdf;
                        added += 1;
                    }
                    Err(err) => failed.push(format!("{err:#}")),
                }
            }
            Ok(())
        });
        if added > 0 {
            self.reopen_viewers(cx);
            self.extract_missing(cx);
        }
        // Why the library could not be read again is said already.
        if !kept { return }
        let done = tf!("已添加 {added} 个附件。", "Added {added} attachments.");
        match (added, failed.is_empty()) {
            (0, true) => {}
            (_, true) => self.say(done, cx),
            (0, false) => self.fail(failed.join("\n"), cx),
            (_, false) => self.fail(format!("{done}\n{}", failed.join("\n")), cx),
        }
    }

    /// 在访达中显示: the file where it lies, chosen in the system's file manager. Of a PDF handed over from outside and
    /// read in a conversation of its own that is the person's own file, not the copy (`glance::original`); only a copy
    /// shown keeps the conversation.
    pub(crate) fn reveal_file(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(lib) = &self.lib else { return };
        let Some(file) = lib.files.iter().find(|f| f.id == id) else { return };
        let (info, copy) = (lib.info.clone(), lib.store.file_path(file));
        let work = cx.background_executor().spawn(async move {
            let original = glance::original(&info, &copy);
            let there = original.is_some() || copy.exists();
            (info.id, original.is_some(), original.unwrap_or(copy), there)
        });
        cx.spawn(async move |this, cx| {
            let (library, own, path, there) = work.await;
            this.update(cx, |this, cx| {
                if !there { return this.fail(t("找不到这份文件"), cx) }
                if !own { this.in_library(&library, cx, |this, _| this.keep_glance()); }
                cx.reveal_path(&path);
            })
            .ok();
        })
        .detach();
    }

    /// 移除附件: the file leaves its paper, to `removed/`; another PDF of the paper, if it has one, takes the viewer.
    /// 移除附件 is asked first (#778): a ✕ beside a file is easily hit. The file itself goes to `removed/`, but the marks
    /// made on it go with its row and do not come back, so the dialog counts them. Asked for in a window of the paper's
    /// own (the viewer of a file that is gone), the main window comes forward: the dialog is there.
    pub(crate) fn ask_remove_file(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(lib) = &self.lib else { return };
        let Some(file) = lib.files.iter().find(|f| f.id == id) else { return };
        let title = &file.title;
        let moved = if lib.store.file_path(file).exists() {
            tf!("「{title}」会移到文献库的 removed 文件夹。", "“{title}” will be moved to the library's removed folder. ")
        } else {
            tf!("「{title}」的文件已经不在文献库的文件夹里，这条附件会从这篇文献里去掉。", "The file of “{title}” is no longer in the library's folder; the attachment will be taken off this paper. ")
        };
        let marks = match lib.store.pdf_annotations(&file.paper_id, &id).map(|marks| marks.len()).unwrap_or(0) {
            0 => String::new(),
            count => tn!("它上面的 {n} 处标注（高亮、下划线、批注等）会一并删除，不能恢复。", "The {n} on it (highlights, underlines, notes and the like) will be deleted with it and cannot be recovered. ", count, "annotation"),
        };
        let message = format!("{moved}{marks}{}", t("题录和笔记不受影响。"));
        self.modal_error.clear();
        self.modal = Some(Modal::Confirm { title: t("移除这个附件？").into(), message, action: t("移除").into(), cmd: Cmd::RemoveFile(id) });
        if self.speaking.is_some() {
            let (window, first) = (self.main_window, self.first);
            cx.defer(move |cx| { let _ = window.update(cx, |_, window, _| crate::background::come_front(first, window)); });
        }
        cx.notify();
    }

    /// What the dialog of `ask_remove_file` leads to.
    pub(crate) fn remove_file(&mut self, id: String, cx: &mut Context<Self>) {
        self.modal = None;
        if let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) { self.close_media(&library, Some(&id), cx) }
        if self.change(cx, |lib| lib.store.remove_file(&id)) {
            self.reopen_viewers(cx);
            self.say(t("附件已移除（文件移到了 removed 文件夹）。"), cx);
        }
    }

    /// 换成另一个文件… (#359): a file picked to take this one's place (`swap_file`).
    pub(crate) fn pick_swap(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
        let picked = self.pick_paths(Pick::Attachment, Choose::File, t("替换"), None, cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update(cx, |this, cx| if this.lib.as_ref().is_some_and(|lib| lib.info.id == library) { this.swap_file(id, &path, cx) }).ok();
        })
        .detach();
    }

    /// The file at `path` takes the place of the file `id` (`Store::swap_file`), as the main text or as the same
    /// attachment number, and is read anew; the one it replaces goes to `removed/`.
    pub(crate) fn swap_file(&mut self, id: String, path: &std::path::Path, cx: &mut Context<Self>) {
        let mut swapped = None;
        if let Some(library) = self.lib.as_ref().map(|lib| lib.info.id.clone()) { self.close_media(&library, Some(&id), cx) }
        if !self.change(cx, |lib| lib.store.swap_file(&id, path).map(|file| swapped = Some(file))) { return }
        let Some(file) = swapped else { return };
        // The file chosen to read in its paper is the one in its place now.
        if let Some(lib) = self.lib.as_mut() && lib.read_file.get(&file.paper_id) == Some(&id) { lib.read_file.insert(file.paper_id.clone(), file.id.clone()); }
        self.reopen_viewers(cx);
        self.extract_missing(cx);
        if file.id == id {
            self.say(tf!("「{}」已放回原处。", "“{}” is back in place.", file.title), cx);
        } else {
            self.say(tf!("已换成「{}」。原来的文件移到了 removed 文件夹。", "Replaced with “{}”. The earlier file moved to the removed folder.", file.title), cx);
        }
    }

    /// 添加备注… / 编辑备注… (#359): what the person notes about a file, shown under its name in the detail panel.
    pub(crate) fn file_note_dialog(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.lib.as_ref().and_then(|lib| lib.files.iter().find(|f| f.id == id)).map(|f| f.note.clone()) else { return };
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let text = self.modal_input("例如：作者寄来的修订版；补充表 S3 是引物序列", &note, true, window, cx);
        text.read(cx).focus(window);
        self.modal = Some(crate::app::Modal::FileNote { file: id, text });
        cx.notify();
    }

    /// Make a stored PDF smaller (`shrink`), out of the window's way, and keep the result when it is worth it.
    pub(crate) fn compress_file(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(file) = lib.files.iter().find(|f| f.id == id) else { return };
        if file.format != "pdf" || !lib.shrinking.insert(id.clone()) { return }
        let (library, path) = (lib.info.id.clone(), lib.store.file_path(file));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let shrunk = cx.background_executor().spawn(async move { std::fs::read(&path).map_err(|e| anyhow::anyhow!(tf!("无法读取文件：{e}", "Cannot read file: {e}"))).and_then(|data| wisp_core::shrink::shrink(&data)) }).await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|l| l.info.id == library) else { return };
                lib.shrinking.remove(&id);
                let (before, after) = match &shrunk { Ok(s) => (file_size(s.before as u64), file_size(s.bytes.len() as u64)), Err(_) => Default::default() };
                match shrunk {
                    Ok(shrunk) if shrunk.worth() => {
                        let kept = lib.store.replace_file(&id, &shrunk.bytes).and_then(|_| lib.reload());
                        match kept {
                            Ok(()) => {
                                // The viewer reads the file anew, at the place it was left.
                                let showing = lib.pdf.as_ref().is_some_and(|view| view.read(cx).resource_id() == id);
                                if showing {
                                    lib.keep_places(cx);
                                    lib.close_pdf();
                                    this.ensure_pdf(cx);
                                }
                                this.say(tf!("已压缩：{before} → {after}。原文件移到了 removed 文件夹。", "Compressed: {before} → {after}. The original moved to the removed folder."), cx);
                            }
                            Err(err) => this.fail(format!("{err:#}"), cx),
                        }
                    }
                    Ok(_) => {
                        lib.no_smaller.insert(id);
                        this.say(tf!("压缩后是 {after}（原来 {before}），小不到一成，文件保持原样。", "Compressed it would be {after} (now {before}): less than a tenth smaller, so the file stays as it is."), cx);
                    }
                    Err(err) => {
                        lib.no_smaller.insert(id);
                        this.fail(tf!("没有压缩：{err:#}", "Not compressed: {err:#}"), cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// A copy of a stored PDF with all its marks written in as PDF annotations, which other readers show (#273):
    /// saved where the person picks, or at `to` (a scripted run). The file in the library is not touched.
    /// A file without marks to write is said so, and nothing is saved: a plain copy is what 在文件夹中显示 gives.
    pub(crate) fn export_marked_pdf(&mut self, id: String, to: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(file) = lib.files.iter().find(|f| f.id == id && f.format == "pdf") else { return };
        let marks = match lib.store.pdf_annotations(&file.paper_id, &file.id) {
            Ok(marks) => marks.into_iter().filter(|mark| wisp_core::annotpdf::exported(mark.kind)).collect::<Vec<_>>(),
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        if marks.is_empty() { return self.say(t("这个文件还没有标注（截图标记不算），没有可写进 PDF 的。"), cx) }
        let source = lib.store.file_path(file);
        let title = std::path::Path::new(&file.title).file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
        let stem = wisp_core::archive::file_stem(&title, "paper");
        let name = tf!("{stem}（带标注）.pdf", "{stem} (annotated).pdf");
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = to.is_none().then(|| self.pick_new_path(Pick::AnnotatedPdf, &directory, &name, cx));
        cx.spawn(async move |this, cx| {
            let mut path = match (picked, to) {
                (Some(picked), _) => match picked.await { Ok(Ok(Some(path))) => path, _ => return },
                (None, Some(to)) => to,
                (None, None) => return,
            };
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
                let mut named = path.into_os_string();
                named.push(".pdf");
                path = PathBuf::from(named);
            }
            let target = path.clone();
            let result = cx.background_executor().spawn(async move { wisp_core::annotpdf::write(&source, &marks, &target) }).await;
            this.update(cx, |this, cx| match result {
                Ok(marked) if marked.left > 0 => this.say(tf!("已导出带 {} 处标注的 PDF 到 {}（{} 处所在的页这个文件没有，没有写进去）", "Exported the PDF with {} marks to {} ({} on pages the file lacks were left out)", marked.written, path.display(), marked.left), cx),
                Ok(marked) => this.say(tf!("已导出带 {} 处标注的 PDF 到 {}", "Exported the PDF with {} marks to {}", marked.written, path.display()), cx),
                Err(err) => this.fail(tf!("没有导出：{err:#}", "Not exported: {err:#}"), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Try once more to get the text of a stored file: after the reader has
    /// improved, or the file was put right outside the app.
    pub(crate) fn reread_file(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(file) = lib.files.iter().find(|f| f.id == id) else { return };
        if !lib.extracting.insert(id.clone()) { return }
        let (library, dir, path) = (lib.info.id.clone(), lib.info.dir.clone(), lib.store.file_path(file));
        cx.notify();
        cx.spawn(async move |this, cx| {
            // Read, sorted into parts and written where it is read: none of it is the window's thread's work.
            let file = id.clone();
            let (pages, kept) = cx.background_executor().spawn(async move {
                let pages = fulltext::file_pages(&path);
                let kept = Store::open(&dir).and_then(|mut store| store.save_fulltext_pages(&file, &pages));
                (pages.map(|pages| pages.len()), kept)
            }).await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|l| l.info.id == library) else { return };
                lib.extracting.remove(&id);
                let said = match &pages {
                    Ok(pages) => Ok(tf!("读出了 {} 页文字，现在可以用于提问。", "Read {} pages of text, now available for chat.", pages)),
                    Err(reason) => Err(tf!("还是没有读出文字：{}", "Still no readable text: {}", crate::i18n::text_failure(reason))),
                };
                let kept = kept.and_then(|()| lib.reload());
                lib.texts_changed();
                match (kept, said) {
                    (Err(err), _) => this.fail(format!("{err:#}"), cx),
                    (Ok(()), Ok(said)) => this.say(said, cx),
                    (Ok(()), Err(said)) => this.fail(said, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Read the text of the stored full texts that have not been read and
    /// sorted into parts yet, a few side by side: new files, and those an
    /// earlier build read without telling headings from paragraphs. First the
    /// texts sorted by older rules are sorted again (`Store::catch_up_texts`).
    /// All of it is done off the window's thread, on connections of its own:
    /// it takes as long as the library holds texts, and a library is opened
    /// with it.
    pub fn extract_missing(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        // One look at a time: a file that came in meanwhile is found by the look after this one.
        if std::mem::replace(&mut lib.texts.looking, true) {
            lib.texts.again = true;
            return;
        }
        let (library, dir) = (lib.info.id.clone(), lib.info.dir.clone());
        let told = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        lib.texts.sorting = Some(told.clone());
        // How far the sorting is is looked at a few times a second while it goes on, and drawn when it moved. A look
        // that finds nothing to sort is over before the first of these.
        let watched = library.clone();
        cx.spawn(async move |this, cx| {
            let mut seen = 0;
            loop {
                cx.background_executor().timer(SORTING_SEEN).await;
                let going = this.update(cx, |this, cx| {
                    let Some(told) = this.reading_library(&watched).and_then(|lib| lib.texts.sorting.clone()) else { return false };
                    let done = told.0.load(Ordering::Relaxed);
                    if std::mem::replace(&mut seen, done) != done { cx.notify() }
                    true
                });
                if !matches!(going, Ok(true)) { break }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let root = dir.clone();
            let looked = cx.background_executor().spawn(async move {
                let mut store = Store::open(&root)?;
                // First, since it may leave a file to be read again.
                let sorted = store.catch_up_texts(|done, total| {
                    told.1.store(total, Ordering::Relaxed);
                    told.0.store(done, Ordering::Relaxed);
                })?;
                let unread: Vec<(String, PathBuf)> = store.unread_files()?.iter().map(|file| (file.id.clone(), store.file_path(file))).collect();
                anyhow::Ok((sorted, unread))
            }).await;
            this.update(cx, |this, cx| {
                let on_show = this.lib.as_ref().is_some_and(|lib| lib.info.id == library);
                let Some(lib) = this.reading_library(&library) else { return };
                lib.texts.looking = false;
                lib.texts.sorting = None;
                cx.notify();
                let again = std::mem::take(&mut lib.texts.again);
                let Ok((sorted, unread)) = looked else { return };
                let todo: Vec<(String, PathBuf)> = unread.into_iter().filter(|(id, _)| lib.extracting.insert(id.clone())).collect();
                lib.texts.queued += todo.len();
                // Texts sorted again are other sentences for 写作, and other counts beside its papers.
                if on_show && sorted > 0 { this.texts_kept(cx) }
                this.read_texts(library, dir, todo, cx);
                if on_show && again { this.extract_missing(cx) }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The files of `todo` read a few side by side, each worker with a connection of its own (`read_and_keep`).
    fn read_texts(&mut self, library: String, dir: PathBuf, mut todo: Vec<(String, PathBuf)>, cx: &mut Context<Self>) {
        if todo.is_empty() { return }
        todo.reverse();
        // Reading is the processor's work: one file per core, up to a few.
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, READ_WORKERS).min(todo.len());
        let queue = std::rc::Rc::new(std::cell::RefCell::new(todo));
        for _ in 0..workers {
            let (queue, library, dir) = (queue.clone(), library.clone(), dir.clone());
            cx.spawn(async move |this, cx| {
                let mut store = None;
                loop {
                    let Some((id, path)) = queue.borrow_mut().pop() else { break };
                    let (root, file) = (dir.clone(), id.clone());
                    store = cx.background_executor().spawn(async move { read_and_keep(&root, store, &file, &path) }).await;
                    let going = this.update(cx, |this, cx| this.text_read(&library, &id, cx));
                    if !matches!(going, Ok(true)) { break }
                    // The library cannot be opened: the files that wait are not being read after all.
                    if store.is_none() {
                        let left: Vec<String> = queue.borrow_mut().drain(..).map(|(id, _)| id).collect();
                        this.update(cx, |this, cx| {
                            if let Some(lib) = this.reading_library(&library) {
                                for id in &left { lib.extracting.remove(id); }
                                if lib.extracting.is_empty() { lib.texts.queued = 0 }
                            }
                            cx.notify();
                        })
                        .ok();
                        break;
                    }
                }
            })
            .detach();
        }
    }

    /// The library `id` where its texts are being read: on show, or at work off screen (`parked`), where the
    /// reading goes on as the work that keeps it there does.
    fn reading_library(&mut self, id: &str) -> Option<&mut Library> {
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == id) { return self.lib.as_mut() }
        self.parked.iter_mut().find(|lib| lib.info.id == id)
    }

    /// A worker read a file and kept its text. The library is read again for it, which takes as long as the library
    /// is large: at once when that was the last file, else once for all that finish before `Reading::took` times ten
    /// is over. False once the library is neither on show nor at work off screen: the reading stops.
    fn text_read(&mut self, library: &str, id: &str, cx: &mut Context<Self>) -> bool {
        let on_show = self.lib.as_ref().is_some_and(|lib| lib.info.id == library);
        let Some(lib) = self.reading_library(library) else { return false };
        lib.extracting.remove(id);
        if lib.extracting.is_empty() { lib.texts.queued = 0 }
        cx.notify();
        // One off screen is read again as it is taken up (`open_library`).
        if !on_show { return true }
        if lib.extracting.is_empty() {
            self.texts_kept(cx);
        } else if !std::mem::replace(&mut lib.texts.due, true) {
            let (wait, library) = (lib.texts.took.saturating_mul(10).max(READ_AGAIN), library.to_string());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update(cx, |this, cx| {
                    if this.lib.as_ref().is_some_and(|lib| lib.info.id == library && lib.texts.due) {
                        this.texts_kept(cx);
                    } else if let Some(lib) = this.reading_library(&library) {
                        // Left meanwhile: taken up again, it is read again then.
                        lib.texts.due = false;
                    }
                })
                .ok();
            })
            .detach();
        }
        true
    }

    /// The library on show read again after workers kept texts in it, and how long that took.
    fn texts_kept(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.texts.due = false;
        let began = std::time::Instant::now();
        // Whether a text came of a file shows in the list.
        let _ = lib.reload();
        lib.texts.took = began.elapsed();
        // The candidates on show were found without these papers.
        if lib.extracting.is_empty() { self.write_texts_changed(cx) }
        cx.notify();
    }
}
