//! 阅读窗口: what is read apart from the library's window is read in one window, a tab each, as pages are in a
//! browser: a paper of the library on show sent there (在阅读窗口中打开, #874: before, each had a window of its
//! own, and reading five papers was five windows to find one's way among), a PDF handed over from outside (Finder,
//! Explorer, the command line; `open_file.rs`), so that what the library's window was at (a list, a conversation, a
//! manuscript, a dialog) stays as it was, and a paper of another library that a conversation cites. The first opens
//! the window, each one after it is a tab of it.
//!
//! A tab is a paper of a library: of the one that holds the file's bytes already, or of a conversation made of the
//! file, as reading it in the library's window makes one (`glance`). Its viewer is the library's, kept in
//! `Library::windows` (a `PaperWindow`), so marks, turned pages and translations go where they always go. A library that is not the one on show is kept off screen for its tabs (`Workspace::parked`,
//! `stays`) and put in the open library's place for what a viewer asks of it (`in_library`); what needs a dialog, a
//! conversation or a panel of the library's window is done there, and said so. With its last tab closed it is left
//! as a library on show is left: a PDF only looked at leaves nothing behind.
//!
//! A paper of another library that a conversation cites or names is read here as well (`read_elsewhere`): following a
//! source to its page is no reason for the window to leave the answer.
//!
//! From the window a paper goes to the library's window (主窗口: it is read there, and asked about), or, one in no
//! library yet, into a library (收进文献库: the tab reads on, now of that library's paper), or into a window of its
//! own (移到单独窗口, `tab_apart`: for a second screen, or two papers side by side). That window is one more
//! `Reader` with one paper, kept as the tabs are; `Workspace::reading` is the window new tabs gather in. The tabs
//! of libraries come back at the next start (`tabs_kept`, `reopen_tabs`).

use crate::app::{Cmd, Library, PaperWindow, Workspace};
use crate::i18n::t;
use crate::pdf::Zoom;
use crate::reader::{Leaf, Reader, reader_options};
use crate::shelve::{Sat, read_alone};
use gpui::*;
use std::path::Path;
use wisp_core::glance;
use wisp_core::libraries;
use wisp_core::lookup;
use wisp_core::model::Paper;
use wisp_core::screens::{Frame, TabKept};
use wisp_core::settings::Session;

/// What a tab says of its paper: the first author's family name and the year, then the title. A tab is narrow and
/// cuts what it says, and the titles of one library begin alike (「A single-cell atlas of…」), so the title alone,
/// cut, told two tabs apart by nothing. A paper with neither (a PDF just handed over) goes by its title.
pub(crate) fn tab_label(paper: &Paper) -> String {
    let family = wisp_core::model::author_names(&paper.authors).into_iter().next().map(|(family, _)| family).unwrap_or_default();
    let who = [family, paper.year.map(|year| year.to_string()).unwrap_or_default()].into_iter().filter(|part| !part.trim().is_empty()).collect::<Vec<_>>().join(" ");
    if who.is_empty() { paper.title.clone() } else { format!("{who} · {}", paper.title) }
}

/// A paper's title and what its tab says, as a `Leaf` takes them.
fn titles(paper: Option<&Paper>) -> (SharedString, SharedString) {
    paper.map_or((SharedString::default(), SharedString::default()), |paper| (paper.title.clone().into(), tab_label(paper).into()))
}

/// A tab taken off its paper, to be put on the paper where it is now (`shelve.rs`): which paper it was of, how large
/// and where it was read.
pub(crate) struct Carried {
    paper: String,
    window: WindowHandle<Reader>,
    zoom: Zoom,
    place: (usize, f32),
}

impl Workspace {
    /// Whether a library left stays, off screen: something is going on in it, or a paper of it is read in a window.
    pub(crate) fn stays(lib: &Library) -> bool {
        lib.at_work() || !lib.windows.is_empty()
    }

