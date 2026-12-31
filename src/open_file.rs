//! A PDF handed to the app to be read: one dropped on the home page, chosen in Finder or Explorer with
//! 打开方式 › Wisp Study, or named on the command line. It is a paper of the library that already holds the same
//! file (its bytes, `Store::paper_holding`; the conversation of an earlier reading included), or else of a new
//! conversation named after the file (a draft, as a first question's PDF makes); 收进文献库 takes that into a library
//! (shelve.rs). Left with nothing done in it, that conversation goes again, with its copy of the file
//! (`wisp_core::glance`): a PDF only looked at leaves nothing behind.
//!
//! Where it is read depends on where it came from. Dropped on the home page (or 阅读 on PDF 模式's page), it is read
//! in the window it was dropped on, in reading mode: Esc leaves the reading for the conversation, where the paper is
//! asked about. Handed over from outside, it is read in the reading window, a tab of it (`reading.rs`), and the
//! library's window stays at whatever it was at. Several files handed over at once are put on PDF 模式's page instead.
//!
//! A `wisp-study://` link comes the same way (`wisp_core::openlink`): one an agent outside the window wrote beside what
//! it cited, which opens the library at that paper and page, or at a figure of its 图片库. It travels with the files
//! as a path that is the link's text, and is told from them by its scheme.

use crate::app::{Cmd, Library, Tab, Talk, Workspace};
use gpui::*;
use crate::i18n::t;
use std::path::{Path, PathBuf};
use wisp_core::glance;
use wisp_core::libraries;
use wisp_core::lookup;
use wisp_core::openlink;
use wisp_core::store::Store;

pub fn is_pdf(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// The PDFs named on the command line: Explorer's 打开方式 passes the file as the first argument; and the links, which
/// Windows hands over the same way (the `wisp-study` class the installer registers).
pub fn from_args() -> Vec<PathBuf> {
    std::env::args_os().skip(1).map(PathBuf::from).filter(|path| is_pdf(path) || link_of(path).is_some()).collect()
}

/// Whether these are one PDF to be read, which the reading window does by itself: several go to PDF 模式's page and a link
/// to a library, both in the library's window.
pub fn one_to_read(paths: &[PathBuf]) -> bool {
    matches!(paths, [one] if link_of(one).is_none() && is_pdf(one))
}

/// What macOS hands over as an address, as it travels to the window: a file's path, or a link as it is.
pub fn handed_of(url: &str) -> Option<PathBuf> {
    if openlink::is_link(url) { return Some(PathBuf::from(url)) }
    file_url_path(url)
}

/// The link a handed path is, if it is one.
fn link_of(path: &Path) -> Option<openlink::Target> {
    openlink::parse(path.to_str()?)
}

/// A `file://` address, as macOS hands a file over, as a path.
pub fn file_url_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    // `file://localhost/…` names the same machine.
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    // A `#` or `?` in a file's name comes encoded: unencoded, they end the path.
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    if !rest.starts_with('/') { return None }
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[i], bytes.get(i + 1).copied().and_then(hex), bytes.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    Some(PathBuf::from(String::from_utf8(out).ok()?))
}

