//! A conversation as the window holds it: `Chat`, the items it shows (`ChatItem`), what a question carries
//! (pictures, passages of a PDF) and the tool calls waiting for the person's yes. A library has three
//! (`Talk`); sending a question and taking the answer is `chat_run.rs`, drawing is `chat.rs`.

use crate::i18n::t;
use crate::input::TextInput;
use gpui::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use serde_json::Value;
use wisp_core::ai::{self, Protocol};
use wisp_core::store::ConversationInfo;
use wisp_core::{compact, usage};

/// The pictures one question may carry.
pub const MAX_ATTACHMENTS: usize = 8;
/// Passages of a PDF a question may carry.
pub const MAX_QUOTES: usize = 6;

/// A picture in a conversation: as it is drawn and sent, and the id it is kept under.
#[derive(Clone)]
pub struct ChatImage {
    pub id: String,
    pub image: Arc<Image>,
}

/// What is shown of a tool's progress under its line: the end of what it said, at most eight lines and 600 characters.
pub(crate) fn live_tail(said: &str) -> String {
    let said = said.trim_end();
    let mut from = said.char_indices().rev().nth(599).map_or(0, |(at, _)| at);
    // The break is found in the tail, so its place counts from `from`.
    if let Some((at, _)) = said[from..].rmatch_indices('\n').nth(7) { from += at + 1 }
    if from == 0 { said.to_string() } else { format!("…{}", said[from..].trim_start()) }
}

/// The pictures as a request carries them.
pub(crate) fn wire_images(images: &[ChatImage]) -> Vec<ai::ImageData> {
    images.iter().map(|picture| ai::ImageData { media_type: picture.image.format.mime_type().to_string(), data: ai::base64(&picture.image.bytes) }).collect()
}

/// Where a picture to attach comes from: the clipboard, or a file still to be read.
pub enum Picture {
    Bytes(Vec<u8>),
    File(PathBuf),
}

/// What a conversation shows, in order.
pub enum ChatItem {
    /// A question, as typed, with the pictures that went with it, and
    /// what went to the model where that is not the text (a slash command
    /// written out, passages from a PDF put before it).
    User { text: String, images: Vec<ChatImage>, prompt: String, files: Vec<String> },
    /// Text of the model; one answer may come in several pieces with tool calls between them.
    Answer(String),
    /// A tool the model called, and what came back (summary, failed) once it has run, with the pictures shown under
    /// it: the figures a plugin's run drew in its work folder. With what it was given and what it said, for its line opened
    /// (`tools::kept_input`, `kept_output`; empty where nothing was kept).
    Tool { call: String, result: Option<(String, bool)>, images: Vec<ChatImage>, input: String, output: String },
}

/// What the person says to the assistant wanting to change the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    Once,
    /// This and every later change in the same conversation.
    Always,
    /// Run subsequent built-in execute_code calls in this conversation.
    AlwaysCode,
    /// This and whatever else would be asked about in this conversation: `/permission full`, never a button of the card.
    Full,
    Deny,
}

/// A tool call made ready to run.
pub struct PreparedCall {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) args: Result<Value, String>,
    pub(crate) writes: bool,
    /// The person is asked before it runs (`ToolDef::confirm`).
    pub confirm: bool,
    /// The call as the window words it.
    pub line: String,
    /// What it would change, a line per paper (`tools::preview_call`), for the card that asks.
    pub details: Vec<String>,
    /// Not a tool of the library: a connector's, or a skill being read.
    pub outside: Option<crate::custom::Outside>,
    /// The file it reads that is neither in a library nor given with a question (`tools::beyond`): what the person is asked about.
    pub(crate) reads: Option<PathBuf>,
    /// The pictures given with the person's question, for a call that names one of them (`tools::attached`).
    pub(crate) given: Vec<Arc<Image>>,
}

/// What a tool says while it runs, by the call (`Workspace::show_progress`).
pub(crate) enum Live {
    /// How far it has come: all of it so far.
    Said(String),
    /// A picture it has made on the way, and what is said of all of them by now (`vectorize::so_far`).
    Drew(ChatImage, String),
}

impl PreparedCall {
    /// Running it may change something: a tool that writes the library or a new file (`ToolDef::writes`), a
    /// connector's that is not read-only, which is what its `confirm` says (`outside_call`; its `writes` is always
    /// false), or a plugin's, which runs a program on this computer whatever its manifest says of asking.
    pub(crate) fn changes(&self) -> bool {
        self.writes || (self.confirm && matches!(self.outside, Some(crate::custom::Outside::Connector(..)))) || self.is_plugin()
    }

    pub(crate) fn is_plugin(&self) -> bool {
        matches!(self.outside, Some(crate::custom::Outside::Plugin(_)))
    }

    fn builtin_code(&self) -> bool {
        matches!(&self.outside, Some(crate::custom::Outside::Plugin(run)) if run.builtin && run.tool == wisp_core::plugin::BUILTIN)
    }

    /// What stopping says to it once it was handed to run (`execute_tools`, with the person's yes or not: `allowed`).
    /// One that runs nothing, refused or not runnable as written, did not run; the others run on to their end.
    pub(crate) fn unanswered(&self, allowed: bool) -> Unanswered {
        if self.args.is_err() || (self.confirm && !allowed) { Unanswered::NotRun } else if self.changes() { Unanswered::Changing } else { Unanswered::Reading }
    }
}

/// What stopping a question says to a call of its turn that has no result yet (`stop_chat`): the model reads it as the
/// call's result. Every call gets one: a conversation that ends on an unanswered call cannot continue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unanswered {
    /// It never ran: it waited for the person's yes or for where its file goes, was refused, or could not run as written.
    NotRun,
    /// It runs on and only reads.
    Reading,
    /// It runs on and changes something (the library, a file, a connector's service): by now it may have.
    Changing,
}

impl Unanswered {
    pub(crate) fn result(self) -> &'static str {
        match self {
            Unanswered::NotRun => t("用户中止了这次提问，这个工具没有执行。"),
            Unanswered::Reading => t("用户中止了这次提问，这个工具的结果没有交回。"),
            Unanswered::Changing => t("用户中止了这次提问，这个工具的结果没有交回；它可能已经生效，重做之前请先核对。"),
        }
    }
}

/// The calls of the turn being answered that have no result yet, and what stopping says to each: those waiting for the
/// person's yes never ran, the others are as `Chat::running` holds them. Each call once, by its id.
pub(crate) fn unanswered(pending: Option<PendingTools>, running: Vec<(String, Unanswered)>) -> Vec<(String, Unanswered)> {
    let waiting = pending.into_iter().flat_map(|pending| pending.calls).map(|call| (call.id, Unanswered::NotRun));
    let mut owed: Vec<(String, Unanswered)> = vec![];
    for (id, said) in waiting.chain(running) {
        if !owed.iter().any(|(known, _)| *known == id) { owed.push((id, said)) }
    }
    owed
}

