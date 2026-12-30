//! The popup menus: what each holds (`Workspace::open_menu`, from a `MenuKind`) and where it stands by what
//! opened it (`menu_place`). A row of a menu is a `Cmd` like any other click, or stands for a second level beside it
//! (`MenuItem::fold`, `Under`); `home.rs` draws the menu.

use crate::app::{Cmd, ExportKind, FilterKey, Talk, Workspace};
use crate::context::Nav;
use crate::listening::{podcast_files, podcast_list};
use crate::viewers::MAX_PINS;
use crate::i18n::t;
use crate::pdf::{Split, Zoom, ZoomTo};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::rc::Rc;
use std::time::Duration;
use wisp_core::ai;
use wisp_core::filter::{self, Filters};
use wisp_core::model::*;
use wisp_core::settings::Task;
use wisp_core::{compact, time};

#[derive(Clone, Debug, PartialEq)]
pub enum MenuKind {
    Add,
    Filter(FilterKey),
    Sort,
    /// The columns of the paper table: which are on show (a right click on their names).
    Columns,
    Export,
    /// What the side column's record is written as (`audit_handed.rs`).
    AuditExport,
    /// 写作's reference list: its cited papers as a file.
    CitedExport,
    Reading(String),
    Screening(String),
    LibraryCard(String),
    /// A group's heading on the home page (`groups.rs`): another name, folded or open, taken apart.
    Group(String),
    /// A conversation of the home page's 最近对话: rename it, make it a library, remove it.
    Draft(String),
    /// The sections of the manuscript an answer can be added to: the text, or `None` for what is selected in the library's conversation.
    InsertInto(Option<String>),
    /// Which model a task uses (设置 › AI).
    TaskModel(Task),
    /// 提取: the model to read what the last run left with.
    ExtractRetry,
    /// 提问目录: the questions of a conversation, to go back to one (`asked.rs`).
    Asked(crate::app::Talk),
    /// 圆桌: the model a guest speaks with, by the guest's number (`roundtable.rs`).
    GuestModel(usize),
    /// What 圆桌's record is written out as.
    RoundtableExport,
    /// 筛选记录: the latest writes of 筛选, each to be taken back (`screen_record.rs`).
    ScreenRecord,
    /// The orders 筛选's queue can be in (`screening::ORDERS`).
    ScreenOrder,
    /// The services a provider can be added from (设置 › AI › 模型).
    AddProvider,
    /// How hard the n-th model of the provider on show thinks.
    ModelEffort(usize),
    /// Default thinking effort for chat conversations (设置 › AI › 任务 › 助手).
    DefaultChatEffort,
    /// Per-conversation thinking effort for a chat box.
    ChatEffort(crate::app::Place),
    /// How much the model of the conversations takes in, from the ring beside its name.
    ChatContext(crate::app::Place),
    /// What kind of model the candidate in `new_model` is to be added as (设置 › AI › 模型).
    NewModelKind,
    /// 工具 › 翻译: the language the files are translated into, and the model (`file_translate.rs`).
    FileLanguage,
    FileModel,
    /// The model pictures are drawn anew with, on 工具 › 图片转 SVG.
    SvgModel,
    /// PDF 模式: what 导出… saves, a file put in, the pages chosen (`pdf_mode.rs`).
    PdfExport,
    PdfFile(usize),
    PdfPages,
    /// How large the PDF's pages are drawn.
    PdfZoom,
    /// 页面颜色 of the PDFs (`page_color::CHOICES`), from the zoom's menu and ⋯.
    PdfColor,
    /// Whether the PDF is shown twice, side by side or one over the other.
    PdfSplit,
    /// The tools the PDF's bar had no room for on its one line (`Workspace::more_items`).
    PdfMore,
    /// What the translation of a file (its resource id) can be saved as.
    FacingSave(String),
    /// The paragraphs of a file's translation with something to look at, each a way to it (`facing_look.rs`).
    FacingRemarks(String),
    /// What can be done with one translated paragraph of a file, by its place among the file's: 重译这一段, 修改译文….
    FacingPiece(String, usize),
    /// The papers kept beside that the window has no room for (`+N` on the last pane's bar): one chosen is shown there.
    Panes,
    /// 版面: how the papers on show are read (#194).
    Layout,
    /// Which of the paper's PDFs is read: its main text or one of its attachments.
    PdfFiles,
    /// 写作: the library's manuscripts, one section's own, export, and the language.
    Manuscripts,
    Section(String),
    ManuscriptExport,
    /// 导出 › 只导出一节…: the sections of the manuscript, each leading to `SectionExport`.
    ExportParts,
    /// 导出 › 排版…: how its Word and LaTeX files are laid out (`typeset::LAYOUTS`).
    ManuscriptLayout,
    /// What a section with what is under it is written out as (#825).
    SectionExport(String),
    WriteLanguage,
    /// The card under the manuscript's title: the title, its requirement and the memories 写作 is given (`write_about.rs`).
    ManuscriptAbout,
    /// 工具 › 翻译: the prompt, written in a card under its button (`file_translate.rs`).
    FilePrompt,
    /// What the bar over a manuscript has no room for in a narrow column (`manuscripts::BAR_NO_TOOLS`).
    ManuscriptMore,
    /// 插入表格: the tables there are to begin with.
    InsertTable,
    /// 小游戏: what a double click on the researcher offers (`play.rs`).
    Games,
    /// 译文对照: the language the manuscript is read beside.
    WriteFacingLanguage,
    /// 术语: the language of the glossary's other side.
    GlossaryLanguage,
    /// 译成…: the language the card's text is translated into.
    WriteAssistTarget,
    /// 译成…, 换个说法 and 重译本句: who writes the versions (`Settings::compare_models`), the task's own model
    /// while none is chosen.
    CompareModels(Task),
    /// 翻译: the manuscript's versions to work on and the languages to make one in; 导出译稿 and ⋯ in the version's head.
    TranslateLanguage,
    TranslateExport,
    TranslateMore,
    /// 换个模型全部重译…: the models a version can be translated anew with.
    TranslateRedo,
    /// 设置 › 写作: default manuscript language and default translation target language.
    DefaultWriteLanguage,
    DefaultFacingLanguage,
    /// 写作: which papers the candidates come from.
    WriteNarrow,
    /// The menus a right click opens (`src/context.rs`): on a paper of a list, a paper in the trash, a file
    /// of the selected paper, a tag of the sidebar, a past conversation (of the paper or the library), a
    /// text that can be selected (the whole of it), an answer (of which conversation, and its text).
    Paper(String),
    /// The ⋯ of the 信息 tab's row of actions: the paper's filing and removing, as its right-click menu names them.
    PaperMore(String),
    /// 复制引用 of the 信息 tab: the paper as a line for somebody else, whole or as short as a slide wants it (#749).
    PaperCite(String),
    /// 收进文献库: where the PDF read in this conversation goes (shelve.rs).
    Shelve(String),
    /// Several papers marked in the list.
    Papers(Vec<String>),
    Trashed(String),
    /// Several papers chosen in the trash (`Library::trash_chosen`).
    TrashedMany(Vec<String>),
    File(String),
    Tag(String),
    /// The order of the sidebar's tags.
    TagOrder,
    /// A tag of the paper in the detail panel, clicked there: the paper, the tag.
    PaperTag(String, String),
    Conversation(Talk, String),
    Text(String),
    Answer(Talk, String),
    /// A piece of the manuscript read through: its section, the piece, whether beside the translation (`write_read.rs`).
    ReadPiece(String, usize, bool),
    /// 探索's canvas (`explore.rs`): a right click on its ground, with the point of the canvas an idea made there
    /// is to stand at, and on an idea, by its number.
    ExploreGround((f32, f32)),
    ExploreIdea(usize),
    /// A figure of the figure library.
    Figure(String),
    /// A method of 方法库 or an introduction of 导言库.
    Excerpt(String),
    /// The podcast kept for a paper (its id): save its sound or its script elsewhere.
    PodcastFiles(String),
    /// 播客's playlist: every podcast kept in the library, the latest first.
    Podcasts,
    /// 现在出一份: which level of 简报 (`bulletins.rs`).
    /// 现在出一份 of a library, by its id.
    Bulletins(String),
    /// The speeds 朗读 and 播客 play at (`playback::SPEEDS`).
    PlaySpeed,
    /// The player's ⋯ for the podcast of a paper (its id): make it anew, save its sound or its script.
    PodcastMore(String),
}

/// How many of the items before the one a list opens at are in sight over it.
const BEFORE: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: SharedString,
    pub checked: bool,
    pub note: Option<SharedString>,
    pub cmd: Cmd,
}

impl MenuItem {
    /// Several items that do one thing to different ends (copy the title, the DOI, the citation), as one row named by
    /// what they do, the items on a card beside it. One alone needs no second level: it is the row itself, so its
    /// label has to say by itself what it does wherever it may come alone.
    pub(crate) fn fold(label: &str, mut items: Vec<MenuItem>) -> Option<MenuItem> {
        if items.len() < 2 { return items.pop() }
        Some(MenuItem { label: label.to_string().into(), checked: false, note: None, cmd: Cmd::Under(items.into()) })
    }

    /// The items of the second level this one stands for.
    pub(crate) fn under(&self) -> Option<&Rc<[MenuItem]>> {
        match &self.cmd {
            Cmd::Under(items) => Some(items),
            _ => None,
        }
    }
}

/// The second level of a menu, on show beside the item that stands for it.
pub struct Under {
    /// The item of the menu it belongs to.
    pub of: usize,
    /// The one of its own items the arrow keys are on; none while the pointer opened it and no key was pressed.
    pub active: Option<usize>,
    pub scroll: ScrollHandle,
}