impl Workspace {
    /// Files dropped on the window. On the home page a single PDF is read; anything else goes where
    /// `import_paths` sends it (the assistant's box on the home side, the library open).
    pub(crate) fn drop_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        // On 自定义 › SKILL they are skills: folders, Markdown files and the archives skills come in.
        if self.skills_take_drop() { return self.install_skills(paths, cx) }
        // On PDF 模式's page they are put in with those there.
        if self.pdf_mode_shown() && self.modal.is_none() { return self.pdf_mode_add(paths, cx) }
        // On 工具's pages, to the tool they are for.
        if self.file_translate_shown() && self.modal.is_none() { return self.file_translate_add(paths, cx) }
        if self.compress_shown() && self.modal.is_none() { return self.compress_add(paths, cx) }
        if self.convert_shown() && self.modal.is_none() { return self.convert_add(paths, cx) }
        if self.svg_shown() && self.modal.is_none() { return self.svg_add(paths, cx) }
        if self.toolbox_shown() && self.modal.is_none() { return self.toolbox_drop(paths, window, cx) }
        let home = self.lib.is_none() && !self.home.open && self.settings_view.is_none();
        if home && let [one] = paths.as_slice() && is_pdf(one) { return self.read_pdf(one.clone(), false, window, cx) }
        // Pictures dropped on a manuscript are its figures: kept in 资料库 and put in at the caret (write_figures.rs).
        if Self::pictures_by_name(&paths) && self.modal.is_none() && self.settings_view.is_none() && self.lib.as_ref().is_some_and(|lib| lib.page == crate::app::Page::Write && lib.writing.current().is_some()) { return self.write_figures_add(paths, true, cx) }
        self.import_paths(paths, cx)
    }

    /// Files handed over from outside the window (Finder, Explorer, the command line). One PDF is read in the reading
    /// window, a tab of it, and this window stays as it is (`reading.rs`). Several are put together on PDF 模式's page,
    /// wherever the window was, and the window comes to the front.
    pub(crate) fn open_handed(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        // A first start has not said yet where a file read would be kept: they wait for that (`place.rs`).
        if self.place_holds(&paths) { return crate::background::come_front(self.first, window) }
        // A link among them is followed, the last if several came: each would put the window somewhere else.
        if let Some(target) = paths.iter().rev().find_map(|path| link_of(path)) { return self.open_link(target, window, cx) }
        let pdfs: Vec<PathBuf> = paths.into_iter().filter(|path| is_pdf(path)).collect();
        let Some(first) = pdfs.first().cloned() else { return };
        if pdfs.len() == 1 { return self.read_pdf(first, true, window, cx) }
        crate::background::come_front(self.first, window);
        self.settings_view = None;
        self.modal = None;
        self.run(Cmd::GoHome, window, cx);
        if self.tutorials.is_some() { self.run(Cmd::Tutorial(crate::tutorial::Do::Close), window, cx) }
        self.run(Cmd::PdfMode(crate::pdf_mode::Do::Open), window, cx);
        self.say(tf!("{} 个 PDF 放在了一起。要读哪个，点它的名字选「阅读」。", "{} PDFs put together here. To read one, click its name and choose “Read”.", pdfs.len()), cx);
        self.pdf_mode_add(pdfs, cx);
    }

    /// A conversation made of a file to be read is left, and at rest: with nothing done in it, it goes; else it is like
    /// any other from now on. So does one made before anything was put in it (`LibraryInfo::blank`).
    pub(crate) fn let_glance_go(&mut self, mut lib: Library, cx: &App) {
        self.left_unshelved(&lib);
        if lib.info.glance.is_none() && !lib.info.blank { return }
        // What is typed and not sent, or asked and not answered, is not in the database.
        let begun = lib.at_work() || [Talk::Library, Talk::Paper, Talk::Write].into_iter().any(|talk| {
            let chat = lib.chat(talk);
            !chat.messages.is_empty() || !chat.input.read(cx).text().trim().is_empty() || !chat.pastes.is_empty() || !chat.attachments.is_empty() || !chat.documents.is_empty() || chat.attaching > 0
        });
        // Read for long, it was no look: the place it was read to stays with it.
        if begun || lib.sat.long() || !(glance::untouched(&lib.info, &lib.store) || glance::blank(&lib.info, &lib.store)) {
            let _ = glance::keep(&mut lib.info);
            return;
        }
        // Its database must be closed before its folder can go. One that will not go now is tried again at the next start.
        let info = lib.info.clone();
        drop(lib);
        match glance::remove(&self.root, &info) {
            Ok(()) => self.libraries.retain(|known| known.id != info.id),
            Err(err) => eprintln!("{err:#}"),
        }
    }

    /// The window is put away: from a PDF only looked at it goes home, so it does not come back on it.
    pub(crate) fn leave_glance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lib.as_ref().is_some_and(|lib| !lib.at_work() && !lib.sat.long() && (glance::untouched(&lib.info, &lib.store) || glance::blank(&lib.info, &lib.store))) { self.run(Cmd::GoHome, window, cx) }
    }

    /// Something is done with the conversation's copy of the file that its database does not say (shown in its folder,
    /// opened elsewhere, written out): it stays.
    pub(crate) fn keep_glance(&mut self) {
        if let Some(lib) = self.lib.as_mut() { let _ = glance::keep(&mut lib.info); }
    }

    /// The library that holds the file is looked for off the main thread (the one on show first, the
    /// libraries before the conversations); the text of a file held nowhere is read there too. `apart`: it is
    /// read in the reading window and not in this one.
    pub(crate) fn read_pdf(&mut self, path: PathBuf, apart: bool, window: &mut Window, cx: &mut Context<Self>) {
        let on_show = self.lib.as_ref().map(|lib| lib.info.id.clone()).unwrap_or_default();
        let mut places: Vec<(bool, bool, String, PathBuf)> = self.libraries.iter().map(|l| (l.id != on_show, l.draft, l.id.clone(), l.dir.clone())).collect();
        places.sort_by_key(|(away, draft, ..)| (*away, *draft));
        let file = path.clone();
        let work = cx.background_executor().spawn(async move {
            let held = places.iter().find_map(|(_, _, id, dir)| {
                let store = Store::open(dir).ok()?;
                let paper = store.paper_holding(&file).ok()??;
                (!store.in_trash(&paper).unwrap_or(true)).then(|| (id.clone(), paper))
            });
            let pages = held.is_none().then(|| wisp_core::fulltext::file_pages(&file));
            (held, pages)
        });
        self.handing += 1;
        cx.spawn_in(window, async move |this, cx| {
            let (held, pages) = work.await;
            this.update_in(cx, |this, window, cx| {
                this.handing -= 1;
                match (held, pages) {
                    (Some((library, paper)), _) if apart => this.tab_held(&library, &paper, window, cx),
                    (Some((library, paper)), _) => this.read_held(&library, &paper, window, cx),
                    (None, Some(pages)) if apart => this.tab_new(&path, pages, window, cx),
                    (None, Some(pages)) => this.read_new(&path, pages, window, cx),
                    (None, None) => {}
                }
                // It could not be opened, and nothing of the app is on the screen: why is said in this window.
                if apart && crate::background::away() && cx.windows().len() <= 1 { crate::background::come_front(this.first, window) }
            })
            .ok();
        })
        .detach();
    }

    /// A `wisp-study://` link: the library it names (by id, or by name as a model may write it), and in it the paper at
    /// its page as a citation of the conversation opens it, or a figure of the 图片库 in its dialog. What is no longer
    /// there is said, and the window stays where it was.
    pub(crate) fn open_link(&mut self, target: openlink::Target, window: &mut Window, cx: &mut Context<Self>) {
        crate::background::come_front(self.first, window);
        let wanted = target.library.trim();
        let Some(info) = self.libraries.iter().find(|l| l.id == wanted).or_else(|| self.libraries.iter().find(|l| l.name.trim() == wanted)).cloned() else {
            return self.fail(tf!("链接里的文献库「{wanted}」不在这里了。", "The library “{wanted}” of the link is not here any more."), cx);
        };
        self.settings_view = None;
        self.modal = None;
        if self.tutorials.is_some() { self.run(Cmd::Tutorial(crate::tutorial::Do::Close), window, cx) }
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != info.id) { self.open_library(&info.id, window, cx) }
        let Some(lib) = self.lib.as_ref().filter(|lib| lib.info.id == info.id) else { return };
        if !target.figure.is_empty() {
            if lib.gallery.figure(&target.figure).is_none() { return self.fail(tf!("这张图已不在「{}」的图片库里。", "This figure is no longer in the figure library of “{}”.", info.name), cx) }
            return self.run(Cmd::OpenFigure(target.figure), window, cx);
        }
        if lib.paper(&target.paper).is_none() { return self.fail(tf!("这篇文献已不在「{}」里。", "This paper is no longer in “{}”.", info.name), cx) }
        let file = (!target.file.is_empty()).then_some(target.file);
        if let Some(id) = &file && !lib.paper_files(&target.paper).iter().any(|f| &f.id == id && f.format == "pdf") {
            return self.fail(t("这份 PDF 已不在这篇文献中。"), cx)
        }
        self.run(Cmd::GotoFile(target.paper, file, (target.page > 0).then_some(target.page), target.quote), window, cx);
        if target.obsidian {
            self.open_note(None, false, window, cx);
            self.note_destination(crate::notes::Destination::Obsidian, cx);
        }
        window.focus(&self.focus);
        cx.notify();
    }

    fn read_held(&mut self, library: &str, paper: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != library) { self.open_library(library, window, cx) }
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == library && lib.paper(paper).is_some()) { self.show_reading(paper, window, cx) }
    }

    /// A file held nowhere: a conversation of its own, the file its paper. The DOIs on its first pages are
    /// looked up afterwards, and what is found fills the record and names the conversation.
    fn read_new(&mut self, path: &Path, pages: Result<Vec<String>, String>, window: &mut Window, cx: &mut Context<Self>) {
        let stem = path.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
        let front: Vec<String> = pages.iter().flatten().take(2).cloned().collect();
        let has_doi = lookup::find_doi(&front.join("\n")).is_some();
        let info = match libraries::create_draft(&self.root, &stem) {
            Ok(info) => info,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.libraries = libraries::list(&self.root);
        self.open_library(&info.id, window, cx);
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != info.id) { return }
        self.add_pdf(path, &[], pages, None, cx);
        let Some(paper) = self.lib.as_ref().and_then(|lib| lib.store.paper_holding(path).ok().flatten()) else {
            let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
            return self.fail(tf!("「{name}」没能打开。", "Could not open “{name}”."), cx);
        };
        // Made of this file, and nothing done so far. One that cannot say so stays like any other.
        if let Some(lib) = self.lib.as_mut() {
            let _ = glance::mark(&mut lib.info, &lib.store, path);
            (lib.handed, lib.naming) = (true, has_doi);
        }
        self.libraries = libraries::list(&self.root);
        self.show_reading(&paper, window, cx);
        if !has_doi { return }
        let work = cx.background_executor().spawn(async move { wisp_net::recognise_paper(&front) });
        let library = info.id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let found = work.await;
            this.update_in(cx, |this, window, cx| {
                // Taken into a library meanwhile, the paper is filled in there.
                let (library, paper) = this.shelved_as(library, paper);
                if let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library) { lib.naming = false }
                if let Some(name) = found.and_then(|found| this.fill_read(&library, &paper, &stem, found, cx)) { window.set_window_title(&format!("{name} — Wisp Study")) }
            }).ok();
        })
        .detach();
    }

    /// What the DOI's lookup found, into a record still as the file made it (its name for a title, no DOI). The
    /// conversation's new name, when that named it after the paper: the window it is on show in says it.
    pub(crate) fn fill_read(&mut self, library: &str, paper: &str, stem: &str, found: wisp_core::model::Paper, cx: &mut Context<Self>) -> Option<String> {
        let lib = self.lib.as_ref().filter(|lib| lib.info.id == library)?;
        let held = lib.paper(paper).cloned()?;
        if !held.doi.is_empty() { return None }
        // What the lookup writes is the app's doing: a conversation nothing was done in before it is one after it.
        let source = lib.info.glance.as_ref().map(|glance| glance.source.clone()).filter(|_| glance::untouched(&lib.info, &lib.store));
        let mut blank = held.clone();
        if blank.title.trim() == stem.trim() { blank.title.clear() }
        let mut merged = lookup::merge_lookup(blank, found);
        self.change(cx, |lib| lib.store.save_paper(&mut merged));
        // The conversation is named after the paper, unless it was renamed meanwhile.
        let lib = self.lib.as_mut().filter(|lib| lib.info.id == library)?;
        let title = lib.paper(paper).map(|p| p.title.clone()).unwrap_or_default();
        let mut named = None;
        if lib.info.draft && lib.info.name == libraries::draft_title(stem) && !title.is_empty() {
            lib.info.name = libraries::draft_title(&title);
            let _ = libraries::save(&lib.info);
            named = Some(lib.info.name.clone());
            self.libraries = libraries::list(&self.root);
        }
        if let Some(source) = source && let Some(lib) = self.lib.as_mut() {
            let _ = glance::mark(&mut lib.info, &lib.store, &source);
            self.libraries = libraries::list(&self.root);
        }
        cx.notify();
        named
    }

    /// The paper on show in reading mode, at its PDF.
    pub(crate) fn show_reading(&mut self, paper: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.select(Some(paper.to_string()), window, cx);
        self.run(Cmd::SetTab(Tab::Pdf), window, cx);
        if let Some(lib) = self.lib.as_mut() { lib.reading = true }
        window.focus(&self.focus);
        cx.notify();
    }

    /// Files handed over while the app runs: macOS's open events (through `inbox`), and on Windows the
    /// files a second launch left, which it tells without this window coming to the front. The files `named` at
    /// this start are read first.
    pub(crate) fn listen_for_files(&mut self, named: Vec<PathBuf>, inbox: async_channel::Receiver<Vec<PathBuf>>, window: &mut Window, cx: &mut Context<Self>) {
        if !named.is_empty() { self.open_handed(named, window, cx) }
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(paths) = inbox.recv().await {
                if this.update_in(cx, |this, window, cx| this.open_handed(paths, window, cx)).is_err() { break }
            }
        })
        .detach();
        #[cfg(target_os = "windows")]
        {
            let told = crate::background::told();
            cx.spawn_in(window, async move |this, cx| {
                while told.recv().await.is_ok() {
                    if this.update_in(cx, |this, window, cx| this.take_left(window, cx)).is_err() { break }
                }
            })
            .detach();
            // Left by a launch that could not tell it.
            cx.observe_window_activation(window, |this, window, cx| if window.is_window_active() { this.take_left(window, cx) }).detach();
        }
    }

    /// Windows: the files a second launch left are read.
    #[cfg(target_os = "windows")]
    fn take_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut paths = crate::background::take_handed();
        if paths.is_empty() { return }
        // Explorer starts the app once for each of several files opened together: those that come right after are waited for.
        self.handing += 1;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            paths.extend(crate::background::take_handed());
            this.update_in(cx, |this, window, cx| {
                this.handing -= 1;
                this.open_handed(paths, window, cx)
            }).ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{file_url_path, one_to_read};
    use std::path::PathBuf;

    /// Only one PDF is read without the library's window: several, a link and a file that is gone need it.
    #[test]
    fn one_pdf_is_read_alone() {
        let dir = std::env::temp_dir().join(format!("wisp-one-to-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.pdf"), dir.join("b.PDF"));
        for file in [&a, &b] { std::fs::write(file, b"%PDF-1.4").unwrap() }
        assert!(one_to_read(std::slice::from_ref(&a)) && one_to_read(std::slice::from_ref(&b)));
        assert!(!one_to_read(&[]) && !one_to_read(&[a, b]) && !one_to_read(&[dir.join("gone.pdf")]));
        assert!(!one_to_read(&["wisp-study://open?library=L-1&paper=P-1".into()]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn file_addresses_become_paths() {
        assert_eq!(file_url_path("file:///Users/a/Papers/Smith%202020.pdf"), Some(PathBuf::from("/Users/a/Papers/Smith 2020.pdf")));
        assert_eq!(file_url_path("file://localhost/tmp/a.pdf"), Some(PathBuf::from("/tmp/a.pdf")));
        assert_eq!(file_url_path("file:///tmp/%E6%96%87%E7%8C%AE.pdf"), Some(PathBuf::from("/tmp/文献.pdf")));
        // A lone % stays as it is.
        assert_eq!(file_url_path("file:///tmp/100%.pdf"), Some(PathBuf::from("/tmp/100%.pdf")));
        assert_eq!(file_url_path("file:///tmp/Notes%20%231.pdf"), Some(PathBuf::from("/tmp/Notes #1.pdf")));
        assert_eq!(file_url_path("https://example.org/a.pdf"), None);
        assert_eq!(file_url_path("wispstudy://oauth"), None);
    }
}
