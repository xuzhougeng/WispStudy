//! 阅读窗口: a PDF handed over from outside (Finder, Explorer, the command line; `open_file.rs`) is read in a window
//! apart from the library's, so that what the library's window was at (a list, a conversation, a manuscript, a
//! dialog) stays as it was. The first opens the window, each one after it is a tab of it, as pages are in a browser.
//!
//! A tab is a paper of a library: of the one that holds the file's bytes already, or of a conversation made of the
//! file, as reading it in the library's window makes one (`glance`). Its viewer is the library's, kept with the
//! papers' own windows (`Library::windows`, a `PaperWindow` with `tab`), so marks, turned pages and translations go
//! where they always go. A library that is not the one on show is kept off screen for its tabs (`Workspace::parked`,
//! `stays`) and put in the open library's place for what a viewer asks of it (`in_library`); what needs a dialog, a
//! conversation or a panel of the library's window is done there, and said so. With its last tab closed it is left
//! as a library on show is left: a PDF only looked at leaves nothing behind.
//!
//! A paper of another library that a conversation cites or names is read here as well (`read_elsewhere`): following a
//! source to its page is no reason for the window to leave the answer.
//!
//! From the window a paper goes to the library's window (主窗口: it is read there, and asked about), or, one in no
//! library yet, into a library (收进文献库: the tab reads on, now of that library's paper).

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

/// A tab taken off its paper, to be put on the paper where it is now (`shelve.rs`): which paper it was of, how large
/// and where it was read.
pub(crate) struct Carried {
    paper: String,
    window: WindowHandle<Reader>,
    zoom: Zoom,
    place: (usize, f32),
}

impl Workspace {
    /// Whether a library left stays, off screen: something is going on in it, or a paper of it is read in the reading window.
    pub(crate) fn stays(lib: &Library) -> bool {
        lib.at_work() || lib.windows.iter().any(|open| open.tab)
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
        // On show in the library's window with its pages in sight, it is read there already.
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == library && lib.selected.as_deref() == Some(paper) && lib.pdf.is_some() && lib.pdf_on_show()) { return window.activate_window() }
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
        self.in_library(library, cx, |this, cx| this.open_tab(paper, place, cx));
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
            if !scripted { window.activate_window() }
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
            if !this.open_tab(paper, place, cx) { return Some(Some(None)) }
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
            this.open_tab(&paper, place, cx).then_some(paper)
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
    /// first, and brought up. A paper read in a window already (its own, or a tab) brings that up.
    fn open_tab(&mut self, paper: &str, place: (WindowBounds, Option<DisplayId>), cx: &mut Context<Self>) -> bool {
        let scripted = wisp_core::settings::env("DEV").is_some();
        let Some(lib) = self.lib.as_ref() else { return false };
        let library = lib.info.id.clone();
        if let Some(open) = lib.windows.iter().find(|open| open.paper == paper).map(|open| open.window) {
            open.update(cx, |reader, window, cx| {
                reader.turn_to(&library, paper, window, cx);
                if !scripted { window.activate_window() }
            }).ok();
            return true;
        }
        let Some(file) = lib.pdf_file(paper).cloned() else {
            self.fail(t("这篇文献还没有 PDF，没有可以在窗口里读的页面。"), cx);
            return false;
        };
        let title: SharedString = lib.paper(paper).map_or(String::new(), |p| p.title.clone()).into();
        let (loose, accent) = (read_alone(lib) == Some(paper), lib.info.color.clone());
        let Some((view, events)) = self.pdf_view(&file, cx) else { return false };
        let leaf = Leaf::new(library, paper.to_string(), title.clone(), accent, view.clone(), loose);
        let handle = match self.reading.filter(|open| open.update(cx, |_, _, _| ()).is_ok()) {
            Some(open) => {
                open.update(cx, |reader, window, cx| {
                    reader.add(leaf, window, cx);
                    if !scripted { window.activate_window() }
                }).ok();
                open
            }
            None => {
                let workspace = cx.entity().downgrade();
                match cx.open_window(reader_options(title, place.0, place.1, true), move |window, cx| cx.new(|cx| Reader::new(workspace, leaf, true, window, cx))) {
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
        lib.windows.push(PaperWindow { paper: paper.to_string(), view, _events: events, window: handle, tab: true });
        true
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
        if !closed.tab { self.frames.readers.remove(paper); }
        drop(closed);
        self.settle_aside(library, cx);
        cx.notify();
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

    /// The reading window is closed.
    pub(crate) fn reading_gone(&mut self) {
        self.reading = None;
    }

    /// A paper's tab is taken out of the reading window, which goes with its last: the paper is no longer read there.
    pub(crate) fn close_tab(&mut self, library: &str, paper: &str, cx: &mut Context<Self>) {
        let Some(open) = self.library_at(library).and_then(|lib| lib.windows.iter().find(|open| open.tab && open.paper == paper).map(|open| open.window)) else { return };
        let (spent, last) = open.update(cx, |reader, window, cx| reader.take(library, paper, window, cx)).ok().flatten().unwrap_or_default();
        if last { self.reading = None }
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
        window.activate_window();
    }

    /// The tabs of a library's papers (of one, or of all) are taken off them, the papers about to be somewhere else:
    /// `tabs_on` puts them on the papers there. Their places in the reading window stay.
    pub(crate) fn tabs_off(&mut self, library: &str, paper: Option<&str>, cx: &App) -> Vec<Carried> {
        let Some(lib) = self.library_at(library) else { return vec![] };
        let (tabs, rest): (Vec<PaperWindow>, Vec<PaperWindow>) = lib.windows.drain(..).partition(|open| open.tab && paper.is_none_or(|paper| open.paper == paper));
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
                let found = this.lib.as_ref().and_then(|lib| Some((lib.pdf_file(paper)?.clone(), lib.paper(paper)?.title.clone(), read_alone(lib) == Some(paper))));
                let made = found.and_then(|(file, title, loose)| Some((this.pdf_view_at(&file, Some(tab.zoom), Some(tab.place), cx)?, title, loose)));
                let Some(((view, events), title, loose)) = made else { left.push((tab.window, tab.paper.clone())); continue };
                let accent = this.lib.as_ref().map(|lib| lib.info.color.clone()).unwrap_or_default();
                let leaf = Leaf::new(library.to_string(), paper.to_string(), title.into(), accent, view.clone(), loose);
                tab.window.update(cx, |reader, window, cx| reader.replace(from, &tab.paper, leaf, window, cx)).ok();
                let Some(lib) = this.lib.as_mut() else { continue };
                lib.windows.push(PaperWindow { paper: paper.to_string(), view, _events: events, window: tab.window, tab: true });
                // In no library still (put back out of one), it is one handed over as it was.
                if loose { lib.handed = true }
            }
            left
        })).flatten();
        let left = put.unwrap_or_else(|| tabs.iter().map(|tab| (tab.window, tab.paper.clone())).collect());
        for (open, was) in left {
            let last = open.update(cx, |reader, window, cx| reader.take(from, &was, window, cx)).ok().flatten().is_some_and(|(_, last)| last);
            if last { self.reading = None }
        }
        cx.notify();
    }