/// How long the pointer rests on a row before the second level it stands for opens: passing over it opens nothing.
const REST: Duration = Duration::from_millis(100);
/// How long it rests on another row before the second level on show goes: the way to that card, down or up beside it,
/// leads over the rows next to its own.
const LEAVE: Duration = Duration::from_millis(280);

pub struct Menu {
    pub kind: MenuKind,
    /// Where the pointer was: a right-click's menu opens there.
    pub at: Point<Pixels>,
    /// The button or row that opened it, when one did: the menu stands by it and leaves it in sight (`menu_place`).
    pub from: Option<(Bounds<Pixels>, MenuSide)>,
    pub items: Vec<MenuItem>,
    /// The items a line is drawn above.
    pub breaks: Vec<usize>,
    /// The item the arrow keys are on; Enter takes it.
    pub active: Option<usize>,
    /// The paper the menu is about, marked in its list while the menu is open.
    pub paper: Option<String>,
    /// A filter's choices: the card of all the filters stays open under it (`render_papers`).
    pub filter: bool,
    /// A menu longer than its card scrolls: the item the arrow keys are on is kept in sight, and a list opens at
    /// the one in use.
    pub scroll: ScrollHandle,
    /// The second level on show.
    pub under: Option<Under>,
    /// The row the pointer came to and the wait before that changes the second level on show (`Workspace::menu_pointed`).
    pub turning: Option<(usize, gpui::Task<()>)>,
}

impl Menu {
    /// Where the item `at` stands among what the menu draws: under a line for each group that begins at it or
    /// before it, and under a tag's colours, drawn over its last group (`render_menu`).
    pub(crate) fn row_of(&self, at: usize) -> usize {
        let colours = matches!(self.kind, MenuKind::Tag(_)) && self.breaks.last().is_some_and(|first| *first <= at);
        at + self.breaks.iter().filter(|first| **first <= at).count() + usize::from(colours)
    }

    /// The arrow keys went to the item `at`: it is the one lit, scrolled into sight.
    pub(crate) fn light(&mut self, at: usize) {
        self.active = Some(at);
        self.scroll.scroll_to_item(self.row_of(at));
    }

    /// The second level the item `at` stands for, on show: by a key, its first item is lit.
    pub(crate) fn open_under(&mut self, at: usize, by_key: bool) {
        if self.items.get(at).is_none_or(|item| item.under().is_none()) { return }
        self.turning = None;
        self.under = Some(Under { of: at, active: by_key.then_some(0), scroll: ScrollHandle::new() });
    }

    /// A key in the open menu: along its items, or along those of the second level once a key went into it; → or Enter
    /// goes in, ← comes back out to the row. What Enter chose is given back, to be run.
    pub(crate) fn key(&mut self, nav: Nav) -> Option<Cmd> {
        self.turning = None;
        if let Some(Under { of, active: Some(at), scroll }) = &mut self.under {
            let items = self.items.get(*of).and_then(MenuItem::under)?;
            let count = items.len();
            let to = match nav {
                Nav::Down => (*at + 1) % count,
                Nav::Up => (*at + count - 1) % count,
                Nav::First => 0,
                Nav::Last => count - 1,
                Nav::Open => return items.get(*at).map(|item| item.cmd.clone()),
                Nav::Left => {
                    self.active = Some(*of);
                    self.under = None;
                    return None;
                }
                _ => return None,
            };
            *at = to;
            scroll.scroll_to_item(to);
            return None;
        }
        let count = self.items.len();
        if count == 0 { return None }
        // The pointer may have opened a second level: the keys go on from its row.
        let from = self.under.as_ref().map(|under| under.of).or(self.active);
        let to = match nav {
            Nav::Down => from.map_or(0, |at| (at + 1) % count),
            Nav::Up => from.map_or(count - 1, |at| (at + count - 1) % count),
            Nav::First => 0,
            Nav::Last => count - 1,
            Nav::Open | Nav::Right => {
                let at = from?;
                let item = self.items.get(at)?;
                if item.under().is_none() { return (nav == Nav::Open).then(|| item.cmd.clone()) }
                self.active = Some(at);
                self.open_under(at, true);
                return None;
            }
            Nav::Left => {
                self.active = from;
                self.under = None;
                return None;
            }
            _ => return None,
        };
        self.under = None;
        self.light(to);
        None
    }

    /// A list opens at the item in use: lit, and in sight with a few of those before it. By its top, which a card
    /// not laid out yet can be asked for: the least scroll that shows an item is worked out only once the card knows
    /// that it scrolls, a frame later. The card holds the offset to its ends.
    fn open_at(&mut self, at: usize) {
        self.active = Some(at);
        self.scroll.scroll_to_top_of_item(self.row_of(at.saturating_sub(BEFORE)));
    }
}

/// Where a menu stands by what opened it: under a button, or to the right of a row of a column of rows (the sidebar),
/// where a menu underneath would cover the rows that follow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuSide {
    Below,
    Beside,
}

/// Where a menu of `height` opened from `from` stands in a window of `window` height: the corner of the menu
/// that is fixed, and where. Under its opener, left edges in line; over it when there is no room underneath and
/// there is above; beside a row, tops in line. Never over the opener: a second click on it is how the menu is
/// put away, and it says what the menu belongs to.
pub fn menu_place(from: Bounds<Pixels>, side: MenuSide, height: Pixels, window: Pixels) -> (Corner, Point<Pixels>) {
    let (gap, margin) = (px(4.), px(8.));
    match side {
        MenuSide::Beside => (Corner::TopLeft, point(from.right() + gap, from.top())),
        MenuSide::Below if from.bottom() + gap + height > window - margin && from.top() - gap - height >= margin => (Corner::BottomLeft, point(from.left(), from.top() - gap)),
        MenuSide::Below => (Corner::TopLeft, point(from.left(), from.bottom() + gap)),
    }
}

/// How far a card's first row stands from its edge: its border and its padding.
const CARD_EDGE: f32 = 5.;
/// How far the card of a second level lies over the menu's: the pointer goes from one to the other without leaving both.
const LAP: f32 = 3.;

/// Where the card of a second level stands, `size` large, beside the menu's `card` in a window: to its right, its
/// first row in line with the `row` that stands for it; to its left where the right has no room; moved up as far as it
/// must to end above the window's foot. With room on neither side it stands on the side with more, over part of the menu.
pub fn under_place(card: (Pixels, Pixels), row: Pixels, size: Size<Pixels>, window: Size<Pixels>) -> Point<Pixels> {
    let margin = px(8.);
    let (right, left) = (card.1 - px(LAP), card.0 + px(LAP) - size.width);
    let most = window.width - margin - size.width;
    let x = if right <= most { right } else if left >= margin { left } else if window.width - card.1 >= card.0 { most.max(margin) } else { margin };
    point(x, (row - px(CARD_EDGE)).min(window.height - margin - size.height).max(margin))
}

/// How wide the card of a second level is for these items: as its longest row needs, between a least and a most, a little over a menu's: a way to export says all it does.
fn under_width(items: &[MenuItem], window: &Window) -> Pixels {
    let row = |item: &MenuItem| crate::ui::text_width(&item.label, crate::theme::text_px(13.), window) + item.note.as_ref().map_or(0., |note| 8. + crate::ui::text_width(note, crate::theme::text_px(12.), window));
    // The tick's place, the gap after it and the row's own padding.
    let widest = items.iter().map(row).fold(0., f32::max) + 14. + 8. + 16. + 2. * CARD_EDGE;
    px((widest.ceil() + 2.).clamp(120., 400.))
}

/// How tall a menu may be in a window with `room` for one: by a button (`by_opener`) no more than `MENU_MOST`, so that
/// it stays by the button and a long list of things to pick from is a card, not a wall; under the pointer all the
/// room there is, since a right click's menu is commands, each one row, and the last of them is as much a part of
/// it as the first. Never more than the room.
pub fn menu_most(by_opener: bool, room: Pixels) -> Pixels {
    if by_opener { px(MENU_MOST).min(room) } else { room }
}

/// The most a menu by a button is tall.
const MENU_MOST: f32 = 520.;

/// How much a model takes in, as a menu offers it: left to the program, with what that comes to, or one of the usual windows.
fn context_items(profile: &ai::Profile, cmd: impl Fn(usize) -> Cmd, items: &mut Vec<MenuItem>) {
    let guessed = compact::window(&ai::Profile { context: 0, ..profile.clone() });
    items.push(MenuItem { label: t("上下文 · 自动").into(), checked: profile.context == 0, note: Some(crate::settings::context_label(guessed).into()), cmd: cmd(0) });
    for tokens in wisp_core::provider::CONTEXTS {
        items.push(MenuItem { label: tf!("上下文 · {}", "Context · {}", crate::settings::context_label(tokens)).into(), checked: profile.context == tokens, note: None, cmd: cmd(tokens) });
    }
}

