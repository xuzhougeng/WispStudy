//! `WISP_STUDY_DEV`: the steps that script a debug window into a state at start, for screenshots while
//! developing. They are listed in `docs/dev/debugging.md`; a new step is an arm of `dev_step`.

use crate::app::{Cmd, ExportKind, FilterKey, Page, ReviewDo, ReviewText, ScopeDo, Side, Tab, Talk, Workspace};
use crate::chat_state::{ChatItem, Consent, Picture};
use crate::fetch::{FETCH_WORKERS, FetchRow, FetchRun};
use crate::importing::{IMPORT_WORKERS, ImportRow, ImportRun, Imported, ZoteroRun};
use crate::manuscripts::ManuscriptExport;
use crate::menus::MenuKind;
use crate::modal::Modal;
use crate::screen_run::ScreenMode;
use crate::input::InputEvent;
use crate::pdf::{Shows, Split, Zoom, ZoomTo};
use crate::settings::{AiTab, SettingsPage};
use gpui::*;
use std::path::PathBuf;
use wisp_core::ai;
use wisp_core::filter::View;
use wisp_core::libraries;
use wisp_core::settings::Language;
use wisp_core::zotero;

/// Debug builds only: `WISP_STUDY_DEV=open:0,select:1,tab:pdf` puts the
/// window into a state at start, for screenshots while developing.
#[cfg(debug_assertions)]
/// A window drawn off the screen into a PNG: what `shot`, `windowshot` and `media:shot` do.
fn shoot(step: &str, path: &std::path::Path, window: &mut Window, cx: &mut App) {
    let Some((width, height, mut pixels)) = window.render_offscreen(cx) else { return eprintln!("{step}: this platform cannot render off the screen") };
    for pixel in pixels.as_chunks_mut::<4>().0 { pixel.swap(0, 2) }
    match image::RgbaImage::from_raw(width as u32, height as u32, pixels).map(|picture| picture.save(path)) {
        Some(Ok(())) => eprintln!("{step}: {}", path.display()),
        other => eprintln!("{step}: not written ({other:?})"),
    }
}

