//! The command palette (⌘K / Ctrl+K): one box over the window that finds a command, or a paper of the
//! open library, by a few letters. On the home page, where no library is open, the papers are those of every
//! library on the shelf, each row naming its library (`wisp_core::shelf_find`, read when the palette opens).
//! Every row ends in a `Cmd`: the palette does nothing a click cannot.
//!
//! 「从其他文献库复制文献…」 turns the palette of an open library into a finder (`Palette::elsewhere`): no commands, the
//! papers of the other libraries on the shelf that this one does not hold, and a row asks about copying its paper
//! here (`transfer.rs`). It is the person's way to bring a paper in from any page, 写作 included, without leaving it.

use crate::app::{Cmd, ExportKind, Page, Workspace};
use crate::hidden::Do as Hidden;
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::settings::SettingsPage;
use crate::shortcuts;
use crate::theme::{self, text_px, Accent, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashSet;
use std::sync::Arc;
use wisp_core::model::Paper;
use wisp_core::shelf_find::{self, Shelf};
use wisp_core::{filter, libraries};

/// The most papers listed: more than the eye takes in, and one more word narrows them.
const PAPERS: usize = 50;
/// The most settings listed: they stand among the commands, before the papers.
const SETTINGS: usize = 6;

pub struct Row {
    pub icon: &'static str,
    pub label: SharedString,
    /// A command's shortcut, or a paper's authors and year.
    pub note: SharedString,
    /// The library a paper found on the home page is in: its name and colour.
    pub place: Option<(SharedString, Accent)>,
    pub cmd: Cmd,
}

pub struct Palette {
    pub input: Entity<TextInput>,
    pub rows: Vec<Row>,
    /// How many of the rows are commands; the papers come after them, under a line.
    pub commands: usize,
    /// The row the arrow keys are on; Enter takes it.
    pub active: usize,
    pub scroll: ScrollHandle,
    /// The finder of the other libraries' papers (`Workspace::find_to_copy`): a row copies its paper into the open
    /// library, once the person agreed.
    pub elsewhere: bool,
    /// On the home page, the papers of every library on the shelf once they are read; `None` while they are. In the
    /// finder, those of the other libraries that the open one does not hold.
    shelf: Option<Arc<Shelf>>,
    /// The reading of the shelf, stopped when the palette is put away.
    _reading: Option<Task<()>>,
    _typed: Subscription,
}

/// Whether a label holds every word typed, whatever the case.
fn holds(label: &str, query: &str) -> bool {
    let label = label.to_lowercase();
    query.to_lowercase().split_whitespace().all(|word| label.contains(word))
}

fn title(paper: &Paper) -> SharedString {
    if paper.title.is_empty() { t("（无题目）").to_string().into() } else { paper.title.clone().into() }
}

fn byline(paper: &Paper) -> SharedString {
    format!("{} {}", crate::i18n::short_authors(paper), paper.year.map_or(String::new(), |year| year.to_string())).trim().to_string().into()
}

/// A DOI as two records of one paper share it, whatever the case; empty for none.
fn doi_key(doi: &str) -> String {
    doi.trim().to_lowercase()
}

/// The papers of the shelf read that `query` finds, those whose title says its words first, each row naming its
/// library and ending in what `cmd` makes of the library and the paper.
fn shelf_rows(shelf: &Shelf, query: &str, cmd: impl Fn(String, String) -> Cmd) -> Vec<Row> {
    let found = shelf_find::find(&shelf.papers, query, PAPERS).into_iter().filter_map(|at| {
        let one = &shelf.papers[at];
        let (library, name, color) = shelf.library(one.library)?;
        Some(Row { icon: "file-text", label: title(&one.paper), note: byline(&one.paper), place: Some((name.to_string().into(), theme::accent_of(color))), cmd: cmd(library.to_string(), one.paper.id.clone()) })
    });
    found.collect()
}

/// Whether a row hides a library by name.
fn hides(row: &Row) -> bool {
    matches!(row.cmd, Cmd::Hidden(Hidden::Hide(_)))
}

impl Workspace {
    /// Open the palette, or put it away again.
    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() { return self.close_palette(window, cx) }
        self.open_palette(false, window, cx);
    }

    /// 从其他文献库复制文献: the palette as a finder of the papers of the other libraries on the shelf. Only in a
    /// library, and only the person's: no assistant is given this (写作's least of all, `tools::writing_catalog`).
    pub(crate) fn find_to_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lib.as_ref().is_none_or(|lib| lib.info.draft) { return }
        if self.move_targets().is_empty() { return self.fail(t("还没有别的文献库可以复制过来。"), cx) }
        self.open_palette(true, window, cx);
    }

    fn open_palette(&mut self, elsewhere: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let home = self.lib.is_none();
        let input = cx.new(|cx| {
            let mut input = TextInput::new(if elsewhere { "搜索其他文献库里的文献：题目、作者、标签…" } else if home { "输入命令，或搜索所有文献库里的文献…" } else { "输入命令，或搜索文献的题目、作者、标签…" }, cx);
            // The arrow keys move in the rows, and Esc closes the palette alone.
            input.choosing = true;
            input
        });
        let typed = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| this.palette_event(*event, window, cx));
        input.read(cx).focus(window);
        let (rows, commands) = self.palette_rows("", elsewhere);
        let reading = (home || elsewhere).then(|| self.palette_read_shelf(cx));
        self.palette = Some(Palette { input, rows, commands, active: 0, scroll: ScrollHandle::new(), elsewhere, shelf: None, _reading: reading, _typed: typed });
        cx.notify();
    }

    /// Read the papers of every library on the shelf off the main thread, and find among them what is typed by then.
    /// In a library (the finder) the others are read, and a paper the library holds already is left out: the same
    /// record or the same DOI, as `@` leaves it out of another library's papers (`elsewhere_hits`).
    fn palette_read_shelf(&self, cx: &mut Context<Self>) -> Task<()> {
        let own = self.lib.as_ref().map(|lib| lib.info.id.as_str());
        let shelf: Vec<libraries::LibraryInfo> = self.settings.shelf(&self.libraries).into_iter().filter(|info| Some(info.id.as_str()) != own).cloned().collect();
        let held: HashSet<String> = self.lib.iter().flat_map(|lib| &lib.papers).flat_map(|paper| [paper.id.clone(), doi_key(&paper.doi)]).filter(|key| !key.is_empty()).collect();
        let work = cx.background_executor().spawn(async move {
            let mut shelf = shelf_find::read(&shelf);
            if !held.is_empty() { shelf.papers.retain(|one| !held.contains(&one.paper.id) && !held.contains(&doi_key(&one.paper.doi))) }
            shelf
        });
        cx.spawn(async move |this, cx| {
            let shelf = Arc::new(work.await);
            this.update(cx, |this, cx| {
                let Some((query, elsewhere)) = this.palette.as_ref().map(|palette| (palette.input.read(cx).text().to_string(), palette.elsewhere)) else { return };
                if let Some(palette) = this.palette.as_mut() { palette.shelf = Some(shelf) }
                // The papers come after the commands: the row the arrow keys are on stays where it is.
                let (rows, commands) = this.palette_rows(&query, elsewhere);
                if let Some(palette) = this.palette.as_mut() {
                    palette.active = palette.active.min(rows.len().saturating_sub(1));
                    (palette.rows, palette.commands) = (rows, commands);
                }
                cx.notify();
            })
            .ok();
        })
    }

    /// A paper found on the home page: its library opened, and the paper in it, as one named in an import's report.
    pub(crate) fn open_paper_in(&mut self, library: String, paper: String, window: &mut Window, cx: &mut Context<Self>) {
        self.run(Cmd::OpenLibrary(library.clone()), window, cx);
        // Not opened (its folder is gone, its database is a newer build's): said by the opening.
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return }
        self.run(Cmd::OpenImported(paper), window, cx);
    }

    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        window.focus(&self.focus);
        cx.notify();
    }

    pub(crate) fn palette_event(&mut self, event: InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.as_ref() else { return };
        match event {
            InputEvent::Changed => {
                let query = palette.input.read(cx).text().to_string();
                let (rows, commands) = self.palette_rows(&query, palette.elsewhere);
                if let Some(palette) = self.palette.as_mut() {
                    (palette.rows, palette.commands, palette.active) = (rows, commands, 0);
                    palette.scroll.scroll_to_item(0);
                }
            }
            InputEvent::Up | InputEvent::Down if !palette.rows.is_empty() => {
                let count = palette.rows.len();
                let active = (palette.active + if event == InputEvent::Up { count - 1 } else { 1 }) % count;
                if let Some(palette) = self.palette.as_mut() {
                    palette.active = active;
                    palette.scroll.scroll_to_item(active);
                }
            }
            InputEvent::Submit => return self.palette_take(palette.active, window, cx),
            InputEvent::Cancel => return self.close_palette(window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// Carry out a row. With nothing found the palette stays, for other words.
    pub fn palette_take(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.as_ref().is_none_or(|palette| at >= palette.rows.len()) { return }
        if self.palette.as_ref().is_some_and(|palette| hides(&palette.rows[at])) { return self.palette_hide(at, window, cx) }
        let Some(row) = self.palette.take().and_then(|palette| palette.rows.into_iter().nth(at)) else { return };
        window.focus(&self.focus);
        // Whatever is not a page or a choice of the settings is done in the library under them.
        if self.settings_view.is_some() && !matches!(row.cmd, Cmd::OpenSettings(_) | Cmd::SeekSetting(_) | Cmd::SetAppearance(_)) { self.close_settings(window, cx) }
        self.run(row.cmd, window, cx);
    }

    /// A library hidden from its row: the palette stays, on the next library, so several are hidden one after the other.
    fn palette_hide(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.as_ref() else { return };
        let (cmd, nth) = (palette.rows[at].cmd.clone(), palette.rows[..at].iter().filter(|row| hides(row)).count());
        self.run(cmd, window, cx);
        let Some((query, elsewhere)) = self.palette.as_ref().map(|palette| (palette.input.read(cx).text().to_string(), palette.elsewhere)) else { return };
        let (rows, commands) = self.palette_rows(&query, elsewhere);
        let left: Vec<usize> = rows.iter().enumerate().filter(|(_, row)| hides(row)).map(|(i, _)| i).collect();
        // None left to hide, the next row would show them all again: not what one more Enter means.
        let Some(&active) = left.get(nth).or(left.last()) else { return self.close_palette(window, cx) };
        // On the home page the papers of every library are read again, without the hidden one's.
        let reading = self.lib.is_none().then(|| self.palette_read_shelf(cx));
        let Some(palette) = self.palette.as_mut() else { return };
        (palette.rows, palette.commands, palette.active, palette.shelf, palette._reading) = (rows, commands, active, None, reading);
        palette.scroll.scroll_to_item(active);
        palette.input.read(cx).focus(window);
        cx.notify();
    }

    /// What `query` finds: the commands on offer where the window is, then the open library's papers
    /// (only once something is typed). The second value is how many are commands. The finder (`elsewhere`) has no
    /// commands: the papers of the other libraries, each to be copied here.
    fn palette_rows(&self, query: &str, elsewhere: bool) -> (Vec<Row>, usize) {
        if elsewhere {
            let shelf = self.palette.as_ref().and_then(|palette| palette.shelf.as_ref());
            return (shelf.map_or(vec![], |shelf| shelf_rows(shelf, query, Cmd::AskCopyIn)), 0);
        }
        let key = |id: &str| if id.is_empty() { String::new() } else { shortcuts::pretty(&shortcuts::key_of(id, &self.settings.shortcuts)) };
        // (icon, label, the shortcut that does the same, command). A fixed label is a key of `locales/en.json`.
        let mut fixed: Vec<(&'static str, &'static str, &'static str, Cmd)> = vec![];
        if let Some(lib) = self.lib.as_ref().filter(|lib| lib.info.draft) {
            // A conversation not yet made a library: its one step on, and the way back.
            if lib.selected.is_some() { fixed.extend([("panel-left", "展开 / 收起文献详情", "detail", Cmd::ToggleWide), ("expand", "进入 / 退出阅读模式", "reading", Cmd::ToggleReading)]) }
            fixed.push(("arrow-left", "回到首页", "home", Cmd::GoHome));
        } else if let Some(lib) = self.lib.as_ref() {
            fixed.extend(crate::library::VIEWS.into_iter().map(|(_, icon, label, view)| (icon, label, "", Cmd::SetView(view))));
            fixed.extend([
                ("sparkle", "助手", "ask", Cmd::SetPage(Page::Ask)),
                ("search", "检索", "", Cmd::SetPage(Page::Sources)),
                ("scroll-text", "简报", "", Cmd::SetPage(Page::Bulletins)),
                ("list-todo", "筛选", "", Cmd::SetPage(Page::Screen)),
                ("scan-text", "提取", "", Cmd::SetPage(Page::Extract)),
                ("pen-line", "写作", "", Cmd::SetPage(Page::Write)),
                ("image", "图片库", "", Cmd::SetPage(Page::Figures)),
                ("flask-conical", "方法库", "", Cmd::SetPage(Page::Methods)),
                ("quote", "导言库", "", Cmd::SetPage(Page::Intros)),
                ("notebook-text", "笔记", "", Cmd::SetPage(Page::Notes)),
                ("bin", "回收站", "", Cmd::SetPage(Page::Trash)),
                ("plus", "通过 DOI / PMID / 网址添加…", "add", Cmd::AddById),
                ("plus", "导入 PDF、EPUB、Word 等文件…", "import-pdf", Cmd::ImportPdfs),
                ("plus", "导入文件夹…", "", Cmd::ImportFolder),
                ("plus", "导入题录文件…", "", Cmd::ImportReferences),
                ("plus", "从 Zotero 导入…", "", Cmd::ImportZotero),
                ("plus", "手动录入…", "", Cmd::AddManual),
            ]);
            if lib.zotero_since.followed { fixed.push(("plus", "查看 Zotero 的更新", "", Cmd::ZoteroSince(crate::zotero_since::Do::Look))) }
            // A paper another library holds is brought in by the person, from whatever page (`find_to_copy`).
            if self.settings.shelf(&self.libraries).iter().any(|info| info.id != lib.info.id) { fixed.push(("copy", "从其他文献库复制文献…", "", Cmd::FindToCopy)) }
            fixed.extend([
                ("search", "新建检索式", "", Cmd::NewSearch),
                ("sliders", "自定义词条", "", Cmd::ManageFields),
                ("panel-left", "显示 / 收起侧边栏", "sidebar", Cmd::ToggleSidebar),
            ]);
            if lib.selected.is_some() { fixed.extend([("panel-left", "展开 / 收起文献详情", "detail", Cmd::ToggleWide), ("expand", "进入 / 退出阅读模式", "reading", Cmd::ToggleReading)]) }
            // The other way of writing, where the manuscript is in view (the switch beside the outline's title).
            if lib.page == Page::Write && !lib.reading {
                use crate::write_agent::Do;
                fixed.push(if self.settings.agent_writing { ("pen-line", "换到「自己写」", "write-mode", Cmd::Agent(Do::Mode(false))) } else { ("sparkle", "换到「助手写」", "write-mode", Cmd::Agent(Do::Mode(true))) });
            }
            // The PDF on show is searched; no key beside it, since beside the full list the search key is the list's.
            if lib.selected.is_some() && lib.book_shown() { fixed.push(("search", "在书里查找", "", Cmd::PdfFind(true))) } else if lib.selected.is_some() && lib.pdf.is_some() && lib.pdf_on_show() { fixed.push(("search", "在 PDF 里查找", "", Cmd::PdfFind(true))) }
            // A paper asked about with its PDF beside: the two change places.
            if lib.selected.is_some() && lib.tab == crate::app::Tab::Ask && lib.split && !self.settings.floating.on { fixed.push(("arrow-left-right", "交换 PDF 与提问的位置", "", Cmd::SwapPanes)) }
            fixed.push(("arrow-left", "回到所有文献库", "home", Cmd::GoHome));
        } else {
            fixed.push(("sparkle", "助手：新对话", "ask", Cmd::Draft(crate::draft::Do::Begin)));
            fixed.push(("plus", "新建文献库", "new-library", Cmd::NewLibrary));
            fixed.push(("library", "导入文献库", "", Cmd::ImportLibrary));
            fixed.push(("folder-open", "加入共享文件夹", "", Cmd::ShareJoin));
            fixed.push(("star", "所有文献库的收藏", "", Cmd::Collected(crate::collected::Do::Open)));
            fixed.push(("scroll-text", "所有文献库的简报", "", Cmd::Bulletin(crate::bulletins::Do::Shelf(crate::bulletin_shelf::Do::Open))));
            fixed.push(("notebook-text", "所有文献库的笔记", "", Cmd::Notebook(crate::notebook::Do::Open)));
            fixed.push(("pen-line", "写作：所有稿件", "", Cmd::Written(crate::written::Do::Open)));
            fixed.push(("files", "PDF：合并、拆分、删页、签名", "", Cmd::PdfMode(crate::pdf_mode::Do::Open)));
            fixed.push(("languages", "翻译文档：PDF、Word、PPT、EPUB、Markdown", "", Cmd::FileTranslate(crate::file_translate::Do::Open)));
            fixed.push(("shrink", "压缩文档：PDF、Word、PPT、Excel", "", Cmd::Compress(crate::compress::Do::Open)));
            fixed.push(("arrow-left-right", "转换文档：PDF 与 Word、PPT 互转", "", Cmd::Convert(crate::convert::Do::Open)));
            fixed.push(("image", "图片转 SVG：把 PNG、JPEG 重画成矢量图", "", Cmd::ToSvg(crate::to_svg::Do::Open)));
            fixed.push(("message-square", "助手：所有对话", "", Cmd::Talks(crate::talks::Do::Open)));
            fixed.push(("pen-line", "写一篇稿件", "", Cmd::Draft(crate::draft::Do::Write)));
        }
        fixed.push(("app-window", "新建窗口", "new-window", Cmd::NewWindow));
        fixed.push(("folder-open", "数据目录", "", Cmd::RevealFolder));
        // Typed in either language, a fixed label is found.
        let mut rows: Vec<Row> = fixed.into_iter().filter(|(_, label, ..)| holds(&format!("{} {label}", t(label)), query)).map(|(icon, label, shortcut, cmd)| Row { icon, label: t(label).to_string().into(), note: key(shortcut).into(), place: None, cmd }).collect();
        // A label put together is found by `also` too: its words in the other language.
        let mut made = |icon: &'static str, label: String, also: &str, shortcut: &str, cmd: Cmd| {
            if holds(&format!("{label} {also}"), query) { rows.push(Row { icon, label: label.into(), note: key(shortcut).into(), place: None, cmd }) }
        };
        if self.shelvable().is_some() {
            made("library", t("收进文献库…").to_string(), "收进文献库 入库 建成文献库 add to library save", "shelve", Cmd::Shelve(crate::shelve::Do::Ask))
        } else if let Some(id) = self.lib.as_ref().filter(|lib| lib.info.draft).map(|lib| lib.info.id.clone()) { made("library", t("建成文献库…").to_string(), "建成文献库 make library promote", "", Cmd::Draft(crate::draft::Do::Promote(id))) }
        if self.lib.as_ref().is_some_and(|lib| !lib.info.draft) {
            made("export", tf!("导出：{}", "Export: {}", "BibTeX（.bib）"), "导出 export", "", Cmd::Export(ExportKind::Bibtex));
            made("export", tf!("导出：{}", "Export: {}", "EndNote（.xml）"), "导出 export enl enw", "", Cmd::Export(ExportKind::EndNote));
            made("export", tf!("导出：{}", "Export: {}", t("表格（.csv）")), "导出 表格 export spreadsheet", "", Cmd::Export(ExportKind::Csv));
            if let Some(id) = self.lib.as_ref().map(|lib| lib.info.id.clone()) {
                made("export", tf!("导出：{}", "Export: {}", t("整个文献库，含 PDF（.wispstudy）…")), "导出 文献库 export library wispstudy", "", Cmd::ExportLibrary(id.clone(), true));
                made("export", tf!("导出：{}", "Export: {}", t("整个文献库，不含 PDF（.wispstudy）…")), "导出 文献库 export library wispstudy", "", Cmd::ExportLibrary(id, false));
            }
        }
        // 延伸出新库 (`derive.rs`) from inside a library: the papers marked, or what the list shows when it is narrowed.
        if let Some(lib) = self.lib.as_ref().filter(|lib| !lib.info.draft) { made("git-branch", t("延伸出新库…").to_string(), "延伸出新库 分出 新建文献库 复制到新库 筛选 new library from this one split branch", "", Cmd::Derive(crate::derive::Do::Ask(lib.info.id.clone(), lib.marked.clone()))) }
        // 文库组 (`groups.rs`): an empty one, to drag libraries into. Where the libraries are, on the home page.
        if self.lib.is_none() { made("folder-open", t("新建文库组…").to_string(), "新建文库组 分组 文件夹 new library group folder", "", Cmd::Groups(crate::groups::Do::New(vec![]))) }
        let open = self.lib.as_ref().map(|lib| lib.info.id.as_str());
        // The marked libraries hidden or shown, all with this one row (`hidden.rs`); before the rows that name one.
        let marked = self.settings.marked_count(&self.libraries);
        if marked > 0 {
            let (icon, label) = if self.settings.hiding { ("eye", tn!("显示隐藏的文献库（{n} 个）", "Show hidden libraries ({n})", marked, "library")) } else { ("eye-off", tn!("隐藏已标记的文献库（{n} 个）", "Hide marked libraries ({n})", marked, "library")) };
            made(icon, label, "隐藏 显示 文献库 演示 截图 hide show hidden libraries demo screenshot", "", Cmd::Hidden(Hidden::All(!self.settings.hiding)));
        }
        for info in self.libraries.iter().filter(|info| Some(info.id.as_str()) != open && !self.settings.hides(&info.id)) {
            if info.draft { made("message-square", tf!("打开对话：{}", "Open conversation: {}", info.name), "打开对话 open conversation", "", Cmd::Draft(crate::draft::Do::Open(info.id.clone()))) } else { made("library", tf!("打开文献库：{}", "Open library: {}", info.name), "打开文献库 open library", "", Cmd::OpenLibrary(info.id.clone())) }
        }
        // Which ones those are, a row for each library, once something is typed: they would double the list that stands there before.
        if !query.trim().is_empty() {
            for info in self.settings.shelf(&self.libraries) {
                if self.settings.marked(&info.id) { made("eye", tf!("不再隐藏：{}", "Stop hiding: {}", info.name), "不再隐藏文献库 stop hiding library", "", Cmd::Hidden(Hidden::Unhide(info.id.clone()))) } else { made("eye-off", tf!("隐藏文献库：{}", "Hide library: {}", info.name), "隐藏文献库 演示 截图 hide library demo screenshot", "", Cmd::Hidden(Hidden::Hide(info.id.clone()))) }
            }
        }
        for (label, also, value) in [("跟随系统", "system", ""), ("浅色", "light", "light"), ("深色", "dark", "dark")] { made("palette", tf!("外观：{}", "Appearance: {}", t(label)), &format!("外观 主题 {label} appearance theme {also}"), "", Cmd::SetAppearance(value.into())) }
        for (key, label) in wisp_core::page_color::CHOICES { made("palette", tf!("PDF 页面颜色：{}", "PDF page color: {}", t(label)), &format!("页面颜色 底色 背景 护眼 夜间 深色 反色 {label} page color background sepia night dark invert {key}"), "", Cmd::PdfColor(key.into())) }
        made("compass", t("新手引导").to_string(), "新手引导 教程 上手 tour getting started onboarding", "", Cmd::Tour(crate::tour::Do::Begin));
        for page in SettingsPage::shown() { made(page.icon(), tf!("设置 › {}", "Settings › {}", page.title()), "设置 settings", if page == SettingsPage::General { "settings" } else { "" }, Cmd::OpenSettings(page)) }
        // A setting itself, by its name or a word it is known by (`settings_find.rs`): its page opens with the row marked.
        rows.extend(crate::settings_find::named(query, SETTINGS).into_iter().map(|entry| Row { icon: entry.page.icon(), label: entry.shown().into(), note: tf!("设置 › {}", "Settings › {}", entry.place()).into(), place: None, cmd: Cmd::SeekSetting(entry) }));
        // The words looked for through the whole library: full texts, marks, notes (`library_find.rs`).
        if !query.trim().is_empty() && self.lib.as_ref().is_some_and(|lib| !lib.info.draft) { rows.push(Row { icon: "file-text", label: tf!("在全文和标注里找「{}」", "Find “{}” in full texts and marks", query.trim()).into(), note: SharedString::default(), place: None, cmd: Cmd::LibraryFind(crate::library_find::Do::Query(query.trim().to_string())) }) }
        // Writing, the outline comes first: a section or a heading of the manuscript by its words or its number
        // (`3.2`), however long the outline is.
        if !query.trim().is_empty() && let Some(lib) = self.lib.as_ref().filter(|lib| lib.page == Page::Write) && let Some(manuscript) = lib.writing.current() {
            let sections = &manuscript.sections;
            let outline = wisp_core::manuscript::contents(sections).into_iter().filter_map(|entry| {
                let section = &sections[entry.at];
                let name = entry.head.as_ref().map_or(section.name.as_str(), |head| head.name.as_str());
                let label = format!("{} {name}", entry.number);
                if !holds(&format!("{label} 跳到 大纲 go to outline"), query) { return None }
                let (note, cmd) = match entry.head {
                    Some(head) => (section.name.clone(), Cmd::PickHeading(section.id.clone(), head.line.start)),
                    None => (String::new(), Cmd::PickSection(section.id.clone())),
                };
                Some(Row { icon: "list", label: label.into(), note: note.into(), place: None, cmd })
            });
            rows.splice(0..0, outline.collect::<Vec<_>>());
        }
        let commands = rows.len();
        if !query.trim().is_empty() && let Some(lib) = self.lib.as_ref() {
            // The words are looked for where the list's search box looks: title, authors, tags, abstract, notes.
            rows.extend(lib.papers.iter().filter(|paper| filter::says(paper, query)).take(PAPERS).map(|paper| Row {
                icon: "file-text",
                label: title(paper),
                note: byline(paper),
                place: None,
                // The paper opens beside the page in view, as one named in an import's report does.
                cmd: Cmd::OpenImported(paper.id.clone()),
            }));
        } else if self.lib.is_none() && let Some(shelf) = self.palette.as_ref().and_then(|palette| palette.shelf.as_ref()) {
            // The home page: the same words through every library on the shelf, those whose title says them first.
            rows.extend(shelf_rows(shelf, query, Cmd::OpenPaperIn));
        }
        (rows, commands)
    }

    pub fn render_palette(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let rows: Vec<AnyElement> = palette
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                // The line over the papers is inside the first one's cell: the n-th child stays the n-th row for the arrow keys' scrolling.
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .when(i == palette.commands && i > 0, |d| d.child(div().flex_none().h(px(1.)).mx(px(6.)).my(px(4.)).bg(Theme::line())))
                    .child(
                        div()
                            .id(("palette-row", i))
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(10.))
                            .h(text_px(32.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(|s| s.bg(Theme::hover()))
                            .when(i == palette.active, |d| d.bg(Theme::hover()))
                            .on_click(cx.listener(move |this, _, window, cx| this.palette_take(i, window, cx)))
                            .child(ui::icon(row.icon, 16., Theme::text_secondary()))
                            .child(div().flex_1().min_w_0().truncate().child(row.label.clone()))
                            .child(div().flex_none().max_w(px(if row.place.is_some() { 160. } else { 220. })).truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(row.note.clone()))
                            .when_some(row.place.clone(), |d, (name, accent)| {
                                d.child(div().flex().flex_none().max_w(px(140.)).items_center().gap(px(5.)).px(px(6.)).py(px(1.)).rounded(px(5.)).bg(accent.soft()).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(div().flex_none().size(px(6.)).rounded_full().bg(accent.strong())).child(div().min_w_0().truncate().child(name)))
                            }),
                    )
                    .into_any_element()
            })
            .collect();
        let found = !rows.is_empty();
        // On the home page and in the finder, words typed before the shelf is read: its papers are on their way.
        let typed = !palette.input.read(cx).text().trim().is_empty();
        let reading = (self.lib.is_none() || palette.elsewhere) && palette.shelf.is_none() && typed;
        let nothing = if reading { "正在读取各文献库的文献…" } else if !palette.elsewhere { "没有匹配的命令或文献" } else if typed { "其他文献库里没有匹配的文献（这里已有的不列出）" } else { "输入几个字，找其他文献库里的文献；选一篇，确认后复制到这个文献库。" };
        let card = ui::dialog(600.)
            .max_h(px(440.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex().flex_none().items_center().gap(px(10.)).h(text_px(46.)).px(px(16.)).child(ui::icon("search", 16., Theme::text_tertiary())).child(div().flex().flex_1().min_w_0().child(palette.input.clone())))
            .child(div().flex_none().h(px(1.)).bg(Theme::line()))
            .child(div().id("palette-rows").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().track_scroll(&palette.scroll).p(px(6.)).children(rows).when(!found, |d| d.child(div().px(px(10.)).py(px(8.)).text_color(Theme::text_tertiary()).child(t(nothing)))));
        Some(
            div()
                .id("palette-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(96.))
                .bg(Theme::scrim())
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_palette(window, cx)))
                .child(card)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::holds;

    #[test]
    fn every_word_typed_is_looked_for_whatever_the_case() {
        assert!(holds("Open settings 打开设置", "SET open"));
        assert!(holds("Open settings 打开设置", "设置"));
        assert!(holds("anything", "  "));
        assert!(!holds("Open settings 打开设置", "open library"));
    }
}