impl Workspace {
    /// 版面: those that come with the window, the person's own, and keeping the window as it stands.
    fn layout_items(&self, items: &mut Vec<MenuItem>, breaks: &mut Vec<usize>, cx: &App) {
        use crate::layouts::Do;
        use wisp_core::layouts::{self, Preset};
        let Some(lib) = &self.lib else { return };
        let now = self.layout_now(cx);
        let own = now.as_ref().and_then(|now| layouts::own(&self.settings.layouts, now)).map(|own| own.id.clone());
        let preset = now.as_ref().filter(|_| own.is_none()).and_then(Preset::of);
        for one in Preset::ALL {
            // The pages alone are one paper's: those kept beside it have their bars.
            if one == Preset::Zen && !lib.pins.is_empty() { continue }
            items.push(MenuItem { label: t(one.label()).into(), checked: preset == Some(one), note: None, cmd: Cmd::Layout(Do::Preset(one)) });
        }
        if !self.settings.layouts.is_empty() { breaks.push(items.len()) }
        for layout in &self.settings.layouts { items.push(MenuItem { label: layout.name.clone().into(), checked: own.as_ref() == Some(&layout.id), note: None, cmd: Cmd::Layout(Do::Own(layout.id.clone())) }) }
        if now.is_none() && self.settings.layouts.is_empty() { return }
        breaks.push(items.len());
        if now.is_some() { items.push(MenuItem { label: t("保存当前版面…").into(), checked: false, note: None, cmd: Cmd::Layout(Do::AskSave) }) }
        if !self.settings.layouts.is_empty() { items.push(MenuItem { label: t("管理我的版面…").into(), checked: false, note: None, cmd: Cmd::Layout(Do::Manage) }) }
    }

    /// 分屏's choices: the viewer whole or in two halves, and what the other half shows.
    fn split_items(&self, items: &mut Vec<MenuItem>, breaks: &mut Vec<usize>, cx: &App) {
        let Some(lib) = &self.lib else { return };
        let Some(pdf) = &lib.pdf else { return };
        let view = pdf.read(cx);
        let other = lib.beside.as_ref().map(|beside| beside.view.read(cx).resource_id().to_string());
        let current = lib.beside.as_ref().map_or(view.split(), |beside| beside.split);
        // With 译文 on, the choice is where the translation stands: beside the pages, under them, or on them.
        if lib.facing_shown() {
            let in_place = self.settings.facing_in_place;
            for (label, split) in [("译文在右边：左右对照", Split::Side), ("译文在下面：上下对照", Split::Stacked)] {
                // Three columns have no way to stand one over the other: under the pages would take the third column
                // away unasked, so it is not offered until that column is put away.
                if split == Split::Stacked && current == Split::Triple { continue }
                // With the third column the translation is at the right as well: chosen again, it changes nothing.
                let here = current == split || (split == Split::Side && current == Split::Triple);
                items.push(MenuItem { label: t(label).into(), checked: !in_place && here, note: None, cmd: Cmd::PdfSplit(if here && !in_place { current } else { split }) });
            }
            items.push(MenuItem { label: t("译文替换原文：原地替换").into(), checked: in_place, note: None, cmd: Cmd::FacingPlace(true) });
            // A column more, scrolled on its own: a figure or the methods kept in sight beside the pages and their
            // translation. Papers kept beside have the width, each with its translation.
            if lib.pins.is_empty() {
                let third = !in_place && current == Split::Triple;
                breaks.push(items.len());
                items.push(MenuItem { label: t("再开一栏原文：单独滚动").into(), checked: third, note: None, cmd: Cmd::PdfSplit(if third { Split::Side } else { Split::Triple }) });
                // Or the page after the one read, which goes along with it: with the third column taken it is that column's label that says so.
                if !in_place && (view.next_shown() || !view.full()) { items.push(MenuItem { label: t("再开一栏下一页：跟着原文").into(), checked: view.next_shown(), note: None, cmd: Cmd::PdfNext }) }
            }
            return;
        }
        for (label, split) in [("不分屏", Split::Off), ("左右分屏", Split::Side), ("上下分屏", Split::Stacked)] {
            items.push(MenuItem { label: t(label).into(), checked: current == split, note: None, cmd: Cmd::PdfSplit(split) });
        }
        // Two pages across are a column more that shows the next page and goes along with the pages (design rule 35):
        // not a fourth way to split, so it stands apart from them and is ticked beside whichever is in force.
        if other.is_none() {
            breaks.push(items.len());
            items.push(MenuItem { label: t("两页并排：旁边一栏显示下一页").into(), checked: view.next_shown(), note: None, cmd: Cmd::PdfNext });
            breaks.push(items.len());
        }
        // 固定 or 自由: the same as the button on the bar beside 分屏, kept from paper to paper.
        let free = self.settings.pdf_split_free;
        items.push(MenuItem { label: t("自由调整：拖动分隔线，每一半各自缩放").into(), checked: free, note: None, cmd: Cmd::PdfSplitFree(!free) });
        // What the other half shows: the same file, or another of the paper's (a supplementary figure beside the text).
        // The translation has the other half while it is on.
        let choices = lib.selected.as_deref().map(|paper| lib.pdf_choices(paper)).unwrap_or_default();
        if choices.len() > 1 && !lib.facing_shown() {
            breaks.push(items.len());
            let shown = other.unwrap_or_else(|| if current == Split::Off { String::new() } else { view.resource_id().to_string() });
            for (id, label) in choices {
                items.push(MenuItem { label: tf!("另一半：{label}", "Other half: {label}").into(), checked: id == shown, note: None, cmd: Cmd::PdfBeside(id) });
            }
        }
    }

    /// The translation of a file as a file of its own (#554).
    fn facing_save_items(file: &str) -> [MenuItem; 4] {
        let file = || file.to_string();
        [(t("保存译文（PDF）…"), Cmd::SaveFacingPdf(file(), false)), (t("保存双语对照（PDF）…"), Cmd::SaveFacingPdf(file(), true)), (t("保存译文（Word）…"), Cmd::SaveFacing(file(), true)), (t("保存译文（Markdown）…"), Cmd::SaveFacing(file(), false))].map(|(label, cmd)| MenuItem { label: label.into(), checked: false, note: None, cmd })
    }

    /// 页面颜色 as one row, with the one chosen; its menu has them all.
    fn color_item(&self) -> MenuItem {
        let chosen = wisp_core::page_color::CHOICES.into_iter().find(|(key, _)| self.settings.pdf_color == *key).map(|(_, label)| t(label).into());
        MenuItem { label: t("页面颜色…").into(), checked: false, note: chosen, cmd: Cmd::OpenMenu(MenuKind::PdfColor) }
    }

    /// What the PDF's bar had no room for (`Library::bar_level`, a level of `detail::BAR_NO_TOOLS` …), under its ⋯:
    /// the same things by the same names, the ones in use ticked.
    fn more_items(&self, items: &mut Vec<MenuItem>, breaks: &mut Vec<usize>, cx: &App) {
        let Some(lib) = &self.lib else { return };
        let Some(pdf) = &lib.pdf else { return };
        let Some(paper) = lib.selected.clone() else { return };
        let level = lib.bar_level;
        let view = pdf.read(cx);
        let plain = |label: &str, cmd: Cmd| MenuItem { label: label.to_string().into(), checked: false, note: None, cmd };
        let ticked = |label: &str, checked: bool, cmd: Cmd| MenuItem { label: label.to_string().into(), checked, note: None, cmd };
        let part = |items: &Vec<MenuItem>, breaks: &mut Vec<usize>| if !items.is_empty() && breaks.last() != Some(&items.len()) { breaks.push(items.len()) };
        // On a bar with room for everything the ⋯ is there for these alone.
        items.extend(self.phone_file_items(view.resource_id()));
        if level >= crate::detail::BAR_NO_CONTENTS && !self.immersed() { items.push(ticked(t("目录"), view.contents_open(), Cmd::PdfContents)) }
        if level >= crate::detail::BAR_NO_KEEP {
            if lib.pins.len() < MAX_PINS && !lib.pins.iter().any(|pin| pin.paper == paper) { items.push(ticked(t("留在旁边"), lib.keep, Cmd::KeepPane)) }
            if let Some((label, cmd)) = self.facing_next() { items.push(plain(&label, cmd)) }
            if let Some(file) = self.facing_kept() { items.extend(Self::facing_save_items(&file)) }
        }
        if level >= crate::detail::BAR_NO_ZOOM {
            part(items, breaks);
            items.push(plain(t("放大"), Cmd::PdfZoom(ZoomTo::In)));
            items.push(plain(t("缩小"), Cmd::PdfZoom(ZoomTo::Out)));
            items.push(ticked(t("适应整页"), view.zoom() == Zoom::FitPage, Cmd::PdfZoom(ZoomTo::Set(Zoom::FitPage))));
            items.push(ticked(t("裁去白边"), self.settings.pdf_trim, Cmd::PdfTrim));
            items.push(ticked(t("顺时针旋转本页"), view.page_turned(), Cmd::PdfTurn));
            items.push(self.color_item());
        }
        if level >= crate::detail::BAR_NO_TOOLS {
            // Floating, the tools are in their column at the page's edge already.
            if !self.settings.pdf_tools_floating {
                part(items, breaks);
                self.split_items(items, breaks, cx);
                part(items, breaks);
                items.push(ticked(t("截图"), view.cutting(), Cmd::PdfCut));
                items.push(ticked(t("移动"), view.tool() == crate::pdf::Tool::Hand, Cmd::PdfTool(crate::pdf::Tool::Hand)));
                items.push(ticked(t("方框"), view.tool() == crate::pdf::Tool::Box, Cmd::PdfTool(crate::pdf::Tool::Box)));
                items.push(ticked(t("便签"), view.tool() == crate::pdf::Tool::Note, Cmd::PdfTool(crate::pdf::Tool::Note)));
                items.push(ticked(t("文本框"), view.tool() == crate::pdf::Tool::Text, Cmd::PdfTool(crate::pdf::Tool::Text)));
                part(items, breaks);
                let playing = lib.playing_here(view.resource_id());
                let paused = lib.aloud_shown.as_ref().is_some_and(|status| status.paused);
                let label = |kind, idle, pause, resume| if playing != Some(kind) { idle } else if paused { resume } else { pause };
                items.push(plain(label(crate::read_aloud::Kind::Aloud, t("朗读"), t("暂停朗读"), t("继续朗读")), Cmd::ReadAloud));
                items.push(plain(label(crate::read_aloud::Kind::Podcast, t("播客"), t("暂停播客"), t("继续播客")), Cmd::Podcast));
                let kept = podcast_files(lib, &paper);
                if kept.0.is_some() || playing == Some(crate::read_aloud::Kind::Podcast) { items.push(plain(t("重新生成播客…"), Cmd::AskNewPodcast)) }
                if kept.0.is_some() { items.push(plain(t("保存播客音频（WAV）…"), Cmd::SavePodcast(paper.clone(), true))) }
                if kept.1.is_some() { items.push(plain(t("保存播客稿子（Markdown）…"), Cmd::SavePodcast(paper.clone(), false))) }
            }
            part(items, breaks);
            items.push(plain(t("在阅读窗口中打开"), Cmd::PaperWindow(paper.clone())));
            if !self.settings.pdf_tools_floating {
                items.push(plain(t("用系统应用打开"), Cmd::OpenFile(view.resource_id().to_string())));
                items.push(plain(crate::ui::reveal_label(), Cmd::RevealFile(view.resource_id().to_string())));
            }
            if view.has_exported_marks() { items.push(plain(t("导出带标注的 PDF…"), Cmd::ExportMarkedPdf(view.resource_id().to_string()))) }
            items.push(ticked(t("工具悬浮在页面右侧"), self.settings.pdf_tools_floating, Cmd::FloatPdfTools(!self.settings.pdf_tools_floating)));
        }
    }