/// The calls of a turn handed to run (`execute_tools`), as the tasks that run them and `stop_chat` share them: which
/// have begun, and whether the person stopped. Each call asks `begin` when its turn comes, so stopping keeps those
/// that wait behind another from running at all; and since both are under one lock, what is said of a call (it never
/// ran, or it may have taken effect) is what became of it.
#[derive(Clone, Default)]
pub(crate) struct Runs(Arc<Mutex<Begun>>);

#[derive(Default)]
struct Begun {
    calls: HashSet<String>,
    stopped: bool,
    /// The calls told that what they have by now is enough (`Runs::enough`).
    enough: HashSet<String>,
}

impl Runs {
    fn lock(&self) -> std::sync::MutexGuard<'_, Begun> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The call's turn has come: whether it may run. Not once the person stopped.
    pub(crate) fn begin(&self, call: &str) -> bool {
        let mut begun = self.lock();
        if !begun.stopped { begun.calls.insert(call.to_string()); }
        !begun.stopped
    }

    /// Nothing begins from here on.
    pub(crate) fn stop(&self) {
        self.lock().stopped = true;
    }

    pub(crate) fn stopped(&self) -> bool {
        self.lock().stopped
    }

    /// The calls under way are to end with what they have, and the answer goes on from it: a picture drawn anew round
    /// after round, whose likest round is then the result. Those still waiting their turn are not meant.
    pub(crate) fn enough(&self) {
        let mut begun = self.lock();
        begun.enough = begun.calls.clone();
    }

    /// Whether this call is to end with what it has: told so, or the person stopped the whole answer.
    pub(crate) fn has_enough(&self, call: &str) -> bool {
        let begun = self.lock();
        begun.stopped || begun.enough.contains(call)
    }

    /// Whether any call was told so in this turn.
    pub(crate) fn ending(&self) -> bool {
        !self.lock().enough.is_empty()
    }

    /// What stopping says to the calls that were running or waited their turn behind one that was: one that had not
    /// begun did not run. Asked after `stop`, so none of them begins any more.
    pub(crate) fn settled(&self, running: Vec<(String, Unanswered)>) -> Vec<(String, Unanswered)> {
        let begun = self.lock();
        running.into_iter().map(|(id, said)| if begun.calls.contains(&id) { (id, said) } else { (id, Unanswered::NotRun) }).collect()
    }
}

/// The calls of a turn that wait for the person's consent, and where their lines stand in the conversation.
pub struct PendingTools {
    pub calls: Vec<PreparedCall>,
    pub(crate) first: usize,
}

/// Grants belong to the live conversation. Each click counts once even if the card contains several runs.
#[derive(Default)]
pub(crate) struct ToolPermissions {
    changes: bool,
    code: bool,
    code_approvals: u8,
    /// The files outside the library that may be read (`PreparedCall::reads`): a yes is for the file, however often it is gone back to.
    files: HashSet<PathBuf>,
    /// `/permission full`: nothing is asked about, programs of any plugin and installs among it.
    full: bool,
}

impl ToolPermissions {
    pub(crate) fn asks(&self, call: &PreparedCall) -> bool {
        call.confirm && !self.full && if call.is_plugin() { !(self.code && call.builtin_code()) } else if let Some(file) = &call.reads { !self.files.contains(file) } else { !self.changes }
    }

    /// Nothing is asked about in this conversation: said at its box for as long as it holds.
    pub(crate) fn full(&self) -> bool {
        self.full
    }

    pub(crate) fn always_option(&self, calls: &[PreparedCall]) -> Option<Consent> {
        if calls.iter().any(|call| self.asks(call) && call.is_plugin()) {
            (self.code_approvals >= 3 && calls.iter().any(|call| self.asks(call) && call.builtin_code())).then_some(Consent::AlwaysCode)
        } else {
            // Changes allowed from here on say nothing of the files of this computer: each is asked about once.
            calls.iter().any(|call| self.asks(call) && call.reads.is_none()).then_some(Consent::Always)
        }
    }

    pub(crate) fn answer(&mut self, calls: &[PreparedCall], consent: Consent) -> bool {
        match consent {
            Consent::Once => {
                if calls.iter().any(|call| self.asks(call) && call.builtin_code()) {
                    self.code_approvals = self.code_approvals.saturating_add(1);
                }
            }
            Consent::Deny => {}
            Consent::Full => self.full = true,
            grant if self.always_option(calls) != Some(grant) => return false,
            Consent::AlwaysCode => self.code = true,
            Consent::Always => self.changes = true,
        }
        if consent != Consent::Deny { self.files.extend(calls.iter().filter_map(|call| call.reads.clone())) }
        true
    }
}

/// A passage selected in a paper's PDF, to go with the next question.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatQuote {
    pub paper_id: String,
    /// The file it was selected in: the paper's main text or an attachment.
    pub file_id: String,
    /// The 1-based page it stands on: where it begins, and where it ends (the same but over a page break).
    pub page: usize,
    pub last: usize,
    pub text: String,
}

/// A very long text pasted into a question box, held in memory until the question is sent
/// (written to `<library>/pasted/` on send, or converted back to full inline text on request).
#[derive(Clone, Debug, PartialEq)]
pub struct PendingPaste {
    pub id: String,
    pub text: String,
    pub chars: usize,
    pub lines: usize,
    /// Relative path under `<library>/pasted/` if already written on disk (e.g. brought back by 撤回).
    pub saved_rel: Option<String>,
    /// Inline preview card open over the composer box.
    pub preview_open: bool,
}

impl PendingPaste {
    pub fn from_text(text: String, saved_rel: Option<String>) -> Self {
        let stats = wisp_core::pasted::stats(&text);
        PendingPaste { id: wisp_core::model::new_id("P"), text, chars: stats.chars, lines: stats.lines, saved_rel, preview_open: false }
    }
}

/// A question sent while an answer was on its way: what the box held then. It waits over the box (`Chat::queued`) and
/// is asked when the answer makes room for it: once the tools of the step under way are in, or when the answer ends
/// (`Workspace::send_queued`). Not kept with the conversation: it has not been said yet.
pub struct Queued {
    /// What its row is known by while it waits: its place changes as those before it go.
    pub(crate) id: u64,
    pub(crate) text: String,
    pub(crate) attachments: Vec<ChatImage>,
    pub(crate) quotes: Vec<ChatQuote>,
    pub(crate) passages: Vec<wisp_core::quoting::Passage>,
    pub(crate) documents: Vec<PathBuf>,
    pub(crate) pastes: Vec<PendingPaste>,
}