    /// The library `id` as the window holds it: on show, or off screen.
    pub(crate) fn library_at(&mut self, id: &str) -> Option<&mut Library> {
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == id) { return self.lib.as_mut() }
        self.parked.iter_mut().find(|lib| lib.info.id == id)
    }

    /// While `what` runs, what the window has to say is said in `reader`: of what was done there.
    pub(crate) fn speaking_in<R>(&mut self, reader: Option<WindowHandle<Reader>>, what: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.speaking, reader);
        let result = what(self);
        self.speaking = before;
        result
    }

    /// The window a viewer is read in, when that is not the library's: a paper's own, or the reading window.
    pub(crate) fn window_of(&self, library: &str, view: &Entity<crate::pdf::PdfView>) -> Option<WindowHandle<Reader>> {
        let lib = self.lib.iter().chain(self.parked.iter()).find(|lib| lib.info.id == library)?;
        lib.windows.iter().find(|open| &open.view == view).map(|open| open.window)
    }

    /// The library `id` is there to work in: on show, off screen, or read from its folder now and kept off screen
    /// (`in_library` lets it go again when nothing comes to keep it there).
    fn load_aside(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == id) || self.parked.iter().any(|lib| lib.info.id == id) { return true }
        let Some(info) = self.libraries.iter().find(|info| info.id == id).cloned() else { return false };
        match self.build_library(info, window, cx) {
            Ok(lib) => {
                self.parked.push(lib);
                true
            }
            Err(why) => {
                self.fail(why, cx);
                false
            }
        }
    }

    /// A file handed over that a library holds already: its paper there, in a tab.
    pub(crate) fn tab_held(&mut self, library: &str, paper: &str, window: &mut Window, cx: &mut Context<Self>) {
        // On show in the library's window with its pages in sight, it is read there already. With that window off the
        // screen they are in nobody's sight: it is read here, at the place it was at there.
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == library && lib.selected.as_deref() == Some(paper) && lib.pdf.is_some() && lib.pdf_on_show()) {
            if self.first && crate::background::away() { return self.open_paper_tab(paper.to_string(), window, cx) }
            return crate::background::come_front(self.first, window);
        }
        // Another window has its library (`windows.rs`), and a library is in one window at a time: it is read there,
        // where its marks are kept, and that window comes to the front.
        if let Some((handle, workspace)) = crate::windows::holder(library, cx.entity_id(), cx) {
            let (library, paper) = (library.to_string(), paper.to_string());
            return cx.defer(move |cx| {
                handle.update(cx, |_, window, cx| workspace.update(cx, |workspace, cx| workspace.tab_to_main(&library, &paper, false, window, cx))).ok();
            });
        }
        if !self.load_aside(library, window, cx) { return }
        self.back_to(library);
        let place = self.reading_opening(window, cx);
        self.in_library(library, cx, |this, cx| this.open_tab(paper, None, place, true, cx));
        cx.notify();
    }

    /// 在阅读窗口中打开 (a paper's menu, 阅读窗口 on the PDF's bar; #874): a paper of the library on show is read in
    /// a tab of the reading window. Of the paper on show, the file being read at the place it is read at, and its
    /// panel closes: the library's window is free again for the list. A paper read in a window already brings that up.
    pub(crate) fn open_paper_tab(&mut self, paper: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let already = lib.windows.iter().any(|open| open.paper == paper);
        let on_show = !already && lib.selected.as_deref() == Some(paper.as_str());
        let shown = lib.pdf.as_ref().filter(|_| on_show).map(|view| { let view = view.read(cx); (view.resource_id().to_string(), view.place()) });
        if let Some((file, place)) = &shown { lib.file_places.insert(file.clone(), *place); }
        let place = self.reading_opening(window, cx);
        if !self.open_tab(&paper, shown.as_ref().map(|(file, _)| file.as_str()), place, true, cx) { return }
        // The paper is read there now: the library's window goes back to its list.
        if on_show {
            if let Some(lib) = self.lib.as_mut() { lib.reading = false }
            self.select(None, window, cx);
        }
        cx.notify();
    }

    /// A paper of another library that a conversation cites or names (a label in an answer, a row under it, an `@` of
    /// one in a question): its pages in a tab, at the page and the sentence cited. The window stays in its library and
    /// at its conversation, as it stays at what it was at when a file is handed over; 主窗口 on the tab is the way to
    /// that library. Where another window has the library it is read there. With no PDF there is nothing to read
    /// here: said, with the way to its record.
    pub(crate) fn read_elsewhere(&mut self, library: &str, paper: &str, page: Option<usize>, quote: String, window: &mut Window, cx: &mut Context<Self>) {
        let scripted = wisp_core::settings::env("DEV").is_some();
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == library) {
            if !scripted { crate::background::come_front(self.first, window) }
            return self.run(Cmd::GotoFile(paper.to_string(), None, page, quote), window, cx);
        }
        let Some(name) = self.libraries.iter().find(|info| info.id == library && !info.draft).map(|info| info.name.clone()) else { return self.fail(tf!("这篇文献所在的文献库已经不在了。", "The library this paper is in is no longer there."), cx) };
        if let Some((handle, workspace)) = crate::windows::holder(library, cx.entity_id(), cx) {
            let (library, paper) = (library.to_string(), paper.to_string());
            return cx.defer(move |cx| {
                handle.update(cx, |_, window, cx| workspace.update(cx, |workspace, cx| workspace.read_elsewhere(&library, &paper, page, quote, window, cx))).ok();
            });
        }
        if !self.load_aside(library, window, cx) { return }
        let place = self.reading_opening(window, cx);
        // None: no such paper there. Some(None): no pages of it to read.
        let read = self.in_library(library, cx, |this, cx| {
            let lib = this.lib.as_ref()?;
            lib.paper(paper)?;
            if lib.pdf_file(paper).is_none() { return Some(None) }
            if !this.open_tab(paper, None, place, true, cx) { return Some(Some(None)) }
            Some(Some(this.lib.as_ref().and_then(|lib| lib.windows.iter().find(|open| open.paper == paper)).map(|open| open.view.clone())))
        }).flatten();
        match read {
            None => self.fail(tf!("这篇文献已经不在文献库「{name}」里了。", "This paper is no longer in the library “{name}”."), cx),
            Some(None) => self.say_with(tf!("这篇文献在文献库「{name}」里，还没有 PDF 可以在这里读。", "This paper is in the library “{name}” and has no PDF to read here."), t("打开文献库"), Cmd::OpenPaperIn(library.to_string(), paper.to_string()), cx),
            Some(Some(view)) => if let (Some(view), Some(page)) = (view, page) { view.update(cx, |pdf, cx| pdf.find(page, &quote, cx)) },
        }
        cx.notify();
    }

    /// A file held nowhere: a conversation of its own, the file its paper, read in a tab. The conversation is kept
    /// off screen for the tab and goes with it when nothing was done (`glance`). The DOIs on the file's first pages are
    /// looked up afterwards, and what is found fills the record and names the conversation and the tab.
    pub(crate) fn tab_new(&mut self, path: &Path, pages: Result<Vec<String>, String>, window: &mut Window, cx: &mut Context<Self>) {
        let stem = path.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
        let front: Vec<String> = pages.iter().flatten().take(2).cloned().collect();
        let has_doi = lookup::find_doi(&front.join("\n")).is_some();
        let info = match libraries::create_draft(&self.root, &stem) {
            Ok(info) => info,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.libraries = libraries::list(&self.root);
        if !self.load_aside(&info.id, window, cx) { return }
        let place = self.reading_opening(window, cx);
        let naming = has_doi;
        let paper = self.in_library(&info.id, cx, |this, cx| {
            this.add_pdf(path, &[], pages, None, cx);
            let paper = this.lib.as_ref().and_then(|lib| lib.store.paper_holding(path).ok().flatten())?;
            // Made of this file, and nothing done so far. One that cannot say so stays like any other.
            if let Some(lib) = this.lib.as_mut() {
                let _ = glance::mark(&mut lib.info, &lib.store, path);
                (lib.handed, lib.naming) = (true, naming);
            }
            this.open_tab(&paper, None, place, true, cx).then_some(paper)
        }).flatten();
        self.libraries = libraries::list(&self.root);
        cx.notify();
        let Some(paper) = paper else {
            let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
            return self.fail(tf!("「{name}」没能打开。", "Could not open “{name}”."), cx);
        };
        if !has_doi { return }
        let work = cx.background_executor().spawn(async move { wisp_net::recognise_paper(&front) });
        let library = info.id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let found = work.await;
            this.update_in(cx, |this, window, cx| {
                // Taken into a library meanwhile, the paper is filled in there.
                let (library, paper) = this.shelved_as(library, paper);
                let named = this.in_library(&library, cx, |this, cx| {
                    if let Some(lib) = this.lib.as_mut() { lib.naming = false }
                    found.and_then(|found| this.fill_read(&library, &paper, &stem, found, cx))
                }).flatten();
                // On show meanwhile, the library's window is named after it.
                if let Some(name) = named && this.lib.as_ref().is_some_and(|lib| lib.info.id == library) { window.set_window_title(&format!("{name} — Wisp Study")) }
                this.retitle_tab(&library, &paper, cx);
            }).ok();
        })
        .detach();
    }

    /// The paper `paper` of the library in `lib`'s place, in a tab of the reading window: the window is opened for the
    /// first, and brought up. A paper read in a window already (a tab, or one moved out) brings that up. `file` is
    /// the one of its PDFs to read (the one on show, the one a session kept), else its main text; `asked` is false
    /// for a tab that comes back with a start, which takes neither the keyboard nor the front and says nothing of a
    /// paper that has no PDF any more.
    fn open_tab(&mut self, paper: &str, file: Option<&str>, place: (WindowBounds, Option<DisplayId>), asked: bool, cx: &mut Context<Self>) -> bool {
        // A scripted debug start must not take the front from whatever the user is doing.
        let front = asked && wisp_core::settings::env("DEV").is_none();
        let Some(lib) = self.lib.as_ref() else { return false };
        let library = lib.info.id.clone();
        if let Some(open) = lib.windows.iter().find(|open| open.paper == paper).map(|open| open.window) {
            open.update(cx, |reader, window, cx| {
                reader.turn_to(&library, paper, window, cx);
                if front { window.activate_window() }
            }).ok();
            return true;
        }
        let file = file.and_then(|id| lib.files.iter().find(|f| f.id == id && f.paper_id == paper && f.format == "pdf")).or(lib.pdf_file(paper)).cloned();
        let Some(file) = file else {
            if asked { self.fail(t("这篇文献还没有 PDF，没有可以在窗口里读的页面。"), cx) }
            return false;
        };
        let names = titles(lib.paper(paper));
        let (loose, accent) = (read_alone(lib) == Some(paper), lib.info.color.clone());
        let Some((view, events)) = self.pdf_view(&file, cx) else { return false };
        let leaf = Leaf::new(library, paper.to_string(), names.clone(), accent, view.clone(), loose);
        let handle = match self.reading.filter(|open| open.update(cx, |_, _, _| ()).is_ok()) {
            Some(open) => {
                open.update(cx, |reader, window, cx| {
                    reader.add(leaf, window, cx);
                    if front { window.activate_window() }
                }).ok();
                open
            }
            None => {
                let workspace = cx.entity().downgrade();
                match cx.open_window(reader_options(names.0, place.0, place.1, front), move |window, cx| cx.new(|cx| Reader::new(workspace, leaf, window, cx))) {
                    Ok(handle) => handle,
                    Err(error) => {
                        self.fail(tf!("无法打开新窗口：{error:#}", "Cannot open a new window: {error:#}"), cx);
                        return false;
                    }
                }
            }
        };
        self.reading = Some(handle);
        let Some(lib) = self.lib.as_mut() else { return false };
        lib.windows.push(PaperWindow { paper: paper.to_string(), view, _events: events, window: handle });
        true
    }

    /// 移到单独窗口 (`Reader::apart`): a tab taken out of its window is the one paper of a window of its own, its
    /// viewer as it was. The window opens where such a window last stood (`Frames::reader`), else on another
    /// screen than the one it came from while there is one, and clear of the window it came from (`from`: that
    /// window's screen and where it stands). It is kept as a tab is: its library stays off screen for it, 主窗口
    /// takes it to the library's window, and at the next start it is a tab again.
    pub(crate) fn tab_apart(&mut self, leaf: Leaf, from: (Option<DisplayId>, Frame), cx: &mut Context<Self>) {
        let (library, paper, title) = (leaf.library.clone(), leaf.paper.clone(), leaf.title.clone());
        let (bounds, display) = self.apart_opening(from.0, &[from.1], cx);
        let workspace = cx.entity().downgrade();
        let front = wisp_core::settings::env("DEV").is_none();
        match cx.open_window(reader_options(title, bounds, display, front), move |window, cx| cx.new(|cx| Reader::new(workspace, leaf, window, cx))) {
            Ok(handle) => if let Some(open) = self.library_at(&library).and_then(|lib| lib.windows.iter_mut().find(|open| open.paper == paper)) { open.window = handle },
            Err(error) => {
                // The tab is gone from its window and there is none to put it in: the paper is no longer read apart.
                self.paper_window_closed(&library, &paper, Sat::default(), cx);
                self.fail(tf!("无法打开新窗口：{error:#}", "Cannot open a new window: {error:#}"), cx);
            }
        }
        cx.notify();
    }

    /// The person closed a paper's window, or its tab: the viewer goes, and where it was read is kept. A library kept
    /// off screen for it alone is left now.
    pub(crate) fn paper_window_closed(&mut self, library: &str, paper: &str, spent: Sat, cx: &mut Context<Self>) {
        let Some(lib) = self.library_at(library) else { return };
        let Some(at) = lib.windows.iter().position(|open| open.paper == paper) else { return };
        let closed = lib.windows.remove(at);
        let place = { let view = closed.view.read(cx); (view.resource_id().to_string(), view.place()) };
        lib.file_places.insert(place.0.clone(), place.1);
        let _ = lib.store.save_reading_places(&[place]);
        // Read there for long, it was no look.
        lib.sat.join(spent);
        drop(closed);
        cx.notify();
        // Once the window is off the screen: what the library leaves behind is looked through and cleared away then.
        let library = library.to_string();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::background::GONE).await;
            this.update(cx, |this, cx| {
                this.settle_aside(&library, cx);
                cx.notify();
            }).ok();
        })
        .detach();
    }

    /// A library kept off screen for the reading window has no paper there any more, and nothing going on: it is left,
    /// as one on show is (a PDF only looked at goes; one worked on is offered a library once).
    pub(crate) fn settle_aside(&mut self, library: &str, cx: &mut Context<Self>) {
        let Some(at) = self.parked.iter().position(|lib| lib.info.id == library && !Self::stays(lib)) else { return };
        let lib = self.parked.remove(at);
        self.let_glance_go(lib, cx);
        self.libraries = libraries::list(&self.root);
    }

    /// A conversation left without a library is being read again: the offer made when it was left is taken back.
    fn back_to(&mut self, library: &str) {
        if self.unshelved.as_deref() == Some(library) { self.unshelved = None }
        if self.toast.as_ref().is_some_and(|toast| toast.action.as_ref().is_some_and(|(_, cmd)| *cmd == Cmd::Shelve(crate::shelve::Do::Late(library.to_string())))) { self.toast = None }
    }

    /// A window of papers is closed, or left by its last paper: the reading window is none now, when it was that
    /// one (a tab moved out has a window of its own, which is nothing to the window tabs gather in).
    pub(crate) fn reader_gone(&mut self, gone: AnyWindowHandle, cx: &mut Context<Self>) {
        if self.reading.map(AnyWindowHandle::from) == Some(gone) { self.reading = None }
        cx.notify();
        if !self.first { return }
        // The last one, with the library's window off the screen: after what it left is settled, unless the next PDF is on its way.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::background::GONE * 3).await;
            let keep = this.read_with(cx, |this, _| (this.handing == 0).then_some(this.settings.keep_running)).ok().flatten();
            if let Some(keep) = keep { cx.update(|cx| crate::background::left_alone(keep, cx)).ok(); }
        })
        .detach();
    }

    /// A paper's tab is taken out of the reading window, which goes with its last: the paper is no longer read there.
    pub(crate) fn close_tab(&mut self, library: &str, paper: &str, cx: &mut Context<Self>) {
        let Some(open) = self.library_at(library).and_then(|lib| lib.windows.iter().find(|open| open.paper == paper).map(|open| open.window)) else { return };
        let (spent, last) = open.update(cx, |reader, window, cx| reader.take(library, paper, window, cx)).ok().flatten().unwrap_or_default();
        if last { self.reader_gone(open.into(), cx) }
        self.paper_window_closed(library, paper, spent, cx);
    }

    /// 主窗口 on the reading window's strip: the paper is read in the library's window instead, where it is asked
    /// about, at the place it was read here. Its library is opened there first, so it is not let go with the tab.
    /// `ask`: something of it was put into its conversation from the tab, and that is where the window goes.
    pub(crate) fn tab_to_main(&mut self, library: &str, paper: &str, ask: bool, window: &mut Window, cx: &mut Context<Self>) {
        (self.settings_view, self.modal) = (None, None);
        if self.tutorials.is_some() { self.run(Cmd::Tutorial(crate::tutorial::Do::Close), window, cx) }
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != library) { self.open_library(library, window, cx) }
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return }
        self.back_to(library);
        self.close_tab(library, paper, cx);
        if ask {
            self.run(Cmd::SetPage(crate::app::Page::Ask), window, cx);
            if let Some(lib) = self.lib.as_mut() { lib.focus_box = Some(crate::app::Talk::Library) }
        } else if self.lib.as_ref().is_some_and(|lib| lib.paper(paper).is_some()) {
            self.show_reading(paper, window, cx);
        }
        crate::background::come_front(self.first, window);
    }

    /// The tabs of a library's papers (of one, or of all) are taken off them, the papers about to be somewhere else:
    /// `tabs_on` puts them on the papers there. Their places in the reading window stay.
    pub(crate) fn tabs_off(&mut self, library: &str, paper: Option<&str>, cx: &App) -> Vec<Carried> {
        let Some(lib) = self.library_at(library) else { return vec![] };
        let (tabs, rest): (Vec<PaperWindow>, Vec<PaperWindow>) = lib.windows.drain(..).partition(|open| paper.is_none_or(|paper| open.paper == paper));
        lib.windows = rest;
        tabs.into_iter().map(|open| { let view = open.view.read(cx); Carried { paper: open.paper.clone(), window: open.window, zoom: view.zoom(), place: view.place() } }).collect()
    }

    /// The tabs taken off the papers of `from` are of `paper` in `library` now, each read on where it was and as
    /// large. A paper that is not there, or has no PDF there, has its tab closed.
    pub(crate) fn tabs_on(&mut self, tabs: Vec<Carried>, from: &str, library: &str, paper: &str, window: &mut Window, cx: &mut Context<Self>) {
        if tabs.is_empty() { return }
        let loaded = self.load_aside(library, window, cx);
        let put = loaded.then(|| self.in_library(library, cx, |this, cx| {
            let mut left = vec![];
            for tab in tabs.iter() {
                let found = this.lib.as_ref().and_then(|lib| Some((lib.pdf_file(paper)?.clone(), titles(Some(lib.paper(paper)?)), read_alone(lib) == Some(paper))));
                let made = found.and_then(|(file, names, loose)| Some((this.pdf_view_at(&file, Some(tab.zoom), Some(tab.place), cx)?, names, loose)));
                let Some(((view, events), names, loose)) = made else { left.push((tab.window, tab.paper.clone())); continue };
                let accent = this.lib.as_ref().map(|lib| lib.info.color.clone()).unwrap_or_default();
                let leaf = Leaf::new(library.to_string(), paper.to_string(), names, accent, view.clone(), loose);
                tab.window.update(cx, |reader, window, cx| reader.replace(from, &tab.paper, leaf, window, cx)).ok();
                let Some(lib) = this.lib.as_mut() else { continue };
                lib.windows.push(PaperWindow { paper: paper.to_string(), view, _events: events, window: tab.window });
                // In no library still (put back out of one), it is one handed over as it was.
                if loose { lib.handed = true }
            }
            left
        })).flatten();
        let left = put.unwrap_or_else(|| tabs.iter().map(|tab| (tab.window, tab.paper.clone())).collect());
        for (open, was) in left {
            let last = open.update(cx, |reader, window, cx| reader.take(from, &was, window, cx)).ok().flatten().is_some_and(|(_, last)| last);
            if last { self.reader_gone(open.into(), cx) }
        }
        cx.notify();
    }

    /// A library is about to be removed: its papers are no longer read in the reading window.
    pub(crate) fn tabs_gone(&mut self, library: &str, cx: &mut Context<Self>) {
        for tab in self.tabs_off(library, None, cx) {
            let last = tab.window.update(cx, |reader, window, cx| reader.take(library, &tab.paper, window, cx)).ok().flatten().is_some_and(|(_, last)| last);
            if last { self.reader_gone(tab.window.into(), cx) }
        }
    }

    /// The reading window goes, with every tab, and the windows tabs were moved out to: the libraries are of another
    /// folder now, or the library's window closed. The videos and sounds in windows of their own go with them.
    pub(crate) fn close_reading(&mut self, cx: &mut App) {
        let mut open: Vec<AnyWindowHandle> = self.reading.take().into_iter().map(AnyWindowHandle::from).collect();
        for lib in self.lib.iter_mut().chain(self.parked.iter_mut()) {
            for gone in lib.windows.drain(..) { if !open.contains(&gone.window.into()) { open.push(gone.window.into()) } }
        }
        open.extend(self.media.drain(..).map(|media| AnyWindowHandle::from(media.window)));
        for window in open { window.update(cx, |_, window, _| window.remove_window()).ok(); }
    }

    /// The tab of a paper says its title as it is now, and whether it is in a library.
    pub(crate) fn retitle_tab(&mut self, library: &str, paper: &str, cx: &mut Context<Self>) {
        let Some((open, names, loose)) = self.library_at(library).and_then(|lib| {
            let open = lib.windows.iter().find(|open| open.paper == paper)?.window;
            Some((open, titles(Some(lib.paper(paper)?)), read_alone(lib) == Some(paper)))
        }) else { return };
        open.update(cx, |reader, window, cx| reader.retitle(library, paper, names, loose, window, cx)).ok();
    }

    /// The tabs as `session.json` keeps them: those of the reading window in their order, then the ones moved out to
    /// windows of their own, each with the file read in it; and which of them is read. Only papers of libraries: a
    /// PDF handed over that is in none is a look, and goes with its tab.
    pub(crate) fn tabs_kept(&self, cx: &App) -> (Vec<TabKept>, usize) {
        let file = |library: &str, paper: &str| {
            let lib = self.lib.iter().chain(self.parked.iter()).find(|lib| lib.info.id == library && !lib.info.draft)?;
            lib.windows.iter().find(|open| open.paper == paper).map(|open| open.view.read(cx).resource_id().to_string())
        };
        let (gathered, on) = self.reading.and_then(|open| open.read(cx).ok()).map(|reader| reader.tabs()).unwrap_or_default();
        let mut kept: Vec<TabKept> = vec![];
        let mut read = 0;
        for (at, (library, paper)) in gathered.iter().enumerate() {
            let Some(file) = file(library, paper) else { continue };
            if at == on { read = kept.len() }
            kept.push(TabKept { library: library.clone(), paper: paper.clone(), file });
        }
        for lib in self.lib.iter().chain(self.parked.iter()).filter(|lib| !lib.info.draft) {
            for open in lib.windows.iter().filter(|open| !gathered.iter().any(|(library, paper)| *library == lib.info.id && *paper == open.paper)) {
                kept.push(TabKept { library: lib.info.id.clone(), paper: open.paper.clone(), file: open.view.read(cx).resource_id().to_string() });
            }
        }
        (kept, read)
    }

    /// The tabs of the last session open again, in their order, the one that was read in front: each the file that
    /// was read in it, at the place it was left at. The keyboard and the front stay with the library's window. A
    /// library, a paper or a file gone since, and a library hidden now, is passed over without a word. The papers an
    /// earlier build read in windows of their own (`Session::readers`, of the library it was in) are tabs too.
    pub(crate) fn reopen_tabs(&mut self, session: &Session, window: &mut Window, cx: &mut Context<Self>) {
        let earlier = session.readers.iter().map(|kept| TabKept { library: session.library.clone(), paper: kept.paper.clone(), file: kept.file.clone() });
        let tabs: Vec<TabKept> = session.tab_papers.iter().cloned().chain(earlier).collect();
        let mut front = None;
        for (at, tab) in tabs.iter().enumerate() {
            if tab.library.is_empty() || self.settings.hides(&tab.library) || !self.libraries.iter().any(|info| info.id == tab.library && !info.draft) { continue }
            if crate::windows::holder(&tab.library, cx.entity_id(), cx).is_some() || !self.load_aside(&tab.library, window, cx) { continue }
            let place = self.reading_opening(window, cx);
            let opened = self.in_library(&tab.library, cx, |this, cx| this.lib.as_ref().is_some_and(|lib| lib.paper(&tab.paper).is_some() && lib.pdf_file(&tab.paper).is_some()) && this.open_tab(&tab.paper, Some(&tab.file), place, false, cx)).unwrap_or(false);
            if opened && at == session.tab_on { front = Some((tab.library.clone(), tab.paper.clone())) }
        }
        if let (Some(open), Some((library, paper))) = (self.reading, front) { open.update(cx, |reader, window, cx| reader.turn_to(&library, &paper, window, cx)).ok(); }
        cx.notify();
    }

    /// Where the reading window opens: where it last stood, and never kept, in the middle of another screen than the
    /// library's window's while there is one. (Where a tab moved out opens is `frames::apart_opening`.)
    fn reading_opening(&self, window: &Window, cx: &App) -> (WindowBounds, Option<DisplayId>) {
        let (bounds, display, _) = self.paper_opening_at(&self.frames.reading, window, cx);
        (bounds, display)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::tab_label;
    use wisp_core::model::Paper;

    /// Who and when come first on a tab, so two papers whose titles begin alike are told apart where the tab cuts them.
    #[test]
    fn a_tab_says_who_and_when_before_the_title() {
        let of = |authors: &str, year: Option<i32>, title: &str| Paper { authors: authors.into(), year, title: title.into(), ..Default::default() };
        assert_eq!(tab_label(&of("Vaswani, Ashish; Shazeer, Noam", Some(2017), "Attention Is All You Need")), "Vaswani 2017 · Attention Is All You Need");
        assert_eq!(tab_label(&of("Benfey PN; Ohler U", Some(2022), "A single-cell atlas")), "Benfey 2022 · A single-cell atlas");
        // One of them missing, the other stands alone; neither (a PDF just handed over), the title as it is.
        assert_eq!(tab_label(&of("Devlin, Jacob", None, "BERT")), "Devlin · BERT");
        assert_eq!(tab_label(&of("", Some(1997), "Long Short-Term Memory")), "1997 · Long Short-Term Memory");
        assert_eq!(tab_label(&of("", None, "maize-ligule-MOESM1")), "maize-ligule-MOESM1");
    }
}