impl Workspace {
    pub fn dev_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(steps) = wisp_core::settings::env("DEV") else { return };
        self.dev_steps(&steps, window, cx);
    }

    /// The steps of a script, in this window: the app's own, or the ones `newwindow:` gives the window it opens.
    fn dev_steps(&mut self, steps: &str, window: &mut Window, cx: &mut Context<Self>) {
        for step in steps.split(',') {
            // `8@shot:/tmp/a.png` takes the step eight seconds after the start: what it is
            // to show (an import, an answer) needs that long to come about.
            // Parts of a second too (`3.2@shot:…`): a tooltip comes half a second after the pointer stops.
            match step.split_once('@').and_then(|(seconds, later)| Some((seconds.parse::<f64>().ok().filter(|s| s.is_finite() && *s >= 0.)?, later.to_string()))) {
                Some((seconds, later)) => {
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_secs_f64(seconds)).await;
                        this.update_in(cx, |this, window, cx| this.dev_step(&later, window, cx)).ok();
                    })
                    .detach();
                }
                None => self.dev_step(step, window, cx),
            }
        }
    }

    fn dev_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        {
            let (name, arg) = step.split_once(':').unwrap_or((step, ""));
            let cmd = match name {
                "do" => {
                    for step in arg.split('|') { self.dev_step(step, window, cx) }
                    return;
                }
                // UI layout checks without changing the normal startup or real libraries.
                "size" => {
                    if let Some((width, height)) = arg.split_once(';').and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))) {
                        window.resize(size(px(width), px(height)));
                    }
                    return;
                }
                "ui" => match arg {
                    "clear" => {
                        self.run(Cmd::CloseModal, window, cx);
                        self.run(Cmd::CloseSettings, window, cx);
                        self.menu = None;
                        return;
                    }
                    "home" => Some(Cmd::GoHome),
                    "detail-close" => Some(Cmd::CloseDetail),
                    "new-library" => Some(Cmd::NewLibrary),
                    "edit-library" => self.lib.as_ref().map(|lib| Cmd::EditLibrary(lib.info.id.clone())),
                    "add" => Some(Cmd::AddById),
                    "manual" => Some(Cmd::AddManual),
                    "fields" => Some(Cmd::ManageFields),
                    "new-search" => Some(Cmd::NewSearch),
                    "zotero" => Some(Cmd::ImportZotero),
                    "edit-paper" => self.lib.as_ref().and_then(|lib| lib.selected.clone()).map(Cmd::EditPaper),
                    "delete-paper" => self.lib.as_ref().and_then(|lib| lib.selected.clone()).map(Cmd::AskDeletePaper),
                    // The trash page's head: 全部恢复 and the dialog of 清空回收站.
                    "restore-all" => Some(Cmd::RestoreAll),
                    "trash-all" => Some(Cmd::ChooseAllTrash(true)),
                    "empty-trash" => Some(Cmd::AskEmptyTrash),
                    "guide" => Some(Cmd::OpenGuide(true)),
                    "guide-search" => Some(Cmd::OpenGuide(false)),
                    _ => None,
                },
                // The n-th library card of the home page; the conversations of 最近对话 are `conv:<n>`.
                "open" => self.settings.shelf(&self.libraries).into_iter().nth(arg.parse::<usize>().unwrap_or(0)).map(|l| Cmd::OpenLibrary(l.id.clone())),
                // `conv:<n>` by place (latest opened first), or `conv:<words>` the first whose name starts so.
                "conv" => match arg.parse::<usize>() {
                    Ok(n) => self.conversations().nth(n),
                    Err(_) => self.conversations().find(|l| l.name.starts_with(arg)),
                }
                .map(|l| Cmd::Draft(crate::draft::Do::Open(l.id.clone()))),
                // The home page's assistant: `home:<words>` leaves them in its box, `homefile:<path>` puts a Word file or a PDF with them
                // (as dropping it on the home page does), `homeask:<words>` sends them, which makes the conversation.
                "home" => {
                    self.home.input.update(cx, |input, cx| input.set_text(arg, cx));
                    self.home.input.read(cx).focus(window);
                    // As if typed: an `@` at its end is offered what it can name.
                    self.home_input(InputEvent::Changed, window, cx);
                    Some(Cmd::Draft(crate::draft::Do::Begin))
                }
                // `assistant` is the home page's corner button; `drafts` 历史 inside a conversation (again: back to it).
                "assistant" => Some(Cmd::Draft(crate::draft::Do::Begin)),
                // `homelist` / `homelist:cards`: the home page's libraries as rows, or as cards again.
                "homelist" => Some(Cmd::HomeList(arg != "cards")),
                // `hide:<n>`: the n-th library on the home page, from 0, marked and hidden; `unhide:<n>` its mark taken away; `hidden:on` / `hidden:off` the marked ones hidden or shown.
                "hide" | "unhide" => {
                    let id = self.settings.shelf(&self.libraries).get(arg.parse::<usize>().unwrap_or(0)).map(|info| info.id.clone());
                    id.map(|id| Cmd::Hidden(if name == "hide" { crate::hidden::Do::Hide(id) } else { crate::hidden::Do::Unhide(id) }))
                }
                "hidden" => Some(Cmd::Hidden(crate::hidden::Do::All(arg != "off"))),
                // 延伸出新库 (`derive.rs`). `derive:<n>`: the dialog for a library made out of the n-th library of the home page, from 0; inside a
                // library, `derive` alone is the dialog for the papers marked there. `derive:papers;all|none|marked|shown` and
                // `derive:carry;criteria|searches|fields` are the dialog's choices, `derive:name;<text>` writes its name, `derive:propose;` is the sparkle by it and `submit` is its button.
                "derive" => match arg.split_once(';') {
                    Some(("papers", which)) => Some(Cmd::Derive(crate::derive::Do::Papers(match which { "none" => crate::derive::Which::None, "marked" => crate::derive::Which::Marked, "shown" => crate::derive::Which::Shown, _ => crate::derive::Which::All }))),
                    Some(("name", text)) => {
                        if let Some(Modal::Derive(form)) = &self.modal { form.name.update(cx, |input, cx| input.set_text(text, cx)) }
                        None
                    }
                    Some(("propose", _)) => Some(Cmd::Derive(crate::derive::Do::Propose)),
                    Some(("carry", part)) => Some(Cmd::Derive(crate::derive::Do::Carry(match part { "searches" => crate::derive::Part::Searches, "fields" => crate::derive::Part::Fields, _ => crate::derive::Part::Criteria }))),
                    _ => match self.lib.as_ref() {
                        Some(lib) => Some(Cmd::Derive(crate::derive::Do::Ask(lib.info.id.clone(), lib.marked.clone()))),
                        None => self.settings.shelf(&self.libraries).get(arg.parse::<usize>().unwrap_or(0)).map(|info| Cmd::Derive(crate::derive::Do::Ask(info.id.clone(), vec![]))),
                    },
                },
                // 文库组 (`groups.rs`). `group:<name>;<n>;<m>`: a group of that name made of the n-th and m-th libraries of the home page, from 0
                // (none: an empty one); `groupfold:<n>`: the n-th group, from 0, folded or opened as a click on its heading does;
                // `groupput:<n>;<g>`: the n-th library put into the g-th group, without `;<g>` taken out of its own; `groupout:<n>`: the n-th group taken apart.
                "group" => {
                    let mut parts = arg.split(';');
                    let name = parts.next().unwrap_or_default().to_string();
                    let shelf = self.settings.shelf(&self.libraries);
                    let libraries: Vec<String> = parts.filter_map(|n| shelf.get(n.parse::<usize>().ok()?).map(|info| info.id.clone())).collect();
                    self.group_submit(None, libraries, name, window, cx);
                    None
                }
                "groupfold" | "groupout" => {
                    let id = self.settings.library_groups.get(arg.parse::<usize>().unwrap_or(0)).map(|group| group.id.clone());
                    id.map(|id| Cmd::Groups(if name == "groupfold" { crate::groups::Do::Fold(id) } else { crate::groups::Do::Disband(id) }))
                }
                "groupput" => {
                    let (library, group) = arg.split_once(';').map_or((arg, None), |(library, group)| (library, Some(group)));
                    let library = self.settings.shelf(&self.libraries).get(library.parse::<usize>().unwrap_or(0)).map(|info| info.id.clone());
                    let group = group.and_then(|n| self.settings.library_groups.get(n.parse::<usize>().ok()?)).map(|group| group.id.clone());
                    library.map(|library| Cmd::Groups(crate::groups::Do::Put(library, group)))
                }
                // The home page's invitation to star the project, due in this run; nothing is written until it is answered.
                // 铃铛 on the home page: `bell` opens its list as a click on it does, `bell:<n>` is a click on its n-th row from 0, `bell:close` puts it away.
                "bell" => match arg {
                    "" => Some(Cmd::Bell(crate::bell::Do::Open)),
                    "close" => Some(Cmd::Bell(crate::bell::Do::Close)),
                    n => n.parse::<usize>().ok().and_then(|n| self.bell.done.get(n)).map(|done| Cmd::Bell(crate::bell::Do::Go(done.id))),
                },
                // 教程: `tutorials` opens them as the book on the home page does, `tutorials:<page>` or `tutorials:<page>#<section>` shows one (`index` is the shelf), `tutorials:close` leaves them.
                "tutorials" => match arg {
                    "" => Some(Cmd::Tutorial(crate::tutorial::Do::Open)),
                    "close" => Some(Cmd::Tutorial(crate::tutorial::Do::Close)),
                    page => {
                        let (page, section) = page.split_once('#').map_or((page, None), |(page, section)| (page, Some(section.to_string())));
                        if self.tutorials.is_none() { self.run(Cmd::Tutorial(crate::tutorial::Do::Open), window, cx) }
                        Some(Cmd::Tutorial(crate::tutorial::Do::Show(page.to_string(), section)))
                    }
                },
                // 收藏 of every library: `collected` opens it as the star on the home page does, `collected:<kind>` shows 文献, 图片, 方法 or 导言 (`papers`, `figures`, `methods`, `intros`), `collected:library:<n>` the n-th library that holds something alone (`collected:library` all again), `collected:go:<n>` is a click on the n-th row on show, `collected:star:<n>` on the n-th paper's star, `collected:close` leaves it.
                "collected" => self.collected_step(arg, cx),
                // 笔记: on the home side `notebook` opens every library's as the notebook there does, `notebook:library:<n>` shows the n-th library that has notes alone (`notebook:library` all again), `notebook:close` puts it away; in a library `notebook` is its page. In both, `notebook:<kind>` shows 笔记, 批注, 高亮 or 下划线 (`notes`, `comments`, `highlights`, `underlines`; `notebook:all` every kind) and `notebook:go:<n>` clicks the n-th row on show; in a library `notebook:paper` keeps the list to the paper on show and `notebook:every` lets it go, `notebook:tick:<n>` ticks the n-th row (`notebook:tick` every one) and `notebook:remove` asks to delete the ticked ones.
                "notebook" => self.notebook_step(arg),
                // 最近对话 on the assistant's page (or 历史 in a conversation not yet a library): `recent:find=<words>` types into its search, `recent:clear` empties it, `recent:<n>` clicks the n-th row on show (from 0); `recent:all` opens 所有对话, where `recent:home` / `recent:everything` / `recent:library:<n>` pick whose, `recent:oldest` / `recent:newest` the order and `recent:close` goes back.
                "recent" => self.talks_step(arg, cx),
                // 写作 from the home page: `written` opens it as the pen does, `written:all` / `written:unbound` / `written:library:<n>` show a place, `written:go:<n>` goes to the n-th row, `written:new` is 新稿件, `written:bind:<n>` opens the dialog that binds the n-th row (in a conversation's window: that conversation), `written:to:<n>` picks the n-th library in it (`submit` binds).
                "written" => self.written_step(arg, cx),
                // PDF 模式: `pdfmode` opens its page as the sheets on the home page do, `pdfmode:add=<a.pdf>|<b.pdf>` puts files in, and the rest is in `pdf_mode_step`.
                // The window's close button while the app stays in the background: what is done before the window is hidden, which a scripted one is not.
                "putaway" => {
                    self.leave_glance(window, cx);
                    return;
                }
                #[cfg(target_os = "macos")]
                "defaultfor" => {
                    Self::default_for_step(arg);
                    return;
                }
                "pdfmode" => {
                    self.pdf_mode_step(arg, window, cx);
                    None
                }
                // 工具: `tools` opens it as its button on the home page does, `tools:close` leaves it, `tools:drop=<file>|<file>` drops files on the page. `filetranslate` is 翻译's page, its steps in `file_translate_step`, `filecompress` 压缩文档's, in `compress_step`.
                "tools" => {
                    self.toolbox_step(arg, window, cx);
                    None
                }
                "filetranslate" => {
                    self.file_translate_step(arg, window, cx);
                    None
                }
                "filecompress" => {
                    self.compress_step(arg, window, cx);
                    None
                }
                "filesvg" => {
                    self.svg_step(arg, window, cx);
                    None
                }
                "fileconvert" => {
                    use crate::convert::Do;
                    if let Some(paths) = arg.strip_prefix("add=") {
                        self.convert_add(paths.split('|').map(std::path::PathBuf::from).collect(), cx);
                    } else {
                        let what = match arg {
                            "" => Do::Open, "close" => Do::Close, "start" => Do::Start,
                            "word" | "slides" => Do::Slides(arg == "slides"),
                            "image" | "editable" => Do::Image(arg == "image"),
                            _ => return,
                        };
                        self.run(Cmd::Convert(what), window, cx);
                    }
                    None
                }
                "starask" => {
                    self.star_ask = true;
                    cx.notify();
                    return;
                }
                // The note in the corner that the guide is in 设置, which a scripted window does not show by itself.
                "guidehint" => {
                    self.tour.hint = true;
                    cx.notify();
                    return;
                }
                // 设置's search: `settingsfind:<words>` types them into it (an empty one empties it), `settingsfound:<n>` takes the n-th found.
                "settingsfind" => {
                    if let Some(view) = self.settings_view.as_ref() { view.find.input.update(cx, |input, cx| input.set_text(arg, cx)) }
                    self.find_event(crate::input::InputEvent::Changed, window, cx);
                    return;
                }
                "settingsfound" => self.settings_view.as_ref().and_then(|view| arg.parse::<usize>().ok().and_then(|n| view.find.found.get(n.saturating_sub(1))).copied()).map(Cmd::SeekSetting),
                // 新手引导, which a scripted window does not begin by itself: `tour` begins it, `tour:next` is 下一步, `tour:end` its ×.
                "tour" => Some(Cmd::Tour(match arg {
                    "next" => crate::tour::Do::Next,
                    "end" => crate::tour::Do::End,
                    _ => crate::tour::Do::Begin,
                })),
                "drafts" => Some(Cmd::Draft(crate::draft::Do::History)),
                "newdraft" => Some(Cmd::Draft(crate::draft::Do::New)),
                // `draftmanuscript:off` closes the manuscript beside a conversation (its ×), `draftmanuscript:on` brings it back (稿件 in the header).
                "draftmanuscript" => Some(Cmd::Draft(crate::draft::Do::Manuscript(arg != "off"))),
                "homefile" => {
                    self.home_attach(vec![arg.into()], cx);
                    None
                }
                // `homestart:<n>` is the n-th start under the box; one that picks a Word file takes the one in the box when there is one.
                "homestart" => Some(Cmd::Draft(crate::draft::Do::Start(arg.parse().unwrap_or(0)))),
                // 探索 (`explore.rs`). `explore:<keyword>` starts one as the home box's 探索一个方向 does (it asks the model);
                // `exploreload:<explore.json>` opens a conversation holding a record a probe wrote, with nothing asked;
                // `explorepick:i3` / `p2` / (nothing) points at an idea, a paper or nothing; `explorecut:3`, `explorestar:3`
                // and `exploreown:<words>` (`exploreown:3;<words>` under idea 3) are the card's; `exploredo:stop|go|more|keep|hand|copy|close|show` the head's.
                "explore" => {
                    self.explore_begin(arg.to_string(), Default::default(), window, cx);
                    None
                }
                // The home box's chip of 探索一个方向 and its two switches: `exploreset:on|off|seeds=6|at=1`.
                "exploreset" => {
                    use crate::draft::Do;
                    match arg.split_once('=') {
                        Some(("seeds", n)) => Some(Do::ExploreSeeds(n.parse().unwrap_or(4))),
                        Some(("at", n)) => Some(Do::ExploreAtOnce(n.parse().unwrap_or(3))),
                        _ => Some(Do::Exploring(arg != "off")),
                    }.map(Cmd::Draft)
                }
                "exploreload" => {
                    match std::fs::read_to_string(arg).map_err(|err| err.to_string()).and_then(|body| serde_json::from_str::<wisp_core::explore::Exploration>(&body).map_err(|err| err.to_string())) {
                        Ok(run) => match libraries::create_draft(&self.root, &run.keyword) {
                            Ok(info) => {
                                let saved = wisp_core::store::Store::open(&info.dir).and_then(|mut store| store.save_exploration(&run.resumed()));
                                if let Err(err) = saved { eprintln!("exploreload: {err:#}") }
                                self.libraries = libraries::list(&self.root);
                                self.open_library(&info.id, window, cx);
                            }
                            Err(err) => eprintln!("exploreload: {err:#}"),
                        },
                        Err(err) => eprintln!("exploreload: {arg}: {err}"),
                    }
                    None
                }
                "explorepick" => {
                    use crate::explore::{Do, Pick};
                    let pick = arg.strip_prefix('i').and_then(|n| n.parse().ok()).map(Pick::Idea).or_else(|| arg.strip_prefix('p').and_then(|n| n.parse::<usize>().ok()).map(|n| Pick::Paper(n.saturating_sub(1))));
                    Some(Cmd::Explore(Do::Pick(pick)))
                }
                "explorecut" => arg.trim_start_matches('-').parse().ok().map(|id| Cmd::Explore(crate::explore::Do::Cut(id, !arg.starts_with('-')))),
                "exploreagain" => arg.parse().ok().map(|id| Cmd::Explore(crate::explore::Do::Again(id))),
                "explorestar" => arg.trim_start_matches('-').parse().ok().map(|id| Cmd::Explore(crate::explore::Do::Star(id, !arg.starts_with('-')))),
                "exploreown" => {
                    let (under, words) = match arg.split_once(';') {
                        Some((id, words)) if id.parse::<usize>().is_ok() => (id.parse().ok(), words),
                        _ => (None, arg),
                    };
                    // A field a right click on the ground opened is written into as it stands: its idea has a place already.
                    let open = under.is_none() && self.lib.as_ref().and_then(|lib| lib.exploring.as_ref()).is_some_and(|ex| ex.under == Some(None));
                    if !open { self.run(Cmd::Explore(crate::explore::Do::Own(Some(under))), window, cx) }
                    if let Some(ex) = self.lib.as_ref().and_then(|lib| lib.exploring.as_ref()) { ex.own.update(cx, |input, cx| input.set_text(words, cx)) }
                    (!words.is_empty()).then_some(Cmd::Explore(crate::explore::Do::AddOwn))
                }
                "exploredo" => {
                    use crate::explore::Do;
                    match arg {
                        "stop" => Some(Do::Stop),
                        "go" => Some(Do::Go),
                        "more" => Some(Do::More),
                        "keep" => Some(Do::Keep(None)),
                        "hand" => Some(Do::Hand(None)),
                        "summarize" => Some(Do::Summarize),
                        "copy" => Some(Do::Copy),
                        "close" => Some(Do::Show(false)),
                        "show" => Some(Do::Show(true)),
                        "think" => Some(Do::Think(None)),
                        _ => None,
                    }.map(Cmd::Explore)
                }
                // 探索 and the library (`explore_library.rs`): `explorestart` is the button that begins a canvas in a library
                // (`explorestart:<n>;<n>` from the n-th papers of the list, from 0), `explorebegin:<direction>` writes the
                // direction and begins, `exploretake:<n>` opens the n-th canvas kept there, `explorepapers` is the list of
                // the canvas's papers, `explorefill[:<p>]` and `explorecheck[:<p>]` are 补全文 and 读全文复核 of all or of
                // one, `exploreopen:<p>[;page]` opens one where it is held, and `exploreadopt:<idea>;<n>` /
                // `exploreleave:<idea>;<n>` answer the n-th correction of an idea, from 0.
                "explorestart" => {
                    let papers = self.lib.as_ref().map(|lib| arg.split(';').filter_map(|n| n.parse::<usize>().ok()).filter_map(|n| lib.shown.get(n)).map(|&i| lib.papers[i].id.clone()).collect()).unwrap_or_default();
                    Some(Cmd::Explore(crate::explore::Do::Start(papers)))
                }
                "explorebegin" => {
                    if let Some(lib) = self.lib.as_ref() { lib.explore_side.keyword.update(cx, |input, cx| input.set_text(arg, cx)) }
                    Some(Cmd::Explore(crate::explore::Do::Begin))
                }
                "exploretake" => self.lib.as_ref().and_then(|lib| lib.explore_side.start.as_ref()).and_then(|start| start.kept.get(arg.parse::<usize>().unwrap_or(0))).map(|(id, ..)| Cmd::Explore(crate::explore::Do::Take(id.clone()))),
                "explorepapers" => Some(Cmd::Explore(crate::explore::Do::Pick(Some(crate::explore::Pick::Papers)))),
                "explorefill" => Some(Cmd::Explore(crate::explore::Do::Fill(arg.parse::<usize>().ok().map(|n| n.saturating_sub(1))))),
                "explorecheck" => Some(Cmd::Explore(crate::explore::Do::Check(arg.parse::<usize>().ok().map(|n| n.saturating_sub(1))))),
                "exploreopen" => {
                    let (paper, page) = arg.split_once(';').unwrap_or((arg, ""));
                    paper.parse::<usize>().ok().map(|n| Cmd::Explore(crate::explore::Do::Open(n.saturating_sub(1), page.parse().ok(), String::new())))
                }
                "exploreadopt" | "exploreleave" => arg.split_once(';').and_then(|(id, n)| Some((id.parse().ok()?, n.parse().ok()?))).map(|(id, n)| Cmd::Explore(if name == "exploreadopt" { crate::explore::Do::Adopt(id, n) } else { crate::explore::Do::Leave(id, n) })),
                // 探索's page (`explore_detail.rs`): `explorefold:on|off` is the canvas head's button, `exploreask:<words>`
                // sends them from the box under a canvas whose conversation is folded, `explorehover:i3|p2|` has the
                // pointer over an idea or a paper (nothing: off what it was over), `explorekey:left|right|up|down` an
                // arrow key on the canvas.
                "explorefold" => Some(Cmd::Explore(crate::explore::Do::Fold(arg != "off"))),
                "exploreask" => {
                    if let Some(lib) = self.lib.as_ref() { lib.explore_side.ask.update(cx, |input, cx| input.set_text(arg, cx)) }
                    Some(Cmd::Explore(crate::explore::Do::Ask))
                }
                "explorehover" => {
                    use crate::explore::{Do, Pick};
                    let pick = arg.strip_prefix('i').and_then(|n| n.parse().ok()).map(Pick::Idea).or_else(|| arg.strip_prefix('p').and_then(|n| n.parse::<usize>().ok()).map(|n| Pick::Paper(n.saturating_sub(1))));
                    pick.or_else(|| self.lib.as_ref().and_then(|lib| lib.explore_side.hover)).map(|on| Cmd::Explore(Do::Hover(on, pick.is_some())))
                }
                "explorekey" => {
                    use crate::explore_detail::Step;
                    let to = match arg { "left" => Some(Step::Left), "right" => Some(Step::Right), "up" => Some(Step::Up), "down" => Some(Step::Down), _ => None };
                    if let (Some(to), Some(ex)) = (to, self.lib.as_ref().and_then(|lib| lib.exploring.as_ref())) { ex.view.update(cx, |view, cx| view.step(to, cx)) }
                    None
                }
                // 审稿 (`referee.rs`). `referee:<file>[;picky][;author][;journal=<name>][;<what the referees are to mind>]` starts
                // one as the home box's 审一份稿件 does (it asks the model); `refereeset:on|off|author|referee|quick|picky` is the
                // box's chip and its two switches, and `refereeset:journal=<name>` writes the journal beside them; `refereeload:<referee.json>[;<file.pdf>]` opens a conversation holding a record a probe wrote, with
                // nothing asked (the PDF is taken in as its paper, and `refereebind` then ties the record to it, so a comment's page
                // opens); `refereeshow:<n>|checks|journal` chooses the part read, `refereecut:5` / `refereecut:-5` strikes a comment out or
                // takes it up, `refereeown:<who>` asks for a referee, `refereegoto:<comment>` goes to a comment's sentence and
                // marks its card, `refereedetail:<comment>` unfolds a comment's detail or folds it again, and
                // `refereedo:stop|go|hand|digest|copy|close|show` are the head's and the foot's.
                // 狼人杀 (`werewolf.rs`). `werewolf` opens its column in a conversation made for it, as `/狼人杀` in the home
                // box does; `wwload:<game.json>[;seat=N][;from=E]` opens a conversation holding a game (`werewolf_probe`'s record,
                // or one the window kept), played on from where it stands once `wwdo:go`, with the person at seat N, its
                // stage saying the speeches from event E on;
                // `wwdo:players=N|edge|city|sit|watch|deal|stop|go|again|skip|thoughts|nothoughts|close|show` are the
                // setup's and the head's buttons, `wwpick:<seat>|none|rescue` the person's seat's choice, `wwsay:<words>`
                // what it says, `wwspot:<seat>` a player's history (0 for everyone). 局域网 as 掼蛋's: `wwdo:host|unhost|leave|limit=<seconds>` (0 for none),
                // `wwjoin:<address>;<code>`.
                "werewolf" => {
                    self.werewolf_begin(window, cx);
                    None
                }
                "wwload" => {
                    let mut parts = arg.split(';');
                    let path = parts.next().unwrap_or("");
                    let parts: Vec<&str> = parts.collect();
                    let number = |key: &str| parts.iter().find_map(|part| part.strip_prefix(key)).and_then(|n| n.parse::<usize>().ok());
                    let (seat, from) = (number("seat="), number("from="));
                    let read = std::fs::read_to_string(path).map_err(|err| err.to_string()).and_then(|body| {
                        serde_json::from_str::<wisp_core::werewolf::Played>(&body).ok().filter(|played| !played.id.is_empty())
                            .map(Ok)
                            .unwrap_or_else(|| serde_json::from_str::<wisp_core::werewolf::Game>(&body).map(|game| wisp_core::werewolf::Played { id: "W-loaded".into(), game, ..Default::default() }).map_err(|err| err.to_string()))
                    });
                    match read {
                        Ok(mut played) => match libraries::create_draft(&self.root, crate::i18n::t("狼人杀")) {
                            Ok(info) => {
                                if seat.is_some() { played.person = seat }
                                let saved = wisp_core::store::Store::open(&info.dir).and_then(|mut store| store.save_werewolf(&played));
                                if let Err(err) = saved { eprintln!("wwload: {err:#}") }
                                self.libraries = libraries::list(&self.root);
                                self.open_library(&info.id, window, cx);
                                if let Some(from) = from { self.werewolf_replay(from) }
                            }
                            Err(err) => eprintln!("wwload: {err:#}"),
                        },
                        Err(err) => eprintln!("wwload: {path}: {err}"),
                    }
                    None
                }
                "wwdo" => {
                    use crate::werewolf::Do;
                    use wisp_core::werewolf::Win;
                    let what = match arg {
                        "edge" => Some(Do::Win(Win::Edge)),
                        "city" => Some(Do::Win(Win::City)),
                        "sit" => Some(Do::Sit(true)),
                        "watch" => Some(Do::Sit(false)),
                        "deal" => Some(Do::Deal),
                        "stop" => Some(Do::Stop),
                        "go" => Some(Do::Go),
                        "again" => Some(Do::Again),
                        "thoughts" => Some(Do::Thoughts(true)),
                        "nothoughts" => Some(Do::Thoughts(false)),
                        "close" => Some(Do::Beside(false)),
                        "show" => Some(Do::Beside(true)),
                        "host" => Some(Do::Host(true)),
                        "unhost" => Some(Do::Host(false)),
                        "leave" => Some(Do::Leave),
                        other => match other.strip_prefix("limit=") {
                            Some(seconds) => seconds.parse::<u64>().ok().map(|seconds| Do::Limit((seconds > 0).then_some(seconds))),
                            None => other.strip_prefix("players=").and_then(|n| n.parse().ok()).map(Do::Players),
                        },
                    };
                    what.map(Cmd::Werewolf)
                }
                "wwjoin" => {
                    let (address, code) = arg.split_once(';').unwrap_or((arg, ""));
                    if let Some(table) = self.lib.as_ref().and_then(|lib| lib.werewolf.as_ref()) {
                        let (field, code_field) = (table.address.clone(), table.code.clone());
                        field.update(cx, |input, cx| input.set_text(address.trim(), cx));
                        code_field.update(cx, |input, cx| input.set_text(code.trim(), cx));
                    }
                    Some(Cmd::Werewolf(crate::werewolf::Do::Join))
                }
                "wwpick" => Some(Cmd::Werewolf(match arg {
                    "none" => crate::werewolf::Do::Pick(None),
                    "rescue" => crate::werewolf::Do::Rescue,
                    seat => crate::werewolf::Do::Pick(seat.parse().ok()),
                })),
                "wwspot" => arg.parse::<usize>().ok().map(|seat| Cmd::Werewolf(crate::werewolf::Do::Spot((seat > 0).then_some(seat)))),
                "wwsay" => {
                    self.werewolf_field(arg, cx);
                    Some(Cmd::Werewolf(crate::werewolf::Do::Say))
                }
                // 掼蛋 (`guandan.rs`). `guandan` opens its column in a conversation made for it, as `/掼蛋` in the home box
                // does; `gddo:sit|watch|bots|models|one|to=N|deal|stop|go|again|thoughts|nothoughts|close|show|hint|pass|play|clear`
                // are the setup's, the head's and the foot's buttons (`hint` picks the plays 提示 offers in turn), and
                // `gdpick:<n>[,<n>…]` toggles cards of the person's hand by their place in it; `gddo:review=N` is 复盘 of hand N.
                // 局域网: `gddo:host|unhost` opens the game to the network or closes it, `gdjoin:<address>;<code>` types
                // both and joins another window's (`127.0.0.1;<code>` for one on this computer, its code in the host's
                // `shot:`), `gddo:leave`.
                "guandan" => {
                    self.guandan_begin(window, cx);
                    None
                }
                "gddo" => {
                    use crate::guandan::Do;
                    use wisp_core::guandan::Goal;
                    let what = match arg {
                        "sit" => Some(Do::Sit(true)),
                        "watch" => Some(Do::Sit(false)),
                        "bots" => Some(Do::Models(false)),
                        "models" => Some(Do::Models(true)),
                        "one" => Some(Do::Goal(Goal::One)),
                        "deal" => Some(Do::Deal),
                        "stop" => Some(Do::Stop),
                        "go" => Some(Do::Go),
                        "again" => Some(Do::Again),
                        "thoughts" => Some(Do::Thoughts(true)),
                        "nothoughts" => Some(Do::Thoughts(false)),
                        "close" => Some(Do::Beside(false)),
                        "show" => Some(Do::Beside(true)),
                        "hint" => Some(Do::Hint),
                        "pass" => Some(Do::Pass),
                        "play" => Some(Do::Play(None)),
                        "clear" => Some(Do::Clear),
                        "host" => Some(Do::Host(true)),
                        "unhost" => Some(Do::Host(false)),
                        "leave" => Some(Do::Leave),
                        other => other.strip_prefix("to=").and_then(|n| n.parse().ok()).map(|level| Do::Goal(Goal::To { level }))
                            .or_else(|| other.strip_prefix("review=").and_then(|n| n.parse().ok()).map(Do::Review)),
                    };
                    what.map(Cmd::Guandan)
                }
                // `gdload:<game.json>[;seat=N]` opens a game kept or written by `guandan_probe` in a conversation made for
                // it, the person in seat N (to review a hand they did not play).
                "gdload" => {
                    let mut parts = arg.split(';');
                    let path = parts.next().unwrap_or("");
                    let seat = parts.find_map(|part| part.strip_prefix("seat=")).and_then(|n| n.parse::<usize>().ok());
                    let read = std::fs::read_to_string(path).map_err(|err| err.to_string()).and_then(|body| {
                        use wisp_core::guandan::{BOT, Game, Played};
                        serde_json::from_str::<Played>(&body).ok().filter(|played| !played.id.is_empty()).map(Ok)
                            .unwrap_or_else(|| serde_json::from_str::<Game>(&body).map(|game| Played { id: "G-loaded".into(), game, models: vec![BOT.into(); 4], titles: vec![crate::i18n::t("代码").into(); 4], ..Default::default() }).map_err(|err| err.to_string()))
                    });
                    match read {
                        Ok(mut played) => match libraries::create_draft(&self.root, crate::i18n::t("掼蛋")) {
                            Ok(info) => {
                                if seat.is_some() { played.person = seat }
                                let saved = wisp_core::store::Store::open(&info.dir).and_then(|mut store| store.save_guandan(&played));
                                if let Err(err) = saved { eprintln!("gdload: {err:#}") }
                                self.libraries = libraries::list(&self.root);
                                self.open_library(&info.id, window, cx);
                            }
                            Err(err) => eprintln!("gdload: {err:#}"),
                        },
                        Err(err) => eprintln!("gdload: {err}"),
                    }
                    None
                }
                "gdjoin" => {
                    let (address, code) = arg.split_once(';').unwrap_or((arg, ""));
                    if let Some(table) = self.lib.as_ref().and_then(|lib| lib.guandan.as_ref()) {
                        let (field, code_field) = (table.address.clone(), table.code.clone());
                        field.update(cx, |input, cx| input.set_text(address.trim(), cx));
                        code_field.update(cx, |input, cx| input.set_text(code.trim(), cx));
                    }
                    Some(Cmd::Guandan(crate::guandan::Do::Join))
                }
                "gdpick" => {
                    for at in arg.split(',').filter_map(|n| n.trim().parse().ok()) { self.run_guandan(crate::guandan::Do::Toggle(at), cx) }
                    None
                }
                // 圆桌 (`roundtable.rs`). `roundtable:<question>[;auto][;seats=N]` sets one going as the home box's 开一场圆桌
                // does (it asks the model); `roundtableload:<record.json>` opens a conversation holding a record, with
                // nothing asked; `rtshow:overview|transcript|report` chooses the part read, `rtfilter:<guest>` the guest
                // of 实录 (0 for all), `rtspot:<guest>[;<round>]` the guest read, `rtreplay` the last round said on the stage again, `rtsay:<words>` writes the field at the foot and sends it, `rtown:<who>` asks for a
                // guest, `rtaway:<guest>` / `rtaway:-<guest>` sends one away or asks it back, and `rtdo:confirm|go|stop|
                // next|conclude|pause|auto|skip|hand|copy|close|show|rewrite|final|draft|follow|unsay` are the buttons;
                // `rtfind`, `rtview`, `rtangle`, `rtaim`, `rtlean` and `rtexport` are below.
                "roundtable" => {
                    let mut parts = arg.split(';');
                    let question = parts.next().unwrap_or("").to_string();
                    let mut setup = crate::roundtable::Setup::default();
                    for part in parts {
                        match part {
                            "auto" => setup.pace = wisp_core::roundtable::Pace::Auto,
                            other => if let Some(n) = other.strip_prefix("seats=").and_then(|n| n.parse().ok()) { setup.seats = n },
                        }
                    }
                    self.roundtable_begin(question, setup, window, cx);
                    None
                }
                "roundtableload" => {
                    match std::fs::read_to_string(arg).map_err(|err| err.to_string()).and_then(|body| serde_json::from_str::<wisp_core::roundtable::Roundtable>(&body).map_err(|err| err.to_string())) {
                        Ok(run) => match libraries::create_draft(&self.root, &run.title) {
                            Ok(info) => {
                                let saved = wisp_core::store::Store::open(&info.dir).and_then(|mut store| store.save_roundtable(&run.resumed()));
                                if let Err(err) = saved { eprintln!("roundtableload: {err:#}") }
                                self.libraries = libraries::list(&self.root);
                                self.open_library(&info.id, window, cx);
                            }
                            Err(err) => eprintln!("roundtableload: {err:#}"),
                        },
                        Err(err) => eprintln!("roundtableload: {arg}: {err}"),
                    }
                    None
                }
                "rtshow" => {
                    use crate::roundtable::{Do, Shown};
                    Some(Cmd::Roundtable(Do::Show(match arg { "transcript" => Shown::Transcript, "report" => Shown::Report, _ => Shown::Overview })))
                }
                "rtfilter" => arg.parse::<usize>().ok().map(|id| Cmd::Roundtable(crate::roundtable::Do::Filter((id > 0).then_some(id)))),
                // `rtreplay` has the stage say the last round's speeches again, as when they came.
                "rtreplay" => {
                    self.roundtable_replay(cx);
                    None
                }
                // `rtspot:<guest>` chooses a guest on the stage, as a click on it does; `rtspot:<guest>;<round>`, with it chosen, a round of it.
                "rtspot" => {
                    let mut parts = arg.split(';').map(|part| part.parse::<usize>().ok());
                    let (guest, round) = (parts.next().flatten(), parts.next().flatten());
                    match round {
                        Some(round) => Some(Cmd::Roundtable(crate::roundtable::Do::SpotRound(round))),
                        None => guest.map(|guest| Cmd::Roundtable(crate::roundtable::Do::Spot(Some(guest)))),
                    }
                }
                "rtsay" => {
                    self.roundtable_field(false, arg, cx);
                    Some(Cmd::Roundtable(crate::roundtable::Do::Say))
                }
                "rtown" => {
                    self.run(Cmd::Roundtable(crate::roundtable::Do::Own(true)), window, cx);
                    self.roundtable_field(true, arg, cx);
                    (!arg.is_empty()).then_some(Cmd::Roundtable(crate::roundtable::Do::AddOwn))
                }
                "rtaway" => arg.trim_start_matches('-').parse().ok().map(|id| Cmd::Roundtable(crate::roundtable::Do::Away(id, !arg.starts_with('-')))),
                "rtdo" => {
                    use crate::roundtable::Do;
                    use wisp_core::roundtable::{Aim, Pace};
                    match arg {
                        "confirm" => Some(Do::Confirm),
                        "go" => Some(Do::Go),
                        "stop" => Some(Do::Stop),
                        "next" => Some(Do::Next(None, false)),
                        "conclude" => Some(Do::Conclude),
                        "pause" => Some(Do::Pace(Pace::Pause)),
                        "auto" => Some(Do::Pace(Pace::Auto)),
                        "hand" => Some(Do::Hand),
                        "copy" => Some(Do::Copy),
                        "close" => Some(Do::Beside(false)),
                        "show" => Some(Do::Beside(true)),
                        "rewrite" => Some(Do::Rewrite(Aim::Action)),
                        "final" => Some(Do::Finalize(true)),
                        "draft" => Some(Do::Finalize(false)),
                        "follow" => Some(Do::Follow),
                        "unsay" => Some(Do::Unsay(0)),
                        _ => None,
                    }.map(Cmd::Roundtable)
                }
                // `rtfind:<letter>` shows a focus in 概览 as a click on a mark of it does; `rtfind:<round>;<guest>` a speech in 实录.
                "rtfind" => {
                    use crate::roundtable::{Do, Find};
                    let find = match arg.split_once(';') {
                        Some((round, guest)) => round.parse().ok().zip(guest.parse().ok()).map(|(round, guest)| Find::Speech(round, guest)),
                        None => self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()).and_then(|rt| rt.ledger.iter().find(|crux| crux.letter == arg)).map(|crux| Find::Crux(crux.id.clone())),
                    };
                    find.map(|find| Cmd::Roundtable(Do::Find(find)))
                }
                // `rtview:round=<n>` reads 实录 of one round (0 for all); `rtview:yours|gists` of what the person said and
                // was answered, or by the gists (`-yours`, `-gists` back); `rtview:points|full` reads the report by its
                // points or whole.
                "rtview" => {
                    use crate::roundtable::Do;
                    match arg {
                        "yours" | "-yours" => Some(Do::Yours(!arg.starts_with('-'))),
                        "gists" | "-gists" => Some(Do::Gists(!arg.starts_with('-'))),
                        "points" | "full" => Some(Do::Points(arg == "points")),
                        other => other.strip_prefix("round=").and_then(|n| n.parse::<usize>().ok()).map(|n| Do::RoundFilter((n > 0).then_some(n))),
                    }.map(Cmd::Roundtable)
                }
                // `rtangle:free|steelman|assumptions|extremes|practice` chooses how the next round asks; `rtaim:insight|action`
                // the report's kind, before the table opens.
                "rtangle" => {
                    use wisp_core::roundtable::Angle;
                    let angle = match arg { "steelman" => Angle::Steelman, "assumptions" => Angle::Assumptions, "extremes" => Angle::Extremes, "practice" => Angle::Practice, _ => Angle::Free };
                    Some(Cmd::Roundtable(crate::roundtable::Do::Angle(angle)))
                }
                "rtaim" => Some(Cmd::Roundtable(crate::roundtable::Do::Aim(if arg == "action" { wisp_core::roundtable::Aim::Action } else { wisp_core::roundtable::Aim::Insight }))),
                // `rtlean:<letter>` opens the field for the person's word on a focus; `rtlean:<letter>;<words>` writes it and
                // gives it to the next round.
                "rtlean" => {
                    use crate::roundtable::Do;
                    let (letter, words) = arg.split_once(';').unwrap_or((arg, ""));
                    let id = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()).and_then(|rt| rt.ledger.iter().find(|crux| crux.letter == letter)).map(|crux| crux.id.clone());
                    match id {
                        Some(id) => {
                            self.run(Cmd::Roundtable(Do::Lean(Some((id, words.to_string())))), window, cx);
                            (!words.is_empty()).then_some(Cmd::Roundtable(Do::LeanSay))
                        }
                        None => None,
                    }
                }
                // `rtexport:<file.html|file.md>` writes the record out there as 导出 does, with no panel.
                "rtexport" => {
                    if let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) {
                        let byline = self.roundtable_byline();
                        let text = if arg.ends_with(".md") { rt.run.markdown(&byline) } else { rt.run.html(&byline) };
                        if let Err(err) = std::fs::write(arg, text) { eprintln!("rtexport: {arg}: {err}") }
                    }
                    None
                }
                "referee" => {
                    use wisp_core::referee::{Angle, Mode};
                    let mut parts = arg.split(';');
                    let file = parts.next().unwrap_or("");
                    let (mut setup, mut note, mut journal) = (crate::referee::Setup::default(), vec![], "");
                    for part in parts {
                        match part {
                            "picky" => setup.mode = Mode::Picky,
                            "author" => setup.angle = Angle::Author,
                            words => match words.strip_prefix("journal=") {
                                Some(name) => journal = name,
                                None => note.push(words),
                            },
                        }
                    }
                    self.referee_begin(file.into(), setup, journal.into(), note.join(";"), window, cx);
                    None
                }
                // `refereeagain:<file>` is 审修改稿… with the file chosen: the review on show is the one before it.
                "refereeagain" => {
                    self.referee_after(arg.into(), window, cx);
                    None
                }
                "refereeset" => {
                    use crate::draft::Do;
                    use wisp_core::referee::{Angle, Mode};
                    if let Some(name) = arg.strip_prefix("journal=") { self.home.journal.update(cx, |input, cx| input.set_text(name, cx)) }
                    match arg {
                        _ if arg.starts_with("journal=") => None,
                        "off" => Some(Do::Refereeing(false)),
                        "author" => Some(Do::RefereeAs(Angle::Author)),
                        "referee" => Some(Do::RefereeAs(Angle::Referee)),
                        "quick" => Some(Do::RefereeBy(Mode::Quick)),
                        "picky" => Some(Do::RefereeBy(Mode::Picky)),
                        _ => Some(Do::Refereeing(true)),
                    }.map(Cmd::Draft)
                }
                "refereeload" => {
                    let (record, file) = arg.split_once(';').map_or((arg, None), |(record, file)| (record, Some(file)));
                    match std::fs::read_to_string(record).map_err(|err| err.to_string()).and_then(|body| serde_json::from_str::<wisp_core::referee::Refereeing>(&body).map_err(|err| err.to_string())) {
                        Ok(run) => match libraries::create_draft(&self.root, &run.title) {
                            Ok(info) => {
                                let saved = wisp_core::store::Store::open(&info.dir).and_then(|mut store| store.save_refereeing(&run.resumed()));
                                if let Err(err) = saved { eprintln!("refereeload: {err:#}") }
                                self.libraries = libraries::list(&self.root);
                                self.open_library(&info.id, window, cx);
                                if let Some(file) = file { self.draft_take_pdf(info.id.clone(), file.into(), cx) }
                            }
                            Err(err) => eprintln!("refereeload: {err:#}"),
                        },
                        Err(err) => eprintln!("refereeload: {record}: {err}"),
                    }
                    None
                }
                "refereebind" => {
                    if let Some(lib) = self.lib.as_mut() {
                        let paper = lib.papers.first().map(|paper| paper.id.clone()).unwrap_or_default();
                        if let Some(rv) = lib.refereeing.as_mut() {
                            rv.run.paper = paper;
                            if let Err(err) = lib.store.save_refereeing(&rv.run) { eprintln!("refereebind: {err:#}") }
                        }
                    }
                    None
                }
                "refereeshow" => Some(Cmd::Referee(crate::referee::Do::Show(arg.parse().map_or(if arg == "journal" { crate::referee::Shown::Journal } else { crate::referee::Shown::Checks }, crate::referee::Shown::Referee)))),
                "refereecut" => arg.trim_start_matches('-').parse().ok().map(|id| Cmd::Referee(crate::referee::Do::Cut(id, !arg.starts_with('-')))),
                "refereeown" => {
                    self.run(Cmd::Referee(crate::referee::Do::Own(true)), window, cx);
                    self.referee_own_words(arg, cx);
                    (!arg.is_empty()).then_some(Cmd::Referee(crate::referee::Do::AddOwn))
                }
                "refereegoto" => arg.parse::<usize>().ok().map(|id| Cmd::Referee(crate::referee::Do::Place(id))),
                "refereedetail" => arg.parse::<usize>().ok().map(|id| Cmd::Referee(crate::referee::Do::Detail(id))),
                "refereedo" => {
                    use crate::referee::Do;
                    match arg {
                        "stop" => Some(Do::Stop),
                        "go" => Some(Do::Go),
                        "hand" => Some(Do::Hand(None)),
                        "digest" => Some(Do::Digest),
                        "copy" => Some(Do::Copy),
                        "close" => Some(Do::Beside(false)),
                        "show" => Some(Do::Beside(true)),
                        _ => None,
                    }.map(Cmd::Referee)
                }
                // 核查 (`audit_desk.rs`, `audit.rs`, `audit_pictures.rs`). `ria` opens its column as the command typed in
                // full does: on the home page in a conversation made for it, in a library beside its conversation.
                // `audit:<file>[+<file>…][;rules]` hands it files as a drop on the column does (tables, a paper's PDF,
                // pictures; with `rules` no model is asked), opening it first. `auditload:<audit.json>[;<file.pdf>]` opens a
                // conversation holding a record a probe wrote, with nothing asked (the PDF is taken in as its paper, and
                // `auditbind` then ties the record to it, so a note's page opens). While the tables are chosen:
                // `auditlook:3` points at the fourth table found, `auditpick:3` / `auditpick:-3` ticks it or not, `auditfile:0` /
                // `auditfile:-0` all of a file's, `auditfold:0` folds a file or unfolds it, and `auditdo:rules|model|confirm`
                // is the rest. `auditshow:leads|explore|tables|paper` chooses the part read, `auditdetail:5` goes to a lead, `auditcut:5`
                // / `auditcut:-5` strikes one out or takes it up again, `auditdo:back|leads` looks at the choice again and
                // returns, `auditdo:stop|go|hand|digest|copy|struck|about` is the rest. Of the figures: `riafigure:2` shows
                // the third figure, `riapick:7` picks the panel with that id, `rialeave:7` / `rialeave:-7` leaves it out or
                // takes it in, `riaopen:2` goes to a lead, `riacut:2` / `riacut:-2` strikes one out or takes it up again,
                // `riado:all|none|bare|compare|stop|back|undo|redo|afresh|in|out|fit|leads|basis|struck|about|hand|copy` is the rest; `riaexport:<file.zip>` writes
                // the panels as training data there without asking, `riahand:<file.wispstudy>` the whole check (dropped or given to `audit:` it is opened); a frame is drawn with the pointer steps (`press:`, `move:`, `release:`). Of the column: `auditdo:pictures|tables` is its switch,
                // `auditdo:chat|fold` the conversation beside it, `auditdrop:0` a file's ×, `auditdo:close|show` all of it. Its
                // keys are `key:` steps, and files over it `filedrag:` and `filedrop:`.
                // Of the figures against their data (`audit_replot.rs`): `auditdo:replot` goes to the module (and pairs),
                // `riareplot:start|stop|go|pair|runs|copy|hand` its buttons, `riareplot:open:2` the third figure, `riareplot:cut:0;1;2`
                // / `riareplot:cut:-0;1;2` strikes a check out (figure, panel, check) or takes it up, `riareplot:agreed:0;1` folds.
                "riareplot" => {
                    use crate::audit_replot::Act;
                    let (what, rest) = arg.split_once(':').unwrap_or((arg, ""));
                    let place = |rest: &str| { let n: Vec<usize> = rest.trim_start_matches('-').split(';').filter_map(|n| n.parse().ok()).collect(); (n.len() == 3).then(|| (n[0], n[1], n[2])) };
                    match what {
                        "start" => Some(Act::Start),
                        "stop" => Some(Act::Stop),
                        "go" => Some(Act::Go),
                        "pair" => Some(Act::Pair),
                        "runs" => Some(Act::Runs),
                        "copy" => Some(Act::Copy),
                        "hand" => Some(Act::Hand(place(rest))),
                        "open" => rest.parse().ok().map(Act::Open),
                        "cut" => place(rest).map(|at| Act::Cut(at, !rest.starts_with('-'))),
                        "agreed" => rest.split_once(';').and_then(|(f, p)| Some(Act::Agreed(f.parse().ok()?, p.parse().ok()?))),
                        _ => None,
                    }.map(|act| Cmd::Audit(crate::audit::Do::Replot(act)))
                }
                "ria" => {
                    if self.lib.is_none() { self.audit_anew(vec![], window, cx) } else { self.audit_open(cx) }
                    None
                }
                "audit" => {
                    let mut parts = arg.split(';');
                    let files: Vec<std::path::PathBuf> = parts.next().unwrap_or("").split('+').filter(|path| !path.is_empty()).map(Into::into).collect();
                    let rules = parts.any(|part| part == "rules");
                    if self.lib.is_none() { self.audit_anew(vec![], window, cx) } else { self.audit_open(cx) }
                    if let Some(lib) = self.lib.as_mut() { lib.audit_desk.review = !rules }
                    self.audit_take(files, window, cx);
                    None
                }
                "auditlook" => arg.parse::<usize>().ok().map(|at| Cmd::Audit(crate::audit::Do::Look(at))),
                "auditpick" => arg.trim_start_matches('-').parse().ok().map(|at| Cmd::Audit(crate::audit::Do::Pick(at, !arg.starts_with('-')))),
                "riafigure" => {
                    let id = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()).and_then(|lk| lk.run.figures.get(arg.parse::<usize>().unwrap_or(0))).map(|figure| figure.id);
                    id.map(|id| Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::Figure(id))))
                }
                // `riafile:0` is the click on the first file's chip, `riapage:3` shows the third page of the file on show and
                // `riatake:3` ticks it; `riaframe:0` / `riawhole:0` / `riaback:0` are the tick on the first figure without a
                // photograph, 改用整页 and 不要这张图, by its place among the figures.
                "riafile" => arg.parse().ok().map(|at| Cmd::Audit(crate::audit::Do::File(at))),
                "riapage" => arg.parse().ok().map(|page| Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::Page(page)))),
                "riatake" => arg.parse().ok().map(|page| Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::Take(page)))),
                "riaframe" | "riawhole" | "riaback" => {
                    use crate::audit_pictures::Act;
                    let id = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()).and_then(|lk| lk.run.figures.get(arg.parse::<usize>().unwrap_or(0))).map(|figure| figure.id);
                    id.map(|id| match name { "riaframe" => Act::Frame(id), "riawhole" => Act::Whole(id), _ => Act::GiveBack(id) }).map(|act| Cmd::Audit(crate::audit::Do::Picture(act)))
                }
                "rialeave" => arg.trim_start_matches('-').parse().ok().map(|id| Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::Leave(id, !arg.starts_with('-'))))),
                "riapick" => arg.parse().ok().map(|id| Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::Pick(id)))),
                "riaopen" => arg.parse().ok().map(|id| Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::Open(id)))),
                // `riaof:<panel id>` is the click on that panel in the figure beside the leads, `riaof` ends it; `riaturn` / `riaturn:-` the
                // other figures of a group, `rialit:in` / `out` / `fit` the buttons over the first figure.
                "riaof" => Some(Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::Of(arg.parse().ok())))),
                // `riapair:<panel id>` is the click on that one of the row of those most like the panel picked.
                "riapair" => arg.parse().ok().map(|id| Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::Pair(id)))),
                "riaturn" => Some(Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::Turn(arg != "-")))),
                "rialit" => {
                    use crate::audit_pictures::Zoom;
                    Some(Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::ZoomLit(0, match arg { "in" => Zoom::In, "out" => Zoom::Out, _ => Zoom::Fit }))))
                }
                "auditfile" => arg.trim_start_matches('-').parse().ok().map(|at| Cmd::Audit(crate::audit::Do::PickFile(at, !arg.starts_with('-')))),
                "auditfold" => arg.parse().ok().map(|at| Cmd::Audit(crate::audit::Do::FoldFile(at))),
                "auditdrop" => arg.parse().ok().map(|at| Cmd::Audit(crate::audit::Do::Drop(at, false))),
                // Files dragged over the window from outside, as the system says it: `filedrag:x;y;<file>[+<file>…]` comes in and stands
                // there, `filedrop:x;y` lets go, `filedrag` leaves again.
                "filedrag" | "filedrop" => {
                    let mut parts = arg.splitn(3, ';');
                    let mut number = || parts.next().and_then(|n| n.parse::<f32>().ok());
                    let position = number().zip(number()).map(|(x, y)| point(px(x), px(y)));
                    let paths: Vec<std::path::PathBuf> = parts.next().unwrap_or("").split('+').filter(|path| !path.is_empty()).map(Into::into).collect();
                    let events = match position {
                        None => vec![FileDropEvent::Exited],
                        Some(position) if name == "filedrop" => vec![FileDropEvent::Submit { position }],
                        Some(position) => vec![FileDropEvent::Entered { position, paths: ExternalPaths::new(paths) }, FileDropEvent::Pending { position }],
                    };
                    window.defer(cx, move |window, cx| for event in events { window.dispatch_event(PlatformInput::FileDrop(event), cx); });
                    return;
                }
                "riacut" => arg.trim_start_matches('-').parse().ok().map(|id| Cmd::Audit(crate::audit::Do::Picture(crate::audit_pictures::Act::Cut(id, !arg.starts_with('-'))))),
                "riahand" => return self.audit_hand_out(Some(arg.into()), cx),
                "riaexport" => return self.picture_export(Some(arg.into()), cx),
                "riado" => {
                    use crate::audit_pictures::Act;
                    match arg {
                        "all" => Some(Act::LeaveAll(false)),
                        "none" => Some(Act::LeaveAll(true)),
                        "compare" => Some(Act::Compare),
                        "stop" => Some(Act::Stop),
                        "leads" => Some(Act::Leads),
                        "bare" => Some(Act::Bare),
                        "basis" => Some(Act::Basis),
                        "struck" => Some(Act::Struck),
                        "about" => Some(Act::About),
                        "back" => Some(Act::Back),
                        "undo" => Some(Act::Undo),
                        "redo" => Some(Act::Redo),
                        "afresh" => Some(Act::Afresh),
                        "in" => Some(Act::Zoom(crate::audit_pictures::Zoom::In)),
                        "out" => Some(Act::Zoom(crate::audit_pictures::Zoom::Out)),
                        "fit" => Some(Act::Zoom(crate::audit_pictures::Zoom::Fit)),
                        "unpair" => Some(Act::Unpair),
                        "note" => Some(Act::Note),
                        "relike" => Some(Act::Relike),
                        "hand" => Some(Act::Hand(None)),
                        "copy" => Some(Act::Copy),
                        _ => None,
                    }.map(|act| Cmd::Audit(crate::audit::Do::Picture(act)))
                }
                "auditload" => {
                    let (record, file) = arg.split_once(';').map_or((arg, None), |(record, file)| (record, Some(file)));
                    match std::fs::read_to_string(record).map_err(|err| err.to_string()).and_then(|body| serde_json::from_str::<wisp_core::audit::Auditing>(&body).map_err(|err| err.to_string())) {
                        Ok(run) => match libraries::create_draft(&self.root, &run.title) {
                            Ok(info) => {
                                let saved = wisp_core::store::Store::open(&info.dir).and_then(|mut store| store.save_auditing(&run.resumed()));
                                if let Err(err) = saved { eprintln!("auditload: {err:#}") }
                                self.libraries = libraries::list(&self.root);
                                self.open_library(&info.id, window, cx);
                                if let Some(file) = file { self.draft_take_pdf(info.id.clone(), file.into(), cx) }
                            }
                            Err(err) => eprintln!("auditload: {err:#}"),
                        },
                        Err(err) => eprintln!("auditload: {record}: {err}"),
                    }
                    None
                }
                "auditbind" => {
                    if let Some(lib) = self.lib.as_mut() {
                        let paper = lib.papers.first().map(|paper| paper.id.clone()).unwrap_or_default();
                        if let Some(ck) = lib.auditing.as_mut() {
                            ck.run.paper = paper;
                            if let Err(err) = lib.store.save_auditing(&ck.run) { eprintln!("auditbind: {err:#}") }
                        }
                    }
                    None
                }
                "auditshow" => Some(Cmd::Audit(crate::audit::Do::Show(match arg {
                    "explore" => crate::audit::Shown::Explore,
                    "tables" => crate::audit::Shown::Tables,
                    "paper" => crate::audit::Shown::Paper,
                    _ => crate::audit::Shown::Leads,
                }))),
                "auditcut" => arg.trim_start_matches('-').parse().ok().map(|id| Cmd::Audit(crate::audit::Do::Cut(id, !arg.starts_with('-')))),
                "auditdetail" => arg.parse::<usize>().ok().map(|id| Cmd::Audit(crate::audit::Do::Detail(id))),
                "auditdo" => {
                    use crate::audit::Do;
                    match arg {
                        "stop" => Some(Do::Stop),
                        "go" => Some(Do::Go),
                        "hand" => Some(Do::Hand(None)),
                        "digest" => Some(Do::Digest),
                        "copy" => Some(Do::Copy),
                        "close" => Some(Do::Beside(false)),
                        "show" => Some(Do::Beside(true)),
                        "chat" => Some(Do::Chat(true)),
                        "fold" => Some(Do::Chat(false)),
                        "back" => Some(Do::Back),
                        "leads" => Some(Do::Leads),
                        "struck" => Some(Do::Struck),
                        "about" => Some(Do::About),
                        "pictures" => Some(Do::Module(crate::audit_desk::Module::Pictures)),
                        "tables" => Some(Do::Module(crate::audit_desk::Module::Tables)),
                        "replot" => Some(Do::Module(crate::audit_desk::Module::Replot)),
                        "rules" => Some(Do::Review(false)),
                        "model" => Some(Do::Review(true)),
                        "confirm" => Some(Do::Confirm),
                        _ => None,
                    }.map(Cmd::Audit)
                }
                "homeask" => {
                    if !arg.is_empty() { self.home.input.update(cx, |input, cx| input.set_text(arg, cx)) }
                    Some(Cmd::Draft(crate::draft::Do::Send))
                }
                // `promote` is 建成文献库 for the conversation on show (the dialog; `submit` makes it one), `promote:propose` its sparkle;
                // `rename` the dialog that names the conversation anew.
                "promote" if arg == "propose" => Some(Cmd::Draft(crate::draft::Do::Propose)),
                "promote" => self.lib.as_ref().map(|lib| Cmd::Draft(crate::draft::Do::Promote(lib.info.id.clone()))),
                "rename" => self.lib.as_ref().map(|lib| Cmd::Draft(crate::draft::Do::Rename(lib.info.id.clone()))),
                // `talks` prints where the conversations of the open library are: the paper's in its place, those set aside, those left at rest, and what each set of papers was left with.
                "talks" => {
                    if let Some(lib) = self.lib.as_ref() {
                        let line = |chat: &crate::chat_state::Chat| format!("id={:?} messages={} busy={} waits={}", chat.id, chat.messages.len(), chat.busy, chat.pending.is_some());
                        eprintln!("talks: paper {:?}: {}", lib.talk_about(Talk::Paper), line(&lib.paper_chat));
                        for (talk, chat) in &lib.aside { eprintln!("talks: aside {} {:?}: {}", talk.side(), chat.about, line(chat)) }
                        for chat in &lib.left_talks { eprintln!("talks: at rest {:?}: {}", chat.about, line(chat)) }
                        let mut left: Vec<_> = lib.paper_talks.iter().collect();
                        left.sort();
                        for (about, id) in left { eprintln!("talks: left {about} -> {id}") }
                    }
                    None
                }
                // What the window does when it comes to the front (`outside.rs`): the papers of the library on show before and after.
                "outside" => {
                    let count = |this: &Self| this.lib.as_ref().map_or(0, |lib| lib.papers.len() + lib.inbox.len());
                    let before = count(self);
                    self.catch_up_outside(cx);
                    eprintln!("outside: {before} -> {} papers", count(self));
                    None
                }
                "select" => self.lib.as_ref().and_then(|l| l.shown.get(arg.parse::<usize>().unwrap_or(0)).map(|&i| Cmd::Select(l.papers[i].id.clone()))),
                "tab" => Some(Cmd::SetTab(Tab::from_key(arg))),
                // An EPUB, or another text read here, on show (book.rs): `book:contents`, `book:go:<piece>`, `book:page:<n>`, `book:find:<words>`,
                // `book:next`, `book:back`, `book:quote` (what is selected), `book:mark:<highlight|underline|note>` (the same), `book:cite:<page>;<words>` as a citation leads there.
                "book" => {
                    use crate::book::Do;
                    match arg.split_once(':').unwrap_or((arg, "")) {
                        ("contents", _) => Some(Cmd::Book(Do::Contents)),
                        ("go", n) => n.parse().ok().map(|n| Cmd::Book(Do::Go(n))),
                        ("find", words) => {
                            self.book_do(Do::Find(true), window, cx);
                            if let Some(book) = self.lib.as_ref().and_then(|lib| lib.book.as_ref()) { book.find.update(cx, |input, cx| input.replace_apart(0..input.text().len(), words, cx)) }
                            None
                        }
                        ("quote", _) => Some(Cmd::Book(Do::Quote)),
                        ("mark", kind) => Some(Cmd::Book(Do::Mark(if kind == "underline" { wisp_core::annotation::Kind::Underline } else { wisp_core::annotation::Kind::Highlight }, kind == "note"))),
                        ("next", _) => Some(Cmd::Book(Do::Step(true))),
                        ("back", _) => Some(Cmd::Book(Do::Back)),
                        ("page", n) => { self.book_to(n.parse().unwrap_or(1), "", cx); None }
                        ("cite", rest) => {
                            let (page, words) = rest.split_once(';').unwrap_or((rest, ""));
                            let paper = self.lib.as_ref().and_then(|lib| lib.selected.clone()).unwrap_or_default();
                            Some(Cmd::GotoFile(paper, None, page.parse().ok(), words.into()))
                        }
                        _ => None,
                    }
                }
                "page" => Some(Cmd::SetPage(Page::from_key(arg))),
                // 简报 of the open library: `bulletin:level=weekly` turns a level on or off, `bulletin:make=weekly` makes one now,
                // `bulletin:show=1` is the second newest, `bulletin:x`, `bulletin:setup` and `bulletin:all` are the page's buttons; `bulletin:scroll=600` goes down the page. `bulletin:shelf` is the home page's list of every library, where
                // `bulletin:level=2;weekly`, `make=2;weekly`, `x=2;` and `listen=2;` are the row of the third and `bulletin:go` opens the latest issue.
                "bulletin" => {
                    use crate::bulletins::Do;
                    use crate::bulletin_shelf::Do as Shelf;
                    let (what, which) = arg.split_once('=').unwrap_or((arg, ""));
                    // On the home page the n-th library: `bulletin:level=2;weekly`.
                    let (at, which) = which.split_once(';').unwrap_or(("0", which));
                    let library = self.lib.as_ref().map(|lib| lib.info.id.clone()).or_else(|| Some(self.settings.shelf(&self.libraries).get(at.parse::<usize>().ok()?)?.id.clone())).unwrap_or_default();
                    let level = wisp_core::bulletin::Level::from_key(which);
                    let issue = self.lib.as_ref().and_then(|lib| lib.bulletins.issues.get(which.parse::<usize>().ok()?)).map(|issue| issue.id.clone());
                    if what == "scroll" {
                        if let Some(lib) = &self.lib { lib.bulletins.scroll.set_offset(gpui::point(px(0.), px(-which.parse().unwrap_or(0.)))) }
                        cx.notify();
                        return;
                    }
                    match what {
                        "shelf" => Some(Do::Shelf(Shelf::Open)),
                        "listen" => Some(Do::Shelf(Shelf::Listen(library))),
                        "go" => self.press.shelf.as_ref().and_then(|shelf| shelf.first()).map(|(library, issue)| Do::Shelf(Shelf::Go(library, issue))),
                        "level" => level.map(|level| Do::Level(library, level)),
                        "make" => level.map(|level| Do::Make(library, level)),
                        "show" => issue.map(Do::Show),
                        "x" => Some(Do::X(library)),
                        "all" => Some(Do::All),
                        _ => Some(Do::Setup),
                    }
                    .map(Cmd::Bulletin)
                }
                // `restore` goes back to where `session.json` says the window was, as a start that is not scripted does.
                "restore" => {
                    self.restore_session(window, cx);
                    return;
                }
                // `datadir:<folder>` is a folder chosen at 设置 › 通用's 更改…: the libraries are moved there (`place.rs`).
                "datadir" => {
                    self.set_data_dir(Some(arg.into()), window, cx);
                    return;
                }
                // The page of a first start (`place.rs`): `place` opens it over a folder that is in use, `place:use` is
                // its button, `place:<folder>` a folder chosen in the system's panel.
                "place" => {
                    match arg {
                        "" => self.placing = Some(crate::place::Placing::new()),
                        "use" => self.place_do(crate::place::Do::Use, window, cx),
                        folder => self.place_named(folder.into(), cx),
                    }
                    cx.notify();
                    return;
                }
                // `write:methods` shows another part of the manuscript; `draft:<text>` leaves text in it, as if typed.
                "write" => Some(Cmd::WriteSection(arg.to_string())),
                // `part:methods` chooses a section as its pill does: with 译文对照 on, it is read beside its translation there.
                "part" => Some(Cmd::PickSection(arg.to_string())),
                // `heading:2` goes to the third heading written in the section being written, as its row in the outline does.
                "heading" => self.lib.as_ref().and_then(|lib| {
                    let section = lib.writing.current()?.section(&lib.writing.section_id)?;
                    let head = section.heads().into_iter().nth(arg.parse().unwrap_or(0))?;
                    Some(Cmd::PickHeading(section.id.clone(), head.line.start))
                }),
                // `manuscript:new` makes another manuscript, `manuscript:<title>` gives the current one its title;
                // `section` / `section:<id>` is the dialog for a new section / one's name and kind;
                // `reading` shows the whole manuscript, `versions` the section's history.
                "manuscript" if arg == "new" => Some(Cmd::NewManuscript),
                // `template:<n>` / `template:new` / `template:remember` / `template:ask` / `template:name;<text>` /
                // `template:outline;<line>;<line>`: 写作模板 (`Workspace::template_step`).
                "template" => self.template_step(arg, cx),
                "memory" => self.memory_step(arg, cx),
                // `habit:order;yes|no`, `habit:requirement;yes|no` answer the question a count put on 写作's card of versions; `habit:unorder` is 设置 › 记忆's way back (habit.rs).
                "habit" => self.habit_step(arg),
                // `flow` and its arguments: 创作流程's band under the manuscript's bar (write_flow.rs, `flow_step`).
                "flow" => {
                    self.flow_step(arg, window, cx);
                    None
                }
                // `about` and its arguments: the card under the manuscript's title (write_about.rs, `about_step`).
                "about" => {
                    self.about_step(arg, window, cx);
                    None
                }
                // `manuscript:open;<n>` writes the n-th of the library's manuscripts, from 0.
                "manuscript" if arg.starts_with("open;") => self.lib.as_ref().and_then(|lib| lib.writing.manuscripts.get(arg[5..].parse::<usize>().ok()?)).map(|m| Cmd::WriteManuscript(m.id.clone())),
                "manuscript" => {
                    if let Some(lib) = self.lib.as_ref() { lib.writing.title.update(cx, |input, cx| input.set_text(arg, cx)) }
                    self.write_title_typed(arg.to_string(), cx);
                    None
                }
                "section" => Some(Cmd::EditSection((!arg.is_empty()).then(|| arg.to_string()))),
                // `subsection` asks for a subsection under the section being written; `indent` / `outdent` make it one level deeper / less deep.
                "subsection" => self.lib.as_ref().map(|lib| Cmd::AddSubsection(lib.writing.section_id.clone())),
                "indent" | "outdent" => self.lib.as_ref().map(|lib| Cmd::IndentSection(lib.writing.section_id.clone(), name == "indent")),
                // `split` / `split:heading` / `split:sub` cut the section at the caret's paragraph (that paragraph a new section's first / its heading / a subsection's heading); `merge` puts the section being written back into the one before;
                // `headings:<n>` / `headings:all` / `headings:none` tick in the dialog of a Word file without heading styles (`submit` imports).
                "split" => Some(Cmd::SplitSection(match arg {
                    "heading" => wisp_core::manuscript::Cut::Heading,
                    "sub" => wisp_core::manuscript::Cut::Subheading,
                    _ => wisp_core::manuscript::Cut::Paragraph,
                })),
                "merge" => self.lib.as_ref().map(|lib| Cmd::MergeSection(lib.writing.section_id.clone())),
                "headings" => Some(Cmd::Comment(match arg {
                    "all" => crate::comments::Do::Headings(true),
                    "none" => crate::comments::Do::Headings(false),
                    n => crate::comments::Do::Heading(n.parse().unwrap_or(0)),
                })),
                "reading" => Some(Cmd::WriteReading(true)),
                // `whole:on` / `whole:off`: 整篇, every section on one page to write on, or one at a time (write_whole.rs).
                "whole" => Some(Cmd::WriteWhole(arg != "off")),
                // A manuscript in LaTeX (write_tex.rs): `tex` shows its pages set by this computer's TeX, `tex:off` the manuscript again,
                // `tex:set` sets it anew, `tex:fault<n>` goes to the n-th fault's line, `tex:preamble` opens the dialog of its preamble,
                // `tex:latex` / `tex:markdown` chooses in 新建稿件's dialog, `tex:body<file>` writes the section on show from a file.
                "tex" => Some(Cmd::Tex(match arg {
                    "off" => crate::write_tex::Do::Show(false),
                    "set" => crate::write_tex::Do::Set,
                    "preamble" => crate::write_tex::Do::Preamble,
                    "latex" => crate::write_tex::Do::Format(wisp_core::manuscript::Format::Tex),
                    "markdown" => crate::write_tex::Do::Format(wisp_core::manuscript::Format::Markdown),
                    _ if arg.starts_with("fault") => crate::write_tex::Do::Fault(arg[5..].parse().unwrap_or(0)),
                    _ if arg.starts_with("body") => {
                        let text = std::fs::read_to_string(&arg[4..]).unwrap_or_default();
                        if let Some(lib) = self.lib.as_ref() { lib.writing.editor.update(cx, |input, cx| { let end = input.text().len(); input.replace_range(0..end, text.trim_end(), cx) }) }
                        return;
                    }
                    _ => crate::write_tex::Do::Show(true),
                })),
                // `wlanguage:<code>` sets the language the manuscript is written in (a code of `manuscript::LANGUAGES`).
                "wlanguage" => Some(Cmd::WriteLanguage(arg.to_string())),
                // 译文对照: `wfacing` reads the manuscript beside its translation, `wfacing:off` without, `wfacing:retry` asks again
                // for what failed, `wfacing:interleave` / `wfacing:beside` puts each translation under its paragraph / beside it,
                // `wfacing:<code>` chooses the language (a code of `manuscript::LANGUAGES`).
                "wfacing" => Some(match arg { "" => Cmd::WriteFacing(true), "off" => Cmd::WriteFacing(false), "retry" => Cmd::WriteFacingRetry, "interleave" => Cmd::WriteFacingInterleave(true), "beside" => Cmd::WriteFacingInterleave(false), code => Cmd::WriteFacingLanguage(code.to_string()) }),
                // 写作's search (write_seek.rs): `wseek:<words>` opens the bar over the manuscript with the words typed (an ASCII comma
                // or colon ends them); `wseek:next` / `wseek:prev` go to the next or previous place, `wseek:close` puts the bar away.
                "wseek" => match arg {
                    "next" => Some(Cmd::Seek(crate::write_seek::Do::Step(true))),
                    "prev" => Some(Cmd::Seek(crate::write_seek::Do::Step(false))),
                    "close" => Some(Cmd::Seek(crate::write_seek::Do::Close)),
                    words => {
                        self.dev_seek(words, window, cx);
                        return;
                    }
                },
                // 翻译 (write_translate.rs): `wtranslate:<code>` works on the version in that language, made when there is none;
                // by a unit's place among the manuscript's units from 0 (the title, each section's name and blocks): `edit;<n>`, `redo;<n>` (`redoall`: 全部重译; `redowith;<model id>`: by that model),
                // `carry;<n>`, `take;<n>`, `leave;<n>`, `check;<n>`, `compare;<n>` (重译整段), `sentence;<n>` / `sentence;<n>;reword` (重译本句 / 换个说法 of the sentence at the caret of the unit edited), `again` (the card's ↻) and `pick;<n>` (the n-th taken); `type;<text>` writes the unit edited, `done`, `next`, `retry`, `stop`,
                // `primary`, `remove`, `alone` / `together`, `peek;<unit>;<n>` (read alone, the pointer resting on the n-th sentence of a unit's translation);
                // `body;<section from 0>;<text>` sets a section's text (¶ between paragraphs);
                // `dump;<file>` writes each unit's state and translation as JSON.
                "wtranslate" => {
                    self.dev_translate(arg, window, cx);
                    return;
                }
                "versions" => Some(Cmd::WriteHistory),
                // 署名与贡献 of the manuscript on show (signing.rs).
                "credits" => Some(Cmd::Credits),
                // 稿件往返包 without a dialog: `packageout:<path>` (`packageout:pdf;<path>` with the cited PDFs), `packagein:<path>`.
                "packageout" => {
                    let (pdfs, path) = match arg.strip_prefix("pdf;") { Some(path) => (true, path), None => (false, arg) };
                    self.package_out_to(path.into(), pdfs, cx);
                    return;
                }
                // 共享文件夹 without a dialog: `shareto:<folder>`, `sharejoin:<folder>`, `sharesync`.
                "shareto" => {
                    self.share_to_folder(arg.into(), cx);
                    return;
                }
                "sharejoin" => {
                    self.share_join_folder(arg.into(), window, cx);
                    return;
                }
                "sharesync" => Some(Cmd::ShareSync),
                // `wisp serve`: `serverconnect:<address>;<token>` connects the open library without the dialog.
                "serverconnect" => {
                    if let Some((url, token)) = arg.split_once(';') { self.server_connect(url.into(), token.into(), cx) }
                    return;
                }
                // `serverdialog:<address>;<token>` writes them into the open dialog of 连接小组的服务器 (`submit` is its 连接).
                "serverdialog" => {
                    if let (Some(Modal::Server { url, token }), Some((address, key))) = (&self.modal, arg.split_once(';')) {
                        url.update(cx, |input, cx| input.set_text(address, cx));
                        token.update(cx, |input, cx| input.set_text(key, cx));
                    }
                    return;
                }
                "packagein" => {
                    self.package_in_from(arg.into(), cx);
                    return;
                }
                // `importdoc:<path>` starts a manuscript from a Word or Markdown file; `comments` shows the comments beside the manuscript (`comments:off` the candidates);
                // `comment:<step>` is `review`, `stop`, `write`, `save`, `cancel`, `takeall`, `import`, `fromreview` (a manuscript of the newest review the assistant wrote sections for), and by a comment's place among those of the section from 0: `take;<n>`, `back;<n>`, `drop;<n>`, `done;<n>`, `show;<n>`;
                // `wish:<text>` / `commenttext:<text>` leave text in the review's box / the comment being written; `exportdoc:<path>` / `exportdoc:track;<path>` write the manuscript as a Word file there.
                // 移到文献库 (`copypaper`: 复制到文献库) for the marked papers or the selected one: the dialog; `moveto:<n>` chooses the n-th library it offers, `submit` moves or copies
                // (覆盖 for those the library holds already), `moveappend` with 追加.
                "movepaper" | "copypaper" => self.lib.as_ref().and_then(|lib| {
                    let ids: Vec<String> = if lib.marked.len() > 1 { lib.shown.iter().map(|&i| lib.papers[i].id.clone()).filter(|id| lib.marked.contains(id)).collect() } else { lib.selected.clone().into_iter().collect() };
                    if ids.is_empty() { return None }
                    Some(if name == "copypaper" { Cmd::AskCopyPapers(ids) } else { Cmd::AskMovePapers(ids) })
                }),
                "moveto" => self.move_targets().get(arg.parse::<usize>().unwrap_or(0)).map(|info| Cmd::ChooseMoveTarget(info.id.clone())),
                "moveappend" => match &self.modal {
                    Some(Modal::MoveTo { papers, to: Some(to), copy, .. }) => Some(if *copy { Cmd::CopyPapers(papers.clone(), to.clone(), wisp_core::transfer::Held::Append) } else { Cmd::MovePapers(papers.clone(), to.clone(), wisp_core::transfer::Held::Append) }),
                    _ => None,
                },
                // 归入已有文献 for the selected paper: the dialog; `fileto:<n>` chooses the n-th paper it offers, `submit` files; `undofiling` is the toast's 撤销.
                // `files:<n>` shows the files of the n-th paper on show under its row, or puts them away.
                "fileinto" => self.lib.as_ref().and_then(|lib| lib.selected.clone()).map(|id| Cmd::AskFileInto(vec![id])),
                "fileto" => self.file_targets(cx).get(arg.parse::<usize>().unwrap_or(0)).map(|id| Cmd::ChooseFileTarget(id.clone())),
                // `toastbutton` presses the button of whatever toast is up (打开 after 移到文献库); like a click, the toast goes.
                "undofiling" | "undotagging" | "toastbutton" => self.toast.take().and_then(|toast| toast.action).map(|(_, cmd)| cmd),
                // 管理标签 for the papers on show (`tagshown`), the marked ones (`tagmarked`) or the selected one (`tagone`):
                // `tagtext:<tags>` writes in the dialog's box and `submit` is Enter there (it joins what is to be added, and with
                // the box empty ends the dialog), `offertag:<tag>` is a click on a tag offered, `picktag:<tag>` one on a tag held,
                // `picktag:+<tag>` with Shift, `picktags:all|none` 全部去掉 / 全部留下, `tagsdone` is 确定, `undotagging` the toast's
                // 撤销. `renametag:<tag>` is the sidebar's 重命名… for a tag, its box written with `tagtext:` too.
                "tagshown" => Some(Cmd::TagShown),
                "tagmarked" => self.lib.as_ref().map(|lib| Cmd::TagPapers(lib.marked.clone())),
                "tagone" => self.lib.as_ref().and_then(|lib| lib.selected.clone()).map(|id| Cmd::TagPapers(vec![id])),
                "picktag" => Some(Cmd::TagForm(crate::tag_form::Do::Pick(arg.trim_start_matches('+').to_string(), arg.starts_with('+')))),
                "picktags" => Some(Cmd::TagForm(crate::tag_form::Do::PickAll(arg == "all"))),
                "tagsdone" => Some(Cmd::TagForm(crate::tag_form::Do::Done)),
                "renametag" => Some(Cmd::RenameTag(arg.to_string())),
                // The sidebar's tree of tags: `removetag:<tag>` is 去掉这个标签… (the question, `submit` answers it), `foldtag:<tag>` a click
                // on the arrow of that parent, `findtag:<words>` what is typed into 找标签 (nothing empties it), `tagmenu:<tag>` its right
                // click's menu, `pintag:<tag>` 置顶, `painttag:<color>;<tag>` a colour, `tagorder:count|name` the order, `foldtags` a
                // click on the caption, `tagsheight:<px>` the height its edge is dragged to.
                "tagmenu" => {
                    self.open_menu(MenuKind::Tag(arg.to_string()), point(px(120.), px(420.)), cx);
                    None
                }
                "pintag" => Some(Cmd::TagList(crate::tag_list::Do::Pin(arg.to_string(), true))),
                "painttag" => arg.split_once(';').map(|(color, tag)| Cmd::TagList(crate::tag_list::Do::Paint(tag.to_string(), color.to_string()))),
                "tagorder" => Some(Cmd::TagList(crate::tag_list::Do::ByCount(arg == "count"))),
                "foldtags" => Some(Cmd::TagList(crate::tag_list::Do::Fold)),
                "tagsheight" => {
                    self.settings.tags_height = arg.parse().unwrap_or(0.);
                    None
                }
                "removetag" => Some(Cmd::AskRemoveTag(arg.to_string())),
                "foldtag" => Some(Cmd::FoldTag(wisp_core::filter::branch_key(arg))),
                "findtag" => {
                    if let Some(lib) = self.lib.as_ref() { lib.tag_find.update(cx, |input, cx| input.set_text(arg, cx)) }
                    None
                }
                "tagtext" => {
                    let name = match &self.modal { Some(Modal::TagPapers(form)) => Some(form.name.clone()), Some(Modal::Tag { name, .. } | Modal::PaperTag { name, .. }) => Some(name.clone()), _ => None };
                    if let Some(name) = name { name.update(cx, |input, cx| input.set_text(arg, cx)) }
                    self.tag_typed(cx);
                    None
                }
                "offertag" => Some(Cmd::OfferTag(arg.to_string())),
                "files" => self.lib.as_ref().and_then(|l| l.shown.get(arg.parse::<usize>().unwrap_or(0)).map(|&i| Cmd::UnfoldFiles(l.papers[i].id.clone()))),
                "importdoc" => {
                    self.import_manuscript_files(vec![PathBuf::from(arg)], cx);
                    None
                }
                "comments" => Some(Cmd::WriteSide(if arg == "off" { Side::Candidates } else { Side::Comments })),
                // `references` shows the reference list beside the manuscript (`references:off` the candidates), `references:whole` the whole manuscript's, as the outline's row does.
                "references" => Some(match arg { "off" => Cmd::WriteSide(Side::Candidates), "whole" => Cmd::WriteReferences, _ => Cmd::WriteSide(Side::References) }),
                // `glossary` shows 术语 beside the manuscript; `glossary:add;<中文>;<译名>`, `glossary:edit;<n>` (the n-th row shown, from 0),
                // `glossary:save`, `glossary:remove;<n>`, `glossary:propose`, `glossary:tick;<n>`, `glossary:take`, `glossary:lang;<code>`;
                // `requirement:<text>` types the manuscript's standing requirement.
                "glossary" => return self.glossary_dev(arg, window, cx),
                "requirement" => {
                    // Setting a field's text is not typing into it: it is kept as typing would keep it.
                    if let Some(lib) = self.lib.as_ref() { lib.glossary.requirement.update(cx, |input, cx| input.set_text(arg, cx)) }
                    self.requirement_typed(arg.to_string(), cx);
                    None
                }
                "wish" | "commenttext" => {
                    if let Some(comments) = self.lib.as_ref().map(|lib| &lib.writing.comments) { (if name == "wish" { &comments.wish } else { &comments.draft }).update(cx, |input, cx| input.set_text(arg, cx)) }
                    None
                }
                // `table` puts a table into the section being written, as 插入表格 does (`table:grouped`, `table:titled` with merged cells).
                "table" => Some(Cmd::InsertTable(match arg { "grouped" => wisp_core::manuscript::Starter::Grouped, "titled" => wisp_core::manuscript::Starter::Titled, _ => wisp_core::manuscript::Starter::Plain })),
                // `exportmd:<path>` writes the manuscript as Markdown there, its pictures in `figures/` beside it.
                "exportmd" => {
                    self.write_markdown_to(PathBuf::from(arg), cx);
                    None
                }
                // `exportpart:<n>;<path>` writes the n-th section (from 0) with what is under it there: Markdown for a `.md` path, else Word.
                "exportpart" => {
                    let (at, path) = arg.split_once(';').unwrap_or(("0", arg));
                    self.write_part_to(at.parse().unwrap_or(0), PathBuf::from(path), cx);
                    None
                }
                // `exportas:<bib|endnote|csv>;<path>` writes the list on show there; `exportcited:<bib|endnote>;<path>` the papers the manuscript cites.
                "exportas" | "exportcited" => {
                    let (kind, path) = arg.split_once(';').unwrap_or(("bib", arg));
                    let kind = match kind { "endnote" => ExportKind::EndNote, "csv" => ExportKind::Csv, _ => ExportKind::Bibtex };
                    if name == "exportas" { self.export(kind, Some(PathBuf::from(path)), cx) } else { self.export_cited(kind, true, Some(PathBuf::from(path)), cx) }
                    None
                }
                // `exporttex:<path>` writes the manuscript as a LaTeX project's zip there; `manuscriptlayout:<key>` sets how its Word and
                // LaTeX files are laid out (`typeset::LAYOUTS`), and opens the export menu as choosing one does.
                "exporttex" => {
                    self.write_latex_to(PathBuf::from(arg), cx);
                    None
                }
                "manuscriptlayout" => Some(Cmd::SetManuscriptLayout(wisp_core::typeset::Layout::from_key(arg))),
                "exportdoc" => {
                    let (kind, path) = match (arg.strip_prefix("track;"), arg.strip_prefix("zotero;"), arg.strip_prefix("endnote;")) {
                        (Some(path), _, _) => (ManuscriptExport::DocxTracked, path),
                        (_, Some(path), _) => (ManuscriptExport::DocxZotero, path),
                        (_, _, Some(path)) => (ManuscriptExport::DocxEndNote, path),
                        _ => (ManuscriptExport::Docx, arg),
                    };
                    self.write_word_to(PathBuf::from(path), kind, cx);
                    None
                }
                "comment" => {
                    use crate::comments::Do;
                    let (what, n) = arg.split_once(';').map_or((arg, 0), |(what, n)| (what, n.parse::<usize>().unwrap_or(0)));
                    let nth = self.lib.as_ref().and_then(|lib| lib.writing.comments.list.iter().filter(|comment| comment.section_id == lib.writing.section_id).nth(n)).map(|comment| comment.id.clone()).unwrap_or_default();
                    Some(Cmd::Comment(match what {
                        "review" => Do::Review,
                        "stop" => Do::Stop,
                        "write" => Do::Write,
                        "save" => Do::Save,
                        "cancel" => Do::Cancel,
                        "takeall" => Do::TakeAll,
                        "import" => Do::Import,
                        "fromreview" => Do::FromReview(self.reviews_written().first().map(|(conversation, _, _)| conversation.clone()).unwrap_or_default()),
                        "take" => Do::Take(nth),
                        "back" => Do::Back(nth),
                        "drop" => Do::Drop(nth),
                        "done" => Do::Done(nth, true),
                        _ => Do::Show(nth),
                    }))
                }
                // `find` asks for candidates as the shortcut does; `find:<words>` puts words in the find box and presses Enter.
                "find" if arg.is_empty() => Some(Cmd::WriteFind),
                "find" => {
                    if let Some(lib) = self.lib.as_ref() { lib.writing.find.update(cx, |input, cx| input.set_text(arg, cx)) }
                    self.write_find(true, cx);
                    return;
                }
                // `unfold` shows the sentences around the first candidate.
                "unfold" => self.lib.as_ref().and_then(|lib| lib.writing.search.candidates.as_ref()?.as_ref().ok()?["sentences"].get(0).map(|s| Cmd::WriteUnfold(format!("{}-{}", s["paperId"].as_str().unwrap_or(""), s["position"].as_u64().unwrap_or(0))))),
                "only" => Some(Cmd::WriteOnly(arg.strip_prefix('*').unwrap_or(arg).to_string(), arg.starts_with('*'))),
                "draft" => {
                    if let Some(lib) = self.lib.as_ref() { lib.writing.editor.update(cx, |input, cx| input.insert(arg, cx)) }
                    return;
                }
                // `import:<folder>` takes in every PDF under a folder, as if it were dropped on the window:
                // the folders below it become tags.
                // As a file dropped on the window: on the home page a PDF is read (`open_file.rs`).
                "import" => {
                    self.drop_paths(vec![PathBuf::from(arg)], window, cx);
                    return;
                }
                // 收进文献库 (shelve.rs): `shelve` is its key, `shelve:into:<n>` takes the n-th library of its menu, `shelve:new` 新建文献库…, `shelve:undo` the toast's 撤销;
                // `sat:<minutes>` has the PDF read for that much longer.
                "shelve" => {
                    use crate::shelve::Do;
                    let from = self.lib.as_ref().map(|lib| lib.info.id.clone()).unwrap_or_default();
                    match arg.split_once(':').unwrap_or((arg, "")) {
                        ("into", n) => self.shelve_menu(&from).0.get(n.parse::<usize>().unwrap_or(0)).map(|item| item.cmd.clone()),
                        ("new", _) => Some(Cmd::Shelve(Do::New(from))),
                        ("undo", _) => Some(Cmd::Shelve(Do::Undo)),
                        _ => Some(Cmd::Shelve(Do::Ask)),
                    }
                }
                "sat" => {
                    if let Some(lib) = self.lib.as_mut() { lib.sat.add(arg.parse().unwrap_or(0)) }
                    return;
                }
                // `openfile:<path>`: a file handed over as Finder's or Explorer's 打开方式 hands it.
                "openfile" => {
                    self.open_handed(arg.split('|').map(PathBuf::from).collect(), window, cx);
                    return;
                }
                // `shot:<file.png>` writes the window as it is drawn to a picture, without the screen:
                // the frame is rendered off it. macOS only.
                // `window` reads the paper on show in a tab of the reading window, `window:<n>` the n-th paper of the list; `windowshot:<file.png>` draws
                // the window the last of them is read in, `windowshot:apart;<file.png>` the window of the last tab moved out (`tabs:apart;<n>`).
                "window" if arg.is_empty() => self.lib.as_ref().and_then(|l| l.selected.clone()).map(Cmd::PaperWindow),
                "window" => self.lib.as_ref().and_then(|l| l.shown.get(arg.parse::<usize>().unwrap_or(0)).map(|&i| Cmd::PaperWindow(l.papers[i].id.clone()))),
                // `windowkey:cmd-f`: a key as the last paper window hears it.
                "windowkey" => {
                    let Some(handle) = self.lib.as_ref().and_then(|l| l.windows.last()).map(|w| AnyWindowHandle::from(w.window)).or(self.reading.map(AnyWindowHandle::from)) else { eprintln!("windowkey: no paper window"); return };
                    if let Ok(stroke) = Keystroke::parse(arg) { cx.defer(move |cx| { handle.update(cx, |_, window, cx| { window.dispatch_keystroke(stroke, cx); }).ok(); }) }
                    return;
                }
                // `newwindow` opens another window of the app (新建窗口). `newwindow:open:1|page:write|2@shot:/tmp/b.png`
                // runs steps in it as a script's are run in the first, `|` between them: its `shot:` draws that window.
                "newwindow" => {
                    let Some(other) = crate::windows::open_another(window, cx) else { return eprintln!("newwindow: not opened") };
                    let steps = arg.replace('|', ",");
                    cx.defer(move |cx| {
                        let handle = other.read(cx).main_window;
                        handle.update(cx, |_, window, cx| other.update(cx, |other, cx| other.dev_steps(&steps, window, cx))).ok();
                    });
                    return;
                }
                // `closewindow`: the close button of the window the step runs in (the first one, or with
                // `newwindow:…|3@closewindow` the one opened beside it).
                "closewindow" => {
                    let (workspace, first, handle) = (cx.entity(), self.first, self.main_window);
                    cx.defer(move |cx| {
                        handle.update(cx, |_, window, cx| if crate::background::should_close(&workspace, first, window, cx) { window.remove_window() }).ok();
                    });
                    return;
                }
                // `showmain`: 打开主窗口 of the app's menu, for a start that was handed one PDF and shows only that.
                "showmain" => {
                    cx.defer(|cx| cx.dispatch_action(&crate::background::ShowMain));
                    return;
                }
                // `windowsize:<w>;<h>` sizes the last paper window, as a drag of its corner does: where it stands is kept (`frames.rs`).
                "windowsize" => {
                    let Some(handle) = self.lib.as_ref().and_then(|l| l.windows.last()).map(|w| AnyWindowHandle::from(w.window)).or(self.reading.map(AnyWindowHandle::from)) else { eprintln!("windowsize: no paper window"); return };
                    if let Some((width, height)) = arg.split_once(';').and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))) { cx.defer(move |cx| { handle.update(cx, |_, window, _| window.resize(size(px(width), px(height)))).ok(); }) }
                    return;
                }
                // The reading window (reading.rs), which `openfile:<path>` opens: `tabs:turn;<n>` reads its n-th tab,
                // `tabs:close;<n>` closes it, `tabs:apart;<n>` moves it out to a window of its own, `tabs:menu;<n>` opens its menu (a right click),
                // `tabs:main` shows the paper read in this window, `tabs:shelve` opens
                // 收进文献库's menu and `tabs:into;<name>` takes the library of that name in it (`tabs:new` 新建文献库…),
                // `tabs:sat;<minutes>` has the tab read for that much longer; `tabs:say` prints its tabs. In the tab read,
                // `tabs:pick;<from>;<to>` selects glyphs of its first page (after a `windowshot:` has drawn it), `tabs:mark`
                // highlights the selection and `tabs:quote` hands it to the conversation; `tabs:toast` presses the button of what the window says.
                // `windowshot`, `windowkey` and `windowsize` are of it while no paper of the library on show has a window.
                "tabs" => {
                    let Some(open) = self.reading else {
                        let drafts: Vec<&str> = self.libraries.iter().filter(|info| info.draft).map(|info| info.name.as_str()).collect();
                        let aside: Vec<&str> = self.parked.iter().map(|lib| lib.info.name.as_str()).collect();
                        eprintln!("tabs: no reading window | conversations: {drafts:?} | off screen: {aside:?} | on show: {:?} | toast: {}", self.lib.as_ref().map(|lib| lib.info.name.as_str()), self.toast.as_ref().map_or("-".into(), |toast| toast.message.to_string()));
                        return;
                    };
                    let (what, arg) = arg.split_once(';').unwrap_or((arg, ""));
                    let (what, arg) = (what.to_string(), arg.to_string());
                    // With the tabs, what the window keeps for them: the conversations there are, the libraries off screen, what it says itself.
                    if what == "say" {
                        let drafts: Vec<&str> = self.libraries.iter().filter(|info| info.draft).map(|info| info.name.as_str()).collect();
                        let aside: Vec<&str> = self.parked.iter().map(|lib| lib.info.name.as_str()).collect();
                        eprintln!("tabs: conversations: {drafts:?} | off screen: {aside:?} | on show: {:?} | toast: {}", self.lib.as_ref().map(|lib| lib.info.name.as_str()), self.toast.as_ref().map_or("-".into(), |toast| toast.message.to_string()));
                    }
                    cx.defer(move |cx| {
                        open.update(cx, |reader, window, cx| match what.as_str() {
                            "turn" => reader.turn(arg.parse().unwrap_or(0), window, cx),
                            "close" => reader.close(arg.parse().unwrap_or(0), window, cx),
                            "apart" => reader.apart(arg.parse().unwrap_or(0), window, cx),
                            "menu" => reader.open_menu(arg.parse().unwrap_or(0), point(px(120.), px(40.)), cx),
                            "main" => reader.show_in_main(window, cx),
                            "reveal" => reader.reveal(window, cx),
                            "shelve" => reader.shelve(window, cx),
                            "into" => match reader.shelf_named(&arg) {
                                Some(to) => reader.shelve_into(Some(to), window, cx),
                                None => eprintln!("tabs: no library “{arg}” in the menu"),
                            },
                            "new" => reader.shelve_into(None, window, cx),
                            "sat" => reader.sat_add(arg.parse().unwrap_or(0)),
                            "toast" => reader.press_toast(window, cx),
                            "pick" | "mark" | "quote" => {
                                let Some(pdf) = reader.viewer() else { return };
                                let ends = arg.split_once(';').and_then(|(from, to)| Some((from.parse::<usize>().ok()?, to.parse::<usize>().ok()?))).unwrap_or((0, 20));
                                pdf.update(cx, |pdf, cx| match what.as_str() {
                                    "pick" => if !pdf.select_marks((0, ends.0), (0, ends.1), cx) { eprintln!("tabs: the glyphs of the first page are not at hand yet") },
                                    "mark" => pdf.annotate(wisp_core::annotation::Kind::Highlight, cx),
                                    _ => pdf.quote(false, cx),
                                })
                            }
                            "say" => eprintln!("tabs: {}", reader.said(cx)),
                            other => eprintln!("tabs: unknown step “{other}”"),
                        })
                        .ok();
                    });
                    return;
                }
                // `stand` anywhere among the steps: the windows open where `session.json` keeps them, as in a start
                // that is not scripted (`frames::scripted` reads it before there is a window). Nothing to do here.
                "stand" => return,
                // `media:open;<n>` plays the n-th video or sound of the library's files in its window (`media.rs`), as 播放 does;
                // `media:pause`, `media:seek;<seconds>`, `media:speed;<n>`, `media:speeds` (its menu), `media:volume;<0 to 1>`,
                // `media:mute` and `media:key;<key>` (`cmd-w` closes it) work the window opened last, `media:say` prints what it is
                // at and `media:shot;<file.png>` draws it. A window off the screen draws no frames: a picture comes with
                // the second `media:shot`, a moment after the first.
                "media" => {
                    let (what, value) = arg.split_once(';').unwrap_or((arg, ""));
                    if what == "open" {
                        let file = self.lib.as_ref().and_then(|lib| lib.files.iter().filter(|file| crate::media::plays(&file.format)).nth(value.parse().unwrap_or(0)).map(|file| file.id.clone()));
                        return match file { Some(file) => self.run(Cmd::PlayMedia(file), window, cx), None => eprintln!("media: no such file") };
                    }
                    let Some(open) = self.media.last().map(|open| open.window) else { return eprintln!("media: no window") };
                    let (what, value) = (what.to_string(), value.to_string());
                    cx.defer(move |cx| match what.as_str() {
                        "shot" => { AnyWindowHandle::from(open).update(cx, |_, window, cx| shoot("media", std::path::Path::new(&value), window, cx)).ok(); }
                        // `media:press;<x>;<y>`, `media:move;…` and `media:release;…`: the pointer in that window.
                        "press" | "move" | "release" => {
                            let (x, y) = value.split_once(';').unwrap_or((&value, "0"));
                            let position = point(px(x.parse().unwrap_or(0.)), px(y.parse().unwrap_or(0.)));
                            let event = match what.as_str() {
                                "press" => PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }),
                                "move" => PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() }),
                                _ => PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, modifiers: Modifiers::default(), click_count: 1 }),
                            };
                            AnyWindowHandle::from(open).update(cx, |_, window, cx| { window.dispatch_event(event, cx); }).ok();
                        }
                        "key" => if let Ok(stroke) = Keystroke::parse(&value) { AnyWindowHandle::from(open).update(cx, |_, window, cx| { window.dispatch_keystroke(stroke, cx); }).ok(); },
                        _ => { open.update(cx, |media, _, cx| media.dev(&what, &value, cx)).ok(); }
                    });
                    return;
                }
                "windowshot" => {
                    let (apart, arg) = arg.strip_prefix("apart;").map_or((false, arg), |rest| (true, rest));
                    let path = PathBuf::from(arg);
                    // Untyped: a typed handle would hold the window's root view, which drawing it needs.
                    let gathered = self.reading.map(AnyWindowHandle::from);
                    let moved_out = self.lib.iter().chain(self.parked.iter()).flat_map(|l| l.windows.iter()).map(|w| AnyWindowHandle::from(w.window)).rfind(|w| Some(*w) != gathered);
                    let handle = if apart { moved_out } else { self.lib.as_ref().and_then(|l| l.windows.last()).map(|w| AnyWindowHandle::from(w.window)).or(gathered) };
                    let Some(handle) = handle else { eprintln!("windowshot: no paper window"); return };
                    cx.defer(move |cx| {
                        handle.update(cx, |_, window, cx| shoot("windowshot", &path, window, cx)).ok();
                    });
                    return;
                }
                "shot" => {
                    let path = PathBuf::from(arg);
                    window.defer(cx, move |window, cx| shoot("shot", &path, window, cx));
                    return;
                }
                // `memos` / `memos:<label>`: how often each memo (memo.rs) was asked since the last `memos`, and how often it
                // had to make what was asked: in frames that change nothing it should make nothing.
                "memos" => {
                    for (name, asked, made) in crate::memo::tallied() { eprintln!("memos: {name} asked {asked}, made {made}{}", if arg.is_empty() { String::new() } else { format!(" ({arg})") }) }
                    return;
                }
                // `rows`: how the long pages' rows were drawn in the last frame (rows.rs): empty, and whole because new or
                // made of something else since, live, or in view.
                "rows" => {
                    if let Some(lib) = self.lib.as_mut() {
                        let said = |name: &str, [empty, changed, live, band]: [usize; 4]| eprintln!("rows: {name}: {empty} empty, whole {changed} new or changed, {live} live, {band} in view");
                        said("version", lib.writing.translate.rows.drawn());
                        said("read", lib.writing.read.rows.drawn());
                        said("whole", lib.writing.whole.rows.drawn());
                        for talk in [Talk::Library, Talk::Paper, Talk::Write] { said(talk.side(), chat_of!(lib, talk).rows.drawn()) }
                    }
                    return;
                }
                // `display:<seconds>` / `display:<seconds>;<label>`: the window shown on a screen of 60 Hz for that long, which a
                // scripted window is not (its display asks for no frames): sixty times a second what a frame of the display
                // does is done (`Window::play_frame`), and how many frames were drawn, because something asked for them, is
                // printed. What asks for frames while nothing is done, an answer streams or a mark turns is counted so.
                "display" => {
                    let (seconds, label) = arg.split_once(';').unwrap_or((arg, ""));
                    let (ticks, label) = ((seconds.parse::<f64>().unwrap_or(5.) * 60.).round() as usize, label.to_string());
                    cx.spawn_in(window, async move |_, cx| {
                        let (mut drawn, from) = (0, std::time::Instant::now());
                        for tick in 1..=ticks {
                            let at = from + std::time::Duration::from_secs_f64(tick as f64 / 60.);
                            cx.background_executor().timer(at.saturating_duration_since(std::time::Instant::now())).await;
                            if cx.update(|window, cx| window.play_frame(cx)).unwrap_or(false) { drawn += 1 }
                        }
                        eprintln!("display: {drawn} frames drawn of {ticks} in {:.1} s{}", ticks as f64 / 60., if label.is_empty() { String::new() } else { format!(" ({label})") });
                    })
                    .detach();
                    return;
                }
                // `frames` / `frames:<n>` / `frames:<n>;<label>`: what one frame of the window as it stands costs. The
                // window is drawn n times (60 when not said), each as a change anywhere draws it (the whole tree built,
                // laid out and painted; nothing is sent to the screen), and the milliseconds a frame took are printed.
                "frames" => {
                    let (count, label) = arg.split_once(';').unwrap_or((arg, ""));
                    let (count, label) = (count.parse::<usize>().unwrap_or(60).max(1), label.to_string());
                    window.defer(cx, move |window, cx| {
                        let mut took: Vec<f64> = (0..count + 3)
                            .map(|_| {
                                window.refresh();
                                let from = std::time::Instant::now();
                                window.draw(cx).clear();
                                from.elapsed().as_secs_f64() * 1000.
                            })
                            .collect();
                        // The first frames lay out text no frame before them had: they are said apart, they are not what a frame costs.
                        let first: Vec<String> = took.drain(..3).map(|ms| format!("{ms:.1}")).collect();
                        eprintln!("frames: {}, the first three {} ms{}", frame_cost(&mut took), first.join(", "), if label.is_empty() { String::new() } else { format!(" ({label})") });
                    });
                    return;
                }
                // `typing:<field>` / `typing:<field>;<n>` / `typing:<field>;<words>` / `typing:<field>;<n>;<label>`: what a
                // typed letter costs in a field (`notes`, the selected paper's; `search`, the list's box; `write`, the section
                // being written). n letters (40 when not said), or the words given, are typed one after another, each as a key
                // puts it in; the milliseconds until the field's owner has done what it does about the change (saved,
                // filtered, reloaded) and those of the frame drawn after it are printed, beside what a frame costs with
                // nothing typed (`frames`), and the first key by itself: it may find things not yet made.
                "typing" => {
                    let mut parts = arg.split(';');
                    let field = parts.next().unwrap_or("").to_string();
                    let what = parts.next().unwrap_or("");
                    let letters: Vec<String> = match what.parse::<usize>() {
                        Ok(count) => (0..count.max(1)).map(|n| char::from(b'a' + (n % 26) as u8).to_string()).collect(),
                        Err(_) if what.is_empty() => (0..40).map(|n| char::from(b'a' + (n % 26) as u8).to_string()).collect(),
                        Err(_) => what.chars().map(String::from).collect(),
                    };
                    let (count, label) = (letters.len(), parts.next().unwrap_or("").to_string());
                    let input = self.lib.as_ref().and_then(|lib| match field.as_str() {
                        "notes" => Some(lib.notes.clone()),
                        "search" => Some(lib.search.clone()),
                        "write" => Some(lib.writing.editor.clone()),
                        _ => None,
                    });
                    let Some(input) = input else { return eprintln!("typing: no field {field} here") };
                    input.read(cx).focus(window);
                    cx.spawn_in(window, async move |_, cx| {
                        let frame = |cx: &mut AsyncWindowContext| {
                            let from = std::time::Instant::now();
                            cx.update(|window, cx| { window.refresh(); window.draw(cx).clear(); }).ok();
                            from.elapsed().as_secs_f64() * 1000.
                        };
                        // The first frames lay out text no frame before them had.
                        for _ in 0..3 { frame(cx); }
                        let mut still: Vec<f64> = (0..count).map(|_| frame(cx)).collect();
                        let (mut keys, mut frames) = (vec![], vec![]);
                        for letter in &letters {
                            let from = std::time::Instant::now();
                            // The update is over once what the change set off is: the owner's subscription runs before it returns.
                            cx.update(|_, cx| input.update(cx, |input, cx| input.insert(letter, cx))).ok();
                            keys.push(from.elapsed().as_secs_f64() * 1000.);
                            frames.push(frame(cx));
                        }
                        let label = if label.is_empty() { String::new() } else { format!(" ({label})") };
                        eprintln!("typing: {field}: the first key {:.1} ms, the frame after it {:.1} ms{label}", keys[0], frames[0]);
                        eprintln!("typing: {field}: a key: {}{label}", frame_cost(&mut keys));
                        eprintln!("typing: {field}: the frame after: {}{label}", frame_cost(&mut frames));
                        eprintln!("typing: {field}: a frame with nothing typed: {}{label}", frame_cost(&mut still));
                    })
                    .detach();
                    return;
                }
                // The pointer, as the window hears of it: `press:x;y`, `move:x;y` (the button held), `release:x;y`,
                // `click:x;y`, `click2:x;y` / `click3:x;y` (the second click of a double click, the third of a triple), `wheel:x;y;dy;cmd` (dy in pixels;
                // `cmd` or `shift` held, or nothing), and `lookup:x;y` (macOS's tap with three fingers: the dictionary over the word there).
                // A key as the window hears it (`key:down`, `key:cmd-backspace`).
                "key" => {
                    if let Ok(stroke) = Keystroke::parse(arg) { window.defer(cx, move |window, cx| { window.dispatch_keystroke(stroke, cx); }) }
                    return;
                }
                // The middle button (autoscroll.rs): `mpress:x;y`, `mmove:x;y` (held), `mrelease:x;y`; a click is a press and a release, two steps.
                "windowmouse" | "mpress" | "mmove" | "mrelease" | "press" | "move" | "hover" | "release" | "click" | "click2" | "click3" | "rclick" | "wheel" | "lookup" => {
                    // `windowmouse:press;x;y` and friends dispatch the same pointer events to the reading window.
                    let reader = name == "windowmouse";
                    let (name, arg) = if reader {
                        let Some(parts) = arg.split_once(';') else { return };
                        parts
                    } else { (name, arg) };
                    let mut numbers = arg.split(';');
                    let mut number = || numbers.next().and_then(|n| n.parse::<f32>().ok()).unwrap_or(0.);
                    let position = point(px(number()), px(number()));
                    let turned = number();
                    let held = arg.rsplit(';').next().unwrap_or("");
                    let modifiers = Modifiers { platform: held == "cmd", control: held == "ctrl", shift: held == "shift", ..Default::default() };
                    let count = match name { "click2" => 2, "click3" => 3, _ => 1 };
                    let events = match name {
                        "mpress" => vec![PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }), PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Middle, position, modifiers, click_count: 1, first_mouse: false })],
                        "mmove" => vec![PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Middle), modifiers })],
                        "mrelease" => vec![PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Middle, position, modifiers, click_count: 1 })],
                        "press" => vec![PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, modifiers, click_count: 1, first_mouse: false })],
                        "move" => vec![PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers })],
                        "hover" => vec![PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers })],
                        "release" => vec![PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, modifiers, click_count: 1 })],
                        "rclick" => vec![PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }), PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position, modifiers, click_count: 1, first_mouse: false }), PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position, modifiers, click_count: 1 })],
                        "lookup" => vec![PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }), PlatformInput::LookUp(LookUpEvent { position, modifiers })],
                        "wheel" => vec![PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }), PlatformInput::ScrollWheel(ScrollWheelEvent { position, delta: ScrollDelta::Pixels(point(px(0.), px(turned))), modifiers, touch_phase: TouchPhase::Moved })],
                        "click" | "click2" | "click3" => vec![
                            PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }),
                            PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, modifiers, click_count: count, first_mouse: false }),
                            PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, modifiers, click_count: count }),
                        ],
                        _ => return,
                    };
                    let send = move |window: &mut Window, cx: &mut App| for event in events { window.dispatch_event(event, cx); };
                    if reader {
                        let Some(open) = self.reading.map(AnyWindowHandle::from) else { return eprintln!("windowmouse: no reading window") };
                        cx.defer(move |cx| { open.update(cx, |_, window, cx| send(window, cx)).ok(); });
                    } else {
                        window.defer(cx, send);
                    }
                    return;
                }
                "textless" => Some(Cmd::ShowTextless),
                // `findpdf` asks about the papers of the list on show, `findpdf:one` about the selected paper; `fetched` shows what came of it.
                "findpdf" => Some(Cmd::FindPdfs(if arg == "one" { self.lib.as_ref().and_then(|lib| lib.selected.clone()) } else { None })),
                "fetched" => Some(Cmd::ShowFetch),
                // 核对撤稿 (retractions.rs): `retractions` asks Crossref about the whole library, `retractions:one` about the selected paper, `retractions:show` is 查看, `retractions:export` writes the manuscript out as Word, which asks first when it cites such a paper.
                "retractions" if arg == "export" => Some(Cmd::ExportManuscript(ManuscriptExport::Docx)),
                "retractions" => Some(Cmd::Retractions(match arg {
                    "show" => crate::retractions::Do::Show,
                    "one" => crate::retractions::Do::Check(self.lib.as_ref().and_then(|lib| lib.selected.clone()).into_iter().collect()),
                    _ => crate::retractions::Do::Check(vec![]),
                })),
                // The PDFs other libraries hold (elsewhere.rs): `elsewhere` brings those the list offers, `elsewhere:one` the selected paper's, `elsewhere:decline` is 不用.
                "elsewhere" => match arg {
                    "decline" => Some(Cmd::Elsewhere(crate::elsewhere::Do::Decline)),
                    "one" => self.lib.as_ref().and_then(|lib| lib.selected.clone()).map(|id| Cmd::Elsewhere(crate::elsewhere::Do::Take(id))),
                    _ => Some(Cmd::Elsewhere(crate::elsewhere::Do::TakeOffered)),
                },
                // 批量补全 (complete_many.rs): `completemany` is the marked rows' menu item, `completemany:show|write|undo|stop|clear`,
                // `completemany:tick;<n>` / `look;<n>` the n-th row of the table as it lists them, `completemany:dump;<file>` its rows as JSON.
                "completemany" => {
                    self.dev_complete_many(arg, window, cx);
                    return;
                }
                // 用浏览器取全文 on the first paper the round found no open copy of, or on the `<n>`-th of its rows (`fetch-browser:<n>`).
                "fetch-browser" => self.lib.as_ref().and_then(|lib| lib.fetching.as_ref()).and_then(|run| match arg.parse::<usize>() {
                    Ok(n) => run.rows.get(n),
                    Err(_) => run.rows.iter().find(|row| row.outcome != "saved"),
                }).map(|row| Cmd::BrowserFetch(row.paper_id.clone())),
                // A network-free preview of a mixed batch in an isolated demo library.
                "fetch-preview" => {
                    let Some(lib) = self.lib.as_mut() else { return };
                    let total = lib.papers.len().min(428);
                    let done = if arg == "complete" { total } else if arg == "empty" { 0 } else { total / 3 };
                    let mut run = FetchRun { total, run: lib.fetching.as_ref().map_or(1, |run| run.run + 1), ..Default::default() };
                    for (i, paper) in lib.papers.iter().take(total).enumerate() {
                        if i < done {
                            let (outcome, detail) = match i % 4 {
                                0 => ("saved", "来自 OpenAlex · 正式版，读出 12 页文字"),
                                1 => ("failed", "出版社返回 HTTP 403，拒绝程序下载。可在浏览器中下载 PDF 后拖入文献库。"),
                                _ => ("not_found", "本次检索未找到可下载的 PDF 地址。"),
                            };
                            run.rows.push(FetchRow { paper_id: paper.id.clone(), title: paper.title.clone(), outcome: outcome.into(), detail: detail.into(), textless: false });
                        } else if run.working.len() < FETCH_WORKERS && arg != "stopped" {
                            run.working.push(paper.id.clone());
                        } else {
                            run.todo.push(paper.id.clone());
                        }
                    }
                    if arg == "stopped" { run.stop() }
                    lib.fetching = Some(run);
                    cx.notify();
                    None
                }
                "view" => Some(Cmd::SetView(match arg { "nopdf" => View::NoPdf, "unread" => View::Unread, _ => View::All })),
                "import-preview" | "zotero-preview" => {
                    let Some(lib) = self.lib.as_mut() else { return };
                    let total = lib.papers.len().min(24);
                    let done = if arg == "complete" { total } else { total / 2 };
                    let mut pdfs = ImportRun { total, ..Default::default() };
                    let mut zotero = ZoteroRun { total, running: done < total, ..Default::default() };
                    for (i, paper) in lib.papers.iter().take(total).enumerate() {
                        let file = format!("{}.pdf", paper.title);
                        if i < done {
                            let failed = i % 5 == 4;
                            let skipped = i % 5 == 3;
                            let incomplete = i % 5 == 2;
                            pdfs.rows.push(ImportRow { name: file, outcome: if failed { Imported::Failed("无法读取这个文件".into()) } else if skipped { Imported::InTrash } else if i % 5 == 1 { Imported::Attached } else { Imported::Added }, paper_id: (!failed).then(|| paper.id.clone()), unrecognised: incomplete, textless: String::new(), no_pdf: String::new() });
                            zotero.rows.push(zotero::Row { title: paper.title.clone(), paper_id: (!failed && !skipped).then(|| paper.id.clone()), added: i % 5 == 0, in_trash: skipped, files_added: usize::from(!failed && !skipped), problems: if failed { vec!["无法读取文献记录".into()] } else if incomplete { vec!["附件尚未下载到本机".into()] } else { vec![] }, ..Default::default() });
                        } else if pdfs.working.len() < IMPORT_WORKERS {
                            pdfs.working.push(file);
                            zotero.current = paper.title.clone();
                        }
                    }
                    if name == "import-preview" { lib.import = Some(pdfs) } else { lib.zotero = Some(zotero) }
                    cx.notify();
                    None
                }
                "materials" => Some(Cmd::ToggleMaterials),
                // `scopefind:xylem` searches in the panel over the library's conversation, as if typed; `pin:2` keeps the next conversation to the third paper it lists (again lets it go).
                "scopefind" => {
                    if let Some(lib) = self.lib.as_ref() { lib.scope_find.update(cx, |input, cx| input.set_text(arg, cx)) }
                    self.scope_typed(arg.to_string(), cx);
                    None
                }
                "pin" => self.lib.as_ref().and_then(|lib| {
                    let id = lib.scope_listed().get(arg.parse::<usize>().unwrap_or(0))?.id.clone();
                    Some(Cmd::Scope(if lib.asked.contains(&id) { ScopeDo::Unpin(id) } else { ScopeDo::Pin(id) }))
                }),
                // `review:requirements|framework|outline|section|checks` takes the last answer for that step, `review:confirm` confirms what the step waits for, `review:skip` goes on without a framework,
                // `review:record` shows the record or the conversation, `review:judge` says the first row of evidence is borne out, `review:manuscript` makes the manuscript.
                "review" => self.lib.as_ref().and_then(|lib| {
                    let answer = lib.library_chat.messages.iter().rev().find_map(|item| if let ChatItem::Answer(text) = item { Some(text.clone()) } else { None }).unwrap_or_default();
                    let review = lib.library_chat.review.as_ref();
                    match arg {
                        "requirements" => Some(Cmd::Review(ReviewDo::Requirements, answer)),
                        "framework" => Some(Cmd::Review(ReviewDo::Framework, answer)),
                        "skip" => Some(Cmd::Review(ReviewDo::SkipFramework, String::new())),
                        "outline" => Some(Cmd::Review(ReviewDo::Outline, answer)),
                        "section" => Some(Cmd::Review(ReviewDo::Section, answer)),
                        "checks" => Some(Cmd::Review(ReviewDo::Checks, answer)),
                        "confirm" => Some(Cmd::Review(match review.map_or(1, |review| review.step()) { 1 => ReviewDo::ConfirmRequirements, 2 => ReviewDo::ConfirmFramework, _ => ReviewDo::ConfirmOutline }, String::new())),
                        "complete" => Some(Cmd::Review(ReviewDo::Complete, String::new())),
                        "record" => Some(Cmd::ToggleReview),
                        "judge" => review.and_then(|review| review.evidence_rows.first()).map(|row| Cmd::JudgeReviewEvidence(row.id.clone(), wisp_core::review::EvidenceJudgment::Supports)),
                        "evidence" => Some(Cmd::EditReviewEvidence(None, String::new())),
                        "edit" => Some(Cmd::EditReviewText(ReviewText::Requirements)),
                        "manuscript" => Some(Cmd::ReviewToManuscript),
                        _ => Some(Cmd::StartReview),
                    }
                }),
                "history-paper" => Some(Cmd::ToggleHistory(Talk::Paper)),
                "newchat" => Some(Cmd::NewChat(match arg { "paper" => Talk::Paper, "write" => Talk::Write, _ => Talk::Library })),
                "note" => {
                    let Some(answer) = self.lib.as_ref().and_then(|lib| lib.paper_chat.messages.iter().rev().find_map(|item| if let ChatItem::Answer(text) = item { Some(text.clone()) } else { None })) else { return };
                    Some(Cmd::AnswerToNote("（脚本）".into(), answer))
                }
                "exportnote" => Some(Cmd::NoteOpen(match arg { "paper" => Some(Talk::Paper), "library" => Some(Talk::Library), _ => None })),
                "notepreview" => Some(Cmd::NotePreview),
                "notedestination" => Some(Cmd::NoteDestination(match arg { "local" => crate::notes::Destination::Local, "web" => crate::notes::Destination::Web, "obsidian" => crate::notes::Destination::Obsidian, _ => crate::notes::Destination::Notion })),
                "vault" => Some(Cmd::Vault(match arg {
                    "advanced" => crate::notes::Action::Advanced,
                    "preview" => crate::notes::Action::Preview,
                    _ => crate::notes::Action::Manage,
                })),
                "notepick" => arg.parse().ok().map(Cmd::NotePick),
                "submit" => Some(Cmd::SubmitModal),
                "reread" | "byeye" | "compress" => {
                    let Some(file) = self.lib.as_ref().and_then(|lib| lib.selected.as_deref().and_then(|id| lib.pdf_file(id)).map(|file| file.id.clone())) else { return };
                    Some(match name { "reread" => Cmd::RereadFile(file), "compress" => Cmd::CompressFile(file), _ => Cmd::ReadPages(file) })
                }
                // `swapfile:<path>` puts the file at the path in the place of the selected paper's file on show (换成另一个文件…, without the dialog).
                "swapfile" => {
                    let Some(file) = self.lib.as_ref().and_then(|lib| lib.selected.as_deref().and_then(|id| lib.pdf_file(id)).map(|file| file.id.clone())) else { return };
                    return self.swap_file(file, std::path::Path::new(arg), cx);
                }
                // `filenote:<n>` opens the note of the selected paper's n-th file (in the detail panel's order), `filenote:<n>;<words>` with the words written in; `submit` keeps it.
                "filenote" => {
                    let (n, words) = arg.split_once(';').unwrap_or((arg, ""));
                    let Some(file) = self.lib.as_ref().and_then(|lib| lib.selected.as_deref().and_then(|id| lib.paper_files(id).get(n.parse::<usize>().unwrap_or(0)).map(|f| f.id.clone()))) else { return };
                    self.file_note_dialog(file, window, cx);
                    if let Some(Modal::FileNote { text, .. }) = &self.modal && !words.is_empty() { text.update(cx, |input, cx| input.set_text(words, cx)) }
                    return;
                }
                // `facingsave:<path>` writes the translation of the file on show there without the save dialog: a PDF laid out as the original when the path ends in .pdf (`facingsave:both:<path>` with the original beside it), Word when in .docx, else Markdown.
                "facingsave" => {
                    let Some(file) = self.lib.as_ref().and_then(|lib| lib.pdf.as_ref()).map(|view| view.read(cx).resource_id().to_string()) else { return };
                    let (both, arg) = arg.strip_prefix("both:").map_or((false, arg), |arg| (true, arg));
                    if arg.ends_with(".pdf") { return self.save_facing_pdf(&file, both, Some(PathBuf::from(arg)), cx) }
                    return self.save_facing(&file, arg.ends_with(".docx"), Some(PathBuf::from(arg)), cx);
                }
                // The file on show with its marks, written to a path without the save dialog.
                "exportpdf" => {
                    let Some(file) = self.lib.as_ref().and_then(|lib| lib.pdf.as_ref()).map(|view| view.read(cx).resource_id().to_string()) else { return };
                    return self.export_marked_pdf(file, Some(PathBuf::from(arg)), cx);
                }
                "width" => {
                    self.settings.detail_width = arg.parse().unwrap_or(0.);
                    cx.notify();
                    return;
                }
                // `readmode` gives the selected paper the whole window, or brings the library back; `chatwidth:400` is the conversation's width beside the PDF.
                "readmode" => Some(Cmd::ToggleReading),
                // `immersed:nav|talk|tools` calls a panel over the pages of reading mode or puts it away, `immersed:pages|headings|figures` is what the left one shows, `immersed:<n>` goes to the n-th heading; `immersed:behind` and `immersed:front` are the window left for another and come back to.
                "immersed" => {
                    use crate::immersed::{Do, Panel, Way};
                    if matches!(arg, "behind" | "front") { return self.immersed_front(arg == "front", window, cx) }
                    let what = match arg { "nav" => Do::Toggle(Panel::Nav), "talk" => Do::Toggle(Panel::Talk), "tools" => Do::Toggle(Panel::Tools), "pages" => Do::Way(Way::Pages), "headings" => Do::Way(Way::Headings), "figures" => Do::Way(Way::Figures), n => Do::Heading(n.parse().unwrap_or(0)) };
                    Some(Cmd::Immersed(what))
                }
                "chatwidth" => {
                    self.settings.chat_width = arg.parse().unwrap_or(0.);
                    cx.notify();
                    return;
                }
                // `asklist:240` is the width of the list beside a paper that is asked about (`tab:ask`).
                "asklist" => {
                    self.settings.ask_list_width = arg.parse().unwrap_or(0.);
                    cx.notify();
                    return;
                }
                // `column:journal=240` gives a column of the paper table a width (`year`, `fulltext`, `reading`, `screening`, `field:<id>`).
                "column" => {
                    if let Some((key, width)) = arg.split_once('=') { self.settings.column_widths.insert(key.into(), width.parse().unwrap_or(0.)); }
                    cx.notify();
                    return;
                }
                // `sidebar` puts the sidebar away or brings it back; `sidebar:300` gives it a width.
                "sidebar" if arg.is_empty() => Some(Cmd::ToggleSidebar),
                "sidebar" => {
                    self.settings.sidebar_width = arg.parse().unwrap_or(0.);
                    cx.notify();
                    return;
                }
                // `report` shows what came of the last import.
                "report" => Some(Cmd::ShowImport),
                "zotero" => {
                    self.modal = Some(Modal::Zotero { known: None });
                    self.zotero_picked(PathBuf::from(arg), cx);
                    None
                }
                "zotero-report" => Some(Cmd::ShowZotero),
                // Zotero 的更新 (zotero_since.rs): `zoterosince` looks as the menu does, `zoterosince:show` is the sidebar's line,
                // `zoterosince:new;<n>` / `paper;<n>` / `field;<n>;<key>` tick, `zoterosince:take|ignore|askundo|undo` are the buttons.
                "zoterosince" => {
                    self.dev_zotero_since(arg, window, cx);
                    return;
                }
                // `screen` starts the assistant on the pending papers, `screen:decided` on the decided ones, `screen:included` on the included ones;
                // `screen:level` is 「在已纳入的 N 篇里继续筛…」 before the goal is another one: the caret in 筛选目标;
                // `screen:unincluded` asks to move the decided papers not included to the trash.
                // `screen:single`, `screen:titles`, `screen:confirm` and `screen:batch` are the page's faces; `screen:go;<n>` the n-th paper of a round;
                // `screen:tickall` ticks every row of 过标题 and `screen:include` includes the ticked ones; `screen:translate` is its 翻译题目;
                // `screen:close` the × of 确认's row in full under the list; `screen:pick;<n>` a click on the n-th row of 批量; `screen:undo` takes the visit's last step back, as Z does.
                // 筛选记录 is `menu:record`; `screen:record;<n>` opens the dialog of its n-th write, and there `screen:return` is 恢复,
                // `screen:again` 重新筛选 and `screen:takeback` 撤销.
                "screen" => Some(match arg {
                    "decided" => Cmd::ScreenRecheck(false),
                    "included" => Cmd::ScreenRecheck(true),
                    "level" => Cmd::ScreenNextLevel,
                    "unincluded" => Cmd::AskTrashUnincluded,
                    "single" => Cmd::ScreenMode(ScreenMode::Single),
                    "titles" => Cmd::ScreenMode(ScreenMode::Titles),
                    "tickall" => Cmd::Titles(crate::screen_titles::Do::TickAll(true)),
                    "include" => Cmd::Titles(crate::screen_titles::Do::Decide("included".into())),
                    "exclude" => Cmd::Titles(crate::screen_titles::Do::Decide("irrelevant".into())),
                    "translate" => Cmd::Titles(crate::screen_titles::Do::Translate),
                    "confirm" => Cmd::ScreenMode(ScreenMode::Confirm),
                    "batch" => Cmd::ScreenMode(ScreenMode::Batch),
                    "learn" => Cmd::ScreenMode(ScreenMode::Learn),
                    "ask" => Cmd::Learn(crate::screen_learn::Do::Ask),
                    "criteria" => Cmd::Learn(crate::screen_learn::Do::UseCriteria),
                    "next" => Cmd::ScreenNextRound,
                    "own" => Cmd::ScreenOwn,
                    order if order.starts_with("order;") => Cmd::ScreenOrder(order[6..].to_string()),
                    // `screen:proposed;<n>` or `screen:proposed;<words>`: the n-th group, or the first whose words hold these.
                    proposed if proposed.starts_with("proposed;") => {
                        let want = &proposed[9..];
                        let at = want.parse().ok().or_else(|| self.lib.as_ref().and_then(|lib| lib.screen.learn.proposed.iter().position(|(_, signal)| signal.label.to_lowercase().contains(&want.to_lowercase()))));
                        let Some(at) = at else { eprintln!("screen:proposed: no group holds {want}"); return };
                        Cmd::Learn(crate::screen_learn::Do::OpenProposed(at))
                    }
                    only if only.starts_with("only;") => {
                        let mut parts = only[5..].splitn(2, ';');
                        Cmd::Learn(crate::screen_learn::Do::Open(parts.next().unwrap_or("authors").to_string(), parts.next().and_then(|n| n.parse().ok()).unwrap_or(0)))
                    }
                    "apply" => Cmd::ConfirmApply,
                    "unconfirm" => Cmd::ConfirmUndo,
                    "close" => Cmd::ConfirmClose,
                    "undo" => Cmd::ScreenUndo,
                    record if record.starts_with("record;") => {
                        let Some(write) = self.lib.as_ref().and_then(|lib| lib.store.screening_writes().ok()?.get(record[7..].parse::<usize>().ok()?).map(|write| write.id)) else { return eprintln!("screen:record: no such write") };
                        Cmd::ShowScreening(write)
                    }
                    "return" | "again" | "takeback" => {
                        let Some(Modal::Screening(version)) = self.modal.as_ref() else { return eprintln!("screen:{arg}: no write is open") };
                        match arg { "return" => Cmd::ReturnToScreening(version.write.id), "again" => Cmd::ScreenAgain(version.write.criteria.clone()), _ => Cmd::UndoScreening(version.write.id) }
                    }
                    go if go.starts_with("go;") => Cmd::ScreenGo(go[3..].parse().unwrap_or(0)),
                    // `screen:pick;<n>` clicks the n-th row of 批量's queue.
                    pick if pick.starts_with("pick;") => {
                        let Some(lib) = self.lib.as_ref() else { return };
                        let Some(paper) = lib.screen_view().0.get(pick[5..].parse().unwrap_or(0)).copied() else { return eprintln!("screen:pick: no such row") };
                        Cmd::Select(paper.id.clone())
                    }
                    _ => Cmd::ScreenStart,
                }),
                // 提取: `extract` is the dialog for the list on show (`extract:marked` for the marked papers), `submit` starts it;
                // the rest are the steps of `Workspace::extract_dev` (extract.rs).
                "extract" => self.extract_dev(arg),
                // `titlewords:<words>` narrows 过标题's rows to titles holding them, as if typed into its field.
                "titlewords" => {
                    if let Some(lib) = self.lib.as_ref() { lib.screen.titles_find.update(cx, |input, cx| input.set_text(arg, cx)) }
                    cx.notify();
                    return;
                }
                // `goal:<text>` writes the screening goal, as if typed.
                "goal" => {
                    if let Some(lib) = self.lib.as_mut() {
                        lib.screen.criteria.update(cx, |input, cx| input.set_text(arg, cx));
                        lib.info.criteria = arg.trim().to_string();
                        libraries::save(&lib.info).ok();
                    }
                    None
                }
                // `sort` has the model sort the full texts into parts, `read` has it read the pages of those without text.
                "sort" => Some(Cmd::WriteRun(false)),
                // `assist:rewrite|translate|polish|<own command>` asks the model about the caret's paragraph;
                // `assisted:replace|below|copy|drop` uses the result, `assiststop` stops it; `caret:<byte>` / `pick:<from>;<to>` place the caret / select.
                // `assist:reword` is 换个说法; `assistto:<code>` asks 译成… again into that language; `once:<text>` types a requirement
                // for this once under the card and asks again with it; `assistrecord` is 记入术语表 beside it.
                "assist" => Some(Cmd::WriteAssist(match arg { "rewrite" => ai::Assist::Rewrite, "translate" => ai::Assist::Translate, "reword" => ai::Assist::Reword, "polish" => ai::Assist::Polish, "cite" => ai::Assist::Cite, own => ai::Assist::Own(own.to_string()) })),
                "assistto" => Some(Cmd::WriteAssistTarget(arg.to_string())),
                "once" => {
                    if let Some(lib) = self.lib.as_ref() { lib.writing.assist.once.update(cx, |input, cx| input.set_text(arg, cx)) }
                    if !arg.is_empty() { self.assist_again(cx) }
                    None
                }
                "assistrecord" => Some(Cmd::WriteAssistRecord),
                // `compare:<id>;<id>` chooses the models 译成… and 换个说法 compare (their ids in settings.json); `compare:` none.
                "compare" => {
                    self.settings.compare_models = arg.split(';').map(str::trim).filter(|id| !id.is_empty()).map(str::to_string).collect();
                    self.save_settings(cx);
                    None
                }
                "assiststop" => Some(Cmd::WriteAssistStop),
                // `cited:tick;<sentence>;<paper>` ticks a paper 配引用 found (by their places from 0), `cited:more;<sentence>` shows its other papers,
                // `cited:rest` the sentences nothing was chosen for, `cited:insert` writes the ticked citations.
                "cited" => {
                    use crate::write_cite::Do;
                    let mut parts = arg.split(';');
                    let what = parts.next().unwrap_or("");
                    let mut number = || parts.next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
                    Some(Cmd::WriteCited(match what {
                        "tick" => Do::Tick(number(), number()),
                        "more" => Do::Unfold(number()),
                        "rest" => Do::Rest,
                        _ => Do::Insert,
                    }))
                }
                // `cite:<n>` is 引用 on the n-th candidate (from 0): the paper cited at the caret, the sentence kept as what the citation rests on.
                "cite" => self.lib.as_ref().and_then(|lib| {
                    let found = lib.writing.search.candidates.as_ref()?.as_ref().ok()?;
                    let sentence = found["sentences"].get(arg.parse::<usize>().unwrap_or(0))?;
                    Some(Cmd::WriteCiteFrom(sentence["paperId"].as_str()?.to_string(), wisp_core::passage::Candidate { text: sentence["text"].as_str()?.to_string(), part: found["section"].as_str().unwrap_or("").to_string(), page: sentence["page"].as_u64().unwrap_or(0) as usize }))
                }),
                // `gocited:<label>` follows the citation of a paper the library's conversation read, as a click on `[P2]` in
                // an answer does (`gocited:P2;3` at page 3): a paper of another library comes up in the reading window.
                // `gocited:elsewhere` is the first paper the conversation read in another library, whatever its label.
                "gocited" => {
                    let (label, page) = arg.split_once(';').map_or((arg, None), |(label, page)| (label, page.parse::<usize>().ok()));
                    let label = if label == "elsewhere" { self.lib.as_ref().and_then(|lib| lib.chat(Talk::Library).sources().iter().find(|source| !source.library.is_empty()).map(|source| source.label.clone())).unwrap_or_default() } else { label.to_string() };
                    eprintln!("gocited: {label}");
                    Some(Cmd::GotoCited(Talk::Library, label, None, page, String::new()))
                }
                // `source` looks for the passages of the citations that have none, `source:stop` stops that;
                // `source:go;<n>` shows the n-th passage kept (from 0) in its paper, `source:drop;<n>` lets go of it.
                "source" => {
                    use crate::write_source::Do;
                    let (what, n) = arg.split_once(';').map_or((arg, 0), |(what, n)| (what, n.parse::<usize>().unwrap_or(0)));
                    let nth = self.lib.as_ref().and_then(|lib| lib.citing.sources.kept.get(n)).cloned();
                    match (what, nth) {
                        ("stop", _) => Some(Cmd::Source(Do::Stop)),
                        ("go", Some(passage)) => Some(Cmd::GotoSource(passage.paper_id.clone(), (passage.page > 0).then_some(passage.page), passage.passage.clone())),
                        ("drop", Some(passage)) => Some(Cmd::Source(Do::Drop(passage.id.clone()))),
                        ("go" | "drop", None) => None,
                        _ => Some(Cmd::Source(Do::Find(None))),
                    }
                }
                // The list of what the assistant changed in the section on show (助手写): `revise:keep`, `revise:undo` (all) /
                // `revise:undo;<n>`, `revise:go;<n>`, `revise:next` / `revise:prev` are its buttons.
                "revise" => {
                    use crate::revise::Do;
                    let (what, n) = arg.split_once(';').map_or((arg, 0), |(what, n)| (what, n.parse::<usize>().unwrap_or(0)));
                    Some(Cmd::Revise(match (what, arg.contains(';')) {
                        ("keep", _) => Do::Keep,
                        ("undo", false) => Do::UndoAll,
                        ("undo", true) => Do::Undo(n),
                        ("go", _) => Do::Go(n),
                        ("next", _) => Do::Step(true),
                        ("prev", _) => Do::Step(false),
                        _ => return,
                    }))
                }
                // 参考文献's 把 N 处引用移到标点之前 (cite.rs).
                "citesettle" => Some(Cmd::WriteCiteSettle),
                // `citepaper:<n>`: the n-th paper of the library cited at the caret, as one found in 参考文献 is.
                "citepaper" => self.lib.as_ref().and_then(|lib| Some(Cmd::WriteCite(lib.papers.get(arg.parse::<usize>().unwrap_or(0))?.id.clone()))),
                // The note over a manuscript on what its file's citations became (cite_note.rs): `citenote:link` is its
                // 换成文献库的引用, `citenote:go` and `citenote:cancel` the answers to what that asks, `citenote:undo` and
                // `citenote:assist` the buttons once it is done, `citenote:close` its ×.
                "citenote" => Some(Cmd::CiteNote(match arg {
                    "link" => crate::cite_note::Do::Link,
                    "go" => crate::cite_note::Do::Go,
                    "cancel" => crate::cite_note::Do::Cancel,
                    "undo" => crate::cite_note::Do::Undo,
                    "assist" => crate::cite_note::Do::Assist,
                    _ => crate::cite_note::Do::Close,
                })),
                // 修订模式 (tracking.rs): `track` / `track:on` is the manuscript's button turning it on, `track:off` turning it
                // off (asking first while changes stand), `track:stop` the dialog's 全部接受并关闭; `track:go;<n>`, `track:next`,
                // `track:prev`, `track:accept;<n>` / `track:reject;<n>` (the change looked at, from 0) and `track:accept` /
                // `track:reject` (全部) are the line's buttons under the manuscript.
                "track" => {
                    use crate::tracking::Do;
                    let (what, n) = arg.split_once(';').map_or((arg, None), |(what, n)| (what, n.parse::<usize>().ok()));
                    Some(Cmd::Track(match (what, n) {
                        ("" | "on", _) => Do::Turn(true),
                        ("off", _) => Do::Turn(false),
                        ("stop", _) => Do::Stop,
                        ("go", Some(n)) => Do::Go(n),
                        ("next", _) => Do::Step(true),
                        ("prev", _) => Do::Step(false),
                        ("accept", Some(n)) => Do::Accept(n),
                        ("reject", Some(n)) => Do::Reject(n),
                        ("accept", None) => Do::AcceptAll,
                        ("reject", None) => Do::RejectAll,
                        _ => return,
                    }))
                }
                // `retype:<words>;<others>` puts `others` in place of the first `words` of the section being written, as
                // typing over a selection would (one step of Undo); `retype:<words>;` takes them out.
                "retype" => {
                    let (from, to) = arg.split_once(';').unwrap_or((arg, ""));
                    if let Some(lib) = self.lib.as_ref() && !from.is_empty() {
                        lib.writing.editor.update(cx, |input, cx| if let Some(at) = input.text().find(from) { input.replace_text(at..at + from.len(), to, cx) });
                    }
                    return;
                }
                // `assisted:take;<n>` takes the n-th version (from 0) where versions of its language go, `assisted:copy;<n>`
                // copies it, `assisted:replace;<n>` puts it in the text's place whatever its language, `assisted:keep` keeps a version in the card's language.
                "assisted" => {
                    use crate::write_assist::Use;
                    let (what, n) = arg.split_once(';').map_or((arg, None), |(what, n)| (what, n.parse::<usize>().ok()));
                    Some(Cmd::WriteAssistUse(match (what, n) { ("take", Some(n)) => Use::Take(n), ("copy", Some(n)) => Use::CopyOne(n), ("replace", Some(n)) => Use::ReplaceOne(n), ("replace", _) => Use::Replace, ("below", _) => Use::Below, ("copy", _) => Use::Copy, ("keep", _) => Use::Keep, _ => Use::Drop }))
                }
                "undo" => {
                    if let Some(lib) = self.lib.as_ref() { lib.writing.editor.update(cx, |input, cx| input.undo_last(cx)) }
                    return;
                }
                "caret" | "pick" => {
                    let (from, to) = arg.split_once(';').unwrap_or((arg, arg));
                    let (from, to) = (from.parse().unwrap_or(0), to.parse().unwrap_or(0));
                    if let Some(lib) = self.lib.as_ref() { lib.writing.editor.update(cx, |input, cx| input.select_range(from..to, cx)) }
                    return;
                }
                // `pickwords:<words>` selects the first place the section being written says them.
                "pickwords" => {
                    if let Some(lib) = self.lib.as_ref() {
                        let at = lib.writing.editor.read(cx).text().find(arg);
                        if let Some(at) = at { lib.writing.editor.update(cx, |input, cx| input.select_range(at..at + arg.len(), cx)) }
                    }
                    return;
                }
                // `paint:<color|bg|underline>;<key|none>` gives what is selected in the manuscript a colour, a colour
                // under it or an underline, as a swatch of the bar beside it does; `swatches:<color|bg>` opens the swatches.
                "paint" | "swatches" => {
                    use wisp_core::tint::{self, Paint};
                    let (which, value) = arg.split_once(';').unwrap_or((arg, ""));
                    let paint = match which { "bg" => Paint::Background, "underline" => Paint::Underline, _ => Paint::Color };
                    let value = tint::INKS.iter().chain(tint::MARKERS).copied().find(|key| *key == value).or((paint == Paint::Underline && value != "none").then_some(tint::UNDERLINE));
                    Some(if name == "swatches" { Cmd::WritePalette(paint) } else { Cmd::WritePaint(paint, value) })
                }
                // `editor` prints the section being written as its editor holds it: the selection, how far it is scrolled, the text.
                "editor" => {
                    if let Some(lib) = self.lib.as_ref() {
                        let input = lib.writing.editor.read(cx);
                        eprintln!("editor: selection {:?}, scrolled {:?}, text {:?}", input.selection(), lib.writing.editor_scroll.offset().y, input.text());
                    }
                    return;
                }
                "read" => Some(Cmd::WriteRun(true)),
                // `guide:new` is what a new library shows; `guide:search` goes straight to composing, `guide:go` also generates.
                "guide" => {
                    self.run(Cmd::OpenGuide(arg == "new"), window, cx);
                    (arg == "go").then_some(Cmd::GuideGenerate)
                }
                // `guidepick:<n>` is 选用 of the n-th drafted query (from 0), `guidepick:import` 保存并导入所选的 N 条.
                "guidepick" => if arg == "import" { Some(Cmd::GuideImport) } else { arg.parse().ok().map(Cmd::GuideToggleIdea) },
                // `quote:3|a sentence` opens the selected paper's PDF at page 3 with that sentence highlighted.
                // `quote:S<n>;<page>|<sentence>` is the same in the n-th attachment, as a citation of it is followed.
                "quote" => self.lib.as_ref().and_then(|l| {
                    let id = l.selected.clone()?;
                    let (page, quote) = arg.split_once('|')?;
                    let (file, page) = match page.strip_prefix('S').and_then(|rest| rest.split_once(';')) {
                        Some((n, page)) => (Some(l.attachments(&id).get(n.parse::<usize>().ok()?.checked_sub(1)?)?.id.clone()), page),
                        None => (None, page),
                    };
                    Some(Cmd::GotoFile(id, file, page.parse().ok(), quote.to_string()))
                }),
                // `pdfpick:<page>;<from>;<to>` selects glyphs of a 1-based page of the PDF on show (after a `shot:` has drawn it),
                // `pdfpick:<page>;<from>;<page2>;<to>` from a glyph of one page to one of a later page, over the page break;
                // `pdftranslate` translates the selection, `pdftranslate:<n>` with the n-th model for this once.
                "pdfpick" => {
                    let numbers: Vec<usize> = arg.split(';').filter_map(|n| n.parse().ok()).collect();
                    let ends = match numbers.as_slice() { [page, from, to] => Some(((*page, *from), (*page, *to))), [page, from, last, to] => Some(((*page, *from), (*last, *to))), _ => None };
                    if let (Some(pdf), Some(((page, from), (last, to)))) = (self.lib.as_ref().and_then(|l| l.pdf.clone()), ends) && !pdf.update(cx, |pdf, cx| pdf.select_marks((page.saturating_sub(1), from), (last.saturating_sub(1), to), cx)) {
                        eprintln!("pdfpick: the glyphs of page {page} or {last} are not at hand yet");
                    }
                    return;
                }
                // `pdffig:<page>;<n>` shows the figure the n-th mention (from 0) of a 1-based page of the PDF on show leads to,
                // as a click on the number does (after a `shot:` has drawn the page and the file's figures are read);
                // `pdffig:pin` keeps it in the other half, `pdffig:go` goes to it, `pdffig:back` comes back;
                // `pdffig:pick;<n>` chooses the n-th of the figures the card lists.
                "pdffig" => {
                    let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) else { return };
                    match arg {
                        "pin" => pdf.update(cx, |pdf, cx| pdf.pin_figure(cx)),
                        "go" => pdf.update(cx, |pdf, cx| pdf.go_to_figure(cx)),
                        "back" => pdf.update(cx, |pdf, cx| pdf.return_back(cx)),
                        _ if arg.starts_with("pick;") => pdf.update(cx, |pdf, cx| pdf.pick_figure(arg[5..].parse().unwrap_or(0), cx)),
                        // 相关文字 of the figure on show, then the n-th paragraph it lists: gone to, or kept beside.
                        "said" => pdf.update(cx, |pdf, cx| pdf.show_said(cx)),
                        _ if arg.starts_with("said;") => pdf.update(cx, |pdf, cx| pdf.go_to_said(arg[5..].parse().unwrap_or(0), cx)),
                        _ if arg.starts_with("saidpin;") => pdf.update(cx, |pdf, cx| pdf.pin_said(arg[8..].parse().unwrap_or(0), cx)),
                        _ => {
                            let numbers: Vec<usize> = arg.split(';').filter_map(|n| n.parse().ok()).collect();
                            if let [page, n] = numbers.as_slice() && !pdf.update(cx, |pdf, cx| pdf.open_figure_mention(page.saturating_sub(1), *n, cx)) {
                                eprintln!("pdffig: page {page} has no such mention of a figure, or it is not read yet");
                            }
                        }
                    }
                    return;
                }
                // `pdflink:<page>;<n>` shows where the n-th link (from 0) of a 1-based page of the PDF on show leads, as a click
                // on it does (after a `shot:` has drawn the page); `pdflink:copy` copies the card's address. It never opens one.
                "pdflink" => {
                    let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) else { return };
                    if arg == "copy" { return pdf.update(cx, |pdf, cx| pdf.copy_link(cx)) }
                    let numbers: Vec<usize> = arg.split(';').filter_map(|n| n.parse().ok()).collect();
                    if let [page, n] = numbers.as_slice() && !pdf.update(cx, |pdf, cx| pdf.open_link_card(page.saturating_sub(1), *n, cx)) {
                        eprintln!("pdflink: page {page} has no such link, or it is not read yet");
                    }
                    return;
                }
                // `pdfcite:<page>;<n>` shows what the n-th citation (from 0) of a 1-based page of the PDF on show cites, as a click on
                // its number does (once the file is read through); `pdfcite:go;<n>` goes to the n-th entry the card lists
                // (`pdffig:back` comes back), `pdfcite:take;<n>` is the button at its end.
                "pdfcite" => {
                    let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) else { return };
                    let (what, n) = arg.split_once(';').unwrap_or((arg, "0"));
                    let n = n.parse().unwrap_or(0);
                    match what {
                        "go" => pdf.update(cx, |pdf, cx| pdf.go_to_cited(n, cx)),
                        "take" => pdf.update(cx, |pdf, cx| pdf.take_cited(n, cx)),
                        page => if !pdf.update(cx, |pdf, cx| pdf.open_cite_card(page.parse::<usize>().unwrap_or(0).saturating_sub(1), n, cx)) { eprintln!("pdfcite: page {page} has no such citation, or the file is not read through yet") }
                    }
                    return;
                }
                // `pdfcheck` is 引文核查 on what `pdfpick:` selected. `citecheck:ask|now|drop` is the button or the cross of the card over 助手's box,
                // `citecheck:drop;<n>` / `again;<n>` those of its n-th work, `citecheck:show;<n>` unfolds the n-th that waits, `citecheck:fold` folds it, `citecheck:go` goes to the sentence.
                "pdfcheck" => {
                    let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) else { return };
                    return pdf.update(cx, |pdf, cx| pdf.check_cites(cx));
                }
                "citecheck" => return self.cite_check_step(arg, window, cx),
                // 引文图: `graph` opens it or closes it; `graph:pick;<words>` a paper or a work by words of its name or title,
                // `graph:tie;<words>;<words>` the first citing the second, `graph:see;<n>` and `graph:check;<n>` the n-th sentence of
                // the tie (from 0), `graph:add;<words>` the library takes a work in, and `graph:outside`, `graph:more`, `graph:ask`,
                // `graph:hand`, `graph:of;<n>` (of the first n of the list), `graph:whole`, `graph:none` (nothing picked) as the buttons do.
                "graph" => return self.graph_step(arg, window, cx),
                // `pdfview:<n>;pages|theirs|map|figures|before|after|close|menu`: the label of the n-th view (from 0) of the PDF on show:
                // it shows the pages / their translation, changes places with the view before / after it, is closed, or opens its menu.
                // `pdfmap`: 导图 on the PDF's bar. `pdfmap:add` makes what is selected a node (after `pdfpick:`), `pdfmap:draft`
                // asks the model for a draft, `pdfmap:xmind:<file>` reads an XMind file into the map, and anything else is a step in the map (`MindMapView::script`: `child:<words>`,
                // `sibling:<words>`, `remove`, `fold`, `indent`, `outdent`, `undo`, `redo`, `up`, `down`, `in`, `out`, `zoom:<in|out|fit|percent>`,
                // `move:<id>;before|under|after`).
                "pdfmap" => {
                    let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) else { return };
                    match arg {
                        "" => return self.run(Cmd::PdfMap, window, cx),
                        "add" => pdf.update(cx, |pdf, cx| pdf.map_selection(cx)),
                        _ if arg.starts_with("xmind:") => self.load_xmind(&pdf, &[std::path::PathBuf::from(&arg["xmind:".len()..])], cx),
                        _ => {
                            let Some(map) = self.ensure_map(&pdf, cx) else { return };
                            if arg == "draft" { self.draft_map(&pdf, &map, cx) } else { map.update(cx, |map, cx| map.script(arg, cx)) }
                        }
                    }
                    return;
                }
                "pdfview" => {
                    let (view, what) = arg.split_once(';').unwrap_or((arg, "menu"));
                    let view = view.parse::<usize>().unwrap_or(0);
                    if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) {
                        pdf.update(cx, |pdf, cx| match what {
                            "pages" => pdf.show_in_view(view, Shows::Pages, cx),
                            "theirs" => pdf.show_in_view(view, Shows::Theirs, cx),
                            "map" => pdf.show_in_view(view, Shows::Map, cx),
                            "figures" => pdf.show_in_view(view, Shows::Figures, cx),
                            "before" => pdf.move_view(view, view.saturating_sub(1), cx),
                            "after" => pdf.move_view(view, view + 1, cx),
                            "close" => pdf.close_view(view, cx),
                            _ => pdf.open_view_menu(view, cx),
                        })
                    }
                    return;
                }
                // `pdfquote` hands the PDF's selection to the paper's conversation, as 添加到对话 does; `pdfquote:library` to the library's.
                "pdfquote" => {
                    if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.quote(arg == "library", cx)) }
                    return;
                }
                "pdftranslate" => {
                    let profile = arg.parse::<usize>().ok().and_then(|n| self.settings.profiles().into_iter().nth(n)).map(|p| p.id);
                    if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.translate(profile, cx)) }
                    return;
                }
                // `try:0` runs the first saved search as a trial.
                "try" => self.lib.as_ref().and_then(|l| l.searches.get(arg.parse::<usize>().unwrap_or(0)).map(|s| Cmd::TrySearch(s.id.clone()))),
                // `runsearch:0` is 运行 of the first saved search, `takeall:0` its 取回全部, `editsearch:0` its dialog.
                "runsearch" | "takeall" | "editsearch" => self.lib.as_ref().and_then(|l| l.searches.get(arg.parse::<usize>().unwrap_or(0))).map(|s| match name {
                    "runsearch" => Cmd::RunSearch(s.id.clone()),
                    "takeall" => Cmd::TakeAllHits(s.id.clone()),
                    _ => Cmd::EditSearch(s.id.clone()),
                }),
                "wide" => Some(Cmd::ToggleWide),
                "cut" => Some(Cmd::PdfCut),
                // `gallery` shows or hides 图片, the column of the figures of the PDF on show (as its button does); `gallery:go;<n>`
                // is a click on its n-th picture (from 0), `gallery:keep;<n>` that figure's star, `gallery:keepall` 全部收藏,
                // `gallery:only` / `gallery:pages` 只看图片 and back.
                "gallery" if arg.is_empty() => Some(Cmd::PdfFigures),
                // `gallery:report;<path>` writes 反馈's report there without the panel; `gallery:wrong;<n>;<too_wide|cut_short|
                // not_a_figure|wrong_caption|none>` marks the n-th figure wrong for that reason (as its menu does), `gallery:menu;<n>` opens that menu.
                "gallery" if arg.starts_with("report;") => {
                    if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) { self.write_figure_report(&pdf, Some(std::path::PathBuf::from(&arg["report;".len()..])), cx) }
                    return;
                }
                "gallery" => {
                    let (what, n) = arg.split_once(';').unwrap_or((arg, ""));
                    let (n, reason) = n.split_once(';').unwrap_or((n, ""));
                    let n = n.parse::<usize>().ok();
                    let reason = wisp_core::figreport::Wrong::ALL.into_iter().find(|wrong| wrong.key() == reason);
                    if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) {
                        pdf.update(cx, |pdf, cx| match (what, n) {
                            // As a click does: from 只看图片, the pages come back for it.
                            ("go", Some(n)) => { pdf.choose_figures_only(false, cx); pdf.go_to_gallery(n, cx) }
                            ("keep", Some(n)) => pdf.keep_from_gallery(Some(n), cx),
                            ("keepall", _) => pdf.keep_from_gallery(None, cx),
                            ("only", _) => pdf.choose_figures_only(true, cx),
                            ("pages", _) => pdf.choose_figures_only(false, cx),
                            ("wrong", Some(n)) => pdf.mark_wrong(n, reason, cx),
                            ("menu", Some(n)) => pdf.open_wrong_menu(n, cx),
                            _ => {}
                        })
                    }
                    return;
                }
                // `readaloud` reads the PDF on show aloud from the page in view (again stops it); `readaloud:selection` reads what is selected on it.
                "readaloud" if arg == "selection" => {
                    if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.read_selection_aloud(cx)) }
                    return;
                }
                "readaloud" => Some(Cmd::ReadAloud),
                // `podcast` plays the podcast of the PDF on show: the one kept, else two hosts talk it over anew (again pauses
                // or goes on, as `pause` does); `podcast:new` makes it anew without asking. `seek:<0..1>` plays it from that
                // share of what was made, `speed:<n>` at the n-th of `playback::SPEEDS`.
                "podcast" if arg == "new" => Some(Cmd::NewPodcast),
                "podcast" => Some(Cmd::Podcast),
                "pause" => Some(Cmd::PauseReading),
                "speed" => Some(Cmd::PlaySpeed(arg.parse().unwrap_or(1))),
                "seek" => {
                    if let Some(reading) = self.lib.as_ref().and_then(|lib| lib.aloud.as_ref()) { reading.seek((arg.parse::<f64>().unwrap_or(0.) * reading.status().length as f64) as usize) }
                    return;
                }
                // `pdftool:box` / `pdftool:note` / `pdftool:text` draw boxes / place a note / write a text box on the PDF on show; again, or `pdftool:off`, selects text.
                "pdftool" => Some(Cmd::PdfTool(match arg { "hand" => crate::pdf::Tool::Hand, "box" => crate::pdf::Tool::Box, "note" => crate::pdf::Tool::Note, "text" => crate::pdf::Tool::Text, _ => crate::pdf::Tool::Select })),
                // `pdfwrite:<words>` writes in the text box being written on the PDF on show, as if typed (`\n` breaks the line).
                "pdfwrite" => {
                    if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.dev_write(arg, cx)) }
                    return;
                }
                // `pdfpicture:<file>` pastes the picture of the file onto the page at the top of the PDF on show, as ⌘V does with
                // a picture on the clipboard (the clipboard itself is left alone); `pdfpicture:<file>;<page>;<x>;<y>` centres it
                // on a point of a 1-based page, in the page's points.
                "pdfpicture" => {
                    let mut parts = arg.split(';');
                    let bytes = std::fs::read(parts.next().unwrap_or_default()).unwrap_or_default();
                    let numbers: Vec<f32> = parts.filter_map(|n| n.parse().ok()).collect();
                    let under = match numbers[..] { [page, x, y] if page >= 1. => Some((page as usize - 1, (x, y))), _ => None };
                    if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.place_picture(bytes, under, cx)) }
                    return;
                }
                // `readfile:<n>` reads the n-th PDF of the selected paper (0 its main text, then its attachments) in the viewer.
                "readfile" => self.lib.as_ref().and_then(|lib| {
                    let paper = lib.selected.as_deref()?;
                    let files: Vec<String> = lib.main_pdf(paper).into_iter().chain(lib.attachments(paper)).map(|f| f.id.clone()).collect();
                    files.get(arg.parse::<usize>().unwrap_or(0)).cloned().map(Cmd::ReadFile)
                }),
                // `pdfbeside:<n>` shows the n-th PDF of the selected paper (counted as `readfile:` does) in the other half of the viewer.
                // `pane` marks the paper on show to stay beside the next one selected (留在旁边), `pane:<n>` pins the n-th paper of the list beside it; `paneclose:<n>` closes the n-th such pane, `panework:<n>` makes it the paper on show where it is (a press in it).
                "pane" if arg.is_empty() => Some(Cmd::KeepPane),
                "pane" => self.lib.as_ref().and_then(|l| l.shown.get(arg.parse::<usize>().unwrap_or(0)).map(|&i| Cmd::PanePaper(l.papers[i].id.clone()))),
                "panework" => self.lib.as_ref().and_then(|l| l.pins.get(arg.parse::<usize>().unwrap_or(0)).map(|pin| Cmd::WorkInPane(pin.paper.clone()))),
                // `layout:zen`, `read` or `translate` is one of 版面; `layout:save` keeps the window as it stands (the
                // dialog; `layout:name;<name>` fills it in, `submit` saves either), `layout:own;<n>` is the n-th kept,
                // `layout:manage` the dialog of those and `layout:drop;<n>` takes a row out of it.
                "layout" => {
                    use crate::layouts::Do;
                    match arg.split_once(';').unwrap_or((arg, "")) {
                        ("save", _) => Some(Do::AskSave),
                        ("name", typed) => {
                            if let Some(Modal::KeepLayout { name, .. }) = &self.modal { name.update(cx, |input, cx| input.set_text(typed, cx)) }
                            return cx.notify();
                        }
                        ("manage", _) => Some(Do::Manage),
                        ("drop", at) => Some(Do::Drop(at.parse().unwrap_or(0))),
                        ("own", at) => self.settings.layouts.get(at.parse::<usize>().unwrap_or(0)).map(|layout| Do::Own(layout.id.clone())),
                        (key, _) => wisp_core::layouts::Preset::from_key(key).map(Do::Preset),
                    }.map(Cmd::Layout)
                }
                "paneclose" => self.lib.as_ref().and_then(|l| l.pins.get(arg.parse::<usize>().unwrap_or(0)).map(|pin| Cmd::ClosePane(pin.paper.clone()))),
                "pdfbeside" => self.lib.as_ref().and_then(|lib| lib.selected.as_deref().and_then(|paper| lib.pdf_choices(paper).into_iter().nth(arg.parse::<usize>().unwrap_or(0)))).map(|(id, _)| Cmd::PdfBeside(id)),
                // `pdfcut:<page>;<x0>;<y0>;<x1>;<y1>` marks a piece of a 1-based page of the PDF on show as cut out, in the page's
                // points (after a `shot:` has drawn the page), `pdfcut:<page>;<x0>;<y0>;<page2>;<x1>;<y1>` one from a point of a page
                // to a point of a later page, over the page break; `collect` hands it to the figure library, as 收藏到图片库 does,
                // and `markcut` leaves it as a dashed frame on its page, as 标记 does.
                "pdfcut" => {
                    let numbers: Vec<f32> = arg.split(';').filter_map(|n| n.parse().ok()).collect();
                    let page = |n: f32| (n as usize).saturating_sub(1);
                    let ends = match numbers.as_slice() { [p, x0, y0, x1, y1] => Some(((page(*p), *x0, *y0), (page(*p), *x1, *y1))), [p, x0, y0, q, x1, y1] => Some(((page(*p), *x0, *y0), (page(*q), *x1, *y1))), _ => None };
                    if let (Some(pdf), Some((from, to))) = (self.lib.as_ref().and_then(|l| l.pdf.clone()), ends) { pdf.update(cx, |pdf, cx| pdf.set_cut(from, to, cx)) }
                    return;
                }
                "markcut" => {
                    if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.mark_cut(cx)) }
                    return;
                }
                "collect" => {
                    if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.collect_cut(cx)) }
                    return;
                }
                // `figure:<n>` opens the n-th figure of the figure library, `figure:source:<n>` the place it was cut from;
                // `figtag:<tag>` narrows the figures to a tag, `figfind:<words>` searches them.
                "figure" => {
                    let (source, n) = arg.strip_prefix("source:").map_or((false, arg), |n| (true, n));
                    self.lib.as_ref().and_then(|l| l.gallery.items.get(n.parse::<usize>().unwrap_or(0))).map(|figure| if source { Cmd::FigureSource(figure.id.clone()) } else { Cmd::OpenFigure(figure.id.clone()) })
                }
                "figtag" => Some(Cmd::FigureTag(arg.to_string())),
                // `method:<n>` / `intro:<n>` opens the n-th method of 方法库 / introduction of 导言库, `method:new` / `intro:new` the
                // dialog of one written down, `method:source:<n>` / `method:ask:<n>` the place its words stand / the library's
                // conversation with it; `methodtag:<tag>` / `introtag:<tag>` narrows that page, `methodfind:<words>` /
                // `introfind:<words>` searches it; in a method's dialog `methodpick` opens or closes the list of figures,
                // `methodlink:<n>` links the n-th figure of the library; `excerptname:<text>` is typed into the dialog's name.
                "method" | "intro" => {
                    let kind = if name == "intro" { wisp_core::excerpt::INTRO } else { wisp_core::excerpt::METHOD };
                    let nth = |this: &Self, n: &str| this.lib.as_ref().and_then(|l| l.excerpts.items.iter().filter(|e| e.kind == kind).nth(n.parse::<usize>().unwrap_or(0))).map(|e| e.id.clone());
                    use crate::excerpts::Do;
                    match arg.split_once(':') {
                        _ if arg == "new" => Some(Cmd::Excerpt(Do::New(kind.into()))),
                        Some(("source", n)) => nth(self, n).map(|id| Cmd::Excerpt(Do::Source(id))),
                        Some(("ask", n)) => nth(self, n).map(|id| Cmd::Excerpt(Do::Ask(id))),
                        _ => nth(self, arg).map(|id| Cmd::Excerpt(Do::Open(id))),
                    }
                }
                "methodtag" | "introtag" => Some(Cmd::Excerpt(crate::excerpts::Do::Tag(if name == "introtag" { wisp_core::excerpt::INTRO } else { wisp_core::excerpt::METHOD }.into(), arg.to_string()))),
                "methodfind" | "introfind" => {
                    let kind = if name == "introfind" { wisp_core::excerpt::INTRO } else { wisp_core::excerpt::METHOD };
                    if let Some(lib) = self.lib.as_ref() { lib.excerpts.shelf(kind).search.update(cx, |input, cx| input.insert(arg, cx)) }
                    return;
                }
                "methodpick" => Some(Cmd::Excerpt(crate::excerpts::Do::Pick)),
                "methodlink" => self.lib.as_ref().and_then(|l| l.gallery.items.get(arg.parse::<usize>().unwrap_or(0))).map(|figure| Cmd::Excerpt(crate::excerpts::Do::Link(figure.id.clone()))),
                "excerptname" => {
                    if let Some(Modal::Excerpt(form)) = self.modal.as_ref() { form.name.update(cx, |input, cx| input.insert(arg, cx)) }
                    return;
                }
                // `pdfmethod` / `pdfintro` keeps what `pdfpick:` selected as a method / an introduction, as 收藏为方法 /
                // 收藏为导言 does: its dialog.
                "pdfmethod" | "pdfintro" => {
                    let kind = if name == "pdfintro" { wisp_core::excerpt::INTRO } else { wisp_core::excerpt::METHOD };
                    if let Some(pdf) = self.lib.as_ref().and_then(|l| l.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.excerpt_selection(kind, cx)) }
                    return;
                }
                // `tag:<tag>` is a click on a tag of the sidebar, `tag:+<tag>` one with ⌘ / Ctrl, `tag:-<tag>` one with ⌥ / Alt.
                "tag" => Some(match (arg.strip_prefix('+'), arg.strip_prefix('-')) {
                    (Some(tag), _) => Cmd::ClickTag(tag.to_string(), true),
                    (_, Some(tag)) => Cmd::ExcludeTag(tag.to_string()),
                    _ => Cmd::ClickTag(arg.to_string(), false),
                }),
                "figfind" => {
                    if let Some(lib) = self.lib.as_ref() { lib.gallery.search.update(cx, |input, cx| input.insert(arg, cx)) }
                    return;
                }
                // `figinfer:legend|tags|notes` has the model write that field of the figure's dialog, as its sparkle does.
                "figinfer" => Some(Cmd::FigureInfer(match arg { "tags" => wisp_core::figure::Ask::Tags, "notes" => wisp_core::figure::Ask::Notes, _ => wisp_core::figure::Ask::Legend })),
                // `figdraw` opens the dialog a picture is drawn in, `figdraw:go` has the model draw (again stops it);
                // `figprompt:<text>` leaves the description in its box, `figshape:wide|tall|square` picks the shape.
                "figdraw" => Some(if arg == "go" { Cmd::FigureDraw } else { Cmd::DrawFigure }),
                "figshape" => Some(Cmd::FigureShape(match arg { "wide" => wisp_core::imagegen::Shape::Wide, "tall" => wisp_core::imagegen::Shape::Tall, _ => wisp_core::imagegen::Shape::Square })),
                "figprompt" => {
                    if let Some(prompt) = self.modal.as_ref().and_then(|modal| match modal { Modal::Figure(form) => form.draw.as_ref().map(|draw| draw.prompt.clone()), _ => None }) {
                        prompt.update(cx, |input, cx| input.set_text(arg, cx));
                    }
                    return;
                }
                // `figlabel:` / `figlegend:` / `figtags:` / `fignotes:` leave text in a field of the figure's dialog, as if typed.
                "figlabel" | "figlegend" | "figtags" | "fignotes" => {
                    if let Some(Modal::Figure(form)) = self.modal.as_ref() {
                        let field = match name { "figlabel" => &form.label, "figlegend" => &form.legend, "figtags" => &form.tags, _ => &form.notes };
                        field.update(cx, |input, cx| input.set_text(arg, cx));
                    }
                    return;
                }
                "beside" => Some(Cmd::BesidePdf(arg != "off")),
                // `swap` puts the paper's PDF and its conversation at each other's side.
                "swap" => Some(Cmd::SwapPanes),
                // `pdftools` / `pdftools:bar`: the PDF's tools floating at the page's right edge, or back in its toolbar.
                "pdftools" => Some(Cmd::FloatPdfTools(arg != "bar")),
                // `pdffree`, `pdffree:off`: 分屏 自由 or 固定. `halves:0.3`: 自由, the first half's share of the room.
                "pdffree" => Some(Cmd::PdfSplitFree(arg != "off")),
                "halves" => {
                    if let Some(lib) = self.lib.as_mut() { lib.split_share = crate::pdf::dragged_share(arg.parse().unwrap_or(0.5), 0., (lib.pdf_area(cx).0 - crate::pdf::DIVIDER).max(0.)) }
                    cx.notify();
                    return;
                }
                // `float` / `float:off`: the paper's conversation over its PDF, or beside it; `fold` / `fold:off` folds it up or opens it.
                "float" => Some(Cmd::FloatChat(arg != "off")),
                "fold" => Some(Cmd::FoldChat(arg != "off")),
                // `follow:pin`, `unpin`, `fold`, `unfold`, `close`, `open`, `auto`: 助手's conversation floating over the other pages.
                "follow" => crate::follow::Do::from_key(arg).map(Cmd::Follow),
                // `pdfsplit:side`, `pdfsplit:stacked`, `pdfsplit:off`: the PDF on show twice, or once again.
                "pdfsplit" => Some(Cmd::PdfSplit(match arg {
                    "side" => Split::Side,
                    "stacked" => Split::Stacked,
                    "triple" => Split::Triple,
                    _ => Split::Off,
                })),
                // `pdfnext`: 下一页 beside the pages of the PDF on show, on or off. `pdfshow:<view>;<pages|theirs|next|map|figures>` is a view's label told what to show.
                "pdfnext" => Some(Cmd::PdfNext),
                "pdfshow" => {
                    let (view, what) = arg.split_once(';').unwrap_or((arg, "pages"));
                    let shows = match what { "theirs" => crate::pdf::Shows::Theirs, "next" => crate::pdf::Shows::Next, "map" => crate::pdf::Shows::Map, "figures" => crate::pdf::Shows::Figures, _ => crate::pdf::Shows::Pages };
                    if let (Some(pdf), Ok(view)) = (self.lib.as_ref().and_then(|lib| lib.pdf.clone()), view.parse::<usize>()) { pdf.update(cx, |pdf, cx| pdf.show_in_view(view, shows, cx)) }
                    None
                }
                // `pdffind`: the find bar of the PDF on show, as its button in the bar opens it (again puts it away);
                // `pdffind:<words>` types them into it. The key itself is `key:cmd-f`.
                "pdffind" if arg.is_empty() => Some(Cmd::PdfFind(!self.lib.as_ref().and_then(|lib| lib.pdf.as_ref()).is_some_and(|pdf| pdf.read(cx).finding()))),
                "pdffind" => {
                    if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.open_finder(Some(arg.to_string()), false, window, cx)) }
                    None
                }
                // `pdfcontents`: 目录 of the PDF on show, on or off; `pdfcontents:<n>` goes to the n-th heading (from 0).
                "pdfcontents" if arg.is_empty() => Some(Cmd::PdfContents),
                "pdfcontents" => {
                    if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.go_to_heading(arg.parse().unwrap_or(0), cx)) }
                    None
                }
                // `pdfoverview`: 页面总览 of the PDF on show, on or off.
                "pdfoverview" => Some(Cmd::PdfOverview),
                // `pdfturn`: the page read in the PDF on show a quarter turn clockwise, as the bar's button turns it.
                "pdfturn" => Some(Cmd::PdfTurn),
                // `pdftrim`: 裁白边 on or off.
                "pdftrim" => Some(Cmd::PdfTrim),
                // `pagecolor:<sepia|dark|auto>`: 页面颜色 of every PDF; `pagecolor` alone is 原色.
                "pagecolor" => Some(Cmd::PdfColor(arg.to_string())),
                // `answertomap:<question>;<answer>`: 加到导图 of an answer in the conversation of the paper on show (`\n` a new line).
                "answertomap" => {
                    let (question, answer) = arg.split_once(';').unwrap_or(("", arg));
                    Some(Cmd::AnswerToMap(question.into(), answer.replace("\\n", "\n")))
                }
                // `pdfpage`: the dialog that goes to a page typed. `pdfpage:12` goes there.
                "pdfpage" => match arg.parse::<usize>() {
                    Ok(page) => {
                        if let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) { pdf.update(cx, |pdf, cx| pdf.go_to(page, cx)) }
                        None
                    }
                    Err(_) => Some(Cmd::AskPdfPage),
                },
                // `zoom:150`, `zoom:page`, `zoom:width`, `zoom:in`, `zoom:out`; `zoom:custom` the dialog of 自定义缩放.
                "zoom" if arg == "custom" => Some(Cmd::AskPdfZoom),
                "zoom" => Some(Cmd::PdfZoom(match arg {
                    "in" => ZoomTo::In,
                    "out" => ZoomTo::Out,
                    "page" => ZoomTo::Set(Zoom::FitPage),
                    "width" => ZoomTo::Set(Zoom::FitWidth),
                    percent => ZoomTo::Set(Zoom::Percent(percent.parse().unwrap_or(100.))),
                })),
                "translate" if matches!(arg, "titles" | "abstracts") => {
                    let Some(lib) = self.lib.as_ref() else { return };
                    let ids = lib.shown.iter().map(|&i| lib.papers[i].id.clone()).filter(|id| lib.marked.contains(id)).collect();
                    Some(Cmd::TranslatePapers(ids, if arg == "titles" { wisp_core::translation::Field::Title } else { wisp_core::translation::Field::Abstract }))
                }
                "translate" if arg == "stop" => Some(Cmd::StopBatchTranslation),
                // `facing` shows the pages with their paragraphs translated beside the PDF and starts translating (or puts
                // it away), `facing:run` translates what is not translated yet, `facing:stop` stops. Of the file on show:
                // `facing:redo;<n>` translates its n-th paragraph anew, `facing:edit;<n>` opens 修改译文 on it and
                // `facing:own;<n>;<words>` writes those as its translation (none: the model's again), `facing:go;<n>` goes
                // to it, `facing:piece;<n>` opens its menu and `facing:remarks` the list of those to look at;
                // `facing:terms` opens 术语 (`facing:terms;<word>` with that word to settle), `facing:term;<word>;<said>`
                // settles one without the dialog, `facing:ask` asks the model for the paper's own and `facing:close` closes
                // either dialog.
                "facing" => {
                    let file = self.lib.as_ref().and_then(|lib| lib.pdf.as_ref()).map(|view| view.read(cx).resource_id().to_string()).unwrap_or_default();
                    let mut parts = arg.splitn(3, ';');
                    let (what, first, second) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
                    let at = first.parse().unwrap_or(0);
                    match what {
                        "run" => Some(Cmd::FacingRun),
                        "stop" => Some(Cmd::FacingStop),
                        "inplace" => Some(Cmd::FacingPlace(true)),
                        "beside" => Some(Cmd::FacingPlace(false)),
                        "redo" => Some(Cmd::FacingRedo(file, at)),
                        "edit" => Some(Cmd::FacingEdit(file, at)),
                        "go" => Some(Cmd::FacingGo(file, at)),
                        "own" => {
                            self.own_facing(&file, at, second, cx);
                            None
                        }
                        "piece" | "remarks" => {
                            self.open_menu(if what == "piece" { MenuKind::FacingPiece(file, at) } else { MenuKind::FacingRemarks(file) }, point(px(700.), px(160.)), cx);
                            return;
                        }
                        "terms" => Some(Cmd::FacingTerms(file, first.to_string())),
                        "close" => Some(Cmd::CloseModal),
                        "term" => {
                            self.open_facing_terms(file, first, cx);
                            if let Some(Modal::FacingTerms { said, .. }) = self.modal.as_ref() { said.clone().update(cx, |input, cx| input.set_text(second, cx)) }
                            self.submit_facing_term(cx);
                            Some(Cmd::CloseModal)
                        }
                        "ask" => {
                            self.settle_terms(&file, false, cx);
                            None
                        }
                        _ => Some(Cmd::ToggleFacing),
                    }
                }
                "translate" => Some(Cmd::ToggleTranslation),
                // `profile:1` shows the second provider on 设置 › AI › 模型.
                "profile" => Some(Cmd::SelectProvider(arg.parse().unwrap_or(0))),
                // `testmodel:0` tests the first model of the provider on show; `testmodel:new` tests the candidate in `new_model`.
                "testmodel" => Some(if arg == "new" { Cmd::TestNewModel } else { Cmd::TestModel(arg.parse().unwrap_or(0)) }),
                // `newmodel:<name>` types into the add-a-model box on 设置 › AI › 模型; `addmodel` adds it once ready.
                "newmodel" => {
                    self.set_new_model_text(arg, cx);
                    None
                }
                "addmodel" => Some(Cmd::AddModel),
                // `providerpaste:<file>` reads the file's text as 粘贴配置 reads the clipboard's; `providerpaste:url=<file>` (or
                // `key=`, `name=`, `model=`) pastes it into that field of the provider on show. `providerdraft:save|drop|show`.
                "providerpaste" => {
                    let (field, file) = arg.split_once('=').unwrap_or(("", arg));
                    let text = std::fs::read_to_string(file).unwrap_or_default();
                    if field.is_empty() { self.read_provider(&text, cx) } else if let Some(view) = self.settings_view.as_ref() {
                        let input = match field { "url" => &view.fields.base_url, "key" => &view.fields.api_key, "model" => &view.fields.new_model, _ => &view.fields.name }.clone();
                        input.update(cx, |input, cx| input.paste_asked(text, cx));
                    }
                    None
                }
                "providerdraft" => Some(Cmd::ProviderDraft(match arg { "save" => crate::provider_draft::Do::Save, "drop" => crate::provider_draft::Do::Drop, _ => crate::provider_draft::Do::Show })),
                // `palette` opens the command palette; `palette:<text>` with that typed into it.
                "palette" => {
                    if self.palette.is_none() { self.toggle_palette(window, cx) }
                    if let Some(input) = self.palette.as_ref().map(|palette| palette.input.clone()) { input.update(cx, |input, cx| input.set_text(arg, cx)) }
                    self.palette_event(InputEvent::Changed, window, cx);
                    return;
                }
                // 从其他文献库复制文献: `copyfrom` turns the palette into the finder of the other libraries' papers, `copyfrom:<text>` with that
                // typed into it; `key:enter` then asks about the row's paper, and `submit` copies it here.
                "copyfrom" => {
                    if self.palette.as_ref().is_none_or(|palette| !palette.elsewhere) {
                        self.palette = None;
                        self.find_to_copy(window, cx);
                    }
                    if let Some(input) = self.palette.as_ref().map(|palette| palette.input.clone()) { input.update(cx, |input, cx| input.set_text(arg, cx)) }
                    self.palette_event(InputEvent::Changed, window, cx);
                    return;
                }
                "menu" => {
                    let kind = match arg { "sort" => MenuKind::Sort, "columns" => MenuKind::Columns, "year" => MenuKind::Filter(FilterKey::Year), "impact" => MenuKind::Filter(FilterKey::Impact), "zones" => MenuKind::Filter(FilterKey::Zone), "zoom" => MenuKind::PdfZoom, "pagecolor" => MenuKind::PdfColor, "pdfsplit" => MenuKind::PdfSplit, "pdfmore" => MenuKind::PdfMore, "panes" => MenuKind::Panes, "layout" => MenuKind::Layout, "pdffiles" => MenuKind::PdfFiles, "fulltext" => MenuKind::Filter(FilterKey::Fulltext), "source" => MenuKind::Filter(FilterKey::Source), "notice" => MenuKind::Filter(FilterKey::Notice), "manuscripts" => MenuKind::Manuscripts, "export" => MenuKind::ManuscriptExport, "exportparts" => MenuKind::ExportParts, "manuscriptlayout" => MenuKind::ManuscriptLayout, "table" => MenuKind::InsertTable, "retry" => MenuKind::ExtractRetry, "record" => MenuKind::ScreenRecord, "order" => MenuKind::ScreenOrder, "podcasts" => MenuKind::Podcasts, "speed" => MenuKind::PlaySpeed, "facinglang" => MenuKind::WriteFacingLanguage, "translatelang" => MenuKind::TranslateLanguage, "translatemore" => MenuKind::TranslateMore, "listexport" => MenuKind::Export, "citedexport" => MenuKind::CitedExport, "facingsave" => MenuKind::FacingSave(self.facing_kept().unwrap_or_default()), _ => MenuKind::Add };
                    self.open_menu(kind, point(px(if matches!(arg, "zoom" | "pagecolor" | "manuscripts" | "export" | "table" | "retry" | "listexport" | "citedexport") { 900. } else if matches!(arg, "facinglang" | "translatelang") { 600. } else if arg == "translatemore" { 760. } else { 20. }), px(120.)), cx);
                    return;
                }
                "search" => {
                    if let Some(lib) = self.lib.as_mut() {
                        lib.search.update(cx, |input, cx| input.set_text(arg, cx));
                        lib.filters.search = arg.to_string();
                        lib.refilter();
                    }
                    None
                }
                // 全库查找: `libfind` what the search box holds, `libfind:<words>` those (as the palette's row), `libfind:go;<n>`
                // the n-th row of the places (a paper, a place), `libfind:add;<n>` the 「+」 of the n-th row (a place in a
                // reference list: the cited work is looked up and added), `libfind:close` the list again.
                "libfind" => Some(Cmd::LibraryFind(match arg.split_once(';') {
                    Some(("go", n)) => crate::library_find::Do::Go(n.parse().unwrap_or(0)),
                    Some(("add", n)) => crate::library_find::Do::Add(n.parse().unwrap_or(0)),
                    _ if arg == "close" => crate::library_find::Do::Close,
                    _ if arg.is_empty() => crate::library_find::Do::Open,
                    _ => crate::library_find::Do::Query(arg.to_string()),
                })),
                // 参考文献 of the paper on show (the tab itself is `tab:references`): `refs:go;<n>` the n-th entry in the
                // PDF, `refs:add;<n>` its 「+」 (or the paper it is), `refs:ask` Crossref's list. Its face 被引: `refs:cited`
                // and `refs:list` switch to it and back, `refs:citing` asks the indexes (it sends the paper's DOI),
                // `refs:more` the next page, `refs:newest` / `refs:most` the order, `refs:take;<n>` the n-th work's 「+」, `refs:library` 把这些建成文献库.
                "refs" => Some(Cmd::References(match arg.split_once(';') {
                    Some(("go", n)) => crate::references::Do::Go(n.parse().unwrap_or(0)),
                    Some(("take", n)) => crate::references::Do::CitingAdd(n.parse().unwrap_or(0)),
                    Some((_, n)) => crate::references::Do::Add(n.parse().unwrap_or(0)),
                    None => match arg {
                        "cited" => crate::references::Do::Show(true),
                        "list" => crate::references::Do::Show(false),
                        "citing" => crate::references::Do::Citing,
                        "more" => crate::references::Do::CitingMore,
                        "newest" => crate::references::Do::CitingOrder(wisp_core::citedby::Order::Newest),
                        "most" => crate::references::Do::CitingOrder(wisp_core::citedby::Order::Cited),
                        "library" => crate::references::Do::CitingLibrary,
                        _ => crate::references::Do::Ask,
                    },
                })),
                // Ask the library a question (no commas in it: they separate the steps).
                "ask" => {
                    if let Some(lib) = self.lib.as_ref() { lib.library_chat.input.update(cx, |input, cx| input.set_text(arg, cx)) }
                    Some(Cmd::Ask(Talk::Library))
                }
                // 提问目录 of the conversation on show (the library's on its page, else the paper's): `asked` opens the list
                // (at the head's right, not hung under its button: a `click:` on the button does that), `asked:<n>` goes to
                // the n-th question, from 0, as a click on its row.
                "asked" => {
                    let Some(lib) = self.lib.as_ref() else { return };
                    let talk = if lib.page == Page::Ask { Talk::Library } else { Talk::Paper };
                    match arg.parse::<usize>() {
                        Ok(n) => crate::asked::asked(&lib.chat(talk).messages).get(n).map(|at| Cmd::AskedGo(talk, *at)),
                        Err(_) => {
                            self.open_menu(MenuKind::Asked(talk), point(px(900.), px(60.)), cx);
                            return;
                        }
                    }
                }
                // The library's conversation, by places from 0: `retract:<n>` takes back the n-th question, `unretract` puts it back,
                // `regenerate` asks for the last answer again, `continue` goes on from an answer an error broke off (继续 / 重试),
                // `fork:<n>` branches after the n-th answer.
                // `paper` first in the argument is the paper's conversation instead: `retract:paper;0`, `regenerate:paper`.
                "retract" | "regenerate" | "continue" | "fork" | "unretract" => self.lib.as_ref().and_then(|lib| {
                    let (talk, arg) = match arg.strip_prefix("paper") { Some(rest) => (Talk::Paper, rest.trim_start_matches(';')), None => (Talk::Library, arg) };
                    let messages = &lib.chat(talk).messages;
                    let n: usize = arg.parse().unwrap_or(0);
                    // An answer ends where the next question (or the conversation) begins.
                    let answer_ends: Vec<usize> = (0..messages.len()).filter(|&i| matches!(messages[i], ChatItem::Answer(_)) && !matches!(messages.get(i + 1), Some(ChatItem::Answer(_) | ChatItem::Tool { .. }))).collect();
                    match name {
                        "retract" => messages.iter().enumerate().filter(|(_, item)| matches!(item, ChatItem::User { .. })).nth(n).map(|(at, _)| Cmd::Retract(talk, at)),
                        "regenerate" => Some(Cmd::Regenerate(talk, messages.len().checked_sub(1)?)),
                        "continue" => Some(Cmd::ContinueChat(talk)),
                        "fork" => answer_ends.get(n).map(|&at| Cmd::Fork(talk, at)),
                        _ => Some(Cmd::Unretract(talk)),
                    }
                }),
                // `wfig` opens 写作's 资料库; `wfig:add:<path>` brings a picture file in, `wfig:put:<path>` also puts it into
                // the manuscript; `wfig:insert:<n>` puts the n-th figure of the library into the manuscript, `wfig:edit:<n>` opens its
                // dialog; `wfig:only:uploaded|papers|drawn|used|all` narrows; `wfig:find:<words>` searches.
                "wfig" => {
                    use crate::write_figures::{Do, Only};
                    let (what, rest) = arg.split_once(':').unwrap_or((arg, ""));
                    let nth = |this: &Self| this.lib.as_ref().and_then(|lib| lib.gallery.items.get(rest.parse::<usize>().unwrap_or(1).saturating_sub(1))).map(|figure| figure.id.clone());
                    match what {
                        "add" => Some(Cmd::WriteFigures(Do::Add(vec![rest.into()]))),
                        "put" => {
                            self.write_figures_add(vec![rest.into()], true, cx);
                            return;
                        }
                        "insert" => nth(self).map(|id| Cmd::WriteFigures(Do::Insert(id))),
                        "edit" => nth(self).map(|id| Cmd::WriteFigures(Do::Edit(id))),
                        "only" => Some(Cmd::WriteFigures(Do::Only(match rest { "uploaded" => Only::Uploaded, "papers" => Only::Papers, "drawn" => Only::Drawn, "used" => Only::Used, _ => Only::All }))),
                        "find" => {
                            if let Some(lib) = self.lib.as_ref() { lib.write_figures.search.update(cx, |input, cx| input.set_text(rest, cx)) }
                            return;
                        }
                        _ => Some(Cmd::WriteFigures(Do::Open)),
                    }
                }
                // `agent` / `agent:off` is 写作's other mode, where the assistant writes; `agent:earlier|later|now|restore` steps through the versions of the section on show.
                "agent" => Some(Cmd::Agent(match arg {
                    "off" => crate::write_agent::Do::Mode(false),
                    "earlier" => crate::write_agent::Do::Step(false),
                    "later" => crate::write_agent::Do::Step(true),
                    "now" => crate::write_agent::Do::Now,
                    "restore" => crate::write_agent::Do::Restore,
                    _ => crate::write_agent::Do::Mode(true),
                })),
                // `askwrite:<what to write>` says it to the assistant that writes the manuscript on show.
                "askwrite" => {
                    self.agent_attend(cx);
                    if let Some(lib) = self.lib.as_ref() { lib.write_chat.input.update(cx, |input, cx| input.set_text(arg, cx)) }
                    Some(Cmd::Ask(Talk::Write))
                }
                // `compacted` shows or puts away the summary a compacted conversation with the library goes on from.
                "compacted" => Some(Cmd::ToggleCompacted(Talk::Library)),
                "history-write" => Some(Cmd::ToggleHistory(Talk::Write)),
                // The same of the selected paper.
                "askpaper" => {
                    if let Some(lib) = self.lib.as_ref() { lib.paper_chat.input.update(cx, |input, cx| input.set_text(arg, cx)) }
                    Some(Cmd::Ask(Talk::Paper))
                }
                // `type:/se` leaves text in the library's question box, as if typed (the slash commands show).
                "type" => {
                    if let Some(lib) = self.lib.as_ref() {
                        lib.library_chat.input.update(cx, |input, cx| input.set_text(arg, cx));
                        lib.library_chat.input.read(cx).focus(window);
                    }
                    self.chat_input(Talk::Library, InputEvent::Changed, cx);
                    None
                }
                // `mention:<n>` takes the n-th row of the list an `@` typed in the library's question box is offered (`type:@对话`),
                // as a click on it does; `quotetalk:<n>` is 在助手里引用 on the n-th of the library's conversations, the latest first,
                // `carrytalk:<n>` 在助手里接着聊 on it (a paper's).
                "mention" => Some(Cmd::PickMention(crate::mention::Place::Chat(Talk::Library), arg.parse().unwrap_or(0))),
                "quotetalk" => self.lib.as_ref().and_then(|lib| lib.past.get(arg.parse::<usize>().unwrap_or(0))).map(|kept| Cmd::QuoteTalk(kept.id.clone())),
                "carrytalk" => self.lib.as_ref().and_then(|lib| lib.past.get(arg.parse::<usize>().unwrap_or(0))).map(|kept| Cmd::CarryTalk(kept.id.clone())),
                // `paste:<file>` pastes the file's text into the library's question box, as ⌘V / Ctrl+V does with it on the
                // clipboard: a very long one becomes a pending text file (`TextInput::paste_text`).
                "paste" => {
                    let text = std::fs::read_to_string(arg).unwrap_or_default();
                    if let Some(lib) = self.lib.as_ref() {
                        lib.library_chat.input.read(cx).focus(window);
                        lib.library_chat.input.update(cx, |input, cx| input.paste_text(&text, cx));
                    }
                    None
                }
                // `pasteword:<file.html>` pastes into the section being written what a word processor copied: the HTML of
                // the file, and as plain text the file of the same name ending in `.txt` (the two things a clipboard holds).
                "pasteword" => {
                    let html = std::fs::read_to_string(arg).unwrap_or_default();
                    let text = std::fs::read_to_string(std::path::Path::new(arg).with_extension("txt")).unwrap_or_default();
                    if let Some(lib) = self.lib.as_ref() { lib.writing.editor.update(cx, |input, cx| input.paste_copied(&text, Some(&html), cx)) }
                    None
                }
                // `typewrite:/jo` does the same in the box of the assistant that writes the manuscript on show.
                "typewrite" => {
                    self.agent_attend(cx);
                    if let Some(lib) = self.lib.as_ref() {
                        lib.write_chat.input.update(cx, |input, cx| input.set_text(arg, cx));
                        lib.write_chat.input.read(cx).focus(window);
                    }
                    self.chat_input(Talk::Write, InputEvent::Changed, cx);
                    None
                }
                // `typebody:@zh` types at the caret of the section being written, letter by letter (the papers its `@` is
                // offered show); `offered:<up|down|take|close>` is a key heard by that list.
                "typebody" => {
                    if let Some(lib) = self.lib.as_ref() {
                        lib.writing.editor.read(cx).focus(window);
                        lib.writing.editor.update(cx, |input, cx| for letter in arg.chars() { input.insert(&letter.to_string(), cx) });
                    }
                    None
                }
                "offered" => {
                    self.cite_offer_key(match arg { "up" => InputEvent::Up, "down" => InputEvent::Down, "close" => InputEvent::Cancel, _ => InputEvent::Submit }, cx);
                    None
                }
                // `typepaper:@zh` does the same in the box of the selected paper's conversation (its 提问 tab).
                "typepaper" => {
                    if let Some(lib) = self.lib.as_ref() {
                        lib.paper_chat.input.update(cx, |input, cx| input.set_text(arg, cx));
                        lib.paper_chat.input.read(cx).focus(window);
                    }
                    self.chat_input(Talk::Paper, InputEvent::Changed, cx);
                    None
                }
                // `image:/path/to.png` puts a picture with the next question to the library.
                "image" => {
                    self.attach_images(Talk::Library, vec![Picture::File(arg.into())], cx);
                    None
                }
                // `document:<path>` puts a Word file or a PowerPoint file with the library's next question, as dropping it on 助手 does.
                "document" => {
                    self.attach_documents(Talk::Library, vec![arg.into()], cx);
                    None
                }
                // `history:paper` is the paper's.
                "history" => Some(Cmd::ToggleHistory(if arg == "paper" { Talk::Paper } else { Talk::Library })),
                // `openchat:<n>` takes up the n-th conversation 历史 lists (it must be open), as a click on its row does.
                "openchat" => self.lib.as_ref().and_then(|lib| lib.library_chat.history.as_ref()?.get(arg.parse::<usize>().unwrap_or(0)).map(|c| Cmd::OpenChat(Talk::Library, c.id.clone()))),
                // The steps below act on the 历史 on show: the library's on its page, else the paper's.
                // `historyall` / `historyall:off` (全部对话 / this place's), `historyfind:<words>` (typed into its search),
                // `historyrow:<n>` / `renamechat:<n>` (a click on the n-th row it shows, from 0 / 重命名… of its menu).
                "historyall" | "historyfind" | "historyrow" | "renamechat" => {
                    let Some(lib) = self.lib.as_ref() else { return };
                    let talk = if lib.page == Page::Ask && lib.library_chat.history.is_some() { Talk::Library } else { Talk::Paper };
                    let chat = lib.chat(talk);
                    let nth = |n: &str| chat.history.as_ref().and_then(|list| list.iter().filter(|c| chat.history_hits.as_ref().is_none_or(|hits| hits.contains_key(&c.id))).nth(n.parse::<usize>().unwrap_or(0)).map(|c| c.id.clone()));
                    match name {
                        "historyall" => Some(Cmd::HistoryAll(talk, arg != "off")),
                        "historyfind" => {
                            chat.history_find.clone().update(cx, |input, cx| input.set_text(arg, cx));
                            self.history_typed(talk, arg.to_string(), cx);
                            None
                        }
                        // As the row does: at the thing said, where the search found the words in one.
                        "historyrow" => nth(arg).map(|id| match chat.history_hits.as_ref().and_then(|hits| hits.get(&id)).and_then(|said| said.as_ref()) {
                            Some(said) => Cmd::OpenChatAt(talk, id, said.item),
                            None => Cmd::OpenChat(talk, id),
                        }),
                        _ => nth(arg).map(|id| Cmd::AskRenameChat(talk, id)),
                    }
                }
                // What stands below the fold of a long page of settings: the page scrolled down by so many pixels.
                "settingsdown" => {
                    self.scroll_settings(arg.parse().unwrap_or(0.), cx);
                    return;
                }
                // `mcp:start`, `mcp:stop`, `mcp:autostart` and `mcp:copy` are the buttons of MCP 服务 (`settings:general`); `mcp:<port>` is typed into its 端口.
                "mcp" => match arg {
                    "start" => Some(Cmd::Mcp(crate::mcp_server::Do::Start)),
                    "stop" => Some(Cmd::Mcp(crate::mcp_server::Do::Stop)),
                    "autostart" => Some(Cmd::Mcp(crate::mcp_server::Do::ToggleAutostart)),
                    "copy" => Some(Cmd::Mcp(crate::mcp_server::Do::CopyConfig)),
                    port => {
                        if let Some(view) = &self.settings_view { view.mcp_port.clone().update(cx, |input, cx| input.set_text(port, cx)) }
                        self.mcp_port_typed(cx);
                        None
                    }
                },
                // 设置 › 手机 (`settings:phone`): `phone:on` and `phone:off` set 手机连接; `phone:relay=<url>` is typed into
                // 中转服务器 and 使用 pressed (`phone:key=<key>` before it types the key,
                // `phone:type=<url>` types the address alone, `phone:use` presses 使用); `phone:pair` is 配对新手机, and `phone:pair=<file>` writes its link into that file too, for
                // `remote_phone`; `phone:unpair=<n>` is 取消配对 of the n-th phone listed (`submit` confirms it);
                // `phone:near=on` and `phone:near=off` set 本机网络; `phone:how` opens 怎样得到一个中转; `phone:send=<n>` is 发送 PDF to the n-th phone,
                // the open library's first PDF.
                "phone" => {
                    use crate::remote::Do;
                    let (what, value) = arg.split_once('=').unwrap_or((arg, ""));
                    match what {
                        "on" | "off" => ((what == "on") != self.settings.phone_on).then_some(Cmd::Phone(Do::Toggle)),
                        "near" => ((value == "on") != self.settings.phone_near).then_some(Cmd::Phone(Do::Near)),
                        "how" => Some(Cmd::Phone(Do::RelayHow)),
                        // The library's first PDF for the 待读 of the n-th phone listed.
                        "send" => {
                            let phone = crate::remote::paired(&self.settings.phones).get(value.parse::<usize>().unwrap_or(0)).map(|phone| phone.secret.clone());
                            let file = self.lib.as_ref().and_then(|lib| lib.files.iter().find(|file| file.format == "pdf")).map(|file| file.id.clone());
                            phone.zip(file).map(|(secret, file)| Cmd::PhoneFile(crate::phone_files::Do::Send(secret, Some(file))))
                        }
                        "relay" => {
                            self.dev_phone_relay(value, cx);
                            None
                        }
                        "key" => {
                            self.dev_phone_key(value, cx);
                            None
                        }
                        "type" => {
                            self.dev_phone_type(value, cx);
                            None
                        }
                        "use" => Some(Cmd::Phone(Do::UseRelay)),
                        "pair" => {
                            self.run(Cmd::Phone(Do::Pair), window, cx);
                            if let Some(link) = self.pairing_link().filter(|_| !value.is_empty()) && let Err(err) = std::fs::write(value, format!("{link}\n")) { self.fail(err.to_string(), cx) }
                            return;
                        }
                        "unpair" => crate::remote::paired(&self.settings.phones).get(value.parse::<usize>().unwrap_or(0)).map(|phone| Cmd::Phone(Do::AskUnpair(phone.secret.clone()))),
                        _ => None,
                    }
                }
                "settings" => Some(match arg {
                    "ai" | "models" => Cmd::AiTab(AiTab::Models),
                    "tasks" => Cmd::AiTab(AiTab::Tasks),
                    "commands" => Cmd::AiTab(AiTab::Commands),
                    "customize" => Cmd::OpenSettings(SettingsPage::Customize),
                    "tex" => Cmd::Tex(crate::write_tex::Do::Settings),
                    "texprompt" => Cmd::Tex(crate::write_tex::Do::Prompt),
                    "plugins" => Cmd::Custom(crate::custom::Do::Tab(crate::custom::Tab::Plugins)),
                    "skills" => Cmd::Custom(crate::custom::Do::Tab(crate::custom::Tab::Skills)),
                    _ => Cmd::OpenSettings(match arg {
                        "appearance" => SettingsPage::Appearance,
                        "shortcuts" => SettingsPage::Shortcuts,
                        "writing" => SettingsPage::Writing,
                        "memory" => SettingsPage::Memory,
                        "network" => SettingsPage::Network,
                        "phone" => SettingsPage::Phone,
                        "storage" => SettingsPage::Storage,
                        "about" => SettingsPage::About,
                        "guide" => SettingsPage::Guide,
                        _ => SettingsPage::General,
                    }),
                }),
                // `citestyles` opens the dialog of the manuscript's citation style (after `page:write`); `citestyle:<key>` is a click
                // on a style in it, or on 设置 › 写作 (`settings:writing`) where it sets the default; `addcitestyle:<file.csl>` adds a file.
                "citestyles" => Some(Cmd::OpenCiteStyles),
                "citestyle" => Some(if matches!(self.modal, Some(Modal::CiteStyle { .. })) { Cmd::LookCiteStyle(arg.to_string()) } else { Cmd::DefaultCiteStyle(arg.to_string()) }),
                "addcitestyle" => {
                    self.take_cite_style(std::path::Path::new(arg), cx);
                    return;
                }
                // 调整 on the list of styles: `adjuststyle` opens it or puts it away; `tunestyle:<detail>;<value>` sets a
                // detail of the style on show (`brackets;square|round|bare`, `raised;on|off`, `cited;<n>`, `listed;<n>`,
                // `first;<n>`, `initials;dotspace|dot|space|none`; `tunestyle:reset` is 还原); `keepstyle` keeps what is
                // set; `askstyle:<key>` takes a style to the assistant.
                "adjuststyle" => Some(Cmd::AdjustCiteStyles),
                "tunestyle" => {
                    use crate::cite_styles::Knob;
                    use wisp_core::adjust::Brackets;
                    let (detail, value) = arg.split_once(';').unwrap_or((arg, ""));
                    let n = value.parse().unwrap_or(0);
                    Some(Cmd::TuneCiteStyle(match detail {
                        "brackets" => Some(Knob::Brackets(match value { "square" => Brackets::Square, "round" => Brackets::Round, _ => Brackets::Bare })),
                        "raised" => Some(Knob::Raised(value == "on")),
                        "cited" => Some(Knob::Cited(n)),
                        "listed" => Some(Knob::Listed(n)),
                        "first" => Some(Knob::ListedFirst(n)),
                        "initials" => Some(Knob::Initials(match value { "dotspace" => ". ", "dot" => ".", "space" => " ", _ => "" })),
                        _ => None,
                    }))
                }
                "keepstyle" => Some(Cmd::KeepCiteStyle),
                "askstyle" => Some(Cmd::AskCiteStyle(arg.to_string())),
                "candidate" => Some(Cmd::CompleteChoose(arg.parse().ok())),
                // `command:0` opens the first of the person's own commands on 设置 › 命令.
                "command" => Some(Cmd::SelectCommand(arg.parse().unwrap_or(0))),
                // `consent` / `consent:always` / `consent:deny` answers the card that asks about the assistant's tools.
                // It is the conversation that waits for a yes which is answered: the one that writes a manuscript before a paper's and the library's.
                // 停止，用最像的一版 under the call that draws a picture anew.
                "enough" => {
                    let lib = self.lib.as_ref();
                    lib.and_then(|lib| [Talk::Write, Talk::Paper, Talk::Library].into_iter().find(|talk| !lib.chat(*talk).drawing.is_empty()).map(Cmd::EnoughRounds))
                }
                "consent" => {
                    self.lib.as_ref().and_then(|lib| [Talk::Write, Talk::Paper, Talk::Library].into_iter().find_map(|talk| {
                        let chat = lib.chat(talk);
                        let pending = chat.pending.as_ref()?;
                        let consent = match arg { "always" => chat.permissions.always_option(&pending.calls)?, "deny" => Consent::Deny, _ => Consent::Once };
                        Some(Cmd::AnswerTools(talk, consent))
                    }))
                }
                // `stopchat` presses 停止 in the library's conversation, `stopchat:paper` / `stopchat:write` in a paper's / the one that writes.
                // `pet` is a click on the researcher on the box of the library's conversation, `pet:paper` / `pet:write` on a paper's /
                // the one that writes: it says its next line now.
                "pet" => Some(Cmd::Pet(match arg { "paper" => Talk::Paper, "write" => Talk::Write, _ => Talk::Library })),
                // `games` is the menu of a double click on the researcher; `play:trail` / `play:leap` / `play:pairs` /
                // `play:catch` / `play:typos` / `play:shelf` opens that game (`play:` alone, one at random); `playstep:<n>` steps it
                // n times as its clock would, even in a window not in front, Leap jumping over what comes and the catcher going under
                // the lowest paper; `playflip:<n>` clicks the n-th card of Pairs, page of Typos, book of Shelf.
                "games" => {
                    self.open_menu(MenuKind::Games, point(px(40.), px(700.)), cx);
                    None
                }
                "play" => Some(Cmd::Play(crate::play::Do::Start(wisp_core::play::Kind::ALL.into_iter().find(|kind| kind.key() == arg)))),
                "playstep" => {
                    self.play_steps(arg.parse().unwrap_or(1), cx);
                    None
                }
                "playflip" => Some(Cmd::Play(crate::play::Do::Flip(arg.parse().unwrap_or(0)))),
                "stopchat" => Some(Cmd::StopChat(match arg { "paper" => Talk::Paper, "write" => Talk::Write, _ => Talk::Library })),
                // `sendnow:<n>` / `unqueue:<n>`: 立刻发送 / 撤回 of the n-th question that waits over the library's box, from 0
                // (`sendnow:paper;0`, `unqueue:write;0` in a paper's conversation or the one that writes).
                "sendnow" | "unqueue" => self.lib.as_ref().and_then(|lib| {
                    let (talk, arg) = match arg.split_once(';') { Some(("paper", rest)) => (Talk::Paper, rest), Some(("write", rest)) => (Talk::Write, rest), _ => (Talk::Library, arg) };
                    let id = lib.chat(talk).queued.get(arg.parse::<usize>().unwrap_or(0))?.id;
                    Some(if name == "sendnow" { Cmd::SendNow(talk, id) } else { Cmd::Unqueue(talk, id) })
                }),
                // `connector:0` opens the first connector on 设置 › 自定义 (after `settings:customize`).
                "connector" => Some(Cmd::Custom(crate::custom::Do::SelectConnector(arg.parse().unwrap_or(0)))),
                // `skill:0` opens the first skill's page on 设置 › 自定义 (after `settings:skills`); `skill:file;<path>` shows a file of it,
                // `skill:fold;<folder>` puts a folder of its files away or brings it back, `skill:source` / `skill:page` is a Markdown
                // file as its source / as the page it makes, `skill:remove` takes the skill out and `skill:back` is the list again.
                "skill" => {
                    use crate::custom::Do;
                    let (what, rest) = arg.split_once(';').unwrap_or((arg, ""));
                    Some(Cmd::Custom(match what {
                        "file" => Do::ShowSkillFile(rest.to_string()),
                        "fold" => Do::FoldSkillFolder(rest.to_string()),
                        "source" => Do::SkillSource(true),
                        "page" => Do::SkillSource(false),
                        "remove" => Do::RemoveSkill,
                        "back" => Do::BackToSkills,
                        _ => Do::SelectSkill(what.parse().unwrap_or(0)),
                    }))
                }
                // `plugin` opens Wisp Bridge's page on 设置 › 自定义 (after `settings:plugins`), `plugin:back` is the list again,
                // `plugin:runtime` the page of Python 与 R, `plugin:browser-setup` how the browser plugin gets here, and `plugin:<folder>` the page of a plugin that is a tool (`plugin:execute_code`). `plugin-on:<folder>` turns its
                // switch (on asks first: `submit` answers), `plugin-new` makes one from the template, `plugin-try:<folder>`
                // runs the example of its first tool.
                "plugin" => Some(Cmd::Custom(match arg {
                    "back" => crate::custom::Do::BackToPlugins,
                    "runtime" => crate::custom::Do::SelectPlugin(crate::plugins::Page::Runtime),
                    "browser-setup" => crate::custom::Do::SelectPlugin(crate::plugins::Page::Browser),
                    "" => crate::custom::Do::SelectPlugin(crate::plugins::Page::Program(crate::plugins::Program::Bridge)),
                    folder => crate::custom::Do::SelectPlugin(crate::plugins::Page::Tool(folder.to_string())),
                })),
                "plugin-on" => Some(Cmd::Custom(crate::custom::Do::TogglePlugin(arg.to_string()))),
                "plugin-new" => Some(Cmd::Custom(crate::custom::Do::NewPlugin)),
                "plugin-try" => self.plugins.iter().find(|plugin| plugin.folder == arg).and_then(|plugin| plugin.tools.first()).map(|tool| Cmd::Custom(crate::custom::Do::TryPlugin { folder: arg.to_string(), tool: tool.name.clone() })),
                // `signin:0` signs in to the first connector in the browser (a scripted run prints the address instead of opening it); `signout:0` signs out.
                "signin" => Some(Cmd::Custom(crate::custom::Do::SignIn(arg.parse().unwrap_or(0)))),
                "signout" => Some(Cmd::Custom(crate::custom::Do::SignOut(arg.parse().unwrap_or(0)))),
                // Saved like the choice in 设置 › 外观: "light", "dark", or empty for the system's.
                "theme" => Some(Cmd::SetAppearance(arg.to_string())),
                // Typography is saved just as through the appearance controls.
                "fontsize" => arg.parse().ok().map(Cmd::SetFontSize),
                // `fontpicker:cjk` opens the Chinese font's picker, anything else the Latin one's.
                "fontpicker" => {
                    self.toggle_font_picker(if arg == "cjk" { crate::settings::FontSlot::Cjk } else { crate::settings::FontSlot::Latin }, window, cx);
                    return;
                }
                "fontsearch" => {
                    self.search_settings_fonts(arg, cx);
                    return;
                }
                "fontfamily" => Some(Cmd::SetFontFamily(crate::settings::FontSlot::Latin, arg.to_string())),
                "cjkfont" => Some(Cmd::SetFontFamily(crate::settings::FontSlot::Cjk, arg.to_string())),
                "fontreset" => Some(Cmd::ResetTypography),
                "linespacing" => Some(Cmd::SetLineSpacing(match arg { "compact" => wisp_core::settings::Spacing::Compact, "relaxed" => wisp_core::settings::Spacing::Relaxed, _ => wisp_core::settings::Spacing::Standard })),
                "paragraphspacing" => Some(Cmd::SetParagraphSpacing(match arg { "compact" => wisp_core::settings::Spacing::Compact, "relaxed" => wisp_core::settings::Spacing::Relaxed, _ => wisp_core::settings::Spacing::Standard })),
                "textwidth" => Some(Cmd::SetTextWidth(match arg { "narrow" => wisp_core::settings::TextWidth::Narrow, "wide" => wisp_core::settings::TextWidth::Wide, "fill" => wisp_core::settings::TextWidth::Fill, _ => wisp_core::settings::TextWidth::Standard })),
                "density" => Some(Cmd::SetDensity(arg.to_string())),
                "zone" => Some(Cmd::SetJournalZone(arg.to_string())),
                // A filter of the paper list set (`filter:year;last:3`, `filter:impact;5-`, `filter:zone;cas:2`, nothing after the `;` clears it), and 自定义区间…'s dialog (`range:year`, `range:impact`).
                "filter" | "range" => {
                    let (which, value) = arg.split_once(';').unwrap_or((arg, ""));
                    let key = match which { "impact" => FilterKey::Impact, "zone" => FilterKey::Zone, _ => FilterKey::Year };
                    Some(if name == "range" { Cmd::FilterRange(key) } else { Cmd::SetFilter(key, value.to_string()) })
                }
                "contrast" => Some(Cmd::ToggleHighContrast),
                "appearancereset" => Some(Cmd::ResetAppearance),
                "language" => Some(Cmd::SetLanguage(if arg == "en" { Language::En } else { Language::Zh })),
                "record" => Some(Cmd::RecordShortcut(arg.to_string())),
                "update" => Some(Cmd::CheckUpdate),
                // The window's close button: put away while 设置 › 通用 › 后台 is on, else closed (and the app quits), after
                // asking while an answer is under way (`background::ask_first`; the system's dialog, out of a `shot:`).
                "close" => {
                    let keep = crate::background::SUPPORTED && self.settings.keep_running;
                    if !keep && crate::background::ask_first(self.answering_everywhere(cx), window, cx, crate::background::leave) { return }
                    if crate::background::close(self.settings.keep_running, false, window, cx) { crate::background::leave(cx) }
                    return;
                }
                // `addid:<DOI or PMID>` opens 通过 DOI / PMID 添加 with that typed; `submit` then looks it up.
                "addid" => {
                    self.run(Cmd::AddById, window, cx);
                    if let Some(Modal::AddById { input, .. }) = &self.modal { input.update(cx, |input, cx| input.set_text(arg, cx)) }
                    None
                }
                // `addpaste:<file>`: what ⌘V over the list of papers does when the clipboard holds that file's text (`paste_to_add`).
                "addpaste" => {
                    if let Ok(bytes) = std::fs::read(arg) { self.add_pasted(&wisp_core::import::decode(&bytes), window, cx) }
                    None
                }
                "modal" => match arg {
                    "fields" => Some(Cmd::ManageFields),
                    "library" => Some(Cmd::NewLibrary),
                    "add" => Some(Cmd::AddById),
                    "search" => Some(Cmd::NewSearch),
                    "paper" => self.lib.as_ref().and_then(|l| l.selected.clone()).map(Cmd::EditPaper),
                    // 按题目补全 for the selected paper; `submit` then looks, `candidate:0` opens the first record found.
                    "complete" => self.lib.as_ref().and_then(|l| l.selected.clone()).map(Cmd::CompletePaper),
                    // 按 DOI / PMID 补全 for the selected paper: asks at once and opens the record.
                    "complete-id" => self.lib.as_ref().and_then(|l| l.selected.clone()).map(Cmd::CompleteById),
                    _ => None,
                },
                _ => None,
            };
            if let Some(cmd) = cmd { self.run(cmd, window, cx) }
        }
    }
}

/// What `frames` prints of the milliseconds its frames took: the one in the middle, the one only a twentieth were
/// slower than, the slowest, and how many a second that middle one allows.
#[cfg(debug_assertions)]
fn frame_cost(took: &mut [f64]) -> String {
    if took.is_empty() { return "none drawn".into() }
    took.sort_by(f64::total_cmp);
    let at = |share: f64| took[((took.len() - 1) as f64 * share).round() as usize];
    format!("median {:.1} ms, p95 {:.1} ms, max {:.1} ms over {} frames: {:.0} a second at most", at(0.5), at(0.95), at(1.), took.len(), 1000. / at(0.5).max(0.001))
}

#[cfg(all(test, debug_assertions))]
mod tests {
    #[test]
    fn frame_cost_reads_the_middle_and_the_slow_end() {
        let mut took: Vec<f64> = (1..=21).rev().map(f64::from).collect();
        assert_eq!(super::frame_cost(&mut took), "median 11.0 ms, p95 20.0 ms, max 21.0 ms over 21 frames: 91 a second at most");
        assert_eq!(super::frame_cost(&mut []), "none drawn");
    }
}