impl Queued {
    /// What came with its words, counted: pictures, passages (of a PDF or the manuscript), files (Word, slides, long pasted texts).
    pub(crate) fn carries(&self) -> (usize, usize, usize) {
        (self.attachments.len(), self.quotes.len() + self.passages.len(), self.documents.len() + self.pastes.len())
    }
}

/// The question `id` goes before the others that wait, which keep their order (立刻发送). False when it no longer waits.
pub(crate) fn put_first(queued: &mut Vec<Queued>, id: u64) -> bool {
    let Some(at) = queued.iter().position(|queued| queued.id == id) else { return false };
    let asked = queued.remove(at);
    queued.insert(0, asked);
    true
}

/// Cached content of a pasted local text file attached to a sent message (`Chat::pasted_cache`),
/// loaded on send or when opening a conversation from 历史 so rendering never reads disk.
#[derive(Clone, Debug)]
pub struct PastedContent {
    pub text: String,
    pub chars: usize,
    pub lines: usize,
    pub missing: bool,
}

/// One conversation: with the library (the current list) or with one paper.
pub struct Chat {
    pub input: Entity<TextInput>,
    /// The researcher on the box, as far as it speaks while nothing is asked: what it looks back at and how much of
    /// it was said (`reflect.rs`).
    pub(crate) pet: crate::reflect::Pet,
    pub messages: Vec<ChatItem>,
    /// The conversation as the model's protocol carries it: questions, the
    /// model's turns as it sent them, tool results. Only ever appended to.
    pub(crate) wire: Vec<Value>,
    /// The protocol `wire` is written in.
    pub(crate) protocol: Option<Protocol>,
    /// The papers the conversation was begun about, each handed over whole: the works a sentence cites (引文核查).
    pub(crate) whole: Vec<String>,
    /// What the conversation is about when it was not read off the window: a question from a phone names the paper or
    /// the whole library (`remote.rs`), whatever the list's filter or the selection is. None: read off the window.
    pub(crate) given: Option<ai::Scope>,
    /// A phone's question it answers, mirrored to the phone as it goes (`remote::Asked`); kept once it ended, to say so.
    pub(crate) phone: Option<crate::remote::Asked>,
    /// Requests made for the question being answered.
    pub steps: usize,
    /// Progress for this question's whole-document citation check only.
    pub(crate) citation_run: crate::chat_run::citation::Run,
    /// The step whose request the service failed, by where its answer piece stood among `messages`: everything before it is
    /// in `wire`, so 继续 sends the request again from there and the calls already run stay done (`Workspace::continue_chat`).
    pub(crate) stalled: Option<usize>,
    /// Taken up from where it was kept while its last answer was not over (`Transcript::unfinished`): it offers 继续,
    /// a question that has the model finish the one before (`Workspace::continue_chat`), until another is asked.
    pub(crate) cut_off: bool,
    /// The next question sent is that 继续: the note that says so goes with it (`chat_run::RESUME_NOTE`).
    pub(crate) resuming: bool,
    /// What the model was given, built with the first question.
    pub ctx: Option<ai::Context>,
    /// The tools its requests carry, settled when a question is asked and the same for every step of its answer
    /// (`ai::Table`: it only grows, until the context is built anew).
    pub(crate) table: ai::Table,
    pub busy: bool,
    pub error: String,
    /// Why the last answer ended early, if it did; while one is awaited, what it is waiting for.
    pub note: String,
    pub scroll: ScrollHandle,
    /// The thing said this conversation is to stand at, by its place among `messages`: it was opened from a search
    /// that found the words there (`Workspace::chat_goto`). Asked of the scroll with every frame until the
    /// conversation was drawn at its settled width (`chat_measured`), since a change of width lays its lines out anew.
    pub(crate) goto: Option<usize>,
    /// The thing said it last stood at so, and how far down the page was then: while the page is still there, that
    /// is the question being read, whatever stands at the view's top (`Workspace::asked_now`).
    pub(crate) stood: Option<(usize, f32)>,
    /// The person wheeled back from the end to read what was said earlier: nothing that arrives brings the
    /// conversation to its end again until they wheel down to it, ask, or take 回到最新回答 (#785; `at_end`, `go_to_end`).
    pub(crate) back: bool,
    /// The question box's own scroll area: a long question scrolls inside it, the caret kept in sight (`TextInput::follow`).
    pub input_scroll: ScrollHandle,
    /// The answers (by their place in `messages`) whose sources are unfolded: a row for each under the line that counts them.
    pub sources_open: HashSet<usize>,
    /// Bumped by 新对话 and by stopping, so what still arrives for the old run is dropped.
    pub generation: u64,
    /// The conversation in the library's history this is; empty until a question was asked.
    pub id: String,
    /// The conversation as it stands is in the library's history.
    pub(crate) kept: bool,
    pub(crate) created_at: String,
    /// What the labels of a conversation taken up again name, until its context is built anew.
    pub(crate) known: Vec<ai::Source>,
    /// The pictures already kept with the conversation.
    pub(crate) stored_images: HashSet<String>,
    /// Passages selected in a PDF that go with the next question.
    pub quotes: Vec<ChatQuote>,
    /// Passages of the manuscript the person quoted for the next question (write_agent.rs): each says where it is from.
    pub passages: Vec<wisp_core::quoting::Passage>,
    /// Pictures that go with the next question, and how many more are still being read.
    pub attachments: Vec<ChatImage>,
    pub attaching: usize,
    /// Files that go with the next question, by their paths: Word files, for the assistant to restyle their citations
    /// (`wisp_core::restyle`), and PowerPoint files, the reference slides are made after (`wisp_core::slideref`).
    pub documents: Vec<PathBuf>,
    /// Very long texts pasted into the box, waiting to be saved as local files on send (or restored to inline text).
    pub pastes: Vec<PendingPaste>,
    /// The questions sent while an answer was on its way, in the order they are asked (`Queued`).
    pub queued: Vec<Queued>,
    /// Moderately long user messages (by their place in `messages`) expanded to show their full text.
    pub expanded_messages: HashSet<usize>,
    /// Sent pasted text files (`(message_index, file_index)`) expanded inline to view their full text.
    pub pasted_open: HashSet<(usize, usize)>,
    /// Cached contents of pasted local text files in this conversation, keyed by the entry in `ChatItem::User::files`.
    pub pasted_cache: HashMap<String, PastedContent>,
    /// Which of the slash commands on offer is picked.
    pub slash: usize,
    /// The list of commands was closed with Escape; typing opens it again.
    pub(crate) slash_closed: bool,
    /// What the `@` being typed in the box is offered, and how its mentions are drawn (`mention.rs`): the box's, like `input`.
    pub mentions: crate::mention::Mentions,
    /// The past conversations, while their list is on show.
    pub history: Option<Vec<ConversationInfo>>,
    /// The search over that list, the place's like the box; and the conversations holding what is typed in it
    /// (`Store::conversations_saying`), each with where it says the words (none: by its name or its paper's title
    /// alone), None while it is empty.
    pub history_find: Entity<TextInput>,
    pub history_hits: Option<HashMap<String, Option<wisp_core::talks::SaidAt>>>,
    /// The tool calls waiting for the person's consent.
    pub pending: Option<PendingTools>,
    pub(crate) permissions: ToolPermissions,
    pub(crate) answer_files: crate::answer_files::AnswerFiles,
    /// The calls of the turn once they left `pending`, waiting for where a file goes (`place_outputs`) or running
    /// (`execute_tools`), with what each is told if the person stops (`unanswered`).
    pub(crate) running: Vec<(String, Unanswered)>,
    /// Which of them have begun, and what keeps the rest from beginning once the person stops; new with every turn that runs.
    pub(crate) runs: Runs,
    /// What the tools still running said last of how far they have come (`live_tail`), by their place among
    /// `messages`: shown under their lines, never kept.
    pub live: HashMap<usize, String>,
    /// The calls running (by their place) that draw a picture anew, round after round: each has a button that ends it with the likest round.
    pub(crate) drawing: HashSet<usize>,
    /// The groups of tool lines (by the place of their first) that are unfolded.
    pub tools_open: HashSet<usize>,
    /// The calls (by their place) opened to show what they were given and what they said.
    pub calls_open: HashSet<usize>,
    /// The items of the conversation as last drawn: those out of view stand as empty blocks (rows.rs).
    pub rows: crate::rows::Rows,
    /// The list of what the model was (or will be) given is unfolded.
    pub materials_open: bool,
    /// The review this conversation writes, as last read from the library (`Library::load_review`); only the conversation with the library has one.
    pub review: Option<wisp_core::review::Review>,
    /// The quotations of the review's evidence looked up in their papers, by the row's id.
    pub review_checks: HashMap<String, ai::Quoted>,
    /// The review's record is on show in place of the conversation.
    pub review_open: bool,
    /// How many messages there were when the review last took a step: an answer from before it is not offered to the next step.
    pub review_mark: usize,
    /// What is selected in an answer: the answer's place among the messages, the two ends in order of selecting, and whether the pointer is still held.
    pub picked: Option<(usize, crate::markdown::Place, crate::markdown::Place, bool)>,
    /// The citation of an answer the pointer rests on, for its card (`cite_card`).
    pub cite_hover: Option<crate::cite_card::CiteHover>,
    /// Where that selection was last drawn, and how big the bar of actions beside it came out (`chat::Spot`).
    pub spot: Option<crate::chat::Spot>,
    pub bar_size: Option<Size<Pixels>>,
    /// The quotations of the answers looked up in the papers they name, by label, page and quotation.
    pub checks: HashMap<(String, Option<usize>, Option<usize>, String), ai::Quoted>,
    /// When the question being answered was asked.
    pub started: Option<Instant>,
    /// What the last 撤回 took away, until the next question: it can be put back (`Cmd::Unretract`).
    pub retracted: Option<Retracted>,
    /// How wide the conversation was last drawn: its column of the reading width is centred in it (`chat::reading_pad`).
    pub drawn_width: f32,
    /// Which conversation this is while the window runs: what a step of its answer finds it by, in its place or set aside (`Workspace::in_chat`).
    pub key: u64,
    /// The card the assistant put under its answer (`offer_action`), with how many messages there were then: it is drawn while no question came
    /// after it, and goes once a button of it is pressed or it is put away (`Cmd::Offer`). Not kept with the conversation.
    pub offer: Option<(usize, wisp_core::offer::Offer)>,
    /// The memories the context was built with (`memory::snapshot`), for the line under the last answer, and whether
    /// that line is open. Taken with the context and so of it: a context built anew takes them anew.
    pub remembered: Vec<wisp_core::memory::Memory>,
    pub remembered_open: bool,
    /// Memories made from this conversation since its context was built: told with its next question (`memory::told_later`).
    pub remembered_later: Vec<wisp_core::memory::Memory>,
    /// The question being answered may say something for every time from now on (`memory::cue`): its answer ended with no
    /// card offered is followed by one more step (`memory::CUE_NOTE`). A card offered clears it.
    pub cue: bool,
    /// That step is under way: what it writes is not shown.
    pub quiet: bool,
    /// The summary the model is given in place of the first of `messages`, once the conversation outgrew its window or the person asked
    /// (`/compact`, `compact_chat`). The person still sees every message; a line marks where the summary stands.
    pub compacted: Option<compact::Compaction>,
    /// That summary is on show under its line.
    pub compacted_open: bool,
    /// A summary of the earlier conversation is being written.
    pub compacting: bool,
    /// No summary could be had for the question being answered: the oldest turns are left out instead.
    pub(crate) no_summary: bool,
    /// How the service's own count of a request compares with the estimate of it (`ChatEvent::Used`): the next estimate is scaled by it.
    /// It is the model's and the estimate's, not the conversation's: a new conversation keeps it.
    pub(crate) calibration: f32,
    /// The estimate of the request in flight.
    pub(crate) sent_estimate: usize,
    /// The papers the panel over the library's conversation was narrowed to when its context was built: built again for a
    /// narrower window (`Workspace::ask_anew`), it is of the same ones.
    pub(crate) narrowed: Option<HashSet<String>>,
    /// The service refused the last request as too long, in these words: the next step compacts whatever the estimate says.
    pub(crate) overflow: Option<String>,
    /// That was already tried for the question being answered.
    pub(crate) squeezed: bool,
    /// What the question last asked used, where the service says what it read from its cache (DeepSeek): the line under the answer.
    pub spent: Option<Spent>,
    /// What the last request held and the answer it got, for the ring beside the model (`chat::render_held`); `None` until
    /// a question is sent, and again once what the next request carries is written anew (a cut, 撤回).
    pub held: Option<usage::Held>,
    /// What all the requests of this conversation used since it was opened, and how many there were. Not kept with the conversation.
    pub used: usage::Usage,
    pub requests: usize,
    /// Per-conversation thinking effort override (`None` follows the default in Settings › AI).
    pub effort: Option<String>,
    /// What it is kept under (`Library::talk_about`) while it is set aside (`Library::aside`): by then the papers on show may be others.
    pub(crate) about: Option<String>,
}