    /// A library is about to be removed: its papers are no longer read in the reading window.
    pub(crate) fn tabs_gone(&mut self, library: &str, cx: &mut Context<Self>) {
        for tab in self.tabs_off(library, None, cx) {
            let last = tab.window.update(cx, |reader, window, cx| reader.take(library, &tab.paper, window, cx)).ok().flatten().is_some_and(|(_, last)| last);
            if last { self.reading = None }
        }
    }

    /// The reading window goes, with every tab: the libraries are of another folder now, or the library's window closed.
    pub(crate) fn close_reading(&mut self, cx: &mut App) {
        for lib in self.lib.iter_mut().chain(self.parked.iter_mut()) { lib.windows.retain(|open| !open.tab) }
        if let Some(open) = self.reading.take() { open.update(cx, |_, window, _| window.remove_window()).ok(); }
    }

    /// The tab of a paper says its title as it is now, and whether it is in a library.
    pub(crate) fn retitle_tab(&mut self, library: &str, paper: &str, cx: &mut Context<Self>) {
        let Some((open, title, loose)) = self.library_at(library).and_then(|lib| {
            let open = lib.windows.iter().find(|open| open.tab && open.paper == paper)?.window;
            Some((open, lib.paper(paper)?.title.clone(), read_alone(lib) == Some(paper)))
        }) else { return };
        open.update(cx, |reader, window, cx| reader.retitle(library, paper, title.into(), loose, window, cx)).ok();
    }

    /// Where the reading window opens: where it last stood, and never kept, in the middle of another screen than the
    /// library's window's while there is one.
    fn reading_opening(&self, window: &Window, cx: &App) -> (WindowBounds, Option<DisplayId>) {
        let (bounds, display, _) = self.paper_opening_at(&self.frames.reading, window, cx);
        (bounds, display)
    }
}
