//! 先聊，后建库: the assistant on the home page. A conversation started there is a library that has not been
//! put on the shelf (`LibraryInfo::draft`): its own folder and database, so the conversation, the papers kept
//! in it, a manuscript handed in for review and its comments are all a library's already, and 建成文献库 only
//! names it and clears the flag (`libraries::promote`). Nothing is made before the first question is sent:
//! the home page's box (`Home`) holds the words and files until then (`draft_send`).
//!
//! A draft is drawn as the window with only the conversation (`render_draft`): no sidebar and no library
//! navigation, the page 助手 (`Page::Ask`, `Talk::Library`), 「← 首页」 at the top left. A Word file handed in
//! is the draft's manuscript, at the right of the conversation with its comments (审稿); the assistant leaves
//! its remarks there with the tool `comment_manuscript`.

use crate::app::{Choose, Cmd, Modal, Pick, Side, Talk, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::{Path, PathBuf};
use wisp_core::ai::{self, Offer};
use wisp_core::libraries;
use wisp_core::settings::Task;

/// What the home page's box says while it is empty.
pub(crate) const PLACEHOLDER: &str = "有个想法，或者一份稿子？直接说，/ 选择命令，@ 指文献库，可以粘贴图片";
/// How wide a column of comments beside a manuscript under review is, and the page it needs beside the other two.
const COMMENTS_W: f32 = 320.;
const ROOM_FOR_COMMENTS: f32 = 1120.;
/// A page narrower than this puts the manuscript over the conversation.
const STACK_UNDER: f32 = 640.;

/// A quiet start under the box: its icon, the short name on the line, what hovering over it says it does (the
/// name in full first, which is all a start says when the line has room for icons only), what it puts in the box,
/// and whether it picks a Word file first (a manuscript is what it is about).
struct Start {
    icon: &'static str,
    label: &'static str,
    tip: &'static str,
    words: &'static str,
    pick: bool,
}

const STARTS: [Start; 8] = [
    Start { icon: "compass", label: "调研想法", tip: "调研一个想法：在框里写下这个想法，助手查文献、整理成一份调研", words: "帮我调研一下这个想法：", pick: false },
    Start { icon: "scan-text", label: "审稿件", tip: "审一份稿件：先选一份 PDF 或 Word 稿件，审稿意见写在它旁边", words: "帮我审一下这份稿件：逻辑、论据和表述，意见作为批注留在稿件上。", pick: true },
    Start { icon: "search", label: "找文献", tip: "找几篇文献：在框里写要找什么，助手去文献数据库里检索", words: "帮我找几篇文献：", pick: false },
    Start { icon: "book-plus", label: "Word 建库", tip: "从 Word 建文献库：先选一份 Word 文件，它参考文献表里的文献收成一个文献库", words: "把这份 Word 文件参考文献表里的文献都收进来，建成一个文献库。", pick: true },
    Start { icon: "library", label: "问文献库", tip: "问我的文献库：在框里写问题，助手在你的文献库里查，只读不改", words: "在我的文献库里查一查：", pick: false },
    Start { icon: "pen-line", label: "写稿件", tip: "写一篇稿件：新建一份稿件，不必先有文献库", words: "", pick: false },
    Start { icon: "git-branch", label: "探索方向", tip: "探索一个方向：给一个关键词，画布上一步步长出思路和它们的文献，由你取舍", words: "", pick: false },
    Start { icon: "users", label: "开圆桌", tip: "讨论一个问题，或让多个模型为一组文献打分排名", words: "", pick: false },
];
/// A start's name on the line: under a context key of its own where the name in another language is shorter than
/// where the same words stand elsewhere (写稿件 is "Write manuscript" in a menu, "Write" here).
fn start_label(start: &Start) -> &'static str {
    crate::i18n::tc(&format!("start.{}", start.label), start.label)
}

/// The starts in the order they are shown, in two groups told apart by what a click does: those that begin a piece
/// of work with a page of its own (a canvas, a table, a review, a manuscript), and after them those that only put
/// the opening words of a question into the box. In each group, by where one is in the work: no idea yet, an idea,
/// a manuscript, papers. Their places in `STARTS` stay as they were, which scripted steps name (`homestart`).
const SHOWN: [usize; 8] = [EXPLORE, ROUNDTABLE, REVIEW, WRITE, 0, 2, ACROSS, COLLECT];
/// How many of `SHOWN` are the first group: after them stands the rule between the two.
const OWN_PAGE: usize = 4;
/// A start's padding at each side, the gap between two, and the room at each side of the rule between the groups.
const START_PAD: f32 = 8.;
const START_GAP: f32 = 2.;
const START_RULE: f32 = 8.;
/// The start that explores a direction (`explore.rs`): what the box holds is then the keyword, and sending it opens
/// a conversation with its canvas instead of asking the assistant.
const EXPLORE: usize = 6;
/// The start that sets a question at the round table (`roundtable.rs`): what the box holds is the question, and
/// sending it opens a conversation with the table beside it.
const ROUNDTABLE: usize = 7;
/// The start that has a manuscript refereed (`referee.rs`): it picks the file, and what the box holds is then what
/// the referees are asked to mind; sending opens a conversation with the review beside it.
const REVIEW: usize = 1;
/// The start that asks the libraries on the shelf (跨库提问): not offered while there is none.
const ACROSS: usize = 4;
/// The start that begins a manuscript in no library (`Do::Write`): it opens that manuscript, and puts no words in the box.
const WRITE: usize = 5;
/// The start whose Word file is read for the works it cites (`import_docx_references`), not taken in as a manuscript to review.
const COLLECT: usize = 3;

/// The words a file dropped on the page leaves in an empty box, by what the file is: a question to begin with, which
/// 审一份稿件 takes out again (what its box holds is what the referees are to mind).
const OPENINGS: [&str; 3] = ["把这篇文献做成幻灯片，以附上的这份幻灯片为参考。", "看看这份幻灯片：之后做幻灯片时以它为参考。", "这篇文献讲了什么？方法和主要结论是什么？"];

/// What the assistant's page says over its box, one line each time it opens: an invitation in words a
/// researcher might be thinking in, never the same one twice running.
const GREETINGS: [&str; 8] = [
    "今天想弄清楚哪个问题？",
    "今天想复盘哪个研究方向？",
    "有什么新的科研想法？说来听听。",
    "哪篇文献还没读透？一起看看。",
    "哪两篇文献值得放在一起比一比？",
    "卡在哪一步了？说说看。",
    "最近读到的哪个结论，还想再核对一遍？",
    "从一个问题、一篇 PDF 或一份稿子开始。",
];

/// The line after `last` for a page opened at `seed` (any number that differs from one opening to the next).
fn greeting_after(last: Option<usize>, seed: u64) -> usize {
    let count = GREETINGS.len();
    match last {
        // One of the others: a step of 1 to count - 1 from the last never lands on it.
        Some(last) => (last + 1 + (seed % (count as u64 - 1)) as usize) % count,
        None => (seed % count as u64) as usize,
    }
}

/// Of the slash commands, those a conversation can begin with: not the ones the window carries out on one that is
/// there, nor the one that works on the manuscript being written (`ai::LINK_CITES`), of which the home page has none.
fn first_offers(mut offers: Vec<Offer>) -> Vec<Offer> {
    offers.retain(|offer| (!offer.runs || offer.custom || offer.name == ai::ROUNDTABLE) && (offer.custom || ![ai::LINK_CITES, ai::TIGHTEN, ai::PERMISSION].contains(&offer.name.as_str())));
    offers
}