/// What a question used, over all the requests it took: the service's own counts (`wisp_core::usage`), about what
/// that cost at its listed prices, and what the account holds, asked once the answer is in. Not kept with the conversation.
#[derive(Default)]
pub struct Spent {
    pub usage: usage::Usage,
    pub requests: usize,
    /// In US dollars; `None` for a model without a listed price.
    pub cost: Option<f64>,
    pub balance: Option<usage::Balance>,
}

/// What an item of a conversation is kept as; nothing for an answer piece without text.
pub(crate) fn said(item: &ChatItem) -> Option<ai::Said> {
    match item {
        ChatItem::User { text, images, prompt, files } => Some(ai::Said::User { text: text.clone(), images: images.iter().map(|picture| picture.id.clone()).collect(), files: files.clone(), prompt: prompt.clone() }),
        ChatItem::Answer(text) if !text.is_empty() => Some(ai::Said::Answer { text: text.clone() }),
        ChatItem::Answer(_) => None,
        ChatItem::Tool { call, result, images, input, output } => {
            let (result, failed) = result.clone().unwrap_or_default();
            Some(ai::Said::Tool { call: call.clone(), result, failed, images: images.iter().map(|picture| picture.id.clone()).collect(), input: input.clone(), output: output.clone() })
        }
    }
}