    /// A click on a button opens its menu under it, not under the pointer: the button stays in sight.
    pub fn on_menu(&self, kind: MenuKind, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        self.on_menu_at(kind, MenuSide::Below, cx)
    }

    /// The same for a row among rows (the sidebar's): its menu opens to its right, over the page, and the rows under it stay in sight too.
    pub fn on_menu_beside(&self, kind: MenuKind, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        self.on_menu_at(kind, MenuSide::Beside, cx)
    }

    fn on_menu_at(&self, kind: MenuKind, side: MenuSide, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, ev: &ClickEvent, _, cx| {
            this.open_menu(kind.clone(), ev.position(), cx);
            if let Some(menu) = this.menu.as_mut() { menu.from = Some((ev.bounds(), side)) }
        })
    }

    /// The rows of a menu of models: each provider's models that `fits`, in its group; one without a key says so beside it.
    fn model_items(&self, fits: impl Fn(&wisp_core::provider::Model) -> bool, chosen: &str, cmd: impl Fn(String) -> Cmd, items: &mut Vec<MenuItem>, breaks: &mut Vec<usize>) {
        let fits = |m: &wisp_core::provider::Model| !m.model.trim().is_empty() && fits(m);
        let mut providers = self.settings.providers.iter().filter(|p| p.models.iter().any(fits)).peekable();
        while let Some(provider) = providers.next() {
            let note: SharedString = if provider.key().is_empty() { tf!("{} · 缺 API Key", "{} · no API key", provider.title()).into() } else { provider.title().into() };
            for model in provider.models.iter().filter(|m| fits(m)) {
                // A model that judges is no model like the others in the list: it says so.
                let note = if model.judges() { tf!("{note} · 判断模型", "{note} · judging model").into() } else { note.clone() };
                items.push(MenuItem { label: model.model.trim().to_string().into(), checked: chosen == model.id, note: Some(note), cmd: cmd(model.id.clone()) });
            }
            if providers.peek().is_some() { breaks.push(items.len()) }
        }
    }

    /// The pointer came to the row `at` of the open menu, or left it. Resting there a moment, it opens the second level
    /// the row stands for and puts away another's; on the way to the card on show it may cross other rows.
    fn menu_pointed(&mut self, at: usize, came: bool, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.as_mut() else { return };
        if !came {
            if menu.turning.as_ref().is_some_and(|(row, _)| *row == at) { menu.turning = None }
            return;
        }
        menu.turning = None;
        let shown = menu.under.as_ref().map(|under| under.of);
        if shown == Some(at) || (shown.is_none() && menu.items.get(at).is_none_or(|item| item.under().is_none())) { return }
        let wait = if shown.is_some() { LEAVE } else { REST };
        menu.turning = Some((at, cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                let Some(menu) = this.menu.as_mut() else { return };
                menu.under = None;
                menu.open_under(at, false);
                cx.notify();
            });
        })));
    }

    /// The row `at` of the menu, as `render_menu` lists it: a click runs what it says, or opens the second level it stands for.
    pub(crate) fn menu_item_row(&self, at: usize, item: &MenuItem, lit: bool, cx: &mut Context<Self>) -> AnyElement {
        // A row keeps its height: a menu longer than its card scrolls, its rows are not pressed flat to fit.
        let row = crate::ui::menu_row(("menu", at), item.label.clone(), item.checked, item.note.clone()).flex_none().when(lit, |d| d.bg(crate::theme::Theme::hover()));
        let row = row.on_hover(cx.listener(move |this, came: &bool, _, cx| this.menu_pointed(at, *came, cx)));
        if item.under().is_none() { return row.on_click(self.on(item.cmd.clone(), cx)).into_any_element() }
        row.child(crate::ui::icon("chevron-right", 12., crate::theme::Theme::text_tertiary()))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(menu) = this.menu.as_mut() { menu.open_under(at, false) }
                cx.notify();
            }))
            .into_any_element()
    }

    /// The card of the second level on show, beside its row. The row is where the last frame drew it.
    pub(crate) fn render_under(&self, scrolls: bool, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let under = menu.under.as_ref()?;
        let items = menu.items.get(under.of)?.under()?;
        let row = menu.scroll.bounds_for_item(menu.row_of(under.of))?;
        let bar = if scrolls { px(crate::scrollbar::STRIP - 2.) } else { px(0.) };
        let card = (row.left() - px(CARD_EDGE), row.right() + bar + px(CARD_EDGE));
        let (tall, room) = (crate::theme::text_px(30.) * items.len() as f32 + px(2. * CARD_EDGE), window.viewport_size().height - px(16.));
        let size = size(under_width(items, window), tall.min(room));
        let at = under_place(card, row.top() + menu.scroll.offset().y, size, window.viewport_size());
        let rows: Vec<AnyElement> = items.iter().enumerate().map(|(i, item)| crate::ui::menu_row(("menu-under", i), item.label.clone(), item.checked, item.note.clone()).flex_none().when(under.active == Some(i), |d| d.bg(crate::theme::Theme::hover())).on_click(self.on(item.cmd.clone(), cx)).into_any_element()).collect();
        Some(
            div()
                .id("menu-under-card")
                .absolute()
                .left(at.x)
                .top(at.y)
                .occlude()
                // On the card, the row it belongs to stays the one chosen.
                .on_hover(cx.listener(|this, came: &bool, _, _| if *came && let Some(menu) = this.menu.as_mut() { menu.turning = None }))
                .child(
                    crate::ui::popover()
                        .min_w(px(0.))
                        .max_w(size.width)
                        .w(size.width)
                        .max_h(size.height)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .child(div().id("menu-under").flex().flex_col().min_h_0().overflow_y_scroll().track_scroll(&under.scroll).children(rows)),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn open_menu(&mut self, kind: MenuKind, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.menu.as_ref().is_some_and(|m| m.kind == kind) {
            self.menu = None;
            return cx.notify();
        }
        let menu_kind = kind.clone();
        let item = |label: &str, cmd: Cmd| MenuItem { label: label.to_string().into(), checked: false, note: None, cmd };
        let mut items = vec![];
        let mut breaks = vec![];
        let paper = match &kind {
            MenuKind::Paper(id) => Some(id.clone()),
            _ => None,
        };
        let filter = matches!(kind, MenuKind::Filter(_));
        // The item a list opens at: the one in use, lit and in sight.
        let mut reading = None;
        match kind {
            MenuKind::Paper(_) | MenuKind::PaperMore(_) | MenuKind::PaperCite(_) | MenuKind::Papers(_) | MenuKind::Trashed(_) | MenuKind::TrashedMany(_) | MenuKind::File(_) | MenuKind::Tag(_) | MenuKind::Conversation(..) | MenuKind::Text(_) | MenuKind::Answer(..) | MenuKind::ReadPiece(..) => (items, breaks) = self.context_menu(&kind),
            MenuKind::Figure(id) => (items, breaks) = self.figure_menu(&id),
            MenuKind::Shelve(from) => (items, breaks) = self.shelve_menu(&from),
            MenuKind::TagOrder => items = self.tag_order_menu(),
            MenuKind::Asked(talk) => (items, reading) = self.asked_menu(talk),
            MenuKind::Games => (items, breaks) = self.games_menu(),
            MenuKind::AuditExport => items = self.audit_export_menu(),
            MenuKind::PdfExport | MenuKind::PdfFile(_) | MenuKind::PdfPages => (items, breaks) = self.pdf_mode_menu(&kind),
            MenuKind::Excerpt(id) => (items, breaks) = self.excerpt_menu(&id),
            MenuKind::ExploreGround(_) | MenuKind::ExploreIdea(_) => (items, breaks) = self.explore_menu(&kind),
            MenuKind::Add => {
                items.push(item(t("通过 DOI / PMID / 网址添加…"), Cmd::AddById));
                items.push(item(t("导入 PDF、EPUB、Word 等文件…"), Cmd::ImportPdfs));
                items.push(item(t("导入文件夹…"), Cmd::ImportFolder));
                items.push(item(t("导入题录文件…"), Cmd::ImportReferences));
                items.push(item(t("从 Zotero 导入…"), Cmd::ImportZotero));
                if self.lib.as_ref().is_some_and(|lib| lib.zotero_since.followed) { items.push(item(t("查看 Zotero 的更新"), Cmd::ZoteroSince(crate::zotero_since::Do::Look))) }
                items.push(item(t("手动录入…"), Cmd::AddManual));
            }
            // A card of its own, with no rows (`render_file_prompt`).
            MenuKind::FilePrompt => {}
            MenuKind::Manuscripts | MenuKind::Section(_) | MenuKind::ManuscriptExport | MenuKind::ExportParts | MenuKind::ManuscriptLayout | MenuKind::SectionExport(_) | MenuKind::WriteLanguage | MenuKind::ManuscriptAbout | MenuKind::ManuscriptMore | MenuKind::InsertTable => (items, breaks) = self.manuscript_menu(&kind, cx),
            MenuKind::WriteFacingLanguage => (items, breaks) = self.translate_facing_menu(),
            MenuKind::TranslateLanguage => (items, breaks) = self.translate_language_menu(),
            MenuKind::TranslateExport => (items, breaks) = self.translate_export_menu(),
            MenuKind::TranslateMore => (items, breaks) = self.translate_more_menu(),
            MenuKind::DefaultWriteLanguage => {
                let current = self.settings.default_write_language();
                for (code, name) in wisp_core::manuscript::LANGUAGES {
                    items.push(MenuItem { label: format!("{} ({code})", t(name)).into(), checked: current == code, note: None, cmd: Cmd::SetDefaultWriteLanguage(code.to_string()) });
                }
            }
            MenuKind::DefaultFacingLanguage => {
                let current = self.settings.write_facing_language.as_str();
                items.push(MenuItem { label: t("自动（中英互译）").into(), checked: current.is_empty(), note: None, cmd: Cmd::SetDefaultFacingLanguage(String::new()) });
                breaks.push(items.len());
                for (code, name) in wisp_core::manuscript::LANGUAGES {
                    items.push(MenuItem { label: format!("{} ({code})", t(name)).into(), checked: current == code, note: None, cmd: Cmd::SetDefaultFacingLanguage(code.to_string()) });
                }
            }
            MenuKind::WriteNarrow => items = self.narrowing_menu(),
            MenuKind::GlossaryLanguage => items = self.glossary_language_menu(),
            MenuKind::WriteAssistTarget => items = self.assist_target_menu(),
            MenuKind::CompareModels(task) => items = self.compare_menu(task),
            MenuKind::FileLanguage => (items, breaks) = self.file_language_menu(),
            MenuKind::FileModel => {
                let own = self.file_translate_profile().id;
                self.model_items(|m| Task::Translate.takes(m), &own, |id| Cmd::FileTranslate(crate::file_translate::Do::Model(id)), &mut items, &mut breaks);
            }
            MenuKind::SvgModel => {
                let own = self.svg_profile().id;
                self.model_items(|m| Task::Chat.takes(m), &own, |id| Cmd::ToSvg(crate::to_svg::Do::Model(id)), &mut items, &mut breaks);
            }
            MenuKind::TranslateRedo => {
                let own = self.settings.profile_for_or_default(Task::Translate).id;
                self.model_items(|m| Task::Translate.takes(m), &own, |id| Cmd::Translate(crate::write_translate::Do::RedoAll(Some(id))), &mut items, &mut breaks);
            }
            MenuKind::Export => {
                items.push(item("BibTeX（.bib）", Cmd::Export(ExportKind::Bibtex)));
                items.push(item("EndNote（.xml）", Cmd::Export(ExportKind::EndNote)));
                items.push(item(t("表格（.csv）"), Cmd::Export(ExportKind::Csv)));
                if let Some(id) = self.lib.as_ref().map(|l| l.info.id.clone()) {
                    items.push(item(t("整个文献库，含 PDF（.wispstudy）…"), Cmd::ExportLibrary(id.clone(), true)));
                    items.push(item(t("整个文献库，不含 PDF（.wispstudy）…"), Cmd::ExportLibrary(id, false)));
                    // Kept in step with others through a shared folder, not a copy sent once.
                    breaks.push(items.len());
                    items.extend(self.share_items());
                }
            }
            MenuKind::CitedExport => {
                items.push(item("BibTeX（.bib）", Cmd::WriteExportCited(ExportKind::Bibtex, false)));
                items.push(item("EndNote（.xml）", Cmd::WriteExportCited(ExportKind::EndNote, false)));
            }
            MenuKind::Draft(id) => {
                items.push(item(t("重命名…"), Cmd::Draft(crate::draft::Do::Rename(id.clone()))));
                items.push(item(t("建成文献库…"), Cmd::Draft(crate::draft::Do::Promote(id.clone()))));
                if !self.settings.shelf(&self.libraries).is_empty() { items.push(item(t("绑定到文献库…"), Cmd::Written(crate::written::Do::AskBind(id.clone())))) }
                breaks.push(items.len());
                items.push(item(t("删除…"), Cmd::AskRemoveLibrary(id)));
            }
            MenuKind::LibraryCard(id) => {
                items.push(item(t("打开"), Cmd::OpenLibrary(id.clone())));
                items.push(item(t("编辑名称与主题…"), Cmd::EditLibrary(id.clone())));
                // A library made out of this one (`derive.rs`).
                items.push(item(t("延伸出新库…"), Cmd::Derive(crate::derive::Do::Ask(id.clone(), vec![]))));
                // 文库组: the groups it can go to, the way out of its own, a new one begun with it (`groups.rs`).
                items.extend(MenuItem::fold(t("文库组"), self.group_items(&id).into_iter().map(|(label, cmd)| MenuItem { label, checked: false, note: None, cmd }).collect()));
                breaks.push(items.len());
                items.extend(MenuItem::fold(t("导出文献库"), vec![item(t("含 PDF…"), Cmd::ExportLibrary(id.clone(), true)), item(t("不含 PDF…"), Cmd::ExportLibrary(id.clone(), false))]));
                // Marked and on show, the mark is taken away; the marked ones are hidden again together (`hidden.rs`).
                items.push(if self.settings.marked(&id) { item(t("不再隐藏"), Cmd::Hidden(crate::hidden::Do::Unhide(id.clone()))) } else { item(t("隐藏文献库"), Cmd::Hidden(crate::hidden::Do::Hide(id.clone()))) });
                items.push(item(t("移除文献库…"), Cmd::AskRemoveLibrary(id)));
            }
            MenuKind::Group(id) => {
                let Some(group) = self.settings.library_groups.iter().find(|group| group.id == id) else { return };
                items.push(item(t(if group.folded { "展开" } else { "折叠" }), Cmd::Groups(crate::groups::Do::Fold(id.clone()))));
                items.push(item(t("重命名…"), Cmd::Groups(crate::groups::Do::Rename(id.clone()))));
                breaks.push(items.len());
                items.push(item(t("解散这一组"), Cmd::Groups(crate::groups::Do::Disband(id))));
            }
            MenuKind::PdfZoom => {
                let Some(current) = self.lib.as_ref().and_then(|lib| lib.pdf.as_ref()).map(|pdf| pdf.read(cx).zoom()) else { return };
                let fits = [(t("适应宽度"), Zoom::FitWidth), (t("适应整页"), Zoom::FitPage)].map(|(label, zoom)| (label.to_string(), zoom));
                let sizes = [50., 75., 100., 125., 150., 200., 300., 400., 600., 800.].map(|percent| (if percent == 100. { t("100%（实际大小）").to_string() } else { format!("{percent}%") }, Zoom::Percent(percent)));
                let key = crate::shortcuts::key_of("zoom-fit", &self.settings.shortcuts);
                for (label, zoom) in fits.into_iter().chain(sizes) {
                    let note = (zoom == Zoom::FitWidth && !key.is_empty()).then(|| crate::shortcuts::pretty(&key).into());
                    items.push(MenuItem { label: label.into(), checked: current == zoom, note, cmd: Cmd::PdfZoom(ZoomTo::Set(zoom)) });
                }
                breaks.push(items.len());
                items.push(MenuItem { label: t("裁去白边").into(), checked: self.settings.pdf_trim, note: None, cmd: Cmd::PdfTrim });
                items.push(self.color_item());
                breaks.push(items.len());
                // Any size between, typed.
                items.push(MenuItem { label: t("自定义缩放…").into(), checked: false, note: None, cmd: Cmd::AskPdfZoom });
            }
            MenuKind::Layout => self.layout_items(&mut items, &mut breaks, cx),
            MenuKind::PdfSplit => self.split_items(&mut items, &mut breaks, cx),
            MenuKind::PdfMore => self.more_items(&mut items, &mut breaks, cx),
            MenuKind::FacingSave(file) => items.extend(Self::facing_save_items(&file)),
            MenuKind::FacingRemarks(file) => items.extend(self.facing_remark_items(&file)),
            MenuKind::FacingPiece(file, at) => items.extend(self.facing_piece_items(&file, at)),
            MenuKind::Panes => {
                let Some(lib) = &self.lib else { return };
                for paper in lib.panes_behind().into_iter().filter_map(|id| lib.paper(&id)) {
                    let title = if paper.title.trim().is_empty() { t("未命名文献").to_string() } else { crate::ui::one_line(paper.title.trim()) };
                    let title: String = if title.chars().count() > 56 { format!("{}…", title.chars().take(54).collect::<String>().trim_end()) } else { title };
                    items.push(MenuItem { label: title.into(), checked: false, note: None, cmd: Cmd::WorkInPane(paper.id.clone()) });
                }
            }
            MenuKind::PodcastFiles(paper) => {
                let Some(lib) = &self.lib else { return };
                let kept = podcast_files(lib, &paper);
                if kept.0.is_some() { items.push(MenuItem { label: t("保存播客音频（WAV）…").into(), checked: false, note: None, cmd: Cmd::SavePodcast(paper.clone(), true) }) }
                if kept.1.is_some() { items.push(MenuItem { label: t("保存播客稿子（Markdown）…").into(), checked: false, note: None, cmd: Cmd::SavePodcast(paper.clone(), false) }) }
            }
            MenuKind::PdfColor => items.extend(wisp_core::page_color::CHOICES.map(|(key, label)| MenuItem { label: t(label).into(), checked: self.settings.pdf_color == key, note: None, cmd: Cmd::PdfColor(key.to_string()) })),
            MenuKind::PlaySpeed => {
                let speed = wisp_core::playback::speed(self.settings.play_speed);
                for (index, each) in wisp_core::playback::SPEEDS.into_iter().enumerate() {
                    items.push(MenuItem { label: wisp_core::playback::speed_label(each).into(), checked: each == speed, note: None, cmd: Cmd::PlaySpeed(index) });
                }
            }
            MenuKind::PodcastMore(paper) => {
                let Some(lib) = &self.lib else { return };
                items.push(item(t("重新生成播客…"), Cmd::AskNewPodcast));
                let kept = podcast_files(lib, &paper);
                if kept.0.is_some() || kept.1.is_some() { breaks.push(items.len()) }
                if kept.0.is_some() { items.push(item(t("保存播客音频（WAV）…"), Cmd::SavePodcast(paper.clone(), true))) }
                if kept.1.is_some() { items.push(item(t("保存播客稿子（Markdown）…"), Cmd::SavePodcast(paper.clone(), false))) }
            }
            MenuKind::Bulletins(library) => {
                for level in wisp_core::bulletin::Level::ALL { items.push(MenuItem { label: t(level.label()).into(), checked: false, note: None, cmd: Cmd::Bulletin(crate::bulletins::Do::Make(library.clone(), level)) }) }
            }
            MenuKind::Podcasts => {
                let Some(lib) = &self.lib else { return };
                let playing = lib.aloud.as_ref().and_then(|r| r.sound.clone());
                for (paper, sound, _) in podcast_list(lib) {
                    // How long it plays: 16-bit samples at the service's rate, after the WAV header.
                    let seconds = sound.size_bytes.saturating_sub(44) / 2 / wisp_core::speech::SAMPLE_RATE as u64;
                    let title = if paper.title.trim().is_empty() { t("未命名文献").to_string() } else { crate::ui::one_line(paper.title.trim()) };
                    let title: String = if title.chars().count() > 48 { format!("{}…", title.chars().take(46).collect::<String>().trim_end()) } else { title };
                    items.push(MenuItem { label: title.into(), checked: playing.as_deref() == Some(sound.id.as_str()), note: Some(format!("{}:{:02}", seconds / 60, seconds % 60).into()), cmd: Cmd::PlayPodcast(sound.id.clone()) });
                }
            }
            MenuKind::PdfFiles => {
                // The paper's main text and each PDF attachment, the one read ticked.
                let Some(lib) = &self.lib else { return };
                let Some(paper) = lib.selected.clone() else { return };
                let shown = lib.book_file(&paper).or(lib.pdf_file(&paper)).map(|f| f.id.clone());
                // The file in the other half is said so: chosen, it is the half worked in.
                let other = lib.beside.as_ref().map(|beside| beside.view.read(cx).resource_id().to_string());
                for (id, label) in lib.pdf_choices(&paper) {
                    let note = (other.as_ref() == Some(&id)).then(|| t("另一半").into());
                    items.push(MenuItem { label: label.into(), checked: shown.as_ref() == Some(&id), note, cmd: Cmd::ReadFile(id) });
                }
            }
            MenuKind::Columns => {
                let Some(lib) = &self.lib else { return };
                for (key, name) in crate::library::COLUMNS {
                    items.push(MenuItem { label: t(name).into(), checked: !self.settings.columns_hidden.iter().any(|k| k == key), note: None, cmd: Cmd::ToggleColumn(key.into()) });
                }
                for field in &lib.fields {
                    items.push(MenuItem { label: field.name.clone().into(), checked: field.in_table, note: None, cmd: Cmd::ToggleFieldInTable(field.id.clone()) });
                }
                if !self.settings.column_widths.is_empty() {
                    breaks.push(items.len());
                    items.push(item(t("恢复默认列宽"), Cmd::ResetColumnWidths));
                }
            }
            MenuKind::Sort => {
                let Some(lib) = &self.lib else { return };
                let current = if lib.filters.sort.is_empty() { "newest" } else { lib.filters.sort.as_str() };
                for (value, label) in [("newest", t("最近添加")), ("year-desc", t("发表年份 ↓")), ("year-asc", t("发表年份 ↑")), ("title-asc", t("题目 A→Z")), ("title-desc", t("题目 Z→A")), ("journal-asc", t("期刊 A→Z")), ("authors-asc", t("作者 A→Z"))] {
                    items.push(MenuItem { label: label.into(), checked: current == value, note: None, cmd: Cmd::SetSort(value.into()) });
                }
                let zone = format!("{}-asc", crate::library::zone_sort(&self.settings));
                items.push(MenuItem { label: t("影响因子 ↓").into(), checked: current == "impact-desc", note: None, cmd: Cmd::SetSort("impact-desc".into()) });
                items.push(MenuItem { label: t("分区 1→4").into(), checked: current == zone, note: None, cmd: Cmd::SetSort(zone) });
            }
            // What the sidebar's row of this tag does with a click, by the same name, and the tag mended or taken off on this paper.
            MenuKind::PaperTag(id, tag) => {
                let Some(lib) = self.lib.as_ref() else { return };
                let only = lib.page == crate::app::Page::Papers && lib.filters.tags.len() == 1 && lib.filters.chosen(&tag);
                items.push(MenuItem { label: (if only { t("不再只看这个标签") } else { t("只看这个标签") }).into(), checked: false, note: None, cmd: Cmd::ClickTag(tag.clone(), false) });
                breaks.push(items.len());
                items.push(MenuItem { label: t("编辑这个标签").into(), checked: false, note: None, cmd: Cmd::EditPaperTag(id.clone(), tag.clone()) });
                items.push(MenuItem { label: t("从这篇文献上去掉").into(), checked: false, note: None, cmd: Cmd::DropTag(id.clone(), tag.clone()) });
            }
            MenuKind::Reading(id) => {
                let Some(current) = self.lib.as_ref().and_then(|l| l.paper(&id)).map(|p| p.reading.clone()) else { return };
                for (value, label) in READINGS {
                    items.push(MenuItem { label: t(label).into(), checked: current == value, note: None, cmd: Cmd::SetReading(id.clone(), value.into()) });
                }
            }
            MenuKind::InsertInto(text) => {
                let Some(lib) = self.lib.as_ref() else { return };
                let Some(text) = text.or_else(|| lib.library_chat.picked_text()) else { return };
                let Some(manuscript) = lib.writing.current().or(lib.writing.manuscripts.first()) else { return };
                for section in &manuscript.sections {
                    let length = section.body.chars().count();
                    items.push(MenuItem { label: section.name.clone().into(), checked: false, note: Some(if length == 0 { t("空").into() } else { tf!("{length} 字", "{length} chars").into() }), cmd: Cmd::InsertInto(section.id.clone(), text.clone()) });
                }
            }
            MenuKind::AddProvider => {
                for preset in &wisp_core::provider::PRESETS {
                    let note = self.settings.providers.iter().any(|p| p.preset == preset.key).then(|| SharedString::from(t("已添加")));
                    items.push(MenuItem { label: preset.name.into(), checked: false, note, cmd: Cmd::AddProvider(preset.key.into()) });
                }
                breaks.push(items.len());
                items.push(MenuItem { label: t("其他 OpenAI 兼容服务").into(), checked: false, note: None, cmd: Cmd::AddProvider(String::new()) });
                items.push(MenuItem { label: t("粘贴配置").into(), checked: false, note: Some(t("地址和 Key、.env、curl").into()), cmd: Cmd::ProviderDraft(crate::provider_draft::Do::Paste) });
            }
            MenuKind::ModelEffort(index) => {
                let Some(view) = self.settings_view.as_ref() else { return };
                let Some(model) = self.settings.providers.get(view.provider()).and_then(|p| p.models.get(index)) else { return };
                if model.judges() {
                    // A model that judges has nothing to set: it is asked one way and does not think aloud.
                } else if model.draws() {
                    // A model that draws does not think: what is chosen is how it is asked for a picture.
                    let guessed = wisp_core::imagegen::guess(&self.settings.providers[view.provider()].base_url, &model.model);
                    for (key, name) in wisp_core::imagegen::INTERFACES {
                        let note = key.is_empty().then(|| SharedString::from(t(guessed.name())));
                        items.push(MenuItem { label: t(name).into(), checked: model.interface == key, note, cmd: Cmd::SetModelInterface(index, key.to_string()) });
                    }
                } else {
                    for (key, name) in ai::EFFORTS {
                        items.push(MenuItem { label: t(name).into(), checked: model.effort == key, note: None, cmd: Cmd::SetEffort(index, key.to_string()) });
                    }
                    // How much it takes in: a conversation is compacted before it outgrows this.
                    breaks.push(items.len());
                    context_items(&self.settings.providers[view.provider()].profile(model), |tokens| Cmd::SetModelContext(index, tokens), &mut items);
                }
                if !items.is_empty() { breaks.push(items.len()) }
                // What kind of model it is: the name tells when it is added, and here it can be said otherwise.
                for (kind, name) in [("", t("对话模型")), (wisp_core::imagegen::KIND, t("生图模型")), (wisp_core::judge::KIND, t("判断模型"))] {
                    items.push(MenuItem { label: name.into(), checked: model.kind == kind, note: None, cmd: Cmd::SetModelKind(index, kind.to_string()) });
                }
            }
            MenuKind::DefaultChatEffort => {
                let model_effort = self.settings.profile_for_or_default(Task::Chat).effort;
                for (key, name) in ai::EFFORTS {
                    let note = (key.is_empty() && !model_effort.is_empty()).then(|| tf!("随模型：{}", "Model: {}", t(ai::effort_label(&model_effort))).into());
                    items.push(MenuItem { label: t(name).into(), checked: self.settings.chat_effort == key, note, cmd: Cmd::SetDefaultChatEffort(key.to_string()) });
                }
            }
            MenuKind::ChatEffort(place) => {
                let overridden = self.chat_effort_override(place).is_some();
                let default = self.settings.default_chat_effort();
                let current = self.chat_profile(place).effort;
                for (key, name) in ai::EFFORTS {
                    items.push(MenuItem { label: t(name).into(), checked: current == key, note: (overridden && key == default).then(|| t("默认设置").into()), cmd: Cmd::SetChatEffort(place, key.to_string()) });
                }
            }
            MenuKind::ChatContext(place) => {
                let profile = self.chat_profile(place);
                // A model that is none of the settings' has nowhere to keep it.
                if self.settings.model(&profile.id).is_none() { return }
                context_items(&profile, |tokens| Cmd::SetContextOf(profile.id.clone(), tokens), &mut items);
            }
            MenuKind::NewModelKind => {
                let Some(view) = self.settings_view.as_ref() else { return };
                let chosen = view.new_model_kind();
                let guessed = crate::settings::model_kind_label(wisp_core::provider::guessed_kind(&view.new_model_text(cx)));
                items.push(MenuItem { label: t("自动").into(), checked: chosen.is_none(), note: Some(guessed.into()), cmd: Cmd::SetNewModelKind(None) });
                breaks.push(items.len());
                for (kind, name) in [("", t("对话模型")), (wisp_core::imagegen::KIND, t("生图模型")), (wisp_core::judge::KIND, t("判断模型"))] {
                    items.push(MenuItem { label: name.into(), checked: chosen == Some(kind), note: None, cmd: Cmd::SetNewModelKind(Some(kind.to_string())) });
                }
            }
            MenuKind::TaskModel(task) => {
                let bound = self.settings.tasks.get(task).to_string();
                // Questions always have a model: the first one until another is chosen.
                let chosen = if task == Task::Chat || task.draws() { self.settings.profile_for(task).map(|p| p.id).unwrap_or_default() } else { bound };
                if task != Task::Chat && !task.draws() {
                    items.push(MenuItem { label: t("与助手相同").into(), checked: chosen.is_empty(), note: None, cmd: Cmd::SetTaskModel(task, String::new()) });
                    breaks.push(items.len());
                }
                self.model_items(|m| task.takes(m), &chosen, |id| Cmd::SetTaskModel(task, id), &mut items, &mut breaks);
            }
            MenuKind::ScreenRecord => items = self.screen_record_menu(),
            MenuKind::ScreenOrder => {
                let Some(lib) = &self.lib else { return };
                let current = crate::screen::order_now(&lib.info.screen_order);
                items.extend(wisp_core::screening::ORDERS.iter().map(|(key, name)| MenuItem { label: t(name).into(), checked: current == *key, note: None, cmd: Cmd::ScreenOrder(key.to_string()) }));
            }
            MenuKind::GuestModel(guest) => {
                let Some(chosen) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()).and_then(|rt| rt.run.guest(guest)).map(|guest| guest.model.clone()) else { return };
                let chat = self.settings.profile_for_or_default(Task::Chat).title();
                items.push(MenuItem { label: tf!("跟对话一样（{}）", "As the conversation ({})", chat).into(), checked: chosen.is_empty(), note: None, cmd: Cmd::Roundtable(crate::roundtable::Do::Model(guest, String::new())) });
                breaks.push(items.len());
                self.model_items(|m| m.speaks(), &chosen, |id| Cmd::Roundtable(crate::roundtable::Do::Model(guest, id)), &mut items, &mut breaks);
            }
            MenuKind::RoundtableExport => {
                use crate::roundtable::{Do, Export};
                items.push(MenuItem { label: t("网页（报告与完整记录）").into(), checked: false, note: Some(t("可点的焦点、发言和参考文献").into()), cmd: Cmd::Roundtable(Do::Export(Export::Html)) });
                items.push(MenuItem { label: t("Markdown").into(), checked: false, note: None, cmd: Cmd::Roundtable(Do::Export(Export::Markdown)) });
            }
            MenuKind::ExtractRetry => {
                let Some(lib) = self.lib.as_ref() else { return };
                // 提取 writes values out: a model that only judges cannot.
                self.model_items(|m| m.speaks(), &self.extract_profile(&lib.extract.with).id, |id| Cmd::Extract(crate::extract::Do::Retry(id)), &mut items, &mut breaks);
            }
            MenuKind::Screening(id) => {
                let Some(current) = self.lib.as_ref().and_then(|l| l.paper(&id)).map(|p| p.screening.clone()) else { return };
                let hints = [("pending", t("还没有判断")), ("included", t("确定要收，进入文献列表")), ("uncertain", t("现在定不了，留到下一轮")), ("irrelevant", t("确定不收，只用来挡住重复导入"))];
                for (value, label) in SCREENINGS {
                    let hint = hints.iter().find(|(v, _)| *v == value).map(|(_, h)| SharedString::from(*h));
                    items.push(MenuItem { label: t(label).into(), checked: current == value, note: hint, cmd: Cmd::SetScreening(id.clone(), value.into()) });
                }
            }
            MenuKind::Filter(key) => {
                let Some(lib) = &self.lib else { return };
                let f = &lib.filters;
                let fixed = |table: &[(&str, &str)]| table.iter().map(|(v, l)| (v.to_string(), t(l).to_string(), None)).collect::<Vec<_>>();
                let counted = |list: Vec<(String, usize)>| list.into_iter().take(40).map(|(v, n)| (v.clone(), v, Some(n))).collect::<Vec<_>>();
                // Several tags can be chosen and some excluded: each chosen one is ticked, an excluded one says so.
                if key == FilterKey::Tag {
                    items.push(MenuItem { label: t("全部").into(), checked: f.tags.is_empty() && f.not_tags.is_empty(), note: None, cmd: Cmd::SetFilter(key.clone(), String::new()) });
                    // The rows of the sidebar's tree by their whole names, those on the most papers first: a parent is here for its branch.
                    for node in filter::tag_hits(&lib.tag_tree, "").into_iter().take(40).map(|at| &lib.tag_tree[at]) {
                        let note = if f.excluded(&node.path) { t("已排除").to_string() } else { node.papers.to_string() };
                        items.push(MenuItem { label: node.path.clone().into(), checked: f.chosen(&node.path), note: Some(note.into()), cmd: Cmd::SetFilter(key.clone(), node.path.clone()) });
                    }
                } else {
                    // A span of numbers: the usual ones by name with how many papers each keeps, then one typed.
                    let now = time::now_millis();
                    let kept = |set: &dyn Fn(&mut Filters)| Some(filter::count_with(&lib.papers, set, now));
                    let (current, choices): (String, Vec<(String, String, Option<usize>)>) = match &key {
                        FilterKey::Year => (f.year.clone(), crate::library::YEARS_BACK.iter().map(|n| format!("last:{n}")).map(|value| (value.clone(), crate::library::year_label(&value), kept(&|f| f.year = value.clone()))).collect()),
                        FilterKey::Impact => (f.impact.clone(), crate::library::IMPACTS.iter().map(|least| filter::span_value(Some(least), None)).map(|value| (value.clone(), crate::library::impact_label(&value), kept(&|f| f.impact = value.clone()))).collect()),
                        FilterKey::Zone => {
                            let which = crate::library::zone_sort(&self.settings);
                            (f.zone.clone(), (1..=3).map(|last| filter::zone_value(which, last)).map(|value| (value.clone(), crate::library::zone_label(&value), kept(&|f| f.zone = value.clone()))).collect())
                        }
                        FilterKey::Source => (f.source.clone(), filter::source_counts(&lib.papers).into_iter().take(40).map(|(v, n)| (v.clone(), crate::i18n::phrase(&v), Some(n))).collect()),
                        FilterKey::Reading => (f.reading.clone(), fixed(&READINGS)),
                        FilterKey::Screening => (f.screening.clone(), fixed(&SCREENINGS)),
                        FilterKey::Fulltext => (f.fulltext.clone(), fixed(&FULLTEXTS)),
                        FilterKey::Preprint => (f.preprint.clone(), fixed(&[("yes", t("只看预印本")), ("no", t("不含预印本"))])),
                        FilterKey::Notice => (f.notice.clone(), [("yes", t("只看有撤稿或关注声明的")), ("no", t("不含有撤稿或关注声明的"))].map(|(value, label)| (value.to_string(), label.to_string(), kept(&|f| f.notice = value.into()))).into()),
                        FilterKey::Field(id) => (f.fields.get(id).cloned().unwrap_or_default(), counted(filter::field_counts(&lib.papers, id))),
                        FilterKey::Tag => unreachable!("the tags are listed above"),
                    };
                    items.push(MenuItem { label: t("全部").into(), checked: current.is_empty(), note: None, cmd: Cmd::SetFilter(key.clone(), String::new()) });
                    let mut named = current.is_empty();
                    for (value, label, count) in choices {
                        named |= current == value;
                        items.push(MenuItem { label: label.into(), checked: current == value, note: count.map(|n| n.to_string().into()), cmd: Cmd::SetFilter(key.clone(), value) });
                    }
                    match &key {
                        FilterKey::Year => {
                            // The years one by one come last; a span typed is ticked on its own row, which says what it is.
                            let years = counted(filter::years(&lib.papers));
                            let typed = !named && !years.iter().any(|(value, ..)| *value == current);
                            items.push(MenuItem { label: t("自定义区间…").into(), checked: typed, note: typed.then(|| crate::library::year_label(&current).into()), cmd: Cmd::FilterRange(key.clone()) });
                            breaks.push(items.len());
                            for (value, label, count) in years {
                                items.push(MenuItem { label: label.into(), checked: current == value, note: count.map(|n| n.to_string().into()), cmd: Cmd::SetFilter(key.clone(), value) });
                            }
                        }
                        FilterKey::Impact => items.push(MenuItem { label: t("自定义范围…").into(), checked: !named, note: (!named).then(|| crate::library::impact_label(&current).into()), cmd: Cmd::FilterRange(key.clone()) }),
                        FilterKey::Zone => {
                            // Which partition the zones are of is the 分区 column's (设置 › 外观): the same choice, here where it is needed.
                            breaks.push(items.len());
                            let which = crate::library::zone_sort(&self.settings);
                            for (value, label) in wisp_core::journals::ZONES {
                                items.push(MenuItem { label: tf!("分区表：{}", "Partition: {}", t(label)).into(), checked: value == which, note: None, cmd: Cmd::SetJournalZone(if value == "cas" { String::new() } else { value.to_string() }) });
                            }
                        }
                        // Where the filter is, what it goes by is brought up to date.
                        FilterKey::Notice => {
                            breaks.push(items.len());
                            items.push(MenuItem { label: t("到 Crossref 核对这个文献库").into(), checked: false, note: Some(t("只发送 DOI").into()), cmd: Cmd::Retractions(crate::retractions::Do::Check(vec![])) });
                        }
                        _ => {}
                    }
                }
            }
        }
        if items.is_empty() && !matches!(menu_kind, MenuKind::WriteLanguage | MenuKind::ManuscriptAbout | MenuKind::FilePrompt) { return }
        let mut menu = Menu { kind: menu_kind, at, from: None, items, breaks, active: None, paper, filter, scroll: ScrollHandle::new(), under: None, turning: None };
        if let Some(at) = reading { menu.open_at(at) }
        self.menu = Some(menu);
        cx.notify();
    }
}

#[cfg(test)]
mod menu_tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{Menu, MenuItem, MenuKind, MenuSide, menu_most, menu_place, under_place};
    use crate::app::Cmd;
    use crate::context::Nav;
    use gpui::{Bounds, Corner, ScrollHandle, point, px, size};

    fn row(label: &str) -> MenuItem {
        MenuItem { label: label.to_string().into(), checked: false, note: None, cmd: Cmd::CopyText(label.into()) }
    }

    #[test]
    fn what_does_one_thing_is_one_row_and_one_alone_stays_itself() {
        assert_eq!(MenuItem::fold("复制", vec![]), None);
        assert_eq!(MenuItem::fold("复制", vec![row("题目")]), Some(row("题目")));
        let folded = MenuItem::fold("复制", vec![row("题目"), row("DOI")]).unwrap();
        assert_eq!((folded.label.as_ref(), folded.under().map(|items| items.len())), ("复制", Some(2)));
        assert!(row("题目").under().is_none());
    }

    #[test]
    fn the_keys_go_into_a_second_level_and_out_again() {
        let items = vec![row("a"), MenuItem::fold("复制", vec![row("x"), row("y"), row("z")]).unwrap(), row("b")];
        let mut menu = Menu { kind: MenuKind::Sort, at: point(px(0.), px(0.)), from: None, items, breaks: vec![], active: None, paper: None, filter: false, scroll: ScrollHandle::new(), under: None, turning: None };
        let at = |menu: &Menu| (menu.active, menu.under.as_ref().map(|under| (under.of, under.active)));
        // Along the menu; → on a row that stands for nothing does nothing.
        assert_eq!((menu.key(Nav::Down), menu.key(Nav::Right), at(&menu)), (None, None, (Some(0), None)));
        // Onto 复制, which opens nothing by itself; → goes in, to its first item, and round its end.
        assert_eq!((menu.key(Nav::Down), at(&menu)), (None, (Some(1), None)));
        assert_eq!((menu.key(Nav::Right), at(&menu)), (None, (Some(1), Some((1, Some(0))))));
        assert_eq!((menu.key(Nav::Up), at(&menu)), (None, (Some(1), Some((1, Some(2))))));
        assert_eq!(menu.key(Nav::Open), Some(Cmd::CopyText("z".into())));
        // ← comes out to its row; Enter there goes in as → does.
        assert_eq!((menu.key(Nav::Left), at(&menu)), (None, (Some(1), None)));
        assert_eq!((menu.key(Nav::Open), at(&menu)), (None, (Some(1), Some((1, Some(0))))));
        // Opened by the pointer, no item of it is lit: ↓ goes on in the menu from its row, → goes in.
        menu.active = None;
        menu.open_under(1, false);
        assert_eq!((menu.key(Nav::Right), at(&menu)), (None, (Some(1), Some((1, Some(0))))));
        menu.open_under(1, false);
        assert_eq!((menu.key(Nav::Down), at(&menu)), (None, (Some(2), None)));
        assert_eq!(menu.key(Nav::Open), Some(Cmd::CopyText("b".into())));
        // A row that stands for nothing opens nothing.
        menu.open_under(0, true);
        assert!(menu.under.is_none());
    }

    #[test]
    fn a_second_level_stands_beside_its_row_inside_the_window() {
        let (window, card) = (size(px(1360.), px(860.)), size(px(160.), px(160.)));
        // To the right, its first row in line with the row; the two cards lap a little.
        assert_eq!(under_place((px(300.), px(520.)), px(200.), card, window), point(px(517.), px(195.)));
        // No room at the right: to the left.
        assert_eq!(under_place((px(1130.), px(1350.)), px(200.), card, window), point(px(973.), px(195.)));
        // Near the foot it is moved up, never over the window's top.
        assert_eq!(under_place((px(300.), px(520.)), px(800.), card, window).y, px(692.));
        assert_eq!(under_place((px(300.), px(520.)), px(800.), size(px(160.), px(900.)), window).y, px(8.));
        // Room on neither side of a narrow window: on the side with more, inside it.
        let narrow = size(px(400.), px(860.));
        assert_eq!(under_place((px(60.), px(280.)), px(200.), card, narrow).x, px(232.));
        assert_eq!(under_place((px(140.), px(380.)), px(200.), card, narrow).x, px(8.));
    }

    /// A right click's menu may take the window's whole room, so that its last row is in sight with the first; one
    /// by a button ends at 520 px, and neither is taller than the window has room for.
    #[test]
    fn a_menu_under_the_pointer_is_as_tall_as_the_window_lets_it() {
        assert_eq!((menu_most(false, px(844.)), menu_most(true, px(844.))), (px(844.), px(520.)));
        assert_eq!((menu_most(false, px(400.)), menu_most(true, px(400.))), (px(400.), px(400.)));
    }

    #[test]
    fn an_item_stands_under_the_lines_drawn_over_it() {
        let menu = |kind: MenuKind, breaks: Vec<usize>| Menu { kind, at: point(px(0.), px(0.)), from: None, items: vec![], breaks, active: None, paper: None, filter: false, scroll: ScrollHandle::new(), under: None, turning: None };
        // No groups: an item is its own row.
        let plain = menu(MenuKind::Sort, vec![]);
        assert_eq!((plain.row_of(0), plain.row_of(7)), (0, 7));
        // A line over the third item and one over the sixth.
        let grouped = menu(MenuKind::Sort, vec![2, 5]);
        assert_eq!([0, 1, 2, 4, 5, 6].map(|at| grouped.row_of(at)), [0, 1, 3, 5, 7, 8]);
        // A tag's colours are a row more, over its last group.
        let tag = menu(MenuKind::Tag("a".into()), vec![2, 5]);
        assert_eq!([1, 2, 4, 5].map(|at| tag.row_of(at)), [1, 3, 5, 8]);
    }

    #[test]
    fn a_menu_stands_by_what_opened_it_and_never_over_it() {
        let window = px(860.);
        // Under a button, left edges in line, a little apart.
        let button = Bounds::new(point(px(100.), px(40.)), size(px(80.), px(30.)));
        assert_eq!(menu_place(button, MenuSide::Below, px(200.), window), (Corner::TopLeft, point(px(100.), px(74.))));
        // At the window's foot there is no room underneath: over it, the menu's foot a little above the button.
        let low = Bounds::new(point(px(100.), px(800.)), size(px(80.), px(30.)));
        assert_eq!(menu_place(low, MenuSide::Below, px(200.), window), (Corner::BottomLeft, point(px(100.), px(796.))));
        // A menu that fits just under it stays under it.
        let mid = Bounds::new(point(px(100.), px(600.)), size(px(80.), px(30.)));
        assert_eq!(menu_place(mid, MenuSide::Below, px(218.), window).0, Corner::TopLeft);
        assert_eq!(menu_place(mid, MenuSide::Below, px(219.), window).0, Corner::BottomLeft);
        // No room either way: under it, where the window's margin moves it up as it must.
        assert_eq!(menu_place(mid, MenuSide::Below, px(700.), window).0, Corner::TopLeft);
        // A row of the sidebar: to its right, tops in line, the rows under it left alone.
        let row = Bounds::new(point(px(10.), px(290.)), size(px(204.), px(30.)));
        assert_eq!(menu_place(row, MenuSide::Beside, px(200.), window), (Corner::TopLeft, point(px(218.), px(290.))));
    }
}