/// The home page's box: what the first question will be, and the files that go with it.
pub struct Home {
    pub input: Entity<TextInput>,
    pub input_scroll: ScrollHandle,
    /// A Word file to review, a PDF to talk about: taken into the conversation when the question is sent.
    pub files: Vec<PathBuf>,
    /// Very long texts pasted into the home box, carried into the conversation when sent.
    pub pastes: Vec<crate::chat_state::PendingPaste>,
    /// Pictures pasted, picked or dropped into the home box, carried into the conversation when sent.
    pub attachments: Vec<crate::chat_state::ChatImage>,
    /// Pictures currently being read and prepared off the main thread.
    pub attaching: usize,
    /// The box's Word files are for the works they cite (the start 从 Word 建文献库): they go with the question as files
    /// the assistant reads, not as a manuscript to review.
    pub collect: bool,
    /// The conversation just made, and how many of its files are still being taken in: its first question waits for them.
    pub waiting: Option<(String, usize)>,
    /// The box is to have the keyboard when it is next drawn (a file was dropped, which brings no window along).
    pub focus: bool,
    /// 探索一个方向 was chosen: what is sent is a keyword to explore, said by a chip in the box, with the first
    /// ideas and how many are looked for at once set beside it (`explore.rs`).
    pub exploring: Option<crate::explore::Setup>,
    /// 审一份稿件 was chosen: the box's file is refereed, on the side and in the way set here (`referee.rs`).
    pub refereeing: Option<crate::referee::Setup>,
    /// 开一场圆桌 was chosen: what is sent is the question, with the pace and the guests set here (`roundtable.rs`).
    pub roundtable: Option<crate::roundtable::Setup>,
    /// 审一份稿件: the journal the manuscript is sent to, written beside the two switches or left empty. With one,
    /// the manuscript is measured by what that journal published of late on the same matter (`referee.rs`).
    pub journal: Entity<TextInput>,
    /// The assistant's page is on show in place of the home page: the box, the starts and 最近对话 (`render_start_page`).
    /// No library is open meanwhile; what is in the box stays while the app runs.
    pub open: bool,
    /// The line over the box (`GREETINGS`), chosen when the page was last opened; none before the first time.
    pub greeting: Option<usize>,
    /// Inside a conversation, 历史 lists the other conversations in its place.
    pub listing: bool,
    /// 稍后 on the card that offers 建成文献库: that conversation, and how many papers it held then. The card is back once more come in.
    pub later: Option<(String, usize)>,
    /// What the `@` being typed in the box can name (the libraries on the shelf), and how its mentions are drawn (`mention.rs`).
    pub mentions: crate::mention::Mentions,
    /// Which of the slash commands on offer at the box is picked, and whether Escape closed their list (until the text changes).
    pub slash: usize,
    pub slash_closed: bool,
    /// Per-conversation thinking effort override before the draft is created.
    pub effort: Option<String>,
    /// 最近对话 beyond the home side's own conversations: the libraries' latest, and the search over the list (`talks.rs`).
    pub talks: crate::talks::Talks,
    _heard: Subscription,
    _heard_journal: Subscription,
}

impl Home {
    /// The assistant's page comes on show, with another line over its box when it was not on show already.
    pub fn show(&mut self) {
        if !self.open {
            let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos() as u64 / 1000);
            self.greeting = Some(greeting_after(self.greeting, seed));
        }
        self.open = true;
    }

    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Home {
        let input_scroll = ScrollHandle::new();
        let input = cx.new(|cx| {
            let mut input = TextInput::new(PLACEHOLDER, cx).multiline(1);
            input.submit_on_enter = true;
            input.accepts_images = true;
            input.accepts_long_paste = true;
            input.follow = Some(input_scroll.clone());
            input
        });
        let heard = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| this.home_input(*event, window, cx));
        let journal = cx.new(|cx| TextInput::new("投稿的期刊，可不填", cx));
        // Enter in it goes on to the box; the line under the box says what the name was taken for as it is typed.
        let heard_journal = cx.subscribe_in(&journal, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Submit => this.home.input.read(cx).focus(window),
            InputEvent::Changed => cx.notify(),
            _ => {}
        });
        Home { input, input_scroll, files: vec![], pastes: vec![], attachments: vec![], attaching: 0, collect: false, exploring: None, refereeing: None, roundtable: None, journal, _heard_journal: heard_journal, waiting: None, focus: false, open: false, greeting: None, listing: false, later: None, mentions: Default::default(), slash: 0, slash_closed: false, effort: None, talks: crate::talks::Talks::new(cx), _heard: heard }
    }
}

/// What the home page's assistant and a conversation not yet made a library can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The assistant's page with nothing said yet: the home page's corner button, the palette, the shortcut `ask` on home.
    Begin,
    /// 新对话 inside a conversation: out of it, to that page.
    New,
    /// 历史 inside a conversation: the conversations listed in its place, or the conversation again.
    History,
    /// Send what the box holds: the conversation is made here.
    Send,
    /// A start line under the box, by its place in `STARTS`.
    Start(usize),
    /// The box's chip of 探索一个方向 closed: what is sent is a question again.
    Exploring(bool),
    ExploreSeeds(usize),
    ExploreAtOnce(usize),
    /// 审一份稿件 chosen, or its chip closed; the side the person is on and the way of reviewing, set in the box.
    Refereeing(bool),
    RefereeAs(wisp_core::referee::Angle),
    RefereeBy(wisp_core::referee::Mode),
    /// 开一场圆桌 chosen, or its chip closed; whether the table waits after every round, and how many guests come.
    Roundtable(bool),
    RankPapers(bool),
    Reviewer(String),
    RoundPace(wisp_core::roundtable::Pace),
    RoundSeats(usize),
    /// Pick pictures, a Word file, a PDF or a PowerPoint file for the box.
    Pick,
    RemoveFile(usize),
    RemoveImage(usize),
    /// Take a conversation up again from 最近对话.
    Open(String),
    /// A row of 最近对话 that is a library's conversation, or one a search found by what was said: gone to (`talks_go`).
    Go(crate::talks::Goto),
    /// The × in the search over 最近对话: the list unsearched again, the keyboard still in the field.
    ClearFind,
    /// The dialog that names it anew.
    Rename(String),
    /// 建成文献库: the new-library dialog, set for this conversation.
    Promote(String),
    /// 稍后 on the card under the conversation that offers 建成文献库.
    Later,
    /// The sparkle by that dialog's name and topic: the model proposes both from the conversation.
    Propose,
    /// A manuscript begun without a library (未绑定, `written.rs`): the start 写一篇稿件, the palette. What the box
    /// holds goes along, into the box of the manuscript's conversation.
    Write,
    /// The manuscript beside the conversation: shown (稿件 in the conversation's header), or closed (its ×) so the conversation has the page.
    Manuscript(bool),
}

/// Under the box while 探索一个方向 is chosen: what sending the keyword sets going, and that it is the person's to steer.
fn explore_line(setup: crate::explore::Setup) -> String {
    if setup.at_once <= 1 { return tf!("写一个关键词或方向，发送后模型先提出 {} 个思路，逐个查文献；随时可以停下、剪掉一支", "Write a keyword; the model proposes {} ideas and looks each up in turn. Stop or cut a branch at any time", setup.seeds) }
    tf!("写一个关键词或方向，发送后模型先提出 {} 个思路，同时查 {} 个；随时可以停下、剪掉一支", "Write a keyword; the model proposes {} ideas and looks {} up at once. Stop or cut a branch at any time", setup.seeds, setup.at_once)
}

/// A switch of the box's options: its choices kept on one line, whatever room the row around it leaves. `segmented`
/// wraps, and in a wrapping row it is measured at its narrowest, a choice to a line.
pub(crate) fn switch(id: &'static str, choices: Vec<(&'static str, Cmd)>, chosen: usize, this: &Workspace, cx: &mut Context<Workspace>) -> Div {
    crate::settings::segmented(id, choices, chosen, this, cx).flex_nowrap().text_size(text_px(12.))
}

/// A count as a switch's label, which lasts as long as the window.
pub(crate) fn number(n: usize) -> &'static str {
    const DIGITS: [&str; 13] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12"];
    DIGITS.get(n).copied().unwrap_or("?")
}

/// Whether a file can start a conversation: a Word file or LaTeX (a manuscript to review), a PDF (a paper to talk about) or
/// a PowerPoint file (the reference slides are made after).
pub fn starts_one(path: &Path) -> bool {
    path.is_file() && (crate::comments::is_deck(path) || path.extension().and_then(|e| e.to_str()).is_some_and(|e| crate::comments::is_written(path) || e.eq_ignore_ascii_case("pdf")))
}