/// Where `Chat::key` comes from.
static CHAT_KEYS: AtomicU64 = AtomicU64::new(1);

/// Put `other` in a conversation's place and the one there in `other`. The box stays where it is: it is the place's, heard by the window,
/// and so does the scroll it is drawn in, which the box follows with its caret (`TextInput::follow`).
pub(crate) fn exchange(place: &mut Chat, other: &mut Chat) {
    std::mem::swap(place, other);
    std::mem::swap(&mut place.input, &mut other.input);
    std::mem::swap(&mut place.input_scroll, &mut other.input_scroll);
    std::mem::swap(&mut place.mentions, &mut other.mentions);
    std::mem::swap(&mut place.history_find, &mut other.history_find);
}

/// What 撤回 took out of a conversation, and what the box held before.
pub struct Retracted {
    /// The questions and answers taken away, in order.
    pub(crate) tail: Vec<ChatItem>,
    /// The box's text, pictures, documents and pasted texts before the question came back into it.
    pub(crate) draft: String,
    pub(crate) attachments: Vec<ChatImage>,
    pub(crate) documents: Vec<PathBuf>,
    pub(crate) pastes: Vec<PendingPaste>,
}

impl Retracted {
    pub fn questions(&self) -> usize {
        self.tail.iter().filter(|item| matches!(item, ChatItem::User { .. })).count()
    }
}

impl Chat {
    /// Whether the conversation is read at its end, or on its way there (a scroll to the bottom waits for the layout
    /// that does it): what arrives then is followed. Near the end counts, since what grows by itself (a tool's
    /// progress, a picture) leaves the end a little behind; a wheel back from it does not, however little (`back`).
    pub(crate) fn at_end(&self) -> bool {
        !self.back && (self.scroll.bottom_wanted() || self.scroll.offset().y <= -self.scroll.max_offset().height + px(40.))
    }

    /// To the end, and following what arrives again: the person asked something, or asked to be there.
    pub(crate) fn go_to_end(&mut self) {
        self.back = false;
        self.scroll.scroll_to_bottom();
    }

    /// What arrived is followed while the conversation is read at its end; a reader further up is left where they are.
    pub(crate) fn follow(&self) {
        if self.at_end() { self.scroll.scroll_to_bottom() }
    }

    pub(crate) fn new(placeholder: &'static str, cx: &mut App) -> Chat {
        let input_scroll = ScrollHandle::new();
        let input = cx.new(|cx| {
            let mut input = TextInput::new(placeholder, cx).multiline(1);
            input.submit_on_enter = true;
            input.accepts_images = true;
            input.accepts_long_paste = true;
            input.asks_paste = true;
            input.follow = Some(input_scroll.clone());
            input
        });
        Chat {
            input,
            pet: Default::default(),
            messages: vec![],
            wire: vec![],
            protocol: None,
            steps: 0,
            citation_run: Default::default(),
            stalled: None,
            cut_off: false,
            resuming: false,
            ctx: None,
            table: ai::Table::default(),
            busy: false,
            error: String::new(),
            note: String::new(),
            scroll: ScrollHandle::new(),
            goto: None,
            stood: None,
            back: false,
            input_scroll,
            sources_open: Default::default(),
            generation: 0,
            id: String::new(),
            kept: false,
            created_at: String::new(),
            known: vec![],
            stored_images: Default::default(),
            quotes: vec![],
            passages: vec![],
            attachments: vec![],
            attaching: 0,
            documents: vec![],
            pastes: vec![],
            queued: vec![],
            expanded_messages: Default::default(),
            pasted_open: Default::default(),
            pasted_cache: HashMap::new(),
            slash: 0,
            slash_closed: false,
            mentions: Default::default(),
            history: None,
            history_find: cx.new(|cx| TextInput::new("找对话：标题、文献、说过的话", cx)),
            history_hits: None,
            pending: None,
            permissions: ToolPermissions::default(),
            answer_files: Default::default(),
            running: vec![],
            runs: Runs::default(),
            live: HashMap::new(),
            drawing: HashSet::new(),
            tools_open: Default::default(),
            calls_open: Default::default(),
            rows: Default::default(),
            materials_open: false,
            review: None,
            review_checks: HashMap::new(),
            review_open: false,
            review_mark: 0,
            picked: None,
            cite_hover: None,
            spot: None,
            bar_size: None,
            checks: HashMap::new(),
            started: None,
            retracted: None,
            drawn_width: 0.,
            key: CHAT_KEYS.fetch_add(1, Ordering::Relaxed),
            given: None,
            phone: None,
            offer: None,
            remembered: vec![],
            remembered_open: false,
            remembered_later: vec![],
            cue: false,
            quiet: false,
            compacted: None,
            compacted_open: false,
            compacting: false,
            no_summary: false,
            calibration: 1.,
            sent_estimate: 0,
            narrowed: None,
            overflow: None,
            squeezed: false,
            spent: None,
            held: None,
            used: Default::default(),
            requests: 0,
            effort: None,
            about: None,
            whole: vec![],
        }
    }

    /// What the labels in the answers name.
    pub fn sources(&self) -> &[ai::Source] {
        self.ctx.as_ref().map_or(&self.known, |ctx| &ctx.sources)
    }

    /// The ends of what is selected in an answer, the earlier first.
    pub fn picked_range(&self) -> Option<(usize, crate::markdown::Place, crate::markdown::Place)> {
        let (at, from, to, _) = self.picked?;
        Some(if to < from { (at, to, from) } else { (at, from, to) })
    }

    /// The text selected in an answer.
    pub fn picked_text(&self) -> Option<String> {
        let (at, from, to) = self.picked_range()?;
        let ChatItem::Answer(answer) = self.messages.get(at)? else { return None };
        let text = crate::markdown::text_between(answer, from, to);
        (!text.trim().is_empty()).then_some(text)
    }

    /// The slash commands to offer for what is in the box right now.
    /// `own` are the person's commands from the settings, `tools` the connectors' tools.
    pub fn slash_list(&self, own: &[ai::Command], skills: &[wisp_core::skill::Skill], tools: &[wisp_core::connector::Tool], cx: &App) -> Vec<ai::Offer> {
        if self.slash_closed { vec![] } else { ai::slash_matches(self.input.read(cx).text(), own, skills, tools) }
    }

    /// What goes with the next question beside its words (pictures, passages, files) changes places with what `queued`
    /// holds: a question that waited is asked as the box's would be, and the box's own is back after (`Workspace::send_queued`).
    pub(crate) fn swap_box(&mut self, queued: &mut Queued) {
        std::mem::swap(&mut self.attachments, &mut queued.attachments);
        std::mem::swap(&mut self.quotes, &mut queued.quotes);
        std::mem::swap(&mut self.passages, &mut queued.passages);
        std::mem::swap(&mut self.documents, &mut queued.documents);
        std::mem::swap(&mut self.pastes, &mut queued.pastes);
    }

    /// The box's question joins those that wait: its words and what goes with them. The box's own text is the caller's to empty.
    pub(crate) fn queue(&mut self, text: String) {
        let mut queued = Queued { id: CHAT_KEYS.fetch_add(1, Ordering::Relaxed), text, attachments: vec![], quotes: vec![], passages: vec![], documents: vec![], pastes: vec![] };
        self.swap_box(&mut queued);
        self.queued.push(queued);
    }

    /// A question that is not the box's joins those that wait, with its words alone: what the box holds stays the box's.
    pub(crate) fn queue_apart(&mut self, text: String) {
        self.queued.push(Queued { id: CHAT_KEYS.fetch_add(1, Ordering::Relaxed), text, attachments: vec![], quotes: vec![], passages: vec![], documents: vec![], pastes: vec![] });
    }

    /// Have the context built again with the next question. The labels
    /// stay what they were: the answers already given use them.
    pub(crate) fn forget_context(&mut self) {
        if let Some(ctx) = self.ctx.take() { self.known = ctx.sources }
        // The texts may have changed: the quotations are looked up again.
        self.checks.clear();
    }

    /// An answer piece that never got any text, or blanks only, leaves no empty bubble behind.
    pub(crate) fn drop_empty_answer(&mut self) {
        if matches!(self.messages.last(), Some(ChatItem::Answer(text)) if text.trim().is_empty()) { self.messages.pop(); }
    }

    /// What was said from this place on is gone. The model's turns in
    /// `wire` belong to the conversation as it was: it is written again
    /// from what is left (as `ask` replays) with the next question.
    pub(crate) fn cut(&mut self, at: usize) -> Vec<ChatItem> {
        let tail = self.messages.split_off(at.min(self.messages.len()));
        self.sources_open.retain(|&i| i < at);
        self.tools_open.retain(|&i| i < at);
        self.calls_open.retain(|&i| i < at);
        self.expanded_messages.retain(|&i| i < at);
        self.pasted_open.retain(|&(i, _)| i < at);
        self.review_mark = self.review_mark.min(at);
        self.picked = None;
        self.spot = None;
        self.error.clear();
        self.note.clear();
        self.history = None;
        self.wire.clear();
        self.protocol = None;
        self.stalled = None;
        self.cut_off = false;
        self.held = None;
        // A summary that stood for more than is left stands for nothing: what is left is sent as it was said.
        if self.compacted.as_ref().is_some_and(|compacted| compacted.at > at) {
            self.compacted = None;
            self.compacted_open = false;
        }
        tail
    }

    /// The place among `messages` of the n-th question from `from` on; their end when there are fewer.
    pub(crate) fn question_at(&self, from: usize, n: usize) -> usize {
        self.messages.iter().enumerate().skip(from).filter(|(_, item)| matches!(item, ChatItem::User { .. })).nth(n).map_or(self.messages.len(), |(i, _)| i)
    }

    /// The question has been answered, or given up on.
    pub(crate) fn end_run(&mut self) {
        self.busy = false;
        self.compacting = false;
        self.overflow = None;
        self.started = None;
        self.pending = None;
        self.running.clear();
        self.live.clear();
        self.drawing.clear();
        // The figures looked at go as words: the next question does not send them again.
        crate::chat_run::release_figures(&mut self.wire, false);
        // After the step that only offers a card (`Chat::quiet`) the answer before it is the last word.
        let quiet = std::mem::take(&mut self.quiet);
        self.cue = false;
        self.drop_empty_answer();
        if !quiet && self.note.is_empty() && self.error.is_empty() && !matches!(self.messages.last(), Some(ChatItem::Answer(_))) { self.note = t("模型没有返回内容。").into() }
        // An answer that came whole is what the researcher on the box looks back at first.
        let whole = self.note.is_empty() && self.error.is_empty();
        self.pet.begin(crate::reflect::Just::of(&self.messages).filter(|_| whole));
    }

    /// The conversation as it is kept in the library: what was said, and
    /// the papers it names, so the labels still lead somewhere later (`Transcript::of`).
    pub(crate) fn transcript(&self) -> ai::Transcript {
        let items = self.messages.iter().filter_map(said).collect();
        // Where the summary stands is counted in what is kept: an answer piece without text is not.
        let compacted = self.compacted.clone().map(|mut compacted| {
            compacted.at = self.messages[..compacted.at.min(self.messages.len())].iter().filter_map(said).count();
            compacted
        });
        let mut transcript = ai::Transcript::of(items, self.sources(), compacted);
        // Kept mid-answer (it is kept from the question on) or after an error: if the program ends now, it was cut off.
        transcript.unfinished = self.busy || self.stalled.is_some() || self.cut_off;
        transcript
    }