/// Whether a file can be refereed: a PDF, a Word file or LaTeX.
fn reviewed(path: &Path) -> bool {
    crate::comments::is_written(path) || path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

impl Workspace {
    pub(crate) fn run_draft(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Begin => {
                self.show_assistant(cx);
                self.home.input.read(cx).focus(window);
            }
            Do::New => {
                self.run(Cmd::GoHome, window, cx);
                self.show_assistant(cx);
                self.home.input.read(cx).focus(window);
            }
            // The list opens unsearched and read anew, with the keyboard in its search; closed, the keyboard is the box's again.
            Do::History => {
                self.home.listing = !self.home.listing;
                if self.home.listing {
                    self.talks_fresh(cx);
                    self.home.talks.find.read(cx).focus(window);
                } else if let Some(lib) = self.lib.as_ref() {
                    lib.library_chat.input.read(cx).focus(window);
                }
            }
            Do::Go(go) => return self.talks_go(go, window, cx),
            Do::ClearFind => {
                self.home.talks.find.update(cx, |input, cx| input.set_text("", cx));
                self.talks_typed(String::new(), cx);
                self.home.talks.find.read(cx).focus(window);
            }
            Do::Send => self.draft_send(window, cx),
            Do::Write => {
                let asked = self.home.input.read(cx).text().to_string();
                let effort = self.home.effort.take();
                let pastes = std::mem::take(&mut self.home.pastes);
                let attachments = std::mem::take(&mut self.home.attachments);
                self.home.input.update(cx, |input, cx| input.set_text("", cx));
                self.write_unbound(asked, window, cx);
                if let Some(lib) = self.lib.as_mut() {
                    lib.library_chat.effort = effort;
                    lib.library_chat.pastes = pastes;
                    lib.library_chat.attachments = attachments;
                }
            }
            Do::Start(WRITE) => return self.run_draft(Do::Write, window, cx),
            Do::Start(EXPLORE) => return self.run_draft(Do::Exploring(true), window, cx),
            Do::Start(REVIEW) => return self.run_draft(Do::Refereeing(true), window, cx),
            Do::Start(ROUNDTABLE) => return self.run_draft(Do::Roundtable(true), window, cx),
            Do::Roundtable(on) => {
                self.home.roundtable = on.then(|| self.home.roundtable.take().unwrap_or_default());
                if on { (self.home.exploring, self.home.refereeing, self.home.collect) = (None, None, false) }
                self.home.input.read(cx).focus(window);
            }
            Do::RankPapers(on) => {
                let Some(setup) = self.home.roundtable.as_mut() else { return };
                if setup.reviewers.is_some() == on { return }
                setup.reading = false;
                setup.reviewers = on.then(|| wisp_core::roundtable::ranking::panel(&self.settings.profiles()).into_iter().map(|p| p.id.clone()).collect());
                if on && STARTS.iter().map(|s| s.words).chain(OPENINGS).any(|words| !words.is_empty() && self.home.input.read(cx).text().trim() == t(words)) {
                    self.home.input.update(cx, |input, cx| input.set_text("", cx));
                }
                self.home.input.read(cx).focus(window);
            }
            Do::Reviewer(id) => {
                let Some(ids) = self.home.roundtable.as_mut().and_then(|s| s.reviewers.as_mut()) else { return };
                let profiles = self.settings.profiles();
                let Some(chosen) = profiles.iter().find(|p| p.id == id) else { return };
                let selected = ids.contains(&id);
                ids.retain(|other| !profiles.iter().any(|p| &p.id == other && p.model.trim().eq_ignore_ascii_case(chosen.model.trim())));
                if !selected { ids.push(id) }
            }
            Do::RoundPace(pace) => if let Some(setup) = self.home.roundtable.as_mut() { setup.pace = pace },
            Do::RoundSeats(seats) => if let Some(setup) = self.home.roundtable.as_mut() { setup.seats = seats.clamp(wisp_core::roundtable::LEAST_SEATS, wisp_core::roundtable::MOST_SEATS) },
            Do::Exploring(on) => {
                self.home.exploring = on.then(|| self.home.exploring.unwrap_or_default());
                if on { (self.home.refereeing, self.home.roundtable) = (None, None) }
                self.home.input.read(cx).focus(window);
            }
            Do::Refereeing(on) => {
                self.home.refereeing = on.then(|| self.home.refereeing.unwrap_or_default());
                if on { (self.home.exploring, self.home.roundtable, self.home.collect) = (None, None, false) }
                // The opening words a dropped file left in the box are a question's, not what the referees are to mind.
                if on && STARTS.iter().map(|start| start.words).chain(OPENINGS).any(|words| !words.is_empty() && self.home.input.read(cx).text().trim() == t(words)) { self.home.input.update(cx, |input, cx| input.set_text("", cx)) }
                if on && !self.home.files.iter().any(|path| reviewed(path)) { return self.draft_pick(None, cx) }
                self.home.input.read(cx).focus(window);
            }
            Do::ExploreSeeds(seeds) => if let Some(setup) = self.home.exploring.as_mut() { setup.seeds = seeds.clamp(1, 12) },
            Do::ExploreAtOnce(at_once) => if let Some(setup) = self.home.exploring.as_mut() { setup.at_once = at_once.clamp(1, 12) },
            Do::RefereeAs(angle) => if let Some(setup) = self.home.refereeing.as_mut() { setup.angle = angle },
            Do::RefereeBy(mode) => if let Some(setup) = self.home.refereeing.as_mut() { setup.mode = mode },
            Do::Start(n) => {
                let Some(Start { words, pick, .. }) = STARTS.get(n) else { return };
                self.home.collect = n == COLLECT;
                if *pick && !self.home.files.iter().any(|path| crate::comments::is_written(path)) { return self.draft_pick(Some(words), cx) }
                self.home.input.update(cx, |input, cx| input.set_text(t(words), cx));
                self.home.input.read(cx).focus(window);
            }
            Do::Pick => self.draft_pick(None, cx),
            Do::RemoveFile(at) => {
                if at < self.home.files.len() { self.home.files.remove(at); }
            }
            Do::RemoveImage(at) => {
                if at < self.home.attachments.len() { self.home.attachments.remove(at); }
            }
            Do::Open(id) => {
                self.home.listing = false;
                self.open_library(&id, window, cx);
                if let Some(lib) = self.lib.as_ref().filter(|lib| lib.info.id == id) { lib.library_chat.input.read(cx).focus(window) }
            }
            Do::Rename(id) => {
                let Some(info) = self.libraries.iter().find(|l| l.id == id).cloned() else { return };
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let name = self.modal_input("对话的名称", &info.name, false, window, cx);
                name.read(cx).focus(window);
                self.modal = Some(Modal::Rename { id, name });
            }
            Do::Promote(id) => {
                // The window is that conversation when the dialog closes: it becomes the library in place.
                if self.lib.as_ref().is_none_or(|lib| lib.info.id != id) { self.open_library(&id, window, cx) }
                if self.lib.as_ref().is_some_and(|lib| lib.info.id == id) { self.run(Cmd::EditLibrary(id), window, cx) }
            }
            Do::Propose => self.draft_propose(cx),
            Do::Later => self.home.later = self.lib.as_ref().map(|lib| (lib.info.id.clone(), lib.papers.len())),
            Do::Manuscript(show) => {
                let Some(lib) = self.lib.as_mut() else { return };
                lib.writing.away = !show;
                if show { lib.writing.editor.read(cx).focus(window) } else { lib.library_chat.input.read(cx).focus(window) }
            }
        }
        cx.notify();
    }

    /// The conversations of the home page, latest first.
    pub(crate) fn conversations(&self) -> impl Iterator<Item = &wisp_core::libraries::LibraryInfo> {
        self.libraries.iter().filter(|info| info.draft)
    }

    /// Whether the open conversation not yet made a library holds a manuscript to stand beside it: one with text,
    /// or, where the conversation was begun as a manuscript (`LibraryInfo::writing`), the manuscript empty as it is.
    pub(crate) fn draft_manuscript(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.info.draft && lib.writing.current().is_some_and(|m| lib.info.writing || m.sections.iter().any(|s| !s.body.trim().is_empty())))
    }

    /// Whether the open library is a conversation not yet made one.
    pub(crate) fn in_draft(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.info.draft)
    }

    /// Whether a button of the assistant's card can be pressed here: 建成文献库 only in a conversation not yet a library,
    /// the library's pages and its search for full texts only in a library. What keeps something for every time only
    /// where its home is (`offer::KEEPING`): 术语表 and the screening goal in a library, the requirement in the
    /// conversation that writes a manuscript, a memory while memory is on.
    pub(crate) fn offer_fits(&self, talk: crate::app::Talk, action: &wisp_core::offer::Action) -> bool {
        let library = self.lib.is_some() && !self.in_draft();
        match action.kind.as_str() {
            "reply" => true,
            "promote_library" => self.in_draft(),
            // 记住 while memory is on; one about the library only in a library, a conversation of the home page having none yet.
            "remember" => !self.settings.memory_off && self.lib.is_some() && (action.scope != wisp_core::memory::Scope::Library.key() || !self.in_draft()),
            // 替换 while memory is on: the memory it replaces is found when it is pressed, and one not found is kept as a new one.
            "replace_memory" => !self.settings.memory_off && self.lib.is_some(),
            "glossary_term" | "screening_criteria" => library,
            "manuscript_requirement" => talk == crate::app::Talk::Write && self.lib.as_ref().is_some_and(|lib| lib.writing.current().is_some()),
            _ => library,
        }
    }

    /// Files or pictures for the first question: dropped on the home page or picked. A box without words is given the
    /// words that say what a document file is for; pictures stay quiet; nothing is sent by itself.
    pub(crate) fn home_attach(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let (pictures, rest): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| crate::picture::is_picture(path));
        // What a LaTeX document is made of comes with it.
        let (documents, rest) = wisp_core::tex::file::sorted(rest);
        let docs: Vec<PathBuf> = documents.into_iter().chain(rest).filter(|path| starts_one(path)).collect();
        if pictures.is_empty() && docs.is_empty() { return self.fail(t("首页的助手收图片、Word 文件（.docx）、LaTeX 文件（.tex）、PDF 和 PowerPoint 文件（.pptx）。其他文件请拖进一个文献库。"), cx) }
        if !pictures.is_empty() {
            self.attach_images_at(crate::mention::Place::Home, pictures.into_iter().map(crate::chat_state::Picture::File).collect(), cx);
        }
        if !docs.is_empty() {
            let word = docs.iter().any(|path| crate::comments::is_written(path));
            // A PowerPoint file alone is a reference to be looked at; with a paper, what the paper's slides are made after.
            let (deck, paper) = (docs.iter().any(|path| crate::comments::is_deck(path)), docs.iter().chain(&self.home.files).any(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))));
            for path in docs {
                if !self.home.files.contains(&path) { self.home.files.push(path) }
            }
            if self.home.input.read(cx).text().trim().is_empty() && self.home.refereeing.is_none() && !self.ranking_selected() {
                let words = if word { STARTS[REVIEW].words } else if deck && paper { OPENINGS[0] } else if deck { OPENINGS[1] } else { OPENINGS[2] };
                self.home.input.update(cx, |input, cx| input.set_text(t(words), cx));
            }
        }
        self.home.focus = true;
        self.show_assistant(cx);
        cx.notify();
    }

    fn draft_pick(&mut self, words: Option<&'static str>, cx: &mut Context<Self>) {
        let ranking = self.ranking_selected();
        let with_pictures = words.is_none() && self.home.refereeing.is_none() && !ranking;
        let extensions: Vec<SharedString> = if ranking {
            vec!["pdf".into(), "docx".into()]
        } else if with_pictures {
            crate::picture::KINDS.into_iter().chain(["docx", "tex", "pdf", "pptx", "potx"]).map(SharedString::from).collect()
        } else {
            ["docx", "tex", "pdf", "pptx", "potx"].into_iter().map(SharedString::from).collect()
        };
        let prompt = if ranking { t("选择要排名的 PDF 或 Word 文献") } else if with_pictures { t("添加图片、Word、LaTeX、PowerPoint 文件或 PDF") } else { t("选择 Word、LaTeX、PowerPoint 文件或 PDF") };
        let picked = self.pick_paths(Pick::ChatFile, Choose::Files, prompt, Some(extensions), cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            this.update(cx, |this, cx| {
                let (pictures, rest): (Vec<PathBuf>, Vec<PathBuf>) = if with_pictures {
                    paths.into_iter().partition(|path| crate::picture::is_picture(path))
                } else {
                    (vec![], paths)
                };
                if !pictures.is_empty() {
                    this.attach_images_at(crate::mention::Place::Home, pictures.into_iter().map(crate::chat_state::Picture::File).collect(), cx);
                }
                for path in rest.into_iter().filter(|path| starts_one(path)) {
                    if !this.home.files.contains(&path) { this.home.files.push(path) }
                }
                this.home.focus = true;
                // A start line's words go with the file it picked; words already typed stay.
                if let Some(words) = words.filter(|_| this.home.input.read(cx).text().trim().is_empty()) { this.home.input.update(cx, |input, cx| input.set_text(t(words), cx)) }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The slash commands on offer at the box: the conversation's own list, skills among them, without those that act
    /// on a conversation (`/new`, `/compact`), which there is none of yet. None while what the box holds is no question
    /// (探索's keyword, what the referees are to mind).
    pub(crate) fn home_slash(&self, cx: &App) -> Vec<Offer> {
        if self.home.slash_closed || self.home.exploring.is_some() || self.home.refereeing.is_some() || self.home.roundtable.is_some() { return vec![] }
        let text = self.home.input.read(cx).text();
        if !text.starts_with('/') { return vec![] }
        first_offers(ai::slash_matches(text, &self.settings.commands, &self.skills_on(), &self.direct_tools()))
    }

    /// The first question: the conversation is made, opened and asked in. Its files are taken in first (a Word
    /// file as the manuscript to review, a PDF as a paper), and the question waits for them.
    pub(crate) fn draft_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.home.input.read(cx).text().trim().to_string();
        if self.ranking_selected() { return self.begin_ranking(text, window, cx) }
        let files = self.home.files.clone();
        let has_pastes = !self.home.pastes.is_empty();
        let has_images = !self.home.attachments.is_empty();
        if text.is_empty() && files.is_empty() && !has_pastes && !has_images { return }
        // The one command this box carries out by itself, and one it never offers: 核查's column, in a conversation
        // made for it (`audit.rs`). The box's files go to it.
        let read = ai::read_input(&text, &self.settings.commands, &self.skills_on(), &self.direct_tools());
        if !has_pastes && !has_images && matches!(read, Ok(ai::Input::Audit)) {
            self.home.input.update(cx, |input, cx| input.set_text("", cx));
            self.home.files.clear();
            return self.audit_anew(files, window, cx);
        }
        // And 开圆桌 (`roundtable.rs`): with a question it begins at once, without one the box waits for it with the
        // table's switches, as the start does.
        if !has_pastes && !has_images && files.is_empty() && let Ok(ai::Input::Roundtable(question)) = &read {
            let question = question.clone();
            self.home.input.update(cx, |input, cx| input.set_text("", cx));
            if question.is_empty() { return self.run_draft(Do::Roundtable(true), window, cx) }
            return self.roundtable_begin(question, crate::roundtable::Setup::default(), window, cx);
        }
        // And the hidden games, 狼人杀 in a conversation made for it (`werewolf.rs`).
        if !has_pastes && !has_images && files.is_empty() && matches!(read, Ok(ai::Input::Werewolf)) {
            self.home.input.update(cx, |input, cx| input.set_text("", cx));
            return self.werewolf_begin(window, cx);
        }
        // And 掼蛋 (`guandan.rs`).
        if !has_pastes && !has_images && files.is_empty() && matches!(read, Ok(ai::Input::Guandan)) {
            self.home.input.update(cx, |input, cx| input.set_text("", cx));
            return self.guandan_begin(window, cx);
        }
        // 审一份稿件: the box's file is refereed, and its words are what the referees are asked to mind.
        if let Some(setup) = self.home.refereeing {
            let Some(file) = files.iter().find(|path| reviewed(path)).cloned() else { return self.fail(t("先附上要审的稿件：一份 PDF 或 Word 文件。"), cx) };
            self.home.refereeing = None;
            self.home.input.update(cx, |input, cx| input.set_text("", cx));
            self.home.files.clear();
            self.home.attachments.clear();
            let journal = self.home.journal.read(cx).text().trim().to_string();
            self.home.journal.update(cx, |input, cx| input.set_text("", cx));
            return self.referee_begin(file, setup, journal, text, window, cx);
        }
        // 开一场圆桌: the words are the question, and the conversation opens with the table beside it.
        if let Some(setup) = self.home.roundtable.clone() {
            if text.is_empty() { return self.fail(t("先写下要讨论的问题。"), cx) }
            self.home.roundtable = None;
            self.home.attachments.clear();
            self.home.input.update(cx, |input, cx| input.set_text("", cx));
            return self.roundtable_begin(text, setup, window, cx);
        }
        // 探索一个方向: the words are the keyword, and the conversation opens with its canvas.
        if let Some(setup) = self.home.exploring {
            if text.is_empty() { return }
            self.home.exploring = None;
            self.home.attachments.clear();
            self.home.input.update(cx, |input, cx| input.set_text("", cx));
            return self.explore_begin(text, setup, window, cx);
        }
        // A command that cannot be asked is said so here, with the words left in the box: no conversation is made for it.
        let direct = match read {
            Ok(ai::Input::NewChat | ai::Input::Compact | ai::Input::Permission { .. }) => return self.fail(t("这个命令要在对话里用：先问第一个问题。"), cx),
            Err(why) => return self.fail(why, cx),
            Ok(input) => matches!(input, ai::Input::Direct { .. }),
        };
        if self.home.attaching > 0 { return self.fail(t("图片还在读取，稍等一下再发送。"), cx) }
        // A connector's tool called by name runs without the model.
        if !direct && let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
            return self.fail(tf!("提问需要一个模型服务（{}）。在设置 › AI 里配置后再问。", "Asking needs a model service ({}). Set one up in Settings › AI first.", t(missing)), cx);
        }
        // A PowerPoint file is taken in nowhere: it goes with the question, read where it is.
        let (decks, files): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|path| crate::comments::is_deck(path));
        let (words, papers): (Vec<PathBuf>, Vec<PathBuf>) = files.iter().cloned().partition(|path| crate::comments::is_written(path));
        // Under 从 Word 建文献库 the Word files are read for what they cite: the conversation is named after the first of them.
        let (cited, words) = if std::mem::take(&mut self.home.collect) { (words, vec![]) } else { (vec![], words) };
        let stem = |path: &PathBuf| path.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
        let about = match cited.first() {
            Some(path) => tf!("{} 的参考文献", "References of {}", stem(path)),
            None if text.is_empty() && !files.is_empty() || (text.is_empty() && !decks.is_empty()) => files.first().or(decks.first()).map(stem).unwrap_or_default(),
            None if text.is_empty() && has_pastes => {
                let first = wisp_core::pasted::headline(&self.home.pastes[0].text, 40);
                if first.is_empty() { t("长文本对话").to_string() } else { first }
            }
            None if text.is_empty() && has_images => t("图片对话").to_string(),
            // The things named with @ by their names, not their tokens.
            None => self.mention_plain(crate::mention::Place::Home, &text),
        };
        let info = match libraries::create_draft(&self.root, &about) {
            Ok(info) => info,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        self.libraries = libraries::list(&self.root);
        self.open_library(&info.id, window, cx);
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.info.id == info.id) else { return };
        lib.library_chat.effort = self.home.effort.take();
        lib.library_chat.input.update(cx, |input, cx| input.set_text(&text, cx));
        lib.library_chat.input.read(cx).focus(window);
        lib.library_chat.documents = cited.into_iter().chain(decks).collect();
        lib.library_chat.pastes = std::mem::take(&mut self.home.pastes);
        lib.library_chat.attachments = std::mem::take(&mut self.home.attachments);
        self.home.input.update(cx, |input, cx| input.set_text("", cx));
        self.home.files.clear();
        if words.is_empty() && papers.is_empty() { return self.ask_library(cx) }
        self.home.waiting = Some((info.id.clone(), words.len() + papers.len()));
        if !words.is_empty() { self.import_manuscript_files(words, cx) }
        for path in papers { self.draft_take_pdf(info.id.clone(), path, cx) }
        cx.notify();
    }

    /// A PDF of the first question becomes the conversation's paper, read off the main thread as an import reads it.
    pub(crate) fn draft_take_pdf(&mut self, library: String, path: PathBuf, cx: &mut Context<Self>) {
        let file = path.clone();
        let work = cx.background_executor().spawn(async move {
            let pages = wisp_core::fulltext::file_pages(&file);
            let found = pages.as_ref().ok().and_then(|pages| wisp_net::recognise_paper(pages));
            (pages, found)
        });
        cx.spawn(async move |this, cx| {
            let (pages, found) = work.await;
            this.update(cx, |this, cx| {
                if this.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return }
                this.add_pdf(&path, &[], pages, found, cx);
                this.draft_file_done(&library, cx);
            })
            .ok();
        })
        .detach();
    }

    /// One file of the first question is in (or could not be): once all are, the question goes.
    pub(crate) fn draft_file_done(&mut self, library: &str, cx: &mut Context<Self>) {
        let Some((_, left)) = self.home.waiting.as_mut().filter(|(id, _)| id == library) else { return };
        *left = left.saturating_sub(1);
        if *left > 0 { return cx.notify() }
        self.home.waiting = None;
        // A conversation made to referee its file starts the review; any other asks its first question.
        if self.referee_start(library, cx) { return cx.notify() }
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == library) { self.ask_library(cx) }
        cx.notify();
    }

    /// The sparkle of 建成文献库: `Task::Chat`'s model proposes a name and a topic from what was said.
    fn draft_propose(&mut self, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(Task::Chat);
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(Modal::Library { editing: Some(id), proposing, .. }) = self.modal.as_mut() else { return };
        if *proposing || *id != lib.info.id { return }
        let said: String = lib.library_chat.messages.iter().filter_map(|item| match item {
            crate::app::ChatItem::User { text, .. } => Some(format!("问：{text}")),
            crate::app::ChatItem::Answer(text) if !text.is_empty() => Some(format!("答：{text}")),
            _ => None,
        }).collect::<Vec<_>>().join("\n\n");
        let titles: Vec<String> = lib.papers.iter().take(30).map(|paper| format!("- {}", paper.title)).collect();
        let said = if titles.is_empty() { said } else { format!("{said}\n\n收进的文献：\n{}", titles.join("\n")) };
        if said.trim().is_empty() { return self.modal_error = t("还没有可依据的对话。").into() }
        let (system, prompt) = libraries::proposal_prompt(&said);
        let request = match wisp_core::ai::plain_request(&profile, &system, &prompt) {
            Ok(request) => request,
            Err(err) => return self.modal_error = err,
        };
        *proposing = true;
        self.modal_error.clear();
        let (library, protocol) = (lib.info.id.clone(), profile.protocol);
        let work = cx.background_executor().spawn(async move { wisp_net::complete(request, protocol).and_then(|reply| libraries::parse_proposal(&reply)) });
        cx.spawn(async move |this, cx| {
            let proposed = work.await;
            this.update(cx, |this, cx| {
                // Another conversation, or the dialog closed meanwhile: the proposal is for nobody.
                if this.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return }
                let Some(Modal::Library { editing: Some(id), name, topic, proposing, .. }) = this.modal.as_mut() else { return };
                if *id != library { return }
                *proposing = false;
                match proposed {
                    Ok((proposed_name, proposed_topic)) => {
                        let (name, topic) = (name.clone(), topic.clone());
                        name.update(cx, |input, cx| input.replace_range(0..input.text().len(), &proposed_name, cx));
                        topic.update(cx, |input, cx| input.replace_range(0..input.text().len(), &proposed_topic, cx));
                    }
                    Err(err) => this.modal_error = err,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // ---- the assistant's page, before anything is said

    /// The whole window, one level under the home page: 「← 首页」 at the top left, and in the reading column the box of
    /// the first question, the quiet starts and 最近对话.
    pub(crate) fn render_start_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let composer = self.render_home_assistant(window, cx);
        let rows = self.render_talks(cx);
        // One line over the box, where the box's own text begins.
        let greeting = self.home.greeting.and_then(|n| GREETINGS.get(n)).map(|line| div().px(px(4.)).text_size(text_px(22.)).line_height(text_px(30.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t(line)));
        // 最近对话: its name, at the right the search over it, and the rows; nothing of it while there is no conversation anywhere.
        let recent = (self.talks_any() || self.talks_searching(cx)).then(|| {
            let head = div().flex().items_center().gap(px(12.)).pb(px(4.)).child(ui::caption(t("最近对话")).flex_1()).child(self.render_talks_find(window, cx).flex_shrink().min_w(px(180.)).w(px(340.)));
            div().flex().flex_col().gap(px(2.)).child(head).child(div().flex().flex_col().ml(px(-8.)).mr(px(-8.)).children(rows))
        });
        let back = ui::title_strip()
            .when(!ui::custom_titlebar(), |d| d.h(text_px(28.)))
            .pl(px(10. + ui::traffic_lights_width()))
            .child(ui::ghost_button("back-home", Some("arrow-left"), Some(t("首页").into())).occlude().on_click(self.on(Cmd::GoHome, cx)));
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(Theme::bg_body())
            .child(back.mt(px(Self::corner_top())))
            .child(
                div()
                    .id("start-page")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(16.))
                    .pt(px(96.))
                    .pb(px(32.))
                    .child(crate::chat::reading_column(div().flex().flex_col().gap(px(36.)).child(div().flex().flex_col().gap(px(20.)).children(greeting).child(composer)).children(recent), 0.)),
            )
            .into_any_element()
    }

    /// The box of a first question, and the quiet starts under it.
    fn render_home_assistant(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if std::mem::take(&mut self.home.focus) { self.home.input.read(cx).focus(window) }
        // The box draws its mentions folded, given anew when its text changed; over it, what the `@` being typed can name.
        self.fold_mentions(crate::mention::Place::Home, cx);
        let mentioning = self.render_mentions(crate::mention::Place::Home, 0., 4., 0., window, cx);
        let input = &self.home.input;
        let focused = input.focus_handle(cx).is_focused(window);
        // The slash commands in the same place: one list at the box at a time.
        let commands = if focused && mentioning.is_none() { self.home_slash(cx) } else { vec![] };
        // With no list at the box, the next one opens at its top.
        if focused && mentioning.is_none() && commands.is_empty() { self.offer.rest() }
        let listed = if commands.is_empty() { mentioning } else { Some(self.render_slash(crate::mention::Place::Home, &commands, self.home.slash, 0., 4., 0., cx)) };
        let ranking = self.ranking_selected();
        let ready = if ranking { self.ranking_ready() } else { !input.read(cx).text().trim().is_empty() || !self.home.files.is_empty() || !self.home.pastes.is_empty() || !self.home.attachments.is_empty() };
        let profile = self.chat_profile(crate::mention::Place::Home);
        let model = profile.title();
        let journal = self.home.journal.read(cx).text().to_string();
        let send = div().id("home-send").flex().flex_none().items_center().justify_center().size(px(30.)).rounded(px(15.)).bg(if ready { Theme::accent() } else { Theme::groove() }).cursor_pointer().hover(|s| s.opacity(0.88)).child(ui::icon("send", 15., if ready { Theme::on_accent() } else { Theme::text_tertiary() })).on_click(self.on(Cmd::Draft(Do::Send), cx));
        let pasted_chips = self.render_pending_pastes(crate::mention::Place::Home, &self.home.pastes, cx);
        let card = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(8.))
            .rounded(px(16.))
            .border_1()
            .border_color(if focused { Theme::accent() } else { Theme::line_strong() })
            .bg(Theme::bg_body())
            .shadow(theme::shadow_card())
            .children(pasted_chips)
            // 探索一个方向: what the box holds is a keyword, and this is where that is said and taken back, with
            // how many ideas come first and how many are looked for at once beside it.
            .when_some(self.home.exploring, |d, setup| {
                use crate::explore::{AT_ONCE, SEEDS};
                let counted = |id: &'static str, label: &'static str, tip: &'static str, counts: &[usize], chosen: usize, does: fn(usize) -> Do, this: &Self, cx: &mut Context<Self>| {
                    let choices = counts.iter().map(|n| (number(*n), Cmd::Draft(does(*n)))).collect();
                    let at = counts.iter().position(|n| *n == chosen).unwrap_or(usize::MAX);
                    div().id(id).flex().flex_none().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).tooltip(ui::tip(t(tip))).child(t(label)).child(switch(id, choices, at, this, cx))
                };
                d.child(div().flex().flex_wrap().items_center().gap(px(10.)).px(px(2.)).pt(px(2.))
                    .child(div().flex().flex_none().items_center().gap(px(5.)).h(text_px(24.)).pl(px(8.)).pr(px(2.)).rounded(px(6.)).bg(Theme::accent_soft()).text_size(text_px(12.)).text_color(Theme::accent())
                        .child(ui::icon("git-branch", 12., Theme::accent())).child(t("探索一个方向"))
                        .child(ui::ghost_button("home-explore-off", Some("x"), None).h(text_px(20.)).min_w(px(20.)).on_click(self.on(Cmd::Draft(Do::Exploring(false)), cx))))
                    .child(counted("home-explore-seeds", "起始思路", "发送后模型先提出几个思路。之后每个思路查到的文献还会引出新的思路", &SEEDS, setup.seeds, Do::ExploreSeeds, self, cx))
                    .child(counted("home-explore-at-once", "同时查", "同时查几个思路的文献。多了快一些，也同时向数据库和模型服务发更多请求，容易碰到限流", &AT_ONCE, setup.at_once, Do::ExploreAtOnce, self, cx)))
            })
            // 审一份稿件: the chip, and beside it what is set before it starts: the side, the way, and the journal.
            .when_some(self.home.refereeing, |d, setup| {
                let journal_focused = self.home.journal.focus_handle(cx).is_focused(window);
                use wisp_core::referee::{Angle, Mode};
                d.child(div().flex().flex_wrap().items_center().gap(px(8.)).px(px(2.)).pt(px(2.))
                    .child(div().flex().flex_none().items_center().gap(px(5.)).h(text_px(24.)).pl(px(8.)).pr(px(2.)).rounded(px(6.)).bg(Theme::accent_soft()).text_size(text_px(12.)).text_color(Theme::accent())
                        .child(ui::icon("scan-text", 12., Theme::accent())).child(t("审稿"))
                        .child(ui::ghost_button("home-referee-off", Some("x"), None).h(text_px(20.)).min_w(px(20.)).on_click(self.on(Cmd::Draft(Do::Refereeing(false)), cx))))
                    .child(div().id("home-referee-angle").flex().flex_none().tooltip(ui::tip(t("我是审稿人：意见写成要作者回应什么。我是作者：投稿前自查，意见写成可以怎么改"))).child(switch("home-referee-as", vec![(t("我是审稿人"), Cmd::Draft(Do::RefereeAs(Angle::Referee))), (t("我是作者"), Cmd::Draft(Do::RefereeAs(Angle::Author)))], usize::from(setup.angle == Angle::Author), self, cx)))
                    .child(div().id("home-referee-mode").flex().flex_none().tooltip(ui::tip(t("快速：三位专长不同的审稿人各自独立审，只看正文。挑刺：一位严格的审稿人分几遍细读，并核对参考文献、引用和已有工作，要几分钟"))).child(switch("home-referee-by", vec![(t("快速"), Cmd::Draft(Do::RefereeBy(Mode::Quick))), (t("挑刺"), Cmd::Draft(Do::RefereeBy(Mode::Picky)))], usize::from(setup.mode == Mode::Picky), self, cx)))
                    // A field as high as the switches, with its width in pixels.
                    .child(div().id("home-referee-journal").flex().flex_none().items_center().gap(px(5.)).w(px(230.)).h(text_px(26.)).px(px(8.)).rounded(px(6.)).border_1().border_color(if journal_focused { Theme::accent() } else { Theme::line() }).text_size(text_px(12.)).text_color(Theme::text())
                        .tooltip(ui::tip(t("写上投稿的期刊：先找出它近三年发表的同类文章，审稿人按它们的水平衡量这份稿件")))
                        .child(ui::icon("book-open", 12., Theme::text_tertiary()))
                        .child(div().flex_1().min_w_0().child(self.home.journal.clone()))))
            })
            // 开一场圆桌: the chip, whether the table waits after every round, and how many guests come.
            .when_some(self.home.roundtable.as_ref(), |d, setup| {
                use wisp_core::roundtable::Pace;
                let seats = crate::roundtable::SEATS.iter().map(|n| (number(*n), Cmd::Draft(Do::RoundSeats(*n)))).collect();
                let at = crate::roundtable::SEATS.iter().position(|n| *n == setup.seats).unwrap_or(usize::MAX);
                let mode = div().flex().flex_wrap().items_center().gap(px(8.)).px(px(2.)).pt(px(2.))
                    .child(ui::icon("users", 12., Theme::accent()))
                    .child(switch("home-roundtable-mode", vec![(t("圆桌讨论"), Cmd::Draft(Do::RankPapers(false))), (t("文献排名"), Cmd::Draft(Do::RankPapers(true)))], usize::from(ranking), self, cx))
                    .child(ui::ghost_button("home-roundtable-off", Some("x"), None).h(text_px(20.)).min_w(px(20.)).on_click(self.on(Cmd::Draft(Do::Roundtable(false)), cx)));
                if let Some(ids) = &setup.reviewers { return d.child(mode).child(self.ranking_panel(ids, cx)) }
                d.child(mode
                    .child(div().id("home-roundtable-pace").flex().flex_none().tooltip(ui::tip(t("每轮停下：每轮结束由你定下一轮问什么，适合弄清机理、辨析争议。自动推进：嘉宾自己讨论几轮再写报告，适合方案、设计和决策；随时可以插话"))).child(switch("home-roundtable-by", vec![(t("每轮停下"), Cmd::Draft(Do::RoundPace(Pace::Pause))), (t("自动推进"), Cmd::Draft(Do::RoundPace(Pace::Auto)))], usize::from(setup.pace == Pace::Auto), self, cx)))
                    .child(div().id("home-roundtable-seats").flex().flex_none().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).tooltip(ui::tip(t("请几位嘉宾：每位代表一种观点，可以各用一个模型"))).child(t("嘉宾")).child(switch("home-roundtable-seats-by", seats, at, self, cx))))
            })
            .when(!self.home.files.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap(px(6.)).px(px(2.)).pt(px(2.)).children(self.home.files.iter().enumerate().map(|(n, path)| {
                    crate::chat::document_chip(&path.display().to_string()).pr(px(2.)).child(ui::ghost_button(SharedString::from(format!("home-file-remove-{n}")), Some("x"), None).h(text_px(20.)).min_w(px(20.)).on_click(self.on(Cmd::Draft(Do::RemoveFile(n)), cx)))
                })))
            })
            .children(self.render_pending_images(crate::mention::Place::Home, &self.home.attachments, self.home.attaching, cx))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(6.))
                    .child(ui::ghost_button("home-attach", Some("plus"), None).h(text_px(30.)).min_w(px(30.)).rounded(px(15.)).tooltip(ui::tip(if ranking { t("选择要排名的 PDF 或 Word 文献") } else { t("添加图片、Word、LaTeX、PowerPoint 文件或 PDF") })).on_click(self.on(Cmd::Draft(Do::Pick), cx)))
                    .child(div().id("home-input-scroll").flex().items_start().flex_1().min_w_0().my(px(5.)).max_h(px(170.)).overflow_y_scroll().track_scroll(&self.home.input_scroll).text_size(text_px(13.)).line_height(text_px(20.)).text_color(Theme::text()).child(input.clone()))
                    .children(self.voice_control("home-voice".into(), crate::mention::Place::Home, cx))
                    .child(send),
            );
        let model_button = self.model_button("home-model".into(), wisp_core::settings::Task::Chat, &model, cx);
        let effort_button = self.effort_button("home-effort".into(), crate::mention::Place::Home, &profile.effort, cx);
        let shelved = !self.settings.shelf(&self.libraries).is_empty();
        let starts = self.render_starts(shelved, window, cx);
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(6.))
            // The list stands by the box itself: near the top of its page it opens under the box, over the lines that follow.
            .child(div().relative().child(card).children(listed))
            .child(div().flex().items_center().gap(px(6.)).px(px(4.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(div().flex_1().min_w_0().truncate().child(if let Some(setup) = self.home.exploring { explore_line(setup) } else if let Some(setup) = self.home.refereeing { crate::referee::setup_line(setup, self.home.files.iter().any(|path| reviewed(path)), &journal) } else if let Some(setup) = &self.home.roundtable { crate::roundtable::setup_line(setup) } else { t("Enter 发送，Shift+Enter 换行 · 回答可能有误，请对照原文").to_string() })).when(!ranking, |d| d.child(model_button).child(effort_button)))
            // The starts stand where the box's text begins, not at the card's rounded edge.
            .child(div().flex().items_center().gap(px(START_GAP)).ml(px(-8.)).overflow_hidden().children(starts))
    }

    /// The starts under the box, on one line: with their names where the column has room for all of them, else all
    /// as icons with the names in their tooltips (design.md, 17 and 63), never a part of them, never a second line.
    fn render_starts(&self, shelved: bool, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let shown: Vec<usize> = SHOWN.iter().copied().filter(|n| *n != ACROSS || shelved).collect();
        // The column the box stands in (`render_start_page`: the reading column in a page padded 16px each side),
        // and the 8px the line reaches left of it.
        let room = (f32::from(window.viewport_size().width) - 32.).min(f32::from(text_px(1.)) * f32::from(theme::manuscript_width())) + 8.;
        let size = text_px(12.);
        let named: f32 = shown.iter().map(|n| 2. * START_PAD + 13. + 6. + ui::text_width(start_label(&STARTS[*n]), size, window)).sum::<f32>() + START_GAP * (shown.len() + 1) as f32 + 1. + 2. * START_RULE;
        let names = named <= room;
        let mut row: Vec<AnyElement> = Vec::new();
        for (at, n) in shown.into_iter().enumerate() {
            let start = &STARTS[n];
            if at == OWN_PAGE { row.push(div().flex_none().w(px(1.)).h(text_px(14.)).mx(px(START_RULE)).bg(Theme::line()).into_any_element()) }
            let item = div().id(("home-start", n)).flex().flex_none().items_center().justify_center().h(text_px(28.)).rounded(px(6.)).text_size(size).text_color(Theme::text_secondary()).cursor_pointer().hover(|s| s.bg(Theme::hover()).text_color(Theme::text())).active(|s| s.bg(Theme::pressed())).tooltip(ui::tip(t(start.tip))).on_click(self.on(Cmd::Draft(Do::Start(n)), cx));
            row.push(if names { item.gap(px(6.)).px(px(START_PAD)).child(ui::icon(start.icon, 13., Theme::text_tertiary())).child(start_label(start)) } else { item.min_w(text_px(28.)).child(ui::icon(start.icon, 14., Theme::text_tertiary())) }.into_any_element());
        }
        row
    }

    /// 回答中 with a spinner, or 等你同意: said of a conversation at work that is not on show.
    pub(crate) fn at_work_mark(id: SharedString, waits: bool) -> Div {
        let mark = div().flex().flex_none().items_center().gap(px(5.)).text_size(text_px(12.));
        if waits {
            mark.text_color(Theme::accent()).child(ui::icon("info", 12., Theme::accent())).child(t("等你同意"))
        } else {
            mark.text_color(Theme::text_secondary()).child(ui::spinner(id, 11., Theme::accent())).child(t("回答中"))
        }
    }

    /// 历史 inside a conversation: 最近对话 in its place, in the reading column, under its search (`talks.rs`).
    pub(crate) fn render_draft_history(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.render_talks(cx);
        div().id("draft-history").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().px(px(16.)).py(px(14.)).child(crate::chat::reading_column(div().flex().flex_col().gap(px(8.)).child(self.render_talks_find(window, cx)).child(div().flex().flex_col().ml(px(-8.)).mr(px(-8.)).children(rows)), 0.)).into_any_element()
    }

    // ---- a conversation not yet made a library

    /// The page of a conversation not yet made a library: the conversation alone, or, once a manuscript was
    /// handed in, the conversation with the manuscript at its right and, where the page has room, its comments.
    pub(crate) fn render_draft(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // A manuscript closed with its × leaves the conversation the page; 稿件 in the conversation's header brings it back.
        // A canvas of ideas beside the conversation (`explore.rs`) has the page before a manuscript does.
        // So has the report of a review (`referee.rs`), and a talk at the round table before it (`roundtable.rs`).
        if self.werewolf_on_show() { return self.render_with_werewolf(width, window, cx) }
        if self.guandan_on_show() { return self.render_with_guandan(width, window, cx) }
        if self.roundtable_on_show() { return self.render_with_roundtable(width, window, cx) }
        if self.referee_on_show() { return self.render_with_referee(width, window, cx) }
        // And 核查's column (`audit.rs`).
        if self.audit_on_show() { return self.render_with_audit(width, window, cx) }
        if self.explore_on_show() { return self.render_with_exploration(width, window, cx) }
        let reviewing = self.draft_manuscript() && self.lib.as_ref().is_some_and(|lib| !lib.writing.away);
        if !reviewing { return self.render_chat(Talk::Library, window, cx) }
        // A manuscript handed in to be reviewed has its comments beside it from the start; one being written, once there is a comment to read.
        let commented = self.lib.as_ref().is_some_and(|lib| !lib.info.writing || !lib.writing.comments.list.is_empty());
        let comments_width = if commented && width >= ROOM_FOR_COMMENTS { COMMENTS_W } else { 0. };
        let rest = width - comments_width;
        let stacked = rest < STACK_UNDER;
        let manuscript_width = if stacked { rest } else { self.agent_manuscript_width(rest) };
        // Side by side, the conversation, the manuscript and its comments are a row the person orders (`panes::DRAFT_ROW`): said before
        // any is drawn, so that their heads know they can be held.
        let row = (!stacked).then(|| {
            let present: Vec<(&'static str, f32)> = [("chat", rest - manuscript_width), ("manuscript", manuscript_width), ("comments", comments_width)].into_iter().filter(|pane| pane.1 > 0.).collect();
            let row = self.panes_in_order("draft", &wisp_core::panes::DRAFT_ROW, &present);
            self.begin_panes("draft", &wisp_core::panes::DRAFT_ROW, self.page_left(window), row.clone());
            row
        });
        let chat = self.render_chat(Talk::Library, window, cx);
        let manuscript = self.render_manuscript_column(manuscript_width, true, stacked, window, cx);
        // Without room for the column, a comment pointed at (a marker clicked, `comment_point`) opens the comments as a
        // drawer over the manuscript's right edge; its close button, or another marker, says when.
        let drawer = comments_width == 0. && self.lib.as_ref().is_some_and(|lib| lib.writing.side == Side::Comments && lib.writing.side_open && lib.writing.comments.focused.is_some());
        let drawer_width = COMMENTS_W.min(manuscript_width - 40.);
        // As a pane of the row the column has its line from its frame, and none where it is first.
        let framed = row.as_ref().is_some_and(|row| row.first().is_some_and(|pane| pane.0 != "comments"));
        let comments = if comments_width > 0. { Some(self.render_draft_comments(comments_width - if framed { 1. } else { 0. }, false, row.is_none(), window, cx)) } else if drawer { Some(self.render_draft_comments(drawer_width, true, true, window, cx)) } else { None };
        // The column stands beside the manuscript; the drawer over it.
        let (over, beside) = if drawer { (comments.map(|drawer| drawer.absolute().top_0().right_0().h_full()), None) } else { (None, comments) };
        let Some(row) = row else {
            return div().id("draft-page").relative().flex().flex_col().size_full()
                .child(div().flex().flex_none().w(px(rest)).h(relative(0.46)).overflow_hidden().border_b_1().border_color(Theme::line()).child(manuscript))
                .child(div().flex_1().min_h_0().w(px(rest)).overflow_hidden().child(chat))
                .children(over)
                .into_any_element();
        };
        let (mut chat, mut manuscript, mut over, mut beside) = (Some(chat), Some(manuscript), over, beside);
        let frames = row.iter().enumerate().filter_map(|(n, &(name, width))| {
            let ground = if name == "comments" { Theme::bg_sunken() } else { Theme::bg_body() };
            let frame = crate::carry::pane_frame(n == 0, width, ground);
            let frame = match name {
                // Widths in pixels for all: a conversation that shares the row is measured wider than it is drawn.
                "chat" => frame.child(div().flex_none().w(px(width - if n == 0 { 0. } else { 1. })).h_full().overflow_hidden().child(chat.take()?)),
                "manuscript" => frame.child(manuscript.take()?).children(over.take()),
                _ => frame.child(beside.take()?),
            };
            Some((name, width, frame, ground))
        }).collect();
        self.render_panes("draft-page", frames, window).size_full().into_any_element()
    }

    /// The comments of the manuscript under review: a column of the page, or (`drawer`) the same over the manuscript, with a way to close it.
    /// `line`: with its own line at the left, carried up through the title strip; as a pane of the page's row its frame has that (`carry::pane_frame`).
    fn render_draft_comments(&self, width: f32, drawer: bool, line: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let waiting = self.lib.as_ref().map_or(0, |lib| lib.writing.comments.list.iter().filter(|c| c.state != wisp_core::comment::DONE).count());
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .when(line, |d| d.border_l_1().border_color(Theme::line()))
            .bg(Theme::bg_sunken())
            .when(!drawer && line, |d| d.child(ui::strip_cap(Theme::bg_sunken())))
            // Floating over the manuscript it is lifted off it, and hears nothing through it.
            .when(drawer, |d| d.occlude().shadow(theme::shadow_panel()))
            .child(
                ui::column_head()
                    .px(px(14.))
                    // As a column of the page it is held by its name, to be carried past the manuscript (carry.rs); the drawer is not.
                    .child(self.held_by(div(), crate::carry::Held::Pane("comments"), !drawer, cx).flex_1().min_w_0().truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(if waiting > 0 { tf!("批注 {waiting}", "Comments {waiting}") } else { t("批注").to_string() }))
                    .when(drawer, |d| d.child(ui::ghost_button("draft-comments-close", Some("x"), None).tooltip(ui::tip(t("收起批注"))).on_click(self.on(Cmd::WriteSide(Side::Comments), cx)))),
            )
            .child(self.render_comments(width, window, cx))
    }

    /// What a draft's conversation shows before anything is said in it: its files still being taken in, or a line on what it is.
    pub(crate) fn render_draft_start(&self) -> AnyElement {
        // Beside a game of 狼人杀.
        if self.lib.as_ref().is_some_and(|lib| lib.werewolf.is_some()) {
            return ui::empty_state("users", t("狼人杀在旁边"), t("模型们在旁边玩。这里还是你和助手的对话：可以问某一步该怎么看、谁的发言站不住。")).into_any_element();
        }
        // Beside a game of 掼蛋.
        if self.lib.as_ref().is_some_and(|lib| lib.guandan.is_some()) {
            return ui::empty_state("users", t("掼蛋在旁边"), t("牌在旁边打。这里还是你和助手的对话：可以问这手牌该怎么出、规则是怎么定的。")).into_any_element();
        }
        // Beside a round table, where what was said is talked over.
        if self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()).is_some_and(|rt| rt.run.ranking()) {
            return ui::empty_state("users", t("文献排名"), t("在旁边查看各模型的分数和讨论。点引号把记录交给助手，可以接着问评分差异的原因。")).into_any_element();
        }
        if self.lib.as_ref().is_some_and(|lib| lib.roundtable.is_some()) {
            return ui::empty_state("users", t("圆桌在旁边"), t("嘉宾讨论的时候，这里还是你和助手的对话：把整场记录交给这里（引号按钮），可以问某个分歧该怎么看、让助手按报告列一个实验方案。想对嘉宾说话，用圆桌底部的插话框。")).into_any_element();
        }
        // Beside a review the conversation is where its comments are talked over.
        if self.lib.as_ref().is_some_and(|lib| lib.refereeing.is_some()) {
            return ui::empty_state("scan-text", t("审稿在旁边"), t("报告出来以后，把某条意见或整份记录交给这里（引号按钮）：问这条该怎么回应、怎么改，或者让助手起草审稿报告、排修改计划。")).into_any_element();
        }
        // Beside a check, where its leads are talked over.
        if self.audit_on_show() {
            return ui::empty_state("search-check", t("核查在右边"), t("线索出来以后，把某一条或整份记录交给这里（引号按钮）：问这条线索可能是怎么来的、该拿什么原始记录来核对，或者让助手写一份核查说明。")).into_any_element();
        }
        let waiting = self.lib.as_ref().is_some_and(|lib| self.home.waiting.as_ref().is_some_and(|(id, _)| *id == lib.info.id));
        if waiting {
            return div().flex().flex_1().items_center().justify_center().gap(px(8.)).text_color(Theme::text_secondary()).child(ui::spinner("draft-taking", 14., Theme::accent())).child(t("正在读入文件，读完就把问题交给助手…")).into_any_element();
        }
        if self.lib.as_ref().is_some_and(|lib| lib.info.writing) {
            return ui::empty_state("pen-line", t("边写边查"), t("在旁边直接写，或者告诉助手要写什么：它会到 PubMed、Europe PMC 等文献数据库里找文献，起草和修改稿件。要引用已有文献库里的文献，把稿件绑定到那个文献库（上方的链环）；想把这里收进的文献留成一个新的文献库，点「建成文献库」。")).into_any_element();
        }
        if self.shelvable().is_some() {
            return ui::empty_state("sparkle", t("问问这一篇"), t("它讲了什么、哪个结论站不住，都可以问；助手也会到 PubMed、Europe PMC 等文献数据库里找相关的文献。想留下这一篇，点上方的「收进文献库」。")).into_any_element();
        }
        ui::empty_state("sparkle", t("说说你的想法"), t("还没有文献库也可以：助手会到 PubMed、Europe PMC 等文献数据库里找文献。拖进一份 Word 稿件，它会把审稿意见作为批注留在稿件上。聊出眉目后，点上方的「建成文献库」。")).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{GREETINGS, ai, first_offers, greeting_after, starts_one};

    #[test]
    fn the_line_over_the_box_is_never_the_one_before() {
        for seed in 0..40 {
            assert!(greeting_after(None, seed) < GREETINGS.len());
            for last in 0..GREETINGS.len() {
                let next = greeting_after(Some(last), seed);
                assert!(next < GREETINGS.len() && next != last, "{last} {seed}");
            }
        }
        // Every line is come to.
        let mut seen: Vec<usize> = (0..GREETINGS.len() as u64).map(|seed| greeting_after(None, seed)).collect();
        seen.dedup();
        assert_eq!(seen.len(), GREETINGS.len());
    }

    #[test]
    fn every_line_over_the_box_has_english() {
        let english: std::collections::BTreeMap<String, String> = serde_json::from_str(include_str!("../locales/en.json")).unwrap();
        for line in GREETINGS { assert!(english.contains_key(line), "{line}") }
        // The boxes' placeholders too, each of which says once what @ does.
        for line in [crate::draft::PLACEHOLDER, crate::chat::LIBRARY_PLACEHOLDER, crate::chat::WRITE_PLACEHOLDER, crate::chat::PAPER_PLACEHOLDER, crate::chat::paper_placeholder(2)] {
            assert!(english.contains_key(line) && line.contains('@'), "{line}");
        }
    }

    #[test]
    fn the_home_box_offers_what_a_conversation_can_begin_with() {
        let names = |typed: &str| first_offers(ai::slash_matches(typed, &[], &[], &[])).into_iter().map(|offer| offer.name).collect::<Vec<_>>();
        assert_eq!(names("/"), ["search", "cite", "review", "compare", "write", "slides", "webslides", "svg", "verify", "citecheck", "roundtable"]);
        assert!(names("/new").is_empty() && names("/clear").is_empty() && names("/compact").is_empty() && names("/permission").is_empty() && names("/linkcites").is_empty() && names("/tighten").is_empty());
        // Each is written out for its words to follow, and stands for a request once it has them; those that open a
        // page of their own are carried out by the box.
        assert!(names("/").iter().all(|name| match ai::read_input(&format!("/{name} x"), &[], &[], &[]) {
            Ok(ai::Input::Ask(_)) => true,
            Ok(ai::Input::Roundtable(question)) => name == ai::ROUNDTABLE && question == "x",
            _ => false,
        }));
    }

    #[test]
    fn a_conversation_starts_from_a_word_file_or_a_pdf() {
        let dir = std::env::temp_dir().join(format!("wisp-draft-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.docx", "b.PDF", "c.md"] { std::fs::write(dir.join(name), b"x").unwrap() }
        assert!(starts_one(&dir.join("a.docx")) && starts_one(&dir.join("b.PDF")));
        assert!(!starts_one(&dir.join("c.md")) && !starts_one(&dir.join("missing.pdf")) && !starts_one(&dir));
        std::fs::remove_dir_all(dir).ok();
    }
}