    pub(crate) fn reset(&mut self, cx: &mut App) {
        self.pet.just = None;
        self.messages.clear();
        self.wire.clear();
        self.protocol = None;
        self.steps = 0;
        self.citation_run = Default::default();
        self.stalled = None;
        self.cut_off = false;
        self.resuming = false;
        self.ctx = None;
        self.busy = false;
        self.error.clear();
        self.note.clear();
        self.sources_open.clear();
        self.generation += 1;
        self.id.clear();
        self.kept = false;
        self.created_at.clear();
        self.known.clear();
        self.stored_images.clear();
        self.quotes.clear();
        self.passages.clear();
        self.attachments.clear();
        self.attaching = 0;
        self.documents.clear();
        self.pastes.clear();
        self.queued.clear();
        self.expanded_messages.clear();
        self.pasted_open.clear();
        self.pasted_cache.clear();
        self.slash = 0;
        self.slash_closed = false;
        self.mentions = Default::default();
        self.history = None;
        self.goto = None;
        self.stood = None;
        self.back = false;
        self.pending = None;
        self.permissions = ToolPermissions::default();
        self.answer_files = Default::default();
        self.running.clear();
        self.runs.stop();
        self.live.clear();
        self.drawing.clear();
        self.tools_open.clear();
        self.calls_open.clear();
        self.review = None;
        self.review_checks.clear();
        self.review_open = false;
        self.review_mark = 0;
        self.picked = None;
        self.spot = None;
        self.checks.clear();
        self.started = None;
        self.retracted = None;
        self.compacted = None;
        self.compacted_open = false;
        self.compacting = false;
        self.no_summary = false;
        self.overflow = None;
        self.squeezed = false;
        self.spent = None;
        (self.held, self.used, self.requests) = (None, Default::default(), 0);
        self.effort = None;
        self.about = None;
        self.whole.clear();
        self.given = None;
        self.phone = None;
        self.input.update(cx, |input, cx| {
            input.choosing = false;
            input.set_text("", cx);
        });
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{ChatQuote, PendingPaste, PendingTools, PreparedCall, Queued, Runs, Unanswered, live_tail, put_first, unanswered};
    use crate::custom::Outside;
    use serde_json::Value;
    use wisp_core::connector::Connector;

    fn call(id: &str, writes: bool, confirm: bool, outside: Option<Outside>) -> PreparedCall {
        PreparedCall { id: id.into(), name: String::new(), args: Ok(Value::Null), writes, confirm, line: String::new(), details: vec![], outside, reads: None, given: vec![] }
    }

    #[test]
    fn plugin_code_needs_three_manual_approvals_before_a_conversation_grant() {
        use super::{Consent, ToolPermissions};
        use wisp_core::plugin::{BUILTIN, INSTALL, Run};
        let plugin = |builtin, name: &str| call("p", false, true, Some(Outside::Plugin(Run { builtin, tool: name.into(), ..Run::default() })));
        let runs = [plugin(true, BUILTIN), plugin(true, BUILTIN)];
        let library = call("library", true, true, None);
        let mut permissions = ToolPermissions::default();
        assert!(permissions.answer(&runs, Consent::Deny));
        for _ in 0..3 {
            assert!(permissions.asks(&runs[0]));
            assert_eq!(permissions.always_option(&runs), None);
            assert!(!permissions.answer(&runs, Consent::AlwaysCode));
            assert!(permissions.answer(&runs, Consent::Once));
        }
        assert!(permissions.asks(&runs[0]));
        assert_eq!(permissions.always_option(&runs), Some(Consent::AlwaysCode));
        assert!(!permissions.answer(&runs, Consent::Always));
        assert!(permissions.answer(&runs, Consent::AlwaysCode));
        assert!(!permissions.asks(&runs[0]));
        for other in [plugin(true, INSTALL), plugin(false, BUILTIN)] {
            assert!(permissions.asks(&other));
            assert_eq!(permissions.always_option(&[other]), None);
        }
        assert!(permissions.asks(&library));
        let mut next = ToolPermissions::default();
        assert!(next.answer(&[library], Consent::Always));
        assert!(next.asks(&runs[0]));
        assert_eq!(next.always_option(&runs), None);
    }

    #[test]
    fn a_yes_to_a_file_is_for_that_file() {
        use super::{Consent, ToolPermissions};
        let read = |file: &str| PreparedCall { reads: Some(file.into()), ..call("r", false, true, None) };
        let (notes, other, change) = (read("/a/notes.txt"), read("/a/other.txt"), call("library", true, true, None));
        let mut permissions = ToolPermissions::default();
        // Changes to the library allowed for good: a file of the computer is asked about all the same, with no such button.
        assert!(permissions.answer(std::slice::from_ref(&change), Consent::Always));
        assert!(!permissions.asks(&change) && permissions.asks(&notes));
        assert_eq!(permissions.always_option(std::slice::from_ref(&notes)), None);
        assert!(permissions.answer(std::slice::from_ref(&notes), Consent::Deny) && permissions.asks(&notes));
        // Allowed, it is read on without asking; another is not.
        assert!(permissions.answer(std::slice::from_ref(&notes), Consent::Once));
        assert!(!permissions.asks(&notes) && permissions.asks(&other));
        // Beside a change on one card, the button for changes allows both.
        let mut permissions = ToolPermissions::default();
        let card = [read("/a/notes.txt"), call("library", true, true, None)];
        assert_eq!(permissions.always_option(&card), Some(Consent::Always));
        assert!(permissions.answer(&card, Consent::Always));
        assert!(!permissions.asks(&notes) && !permissions.asks(&change) && permissions.asks(&other));
        // Refused, it did not run; read, it changed nothing.
        assert_eq!((notes.unanswered(false), notes.unanswered(true)), (Unanswered::NotRun, Unanswered::Reading));
    }

    #[test]
    fn full_permission_asks_about_nothing_until_it_is_taken_back() {
        use super::{Consent, ToolPermissions};
        use wisp_core::plugin::{BUILTIN, INSTALL, Run};
        let plugin = |builtin, name: &str| call("p", false, true, Some(Outside::Plugin(Run { builtin, tool: name.into(), ..Run::default() })));
        let calls = [call("library", true, true, None), plugin(true, BUILTIN), plugin(true, INSTALL), plugin(false, "other")];
        let mut permissions = ToolPermissions::default();
        assert!(calls.iter().all(|call| permissions.asks(call)) && !permissions.full());
        // With a card waiting or with none: unlike the grants of the card, it is not one the calls have to offer.
        assert!(permissions.answer(&[], Consent::Full) && permissions.full());
        assert!(calls.iter().all(|call| !permissions.asks(call)));
        assert_eq!(permissions.always_option(&calls), None);
        permissions = ToolPermissions::default();
        assert!(calls.iter().all(|call| permissions.asks(call)));
    }

    #[test]
    fn the_end_of_a_tools_progress_is_shown() {
        assert_eq!(live_tail("正在执行：读图\n"), "正在执行：读图");
        let lines: String = (1..=12).map(|n| format!("第 {n} 行\n")).collect();
        assert_eq!(live_tail(&lines), format!("…{}", (5..=12).map(|n| format!("第 {n} 行")).collect::<Vec<_>>().join("\n")));
        let long = "图".repeat(1000);
        assert_eq!(live_tail(&long), format!("…{}", "图".repeat(600)));
        // Over 600 characters and over eight lines: the lines are counted in the tail (once a slice through a character).
        let both = (1..=40).map(|n| format!("第 {n} 步：检索相关的论文与综述")).collect::<Vec<_>>().join("\n");
        assert_eq!(live_tail(&both), format!("…{}", (33..=40).map(|n| format!("第 {n} 步：检索相关的论文与综述")).collect::<Vec<_>>().join("\n")));
    }

    fn queued(id: u64, text: &str) -> Queued {
        Queued { id, text: text.into(), attachments: vec![], quotes: vec![], passages: vec![], documents: vec![], pastes: vec![] }
    }

    #[test]
    fn a_question_sent_now_goes_before_the_others_that_wait() {
        let mut waiting = vec![queued(1, "一"), queued(2, "二"), queued(3, "三")];
        assert!(put_first(&mut waiting, 3));
        assert_eq!(waiting.iter().map(|queued| queued.id).collect::<Vec<_>>(), [3, 1, 2], "the others keep their order");
        // The first already: nothing moves.
        assert!(put_first(&mut waiting, 3));
        assert_eq!(waiting.iter().map(|queued| queued.id).collect::<Vec<_>>(), [3, 1, 2]);
        // One that went meanwhile (its row was still drawn when the answer made room for it): nothing is sent in its place.
        assert!(!put_first(&mut waiting, 7));
        assert_eq!(waiting.len(), 3);
    }

    #[test]
    fn a_waiting_question_counts_what_came_with_it() {
        let mut asked = queued(1, "");
        assert_eq!(asked.carries(), (0, 0, 0));
        // Passages of a PDF and of the manuscript are both quoted passages; a Word file and a long pasted text are both files.
        asked.quotes.push(ChatQuote { paper_id: "p".into(), file_id: "f".into(), page: 2, last: 2, text: "原文".into() });
        asked.documents.push("a.docx".into());
        asked.pastes.push(PendingPaste::from_text("很长的一段".into(), None));
        assert_eq!(asked.carries(), (0, 1, 2));
    }

    // As `outside_call` makes them: a connector's tool that is not read-only is asked about, a read-only one is not.
    fn connector(id: &str, read_only: bool) -> PreparedCall {
        call(id, false, !read_only, Some(Outside::Connector(Connector::default(), "pages.create".into(), Default::default())))
    }

    #[test]
    fn a_running_call_that_reads_is_not_said_to_have_changed_anything() {
        assert_eq!(call("a", false, false, None).unanswered(true), Unanswered::Reading);
        assert_eq!(connector("b", true).unanswered(true), Unanswered::Reading);
        // A skill being read.
        assert_eq!(call("c", false, false, Some(Outside::Said(Ok("说明".into())))).unanswered(true), Unanswered::Reading);
    }

    #[test]
    fn a_running_call_that_writes_may_have_taken_effect() {
        // A library tool that writes, asked about and allowed, or not asked about (the pen handed over, a file placed in its dialog).
        assert_eq!(call("a", true, true, None).unanswered(true), Unanswered::Changing);
        assert_eq!(call("b", true, false, None).unanswered(false), Unanswered::Changing);
        // A connector's that is not read-only: its `writes` is false, its `confirm` says it.
        assert_eq!(connector("c", false).unanswered(true), Unanswered::Changing);
    }

    #[test]
    fn a_call_that_runs_nothing_did_not_run() {
        // Refused: it is answered with the refusal and does nothing.
        assert_eq!(call("a", true, true, None).unanswered(false), Unanswered::NotRun);
        assert_eq!(connector("b", false).unanswered(false), Unanswered::NotRun);
        // Arguments that did not parse, or a save dialog closed (`place_outputs`): it fails by itself.
        let broken = PreparedCall { args: Err("用户关掉了保存对话框".into()), ..call("c", true, false, None) };
        assert_eq!(broken.unanswered(true), Unanswered::NotRun);
    }

    #[test]
    fn every_call_waiting_or_running_is_answered_once() {
        // Waiting for the person's yes: none of them ran, the one that only reads included.
        let pending = PendingTools { calls: vec![call("a", true, true, None), call("b", false, false, None)], first: 0 };
        assert_eq!(unanswered(Some(pending), vec![]), vec![("a".into(), Unanswered::NotRun), ("b".into(), Unanswered::NotRun)]);
        // Waiting for a save dialog (`place_outputs`), then running (`execute_tools`): as `running` holds them.
        assert_eq!(unanswered(None, vec![("a".into(), Unanswered::NotRun), ("b".into(), Unanswered::NotRun)]), vec![("a".into(), Unanswered::NotRun), ("b".into(), Unanswered::NotRun)]);
        assert_eq!(unanswered(None, vec![("a".into(), Unanswered::Changing), ("b".into(), Unanswered::Reading)]), vec![("a".into(), Unanswered::Changing), ("b".into(), Unanswered::Reading)]);
        // A call in both is answered once, as one that did not run: two results for one call are refused as surely as none.
        let pending = PendingTools { calls: vec![call("a", true, true, None)], first: 0 };
        assert_eq!(unanswered(Some(pending), vec![("a".into(), Unanswered::Changing), ("c".into(), Unanswered::Reading)]), vec![("a".into(), Unanswered::NotRun), ("c".into(), Unanswered::Reading)]);
        assert!(unanswered(None, vec![]).is_empty());
    }

    #[test]
    fn stopping_keeps_the_calls_that_had_not_begun_from_running() {
        let runs = Runs::default();
        assert!(runs.begin("a") && !runs.stopped());
        runs.stop();
        // Its turn comes after the person stopped, on the task that ran the first: the same runs, seen from there.
        assert!(!runs.clone().begin("b") && runs.stopped());
        // The first may have taken effect; the second is said not to have run, though it would have changed something.
        assert_eq!(runs.settled(vec![("a".into(), Unanswered::Changing), ("b".into(), Unanswered::Changing)]), vec![("a".into(), Unanswered::Changing), ("b".into(), Unanswered::NotRun)]);
        // Told that it is enough, a call under way ends with what it has; the turn goes on, and so do the calls after it.
        let runs = Runs::default();
        assert!(runs.begin("a") && !runs.has_enough("a") && !runs.ending());
        runs.enough();
        assert!(runs.has_enough("a") && runs.ending() && !runs.stopped() && runs.begin("b") && !runs.has_enough("b"));
        runs.stop();
        assert!(runs.has_enough("b"));
        // The next turn has runs of its own.
        assert!(Runs::default().begin("b"));
    }

    #[test]
    fn each_way_of_being_unanswered_says_something_else() {
        let said = [Unanswered::NotRun, Unanswered::Reading, Unanswered::Changing].map(Unanswered::result);
        assert!(said[0] != said[1] && said[1] != said[2] && said[0] != said[2]);
    }
}
