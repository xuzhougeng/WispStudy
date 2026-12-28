//! 圆桌: a question talked over by a few guests, round after round, with a host who keeps the record.
//!
//! The host first looks the question up (the web and the literature databases, `cast_queries_prompt`) and asks a
//! few guests to the table from what was found (`cast_prompt`): each guest is a view, a school or a practitioner's
//! role, never a real person, with the works it stands on and a line to introduce itself. The person sees them
//! before anything is said (`Wait::Cast`): drops one, asks for another by what they are (`add_guest`), gives one
//! another model (`set_model`), and opens the table (`confirm`).
//!
//! A round is the guests speaking to its topic (`speak_prompt`): the first round each alone, at once; every later one
//! in turn, each hearing what was said before it and made to answer a disagreement by name. What the person says
//! between rounds (`interject`) is handed to every guest of the next round in their own words. After a round the
//! sources the guests cited are looked up (`Kind::Check`: a source of the host's searches stands; a DOI or a title
//! is asked of Crossref, and is 已核实 only when a record says it) and the host sums the round up (`digest_prompt`:
//! the consensus, the splits, who held and who moved, what is still open, what to ask next). Then the table waits
//! for the person (`Pace::Pause`) or goes on by itself to `Plan::rounds` (`Pace::Auto`), and the host writes the
//! report (`report_prompt`) once the person closes it (`conclude`) or the rounds are through.
//!
//! The record (`Roundtable`) is a queue of steps, as a review's is (`referee.rs`): `next_job` hands out the next step
//! that can be done, `finish` writes what came of it. Nothing here reaches outside: `work` is given the fetching,
//! the web search and the models as functions (`Outside`).
//!
//! The host's summing up of a round patches the table's focuses (`CruxPatch`, `ledger.rs`): a focus keeps its id
//! from round to round, so the record says of each when it was raised, where each guest stood on it round by round,
//! and when it settled. The report is read as points with what each rests on (`written.rs`), and written out as a
//! page or as Markdown.

mod ledger;
pub mod ranking;
mod written;
pub use ledger::{Change, ChangeKind, Crux, changes, letter};
pub use written::{Evidence, Point, Ref, Section, points};

use crate::ai;
use crate::explore::{object, text, twice};
pub use crate::explore::{Searched, Spent};
use crate::model::{Paper, author_names, title_key};
use crate::reflist;
use crate::sources::{self, Fetch};
use crate::websearch;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::Cell;

/// What the host is told to be.
pub const HOST: &str = "你是一场学术圆桌讨论的主持人：先查资料、请对嘉宾，讨论中整理共识与分歧、核对出处，最后写报告。你只依据给你的材料说话，不编造文献、数据或任何人说过的话。按要求只输出一个 JSON 对象，不要任何其他文字。";
/// What the host is told when the report is written, which is Markdown and not JSON.
pub const WRITER: &str = "你是一场学术圆桌讨论的主持人，现在把讨论写成一篇研究报告。只依据给你的讨论记录和已核实的文献，不添加记录里没有的观点，不把待核实的说成已核实的。用 Markdown 写。";

/// Guests at the table at most and at least.
pub const MOST_SEATS: usize = 6;
pub const LEAST_SEATS: usize = 2;
/// Web results and database records a query brings, and sources kept at most.
const WEB_HITS: usize = 6;
const PAPER_HITS: usize = 6;
const MOST_SOURCES: usize = 24;
/// How much of a source's summary or abstract a model is handed.
const SOURCE_CHARS: usize = 320;
/// Works of a guest looked up at most.
const MOST_WORKS: usize = 3;
/// Sources a speech may cite, and of them looked up.
const MOST_CITES: usize = 6;
/// How much of the transcript a guest is handed, in characters: earlier rounds by their digest past this.
const TRANSCRIPT: usize = 24_000;
/// The longest a line over a guest's head may be, in characters.
pub const GIST: usize = 40;
pub const INTRO: usize = 70;

/// Whether the table waits for the person after every round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pace {
    /// After every round: the person says what the next asks, or closes the table.
    #[default]
    Pause,
    /// The rounds go on by themselves to `Plan::rounds`, and the report is written.
    Auto,
}

/// What the report is for: a question to understand, or a thing to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Aim {
    /// 洞察报告: what is agreed, where the splits are and why, what would settle them.
    #[default]
    Insight,
    /// 行动报告: what to do, in what steps, with what risks and when to stop.
    Action,
}

impl Aim {
    pub fn label(self) -> &'static str {
        match self {
            Aim::Insight => "洞察报告",
            Aim::Action => "行动报告",
        }
    }
}

/// How a talk goes, set before it starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Plan {
    pub question: String,
    pub pace: Pace,
    /// Guests asked to the table.
    pub seats: usize,
    /// Rounds an `Auto` table goes to before the report.
    pub rounds: usize,
    /// The language they talk in, as `ai::language_name` reads it.
    pub language: String,
    /// The databases the host searches, keys of `sources::KINDS`.
    pub sources: Vec<String>,
}

impl Default for Plan {
    fn default() -> Self {
        Plan { question: String::new(), pace: Pace::Pause, seats: 4, rounds: 3, language: "zh".into(), sources: vec!["europepmc".into()] }
    }
}

/// Where a step stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Waiting,
    Working,
    Done,
    /// It did not come: `Step::error` says why, and `Roundtable::retry` has it wait again.
    Failed,
}

/// What a step is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The host looks the question up and asks the guests.
    #[default]
    Cast,
    /// A guest the person asked for by what they are (`Step::of` is the guest's number).
    Guest,
    /// A guest speaks in a round (`Step::round`, `Step::of` the guest).
    Speak,
    /// The sources a round's speeches cite, looked up.
    Check,
    /// The host sums a round up.
    Digest,
    /// The host writes the report.
    Report,
}

/// One step of a talk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub kind: Kind,
    /// The round, counted from 1; 0 for the steps of no round.
    pub round: usize,
    pub of: usize,
    pub state: State,
    pub error: String,
}

/// Whether a work or a citation was found to be what it says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Checked {
    /// Not yet looked up.
    #[default]
    Unchecked,
    /// 已核实: a source the host's searches brought, or a record Crossref holds.
    Verified,
    /// 待核实: no record says it; it may still be real (a book, a report), but it was not found.
    Unverified,
}

impl Checked {
    pub fn label(self) -> &'static str {
        match self {
            Checked::Unchecked => "未核对",
            Checked::Verified => "已核实",
            Checked::Unverified => "待核实",
        }
    }
}

/// Something the host's searches found: a web page or a record of a database.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    /// Its number, `[S3]`, counted from 1.
    pub n: usize,
    pub title: String,
    pub url: String,
    pub doi: String,
    /// The site or the journal, and the year when known.
    pub site: String,
    pub year: String,
    pub summary: String,
    /// `web`, or the key of the database.
    pub from: String,
}

/// A work a guest stands on, or a work a speech cites: as the model wrote it, and what looking it up found.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cite {
    /// The source of the host's searches it is, by number.
    pub source: Option<usize>,
    pub title: String,
    pub year: String,
    pub doi: String,
    pub url: String,
    pub checked: Checked,
    /// The record found for it, in a line, and its DOI.
    pub record: String,
    pub record_doi: String,
}

/// A guest: a view at the table, with what it stands on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guest {
    pub id: usize,
    /// What it is called at the table: a short name that says where it stands.
    pub name: String,
    /// Who it speaks for: a field, a school, a practitioner's role.
    pub role: String,
    /// What it holds, in a sentence or two.
    pub stance: String,
    /// What it says when it comes to the table, in its own voice.
    pub intro: String,
    pub works: Vec<Cite>,
    /// The model it speaks with, a profile's id; empty for the conversation's.
    pub model: String,
    /// Asked for by the person.
    pub own: bool,
    /// Sent away before the table opened.
    pub gone: bool,
}

/// What a speech does to the guest it answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Retort {
    /// It answers, neither for nor against (and every reply of an earlier build).
    #[default]
    Answer,
    /// 反驳: it says the other is wrong, and why.
    Object,
    /// 追问: it asks the other for what its claim rests on.
    Press,
    /// 让步: it grants the other a point.
    Concede,
    /// 补充: it builds on what the other said.
    Build,
}

impl Retort {
    pub fn label(self) -> &'static str {
        match self {
            Retort::Answer => "回应",
            Retort::Object => "反驳",
            Retort::Press => "追问",
            Retort::Concede => "让步",
            Retort::Build => "补充",
        }
    }

    fn read(word: &str) -> Retort {
        match word.trim().to_lowercase().as_str() {
            "object" | "objection" | "rebut" | "反驳" => Retort::Object,
            "press" | "ask" | "question" | "追问" => Retort::Press,
            "concede" | "agree" | "让步" | "认同" => Retort::Concede,
            "build" | "extend" | "补充" => Retort::Build,
            _ => Retort::Answer,
        }
    }
}

/// What a speech says to another guest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reply {
    pub to: String,
    pub point: String,
    pub kind: Retort,
}

/// How a round asks: what the guests are told to do besides answering its topic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Angle {
    /// As the guests see fit.
    #[default]
    Free,
    /// 换位复述: each first says the strongest reason of the one it disagrees with most, then answers it.
    Steelman,
    /// 查默认前提: each names an assumption the others take for granted and says what follows if it fails.
    Assumptions,
    /// 极端情形: each pushes the others' claims to an extreme case and says whether they still hold.
    Extremes,
    /// 落地建议: each says what should be done, by whom, how to tell it worked and when to stop.
    Practice,
}

impl Angle {
    pub const ALL: [Angle; 5] = [Angle::Free, Angle::Steelman, Angle::Assumptions, Angle::Extremes, Angle::Practice];

    pub fn label(self) -> &'static str {
        match self {
            Angle::Free => "自由讨论",
            Angle::Steelman => "换位复述",
            Angle::Assumptions => "查默认前提",
            Angle::Extremes => "极端情形",
            Angle::Practice => "落地建议",
        }
    }

    /// What it asks of the guests, in a line, for the person choosing it.
    pub fn about(self) -> &'static str {
        match self {
            Angle::Free => "各位按自己的判断回应分歧",
            Angle::Steelman => "先复述对方最强的理由，再回应",
            Angle::Assumptions => "找出对方没说出口的前提，问它不成立会怎样",
            Angle::Extremes => "把对方的说法推到极端情形，看还站不站得住",
            Angle::Practice => "说清该怎么做、谁来做、怎样算成、何时停",
        }
    }

    /// What a guest is told to do in a round of it.
    fn instruction(self) -> &'static str {
        match self {
            Angle::Free => "",
            Angle::Steelman => "这一轮的方式是「换位复述」：先用一两句话把你最不同意的那位嘉宾最强的理由复述出来，要复述到他本人会点头，再说你为什么仍然不同意，或者被说服到什么程度。",
            Angle::Assumptions => "这一轮的方式是「查默认前提」：找出别的嘉宾论证里没有说出口的一个前提，说清它是什么、凭什么不一定成立、它不成立时结论会怎样；也承认你自己依赖的一个前提。",
            Angle::Extremes => "这一轮的方式是「极端情形检验」：把别的嘉宾的说法推到一个极端但现实中可能出现的情形（样本极小、效应极大、条件反过来……），看它还站不站得住；也说你自己的主张在哪种极端下会失效。",
            Angle::Practice => "这一轮的方式是「给出落地建议」：别再重复立场，说清你建议具体怎么做、先做什么、需要什么条件、用什么指标判断成没成、出现什么情况就该停。",
        }
    }
}

/// Whether a guest held what it held before, or moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stance {
    #[default]
    Unsaid,
    Holds,
    Shifts,
}

/// What a guest said in a round.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Speech {
    pub guest: usize,
    /// In paper order, only for the ranking table. The reasons are in the speech.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scores: Vec<ranking::Score>,
    /// One line, over its head while it is on show.
    pub gist: String,
    /// The speech itself, in Markdown.
    pub text: String,
    pub replies: Vec<Reply>,
    pub stance: Stance,
    /// What moved, when it moved.
    pub shift: String,
    pub cites: Vec<Cite>,
    /// How it answers what the person said to the round, in a sentence; empty when the person said nothing.
    pub to_you: String,
    /// The model that spoke, by its title, and whether it stood in for the one chosen.
    pub by: String,
    pub stood_in: bool,
}

impl Speech {
    /// What it does to the others, the sharpest first: an objection over a question over the rest.
    pub fn retort(&self) -> Option<Retort> {
        [Retort::Object, Retort::Press, Retort::Concede, Retort::Build, Retort::Answer].into_iter().find(|kind| self.replies.iter().any(|reply| reply.kind == *kind)).filter(|_| !self.replies.is_empty())
    }
}

/// Where a focus stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// 待讨论: the guests are split on it.
    #[default]
    Open,
    /// 渐趋一致: they are coming together.
    Converging,
    /// 已达成共识: settled, with what they settled on.
    Settled,
    /// Set aside: merged into another, or no longer worth the table's time.
    Dropped,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Open => "待讨论",
            Status::Converging => "渐趋一致",
            Status::Settled => "已达成共识",
            Status::Dropped => "已搁置",
        }
    }

    /// Still argued over.
    pub fn active(self) -> bool {
        matches!(self, Status::Open | Status::Converging)
    }
}

/// Who raised a focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Raiser {
    #[default]
    Host,
    /// The person, by what they said to a round.
    You,
    Guest(usize),
}

/// The two ends of a focus that is a matter of more or less: where the guests stand is a place between them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Axis {
    pub left: String,
    pub right: String,
}

/// What a guest did with its position on a focus in a round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Took {
    /// Its first word on it.
    #[default]
    New,
    Held,
    Shifted,
    /// It gave the point up.
    Conceded,
}

impl Took {
    pub fn label(self) -> &'static str {
        match self {
            Took::New => "首次表态",
            Took::Held => "维持观点",
            Took::Shifted => "观点有调整",
            Took::Conceded => "已让步",
        }
    }
}

/// Where the person counts as a guest: in a position, or as who raised a focus.
pub const YOU: usize = 0;

/// A guest's position on a focus after a round (`guest` `YOU` for the person).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Position {
    pub guest: usize,
    /// The round it was taken in: set as the digest is put in the record.
    pub round: usize,
    /// Where between the axis's ends, 0 the left and 100 the right; none for a focus with no axis.
    pub at: Option<u8>,
    pub text: String,
    pub took: Took,
}

/// What a round's summing up says of one focus: a new one, or what changed of one there was (by its `id`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CruxPatch {
    /// The focus's name in the record, kept from round to round.
    pub id: String,
    pub question: String,
    pub status: Status,
    pub raised_by: Raiser,
    pub axis: Option<Axis>,
    /// What would settle it: the evidence or the experiment.
    pub settle_by: String,
    /// What it settled on, once it has.
    pub resolution: String,
    pub positions: Vec<Position>,
}

/// What a speech did to a focus, as the host reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Push {
    #[default]
    Raise,
    Deepen,
    Oppose,
    Concede,
    Settle,
    Support,
}

impl Push {
    pub fn label(self) -> &'static str {
        match self {
            Push::Raise => "提出",
            Push::Deepen => "深化",
            Push::Oppose => "质疑",
            Push::Concede => "认可此点",
            Push::Settle => "促成共识",
            Push::Support => "补充依据",
        }
    }
}

/// A speech's part in a focus: the guest that said it in the round summed up, the focus by its id, and what it did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effect {
    pub guest: usize,
    pub crux: String,
    pub kind: Push,
}

/// One side of a split.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Side {
    pub guest: usize,
    pub position: String,
}

/// A point the guests split on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Split {
    pub point: String,
    pub sides: Vec<Side>,
}

/// Where a guest stands after a round, as the host reads it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Move {
    pub guest: usize,
    pub holds: bool,
    pub note: String,
}

/// The host's summing up of a round. `consensus` and `splits` are what a summing up of an earlier build said in
/// place of `cruxes`, read for the records that have them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Digest {
    pub summary: String,
    pub consensus: Vec<String>,
    pub splits: Vec<Split>,
    /// The focuses this round raised or changed.
    pub cruxes: Vec<CruxPatch>,
    /// What each speech of the round did to the focuses.
    pub effects: Vec<Effect>,
    pub moves: Vec<Move>,
    pub open: Vec<String>,
    /// What the next round could ask, the host's choice first.
    pub next: Vec<String>,
}

/// A round: what it asks, what the person said to it, what each guest said, and the host's summing up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Round {
    pub n: usize,
    pub topic: String,
    /// How it asks.
    pub angle: Angle,
    /// Its topic is the person's own (written, or a focus they chose), not the host's proposal.
    pub own: bool,
    /// The person's words, as they wrote them.
    pub words: Vec<String>,
    pub speeches: Vec<Speech>,
    pub digest: Option<Digest>,
}

/// The report: its kind and its text (the byline and the references are the record's), and whether the person
/// called it final.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub aim: Aim,
    pub body: String,
    pub confirmed: bool,
}

/// A talk: the question, who came, what each said, and the report.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Roundtable {
    pub id: String,
    /// The same material for every reviewer. Empty on an ordinary table.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub papers: Vec<ranking::Entry>,
    pub created_at: String,
    /// What the host calls the talk.
    pub title: String,
    pub plan: Plan,
    pub aim: Aim,
    pub searched: Vec<Searched>,
    pub sources: Vec<Source>,
    pub guests: Vec<Guest>,
    pub rounds: Vec<Round>,
    pub steps: Vec<Step>,
    /// The person opened the table.
    pub confirmed: bool,
    /// The person closed it (or the rounds of an `Auto` table are through): the report is written.
    pub closing: bool,
    /// What the person said that no round has yet.
    pub words: Vec<String>,
    pub report: Option<Report>,
    /// How the person asked the report to be changed, while it is being written anew.
    pub amending: String,
    pub spent: Spent,
}

/// What the table waits for the person to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// The guests are there: open the table, or change who sits at it.
    Cast,
    /// A round is through: what the next one asks, or close it.
    Next,
}

/// One step to do, with all that doing it needs: it is handed to another thread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub step: usize,
    pub papers: Vec<ranking::Entry>,
    pub kind: Kind,
    pub round: usize,
    pub of: usize,
    pub plan: Plan,
    pub title: String,
    pub aim: Aim,
    pub sources: Vec<Source>,
    /// The guests at the table (for a new guest, those there already).
    pub guests: Vec<Guest>,
    /// The guest that speaks, or that the person asked for (its `role` is what they wrote).
    pub guest: Guest,
    /// The rounds so far, the one under way last with the speeches it has.
    pub rounds: Vec<Round>,
    /// For a check: the citations of the round's speeches, by guest.
    pub cites: Vec<(usize, Vec<Cite>)>,
    /// For the report: the one written before, and how the person asked it to be changed.
    pub report: Option<Report>,
    pub amend: String,
}

/// What `work` reaches outside with.
pub struct Outside<'a> {
    pub fetch: Fetch<'a>,
    /// The web search chosen in settings; none when it is off.
    pub search: Option<websearch::Search<'a>>,
    /// A model, by its profile's id (empty for the conversation's): instructions and a question in, its answer and
    /// the title of the model that gave it out, and whether that model stood in for the one asked for.
    pub ask: &'a dyn Fn(&str, &str, &str) -> Result<(String, String, bool), String>,
}

/// Where the work on a step stands, for whoever shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    Asking,
    Searching(String),
    /// Works or citations looked up so far, of how many.
    Checking(usize, usize),
}

/// What the host's casting brought.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cast {
    pub title: String,
    pub aim: Aim,
    pub searched: Vec<Searched>,
    pub sources: Vec<Source>,
    pub guests: Vec<Guest>,
}

/// What a step came to, by its kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Came {
    Cast(Result<Cast, String>),
    Guest(Result<Guest, String>),
    Speak(Result<Speech, String>),
    Check(Vec<(usize, Vec<Cite>)>),
    Digest(Result<Digest, String>),
    Report(Result<String, String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub came: Came,
    pub spent: Spent,
}

impl Outcome {
    /// Why the step did not come, when that is of the moment (the network, a busy service): it waits and is tried
    /// again (`Roundtable::put_back`) in place of being written down as failed.
    pub fn unreached(&self) -> Option<&str> {
        match &self.came {
            Came::Cast(Err(error)) | Came::Guest(Err(error)) | Came::Speak(Err(error)) | Came::Digest(Err(error)) | Came::Report(Err(error)) => Some(error.as_str()),
            _ => None,
        }.filter(|error| sources::not_now(error))
    }
}

impl Roundtable {
    /// A talk of `plan` not yet begun: the host's casting waits.
    pub fn new(plan: Plan) -> Roundtable {
        let seats = plan.seats.clamp(LEAST_SEATS, MOST_SEATS);
        let rounds = plan.rounds.max(1);
        Roundtable { id: crate::model::new_id("T"), created_at: crate::time::now_iso(), title: one_line(&plan.question), plan: Plan { seats, rounds, ..plan }, steps: vec![Step::default()], ..Default::default() }
    }

    /// The guests at the table, in their order.
    pub fn seated(&self) -> impl Iterator<Item = &Guest> {
        self.guests.iter().filter(|guest| !guest.gone)
    }

    pub fn guest(&self, id: usize) -> Option<&Guest> {
        self.guests.iter().find(|guest| guest.id == id)
    }

    /// A guest by the name a model wrote, or its number.
    fn guest_named(&self, name: &str) -> Option<usize> {
        let name = name.trim().trim_start_matches(['@', '「', '“', '"']).trim_end_matches(['」', '”', '"']);
        self.guests.iter().find(|guest| guest.name == name).or_else(|| self.guests.iter().find(|guest| !name.is_empty() && (guest.name.contains(name) || name.contains(&guest.name)))).map(|guest| guest.id)
    }

    pub fn step(&self, kind: Kind, round: usize, of: usize) -> Option<&Step> {
        self.steps.iter().find(|step| step.kind == kind && step.round == round && step.of == of)
    }

    /// The step a guest is at in the round under way, when it is speaking or waits to.
    pub fn speaking(&self) -> Vec<usize> {
        self.steps.iter().filter(|step| step.kind == Kind::Speak && step.state == State::Working).map(|step| step.of).collect()
    }

    fn settled(&self, at: usize) -> bool {
        matches!(self.steps[at].state, State::Done | State::Failed)
    }

    /// Whether a step can be done now.
    fn ready(&self, at: usize) -> bool {
        let step = &self.steps[at];
        if step.state != State::Waiting { return false }
        // Ranking opens a round only when all of the previous ballots are in.
        if self.ranking() { return step.kind == Kind::Speak }
        let cast = self.steps.first().is_some_and(|first| first.kind == Kind::Cast && first.state == State::Done);
        let of_round = |kind: Kind| (0..self.steps.len()).filter(move |other| self.steps[*other].kind == kind && self.steps[*other].round == step.round);
        match step.kind {
            Kind::Cast => true,
            Kind::Guest => cast,
            // The first round each alone and at once; every later one in turn, each hearing those before it.
            Kind::Speak => cast && self.confirmed && !self.steps.iter().any(|other| other.kind == Kind::Guest && matches!(other.state, State::Waiting | State::Working)) && (step.round <= 1 || of_round(Kind::Speak).filter(|other| *other < at).all(|other| self.settled(other))),
            Kind::Check | Kind::Digest => of_round(Kind::Speak).all(|other| self.settled(other)),
            Kind::Report => (0..self.steps.len()).filter(|other| self.steps[*other].kind != Kind::Report).all(|other| self.settled(other)),
        }
    }

    /// The steps that wait and can be done now.
    pub fn queue(&self) -> Vec<usize> {
        (0..self.steps.len()).filter(|at| self.ready(*at)).collect()
    }

    /// Whether nothing waits that could be done and nothing is being done.
    pub fn done(&self) -> bool {
        self.queue().is_empty() && !self.steps.iter().any(|step| step.state == State::Working)
    }

    /// What the table waits for the person to do, once nothing is being done.
    pub fn awaiting(&self) -> Option<Wait> {
        if self.ranking() { return None }
        let cast = self.steps.first().is_some_and(|first| first.state == State::Done);
        if !cast || self.steps.iter().any(|step| matches!(step.state, State::Waiting | State::Working) && step.kind != Kind::Speak) { return None }
        if !self.confirmed { return (self.seated().count() > 0).then_some(Wait::Cast) }
        if self.closing || self.report.is_some() || !self.done() { return None }
        self.rounds.last().filter(|round| round.digest.is_some()).map(|_| Wait::Next)
    }

    /// The next step to do, marked as being worked on. None when nothing can be done now.
    pub fn next_job(&mut self) -> Option<Job> {
        let at = *self.queue().first()?;
        self.steps[at].state = State::Working;
        self.steps[at].error.clear();
        let step = self.steps[at].clone();
        let guest = match step.kind {
            Kind::Speak | Kind::Guest => self.guest(step.of).cloned().unwrap_or_default(),
            _ => Guest::default(),
        };
        let rounds = match step.kind {
            Kind::Speak if self.ranking() => self.rounds.iter().take(step.round.saturating_sub(1)).cloned().collect(),
            Kind::Speak | Kind::Check | Kind::Digest => self.rounds.iter().take(step.round).cloned().collect(),
            Kind::Report => self.rounds.clone(),
            _ => vec![],
        };
        let cites = match step.kind {
            Kind::Check => self.rounds.get(step.round.saturating_sub(1)).map_or(vec![], |round| round.speeches.iter().map(|speech| (speech.guest, speech.cites.clone())).collect()),
            _ => vec![],
        };
        let (report, amend) = match step.kind {
            Kind::Report => (self.report.clone().filter(|_| !self.amending.is_empty()), self.amending.clone()),
            _ => (None, String::new()),
        };
        Some(Job { step: at, papers: self.papers.clone(), kind: step.kind, round: step.round, of: step.of, plan: self.plan.clone(), title: self.title.clone(), aim: self.aim, sources: self.sources.clone(), guests: self.seated().cloned().collect(), guest, rounds, cites, report, amend })
    }

    /// The steps that did not come.
    pub fn failed(&self) -> Vec<&Step> {
        self.steps.iter().filter(|step| step.state == State::Failed).collect()
    }

    /// Have every step that did not come wait again. A round's speech done again has its round summed up again
    /// when it is the last one, and the report written anew. Whether there was one.
    pub fn retry(&mut self) -> bool {
        let failed: Vec<usize> = (0..self.steps.len()).filter(|at| self.steps[*at].state == State::Failed).collect();
        if failed.is_empty() { return false }
        let last = self.rounds.len();
        let again: Vec<usize> = failed.iter().filter(|at| self.steps[**at].kind == Kind::Speak && self.steps[**at].round == last).map(|_| last).collect();
        for at in failed {
            self.steps[at].state = State::Waiting;
            self.steps[at].error.clear();
        }
        for step in self.steps.iter_mut() {
            let redo = (again.contains(&step.round) && matches!(step.kind, Kind::Check | Kind::Digest)) || (step.kind == Kind::Report && !again.is_empty());
            if redo && step.state == State::Done { step.state = State::Waiting }
        }
        true
    }

    /// A step that did not come for a reason of the moment waits again.
    pub fn put_back(&mut self, at: usize, outcome: Outcome) {
        self.spent.add(outcome.spent);
        if let Some(step) = self.steps.get_mut(at).filter(|step| step.state == State::Working) { step.state = State::Waiting }
    }

    /// A record read back after the program was closed while it worked: what was being done waits again.
    pub fn resumed(mut self) -> Roundtable {
        for step in self.steps.iter_mut().filter(|step| step.state == State::Working) { step.state = State::Waiting }
        self
    }

    /// How many steps there are, and how many of them are through.
    pub fn progress(&self) -> (usize, usize) {
        let total = if self.ranking() { self.guests.len() * self.plan.rounds } else { self.steps.len() };
        (self.steps.iter().filter(|step| matches!(step.state, State::Done | State::Failed)).count(), total)
    }

    /// A guest the person asks for by what they are: the host writes them up from what was found. Only before the
    /// table opens, and not without words.
    pub fn add_guest(&mut self, what: &str) -> Option<usize> {
        let what = one_line(what);
        if what.is_empty() || self.confirmed || self.steps.first().is_none_or(|first| first.state != State::Done) || self.seated().count() >= MOST_SEATS { return None }
        let id = self.guests.iter().map(|guest| guest.id).max().unwrap_or(0) + 1;
        self.guests.push(Guest { id, role: what, own: true, ..Default::default() });
        self.steps.push(Step { kind: Kind::Guest, of: id, ..Default::default() });
        Some(id)
    }

    /// A guest sent away before the table opened, or asked back.
    pub fn send_away(&mut self, id: usize, gone: bool) {
        if self.confirmed { return }
        if let Some(guest) = self.guests.iter_mut().find(|guest| guest.id == id) { guest.gone = gone }
    }

    /// The model a guest speaks with from now on; empty for the conversation's.
    pub fn set_model(&mut self, id: usize, model: &str) {
        if self.ranking() { return }
        if let Some(guest) = self.guests.iter_mut().find(|guest| guest.id == id) { guest.model = model.to_string() }
    }

    /// Models handed round to guests that have none, so that different services speak at the table: `models` in
    /// turn by the guest's place among those asked, an empty one being the conversation's. Only these guests, and
    /// only before the table opens: a model the person chose, or set back to the conversation's, stays.
    pub fn spread(&mut self, ids: &[usize], models: &[String]) {
        if models.len() < 2 || self.confirmed { return }
        for (at, guest) in self.guests.iter_mut().enumerate() {
            if ids.contains(&guest.id) && guest.model.is_empty() { guest.model = models[at % models.len()].clone() }
        }
    }

    /// The table opened: the first round asks the question itself.
    pub fn confirm(&mut self) -> bool {
        if self.awaiting() != Some(Wait::Cast) || self.steps.iter().any(|step| step.kind == Kind::Guest && matches!(step.state, State::Waiting | State::Working)) { return false }
        self.confirmed = true;
        // A guest that did not come (its step failed) does not sit at the table.
        let failed: Vec<usize> = self.steps.iter().filter(|step| step.kind == Kind::Guest && step.state == State::Failed).map(|step| step.of).collect();
        for guest in self.guests.iter_mut().filter(|guest| failed.contains(&guest.id) || guest.name.is_empty()) { guest.gone = true }
        self.steps.retain(|step| !(step.kind == Kind::Guest && step.state == State::Failed));
        let question = self.plan.question.clone();
        self.open_round(&question, Angle::Free, false);
        true
    }

    /// What the person says: handed to the guests of the next round as they wrote it. A round that has not begun
    /// takes it.
    pub fn interject(&mut self, words: &str) -> bool {
        if self.ranking() { return false }
        let words = words.trim().to_string();
        if words.is_empty() || self.report.is_some() { return false }
        let last = self.rounds.len();
        let begun = self.steps.iter().any(|step| step.kind == Kind::Speak && step.round == last && step.state != State::Waiting);
        match self.rounds.last_mut() {
            Some(round) if !begun => round.words.push(words),
            _ => self.words.push(words),
        }
        true
    }

    /// The next round, on what the person chose (else what the host proposed), asked in the way chosen: only while
    /// the table waits for it. `own` is whether the topic is the person's own rather than one the host proposed.
    pub fn next_round(&mut self, topic: &str, angle: Angle, own: bool) -> bool {
        if self.awaiting() != Some(Wait::Next) { return false }
        let proposed = self.rounds.last().and_then(|round| round.digest.as_ref()).and_then(|digest| digest.next.first().cloned()).unwrap_or_default();
        let (topic, own) = if topic.trim().is_empty() { (proposed, false) } else { (topic.trim().to_string(), own) };
        if topic.is_empty() { return false }
        self.open_round(&topic, angle, own);
        true
    }

    /// What the person said that waits for the next round, taken back.
    pub fn unsay(&mut self, at: usize) {
        if at < self.words.len() { self.words.remove(at); }
    }

    /// The kind of report the table works towards, before it is written.
    pub fn set_aim(&mut self, aim: Aim) {
        if self.report.is_none() && !self.closing { self.aim = aim }
    }

    /// The report written anew as the person asks (`words`): only once it is there and nothing is writing it.
    pub fn amend(&mut self, words: &str) -> bool {
        let words = words.trim();
        if words.is_empty() || self.report.is_none() { return false }
        let Some(step) = self.steps.iter_mut().find(|step| step.kind == Kind::Report && matches!(step.state, State::Done | State::Failed)) else { return false };
        (step.state, self.amending) = (State::Waiting, words.to_string());
        step.error.clear();
        if let Some(report) = self.report.as_mut() { report.confirmed = false }
        true
    }

    /// The person calls the report final, or takes that back.
    pub fn confirm_report(&mut self, confirmed: bool) {
        if let Some(report) = self.report.as_mut() { report.confirmed = confirmed }
    }

    /// The guests of a round in the order they speak in it.
    pub fn order(&self, round: usize) -> Vec<usize> {
        let mut order: Vec<usize> = self.steps.iter().filter(|step| step.kind == Kind::Speak && step.round == round).map(|step| step.of).collect();
        // A guest whose step is gone (a record of an earlier build), after them in its place at the table.
        if let Some(said) = self.rounds.get(round.saturating_sub(1)) {
            for speech in &said.speeches { if !order.contains(&speech.guest) { order.push(speech.guest) } }
        }
        order
    }

    /// The person closes the table: the report is written once what is under way is through.
    pub fn conclude(&mut self) -> bool {
        if self.ranking() { return false }
        if self.closing || !self.confirmed || self.rounds.is_empty() { return false }
        self.closing = true;
        if !self.steps.iter().any(|step| step.kind == Kind::Report) { self.steps.push(Step { kind: Kind::Report, ..Default::default() }) }
        true
    }

    /// Have the report written anew, of the other kind or the same.
    pub fn rewrite(&mut self, aim: Aim) -> bool {
        let Some(step) = self.steps.iter_mut().find(|step| step.kind == Kind::Report && matches!(step.state, State::Done | State::Failed)) else { return false };
        (step.state, self.aim) = (State::Waiting, aim);
        step.error.clear();
        self.amending.clear();
        true
    }

    /// A round opened. After the first, where everyone speaks at once, the guests speak in turn, each round starting
    /// one further along the table: nobody always speaks first and is never answered within the round, or always last
    /// and has the last word.
    fn open_round(&mut self, topic: &str, angle: Angle, own: bool) {
        let n = self.rounds.len() + 1;
        let words = std::mem::take(&mut self.words);
        self.rounds.push(Round { n, topic: topic.to_string(), angle, own, words, ..Default::default() });
        let mut seated: Vec<usize> = self.seated().map(|guest| guest.id).collect();
        if !seated.is_empty() {
            let turn = n.saturating_sub(1) % seated.len();
            seated.rotate_left(turn);
        }
        // Before a report that waits: the report is written after them.
        let at = self.steps.iter().position(|step| step.kind == Kind::Report).unwrap_or(self.steps.len());
        let new = seated.into_iter().map(|of| Step { kind: Kind::Speak, round: n, of, ..Default::default() }).chain([Step { kind: Kind::Check, round: n, ..Default::default() }, Step { kind: Kind::Digest, round: n, ..Default::default() }]);
        self.steps.splice(at..at, new);
    }

    /// Put what a step came to into the record.
    pub fn finish(&mut self, at: usize, outcome: Outcome) {
        let Some(step) = self.steps.get(at).cloned() else { return };
        if self.ranking() && step.state != State::Working { return }
        self.spent.add(outcome.spent);
        let failed = match outcome.came {
            Came::Cast(Ok(cast)) => {
                if !cast.title.is_empty() { self.title = cast.title }
                (self.aim, self.searched, self.sources) = (cast.aim, cast.searched, cast.sources);
                // Cast anew after a failure, guests of the person's own stay.
                self.guests.retain(|guest| guest.own);
                let first = self.guests.iter().map(|guest| guest.id).max().unwrap_or(0);
                for (n, guest) in cast.guests.into_iter().enumerate() { self.guests.insert(n, Guest { id: first + n + 1, ..guest }) }
                None
            }
            Came::Guest(Ok(made)) => {
                if let Some(guest) = self.guests.iter_mut().find(|guest| guest.id == step.of) { *guest = Guest { id: guest.id, own: true, gone: guest.gone, model: guest.model.clone(), ..made } }
                None
            }
            Came::Speak(Ok(speech)) if self.ranking() && (speech.stood_in || speech.scores.len() != self.papers.len() || speech.scores.iter().any(|score| !score.valid())) => Some(ranking::INVALID.into()),
            Came::Speak(Ok(speech)) => {
                if let Some(round) = self.rounds.get_mut(step.round.saturating_sub(1)) {
                    round.speeches.retain(|said| said.guest != step.of);
                    round.speeches.push(Speech { guest: step.of, ..speech });
                }
                // In the order they speak in, whoever came first.
                let order = self.order(step.round);
                if let Some(round) = self.rounds.get_mut(step.round.saturating_sub(1)) { round.speeches.sort_by_key(|said| order.iter().position(|id| *id == said.guest)) }
                None
            }
            Came::Check(checked) => {
                if let Some(round) = self.rounds.get_mut(step.round.saturating_sub(1)) {
                    for (guest, cites) in checked {
                        if let Some(speech) = round.speeches.iter_mut().find(|speech| speech.guest == guest) { speech.cites = cites }
                    }
                }
                None
            }
            Came::Digest(Ok(mut digest)) => {
                for crux in digest.cruxes.iter_mut() { for position in crux.positions.iter_mut() { position.round = step.round } }
                if let Some(round) = self.rounds.get_mut(step.round.saturating_sub(1)) { round.digest = Some(digest) }
                // An `Auto` table goes on by itself while it has rounds left; then the report.
                let last = step.round == self.rounds.len();
                if last && self.plan.pace == Pace::Auto && !self.closing {
                    if self.rounds.len() < self.plan.rounds {
                        let topic = self.rounds.last().and_then(|round| round.digest.as_ref()).and_then(|digest| digest.next.first().cloned()).unwrap_or_else(|| self.plan.question.clone());
                        self.steps[at].state = State::Done;
                        self.open_round(&topic, Angle::Free, false);
                        return;
                    }
                    self.steps[at].state = State::Done;
                    self.conclude();
                    return;
                }
                None
            }
            Came::Report(Ok(body)) => {
                self.report = Some(Report { aim: self.aim, body, confirmed: false });
                self.amending.clear();
                None
            }
            Came::Cast(Err(error)) | Came::Guest(Err(error)) | Came::Speak(Err(error)) | Came::Digest(Err(error)) | Came::Report(Err(error)) => Some(error),
        };
        let Some(step) = self.steps.get_mut(at) else { return };
        match failed {
            Some(error) => (step.state, step.error) = (State::Failed, error),
            None => step.state = State::Done,
        }
        if self.ranking() && self.steps.iter().all(|step| step.state == State::Done) { self.advance_ranking() }
    }

    /// The sources and works the report cites, numbered as it cites them: the host's sources a speech cited, the
    /// citations found in Crossref, and the guests' works that were.
    pub fn references(&self) -> Vec<Cite> {
        let mut refs: Vec<Cite> = vec![];
        let mut add = |cite: Cite| {
            let same = |other: &Cite| (!cite.doi.is_empty() && cite.doi.eq_ignore_ascii_case(&other.doi)) || (!cite.url.is_empty() && cite.url == other.url) || (cite.source.is_some() && cite.source == other.source) || (!cite.title.is_empty() && title_key(&cite.title) == title_key(&other.title));
            if !refs.iter().any(same) { refs.push(cite) }
        };
        let cited = self.rounds.iter().flat_map(|round| round.speeches.iter()).flat_map(|speech| speech.cites.iter()).chain(self.seated().flat_map(|guest| guest.works.iter()));
        for cite in cited.filter(|cite| cite.checked == Checked::Verified) {
            let mut cite = cite.clone();
            if let Some(source) = cite.source.and_then(|n| self.sources.get(n.saturating_sub(1))) {
                (cite.title, cite.url, cite.year) = (source.title.clone(), source.url.clone(), source.year.clone());
                if cite.doi.is_empty() { cite.doi = source.doi.clone() }
            }
            if cite.doi.is_empty() { cite.doi = cite.record_doi.clone() }
            add(cite);
        }
        refs
    }

    /// The byline of the report: the guests, each with the model it spoke with.
    pub fn byline(&self, model_of: &dyn Fn(&Guest) -> String) -> Vec<String> {
        self.seated().map(|guest| format!("{}（{}）", guest.name, model_of(guest))).collect()
    }

    /// Citations of the record that were looked up, and of them found.
    pub fn checked(&self) -> (usize, usize) {
        let cites: Vec<&Cite> = self.rounds.iter().flat_map(|round| round.speeches.iter()).flat_map(|speech| speech.cites.iter()).filter(|cite| cite.checked != Checked::Unchecked).collect();
        (cites.iter().filter(|cite| cite.checked == Checked::Verified).count(), cites.len())
    }

    /// The whole record as text, for the conversation or the clipboard.
    pub fn record(&self) -> String {
        if self.ranking() { return self.ranking_record() }
        let name = |id: usize| self.guest(id).map_or_else(|| "？".to_string(), |guest| guest.name.clone());
        let mut out = format!("# 圆桌：{}\n\n问题：{}\n\n## 嘉宾\n", self.title, self.plan.question);
        for guest in self.seated() { out.push_str(&format!("- **{}**（{}）：{}\n", guest.name, guest.role, guest.stance)) }
        let ledger = self.ledger();
        if !ledger.is_empty() {
            out.push_str("\n## 讨论焦点\n");
            for crux in &ledger {
                out.push_str(&format!("- 焦点 {}（{}）：{}", crux.letter, crux.status.label(), crux.question));
                if !crux.resolution.is_empty() { out.push_str(&format!(" 结论：{}", crux.resolution)) }
                out.push('\n');
                for position in crux.standing() { out.push_str(&format!("  - {}：{}\n", if position.guest == YOU { "提问者".to_string() } else { name(position.guest) }, position.text)) }
            }
        }
        for round in &self.rounds {
            out.push_str(&format!("\n## 第 {} 轮：{}\n", round.n, round.topic));
            if round.angle != Angle::Free { out.push_str(&format!("\n方式：{}\n", round.angle.label())) }
            for words in &round.words { out.push_str(&format!("\n> 提问者：{words}\n")) }
            for speech in &round.speeches {
                out.push_str(&format!("\n### {}\n\n{}\n", name(speech.guest), speech.text));
                for cite in &speech.cites { out.push_str(&format!("- 出处（{}）：{}\n", cite.checked.label(), cite_words(cite, &self.sources))) }
            }
            if let Some(digest) = &round.digest {
                out.push_str(&format!("\n**本轮小结**：{}\n", digest.summary));
                for point in &digest.consensus { out.push_str(&format!("- 共识：{point}\n")) }
                for split in &digest.splits { out.push_str(&format!("- 分歧：{}（{}）\n", split.point, split.sides.iter().map(|side| format!("{}：{}", name(side.guest), side.position)).collect::<Vec<_>>().join("；"))) }
                for open in &digest.open { out.push_str(&format!("- 尚未展开：{open}\n")) }
            }
        }
        if let Some(report) = &self.report { out.push_str(&format!("\n## {}\n\n{}\n", report.aim.label(), report.body)) }
        out
    }
}

/// A citation in a line: its title, year, and where it is.
pub fn cite_words(cite: &Cite, sources: &[Source]) -> String {
    if let Some(source) = cite.source.and_then(|n| sources.get(n.saturating_sub(1))) {
        let at = if source.doi.is_empty() { source.url.clone() } else { format!("doi:{}", source.doi) };
        return [source.title.as_str(), source.site.as_str(), source.year.as_str(), at.as_str()].iter().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
    }
    let doi = if cite.doi.is_empty() { cite.record_doi.clone() } else { cite.doi.clone() };
    let at = if doi.is_empty() { cite.url.clone() } else { format!("doi:{doi}") };
    [cite.title.as_str(), cite.year.as_str(), at.as_str()].iter().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clipped(text: &str, most: usize) -> String {
    let text = one_line(text);
    if text.chars().count() <= most { return text }
    format!("{}…", text.chars().take(most).collect::<String>())
}

// ---- the questions

fn language_note(plan: &Plan) -> String {
    format!("所有文字用{}写。", ai::language_name(&plan.language))
}

/// The sources, numbered as the guests cite them.
fn sources_in_words(sources: &[Source]) -> String {
    if sources.is_empty() { return "（检索没有找到资料。）".into() }
    sources.iter().map(|source| {
        let at = if source.doi.is_empty() { source.url.clone() } else { format!("doi:{}", source.doi) };
        let place = [source.site.as_str(), source.year.as_str()].iter().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join("，");
        format!("[S{}] {}（{}）{}\n    {}", source.n, source.title, place, at, clipped(&source.summary, SOURCE_CHARS))
    }).collect::<Vec<_>>().join("\n")
}

fn guest_in_words(guest: &Guest) -> String {
    let works = guest.works.iter().map(|work| format!("《{}》{}", work.title, if work.year.is_empty() { String::new() } else { format!("（{}）", work.year) })).collect::<Vec<_>>().join("、");
    format!("「{}」——{}。立场：{}{}", guest.name, guest.role, guest.stance, if works.is_empty() { String::new() } else { format!("。代表作：{works}") })
}

/// What was said so far: the last two rounds whole, earlier ones by their summing up; within `TRANSCRIPT`.
fn transcript(rounds: &[Round], guests: &[Guest], upto: usize) -> String {
    let name = |id: usize| guests.iter().find(|guest| guest.id == id).map_or_else(|| "一位已离席的嘉宾".to_string(), |guest| guest.name.clone());
    let mut parts: Vec<String> = vec![];
    for round in rounds.iter().take(upto) {
        let whole = round.n + 2 > upto;
        let mut part = format!("【第 {} 轮：{}】\n", round.n, round.topic);
        for words in &round.words { part.push_str(&format!("提问者原话：「{words}」\n")) }
        match (&round.digest, whole) {
            (Some(digest), false) => part.push_str(&format!("主持人小结：{}\n", digest.summary)),
            _ => for speech in &round.speeches { part.push_str(&format!("〔{}〕{}\n", name(speech.guest), speech.text)) },
        }
        parts.push(part);
    }
    // The oldest go first when it is too long.
    while parts.iter().map(|part| part.chars().count()).sum::<usize>() > TRANSCRIPT && parts.len() > 1 { parts.remove(0); }
    parts.join("\n")
}

/// The host's queries for the question.
pub fn cast_queries_prompt(job: &Job, web: bool) -> String {
    let web_line = if web { "3 条给网页搜索（source 写 web，找这个话题下的代表性观点、争论和实践）、" } else { "" };
    format!("讨论的问题：{}\n\n先查资料，找出这个问题下有代表性的研究方向、流派和实务角色。写 {}2 条给文献数据库 Europe PMC（source 写 europepmc，英文关键词，可以用 AND / OR）。再给这场圆桌起一个不超过 20 个字的标题。{}\n输出：{{\"title\": \"…\", \"queries\": [{{\"source\": \"web\", \"query\": \"…\"}}]}}", job.plan.question, web_line, language_note(&job.plan))
}

const GUEST_RULES: &str = "嘉宾不是真实人物，而是一种有代表性的观点、流派或实务角色（如「先看数据派」「临床一线」「机制派」）：不要用真实研究者的姓名做嘉宾的名字，也不要说自己是某位真实的人。名字 2 到 8 个字，像一个外号，一听就知道站在哪边；彼此立场要真有分歧，不要都差不多。代表作只写下面资料里有的（写上它的编号 source），或你确定存在、写得出 DOI 的文献，最多 3 篇；写不出就不写。自我介绍是嘉宾进场时的第一句话，第一人称，一两句，可以俏皮，但要说清它信什么，不超过 50 个字。";

/// The host asks the guests, from what was found.
pub fn cast_prompt(job: &Job, sources: &[Source]) -> String {
    format!("讨论的问题：{}\n\n检索到的资料：\n{}\n\n根据问题和资料，请 {} 位嘉宾。{}\n再判断这场讨论更像探索型（弄清机理、争议、路线，aim 写 insight）还是执行型（方案、设计、决策，aim 写 action）。{}\n输出：{{\"aim\": \"insight\", \"guests\": [{{\"name\": \"…\", \"role\": \"代表谁、什么背景\", \"stance\": \"核心观点，一两句\", \"intro\": \"…\", \"works\": [{{\"source\": 3, \"title\": \"…\", \"year\": \"…\", \"doi\": \"\", \"url\": \"\"}}]}}]}}", job.plan.question, sources_in_words(sources), job.plan.seats, GUEST_RULES, language_note(&job.plan))
}

/// A guest the person asked for by what they are.
pub fn guest_prompt(job: &Job) -> String {
    let there = job.guests.iter().filter(|guest| !guest.name.is_empty()).map(guest_in_words).collect::<Vec<_>>().join("\n");
    format!("讨论的问题：{}\n\n已经在座的嘉宾：\n{}\n\n检索到的资料：\n{}\n\n提问者想再请一位嘉宾，他说：「{}」。照他说的请这一位，立场要和在座的不同。{}{}\n输出：{{\"name\": \"…\", \"role\": \"…\", \"stance\": \"…\", \"intro\": \"…\", \"works\": [{{\"source\": 3, \"title\": \"…\", \"year\": \"…\", \"doi\": \"\", \"url\": \"\"}}]}}", job.plan.question, there, sources_in_words(&job.sources), job.guest.role, GUEST_RULES, language_note(&job.plan))
}

/// Who a guest is, as the model is told to be them.
pub fn persona(guest: &Guest, plan: &Plan) -> String {
    format!("你在一场学术圆桌讨论里做嘉宾「{}」：{}。你的立场：{}\n你代表的是一种观点，不是任何真实的人：不要自称某位真实研究者，也不要替真实作者说他们没写过的话。你只说你真有把握的事，引用文献只用给你的资料编号，或你确定存在、写得出 DOI 的文献；数据和结论不编造。说话要像在桌边当面交锋：直接、具体，不说客套话，不说「我同意上一位」。按要求只输出一个 JSON 对象，不要任何其他文字。{}", guest.name, guest.role, guest.stance, language_note(plan))
}

/// A guest speaks in a round.
pub fn speak_prompt(job: &Job) -> String {
    let round = job.rounds.last().cloned().unwrap_or_default();
    let others = job.guests.iter().filter(|guest| guest.id != job.guest.id).map(guest_in_words).collect::<Vec<_>>().join("\n");
    let before = transcript(&job.rounds[..job.rounds.len().saturating_sub(1)], &job.guests, round.n.saturating_sub(1));
    let name = |id: usize| job.guests.iter().find(|guest| guest.id == id).map_or_else(|| "一位嘉宾".to_string(), |guest| guest.name.clone());
    let now = round.speeches.iter().filter(|speech| speech.guest != job.guest.id).map(|speech| format!("〔{}〕{}", name(speech.guest), speech.text)).collect::<Vec<_>>().join("\n");
    let words = round.words.iter().map(|words| format!("「{words}」")).collect::<Vec<_>>().join("\n");
    let mut prompt = format!("讨论的问题：{}\n\n在座的其他嘉宾：\n{}\n\n资料（引用时写编号）：\n{}\n", job.plan.question, others, sources_in_words(&job.sources));
    if !before.is_empty() { prompt.push_str(&format!("\n前几轮的发言：\n{before}\n")) }
    let focuses = focuses_in_words(&ledger::fold(&job.rounds[..job.rounds.len().saturating_sub(1)]), &job.guests);
    if !focuses.is_empty() { prompt.push_str(&format!("\n主持人整理的讨论焦点：\n{focuses}\n")) }
    prompt.push_str(&format!("\n现在是第 {} 轮，议题：{}\n", round.n, round.topic));
    let angle = round.angle.instruction();
    if !angle.is_empty() && round.n > 1 { prompt.push_str(&format!("{angle}\n")) }
    if !words.is_empty() { prompt.push_str(&format!("提问者在这一轮前说了下面的话，原话转给你，请在发言里正面回应（同意、反对或补充都要说清理由），并在 to_you 里用一句话说你怎么回应他：\n{words}\n")) }
    if !now.is_empty() { prompt.push_str(&format!("这一轮在你之前已经发言的：\n{now}\n")) }
    let answer = if round.n <= 1 { "这是开场：亮出你的立场和最硬的依据，并指出你预计和谁会有分歧。replies 可以空着。" } else { "至少点名回应一位嘉宾的一个具体分歧（写在 replies 里，to 写他的名字），说清你同意什么、不同意什么、凭什么；如果被说服了，就承认并说清改了什么（stance 写 shift）。" };
    prompt.push_str(&format!("\n{answer}\nreplies 里每条的 kind 说你对他做了什么：object（反驳：说他错了、错在哪）、press（追问：要他拿出依据或说清一处）、concede（让步：承认他说得对）、build（补充：顺着他往下说）。发言 150 到 300 字，用 Markdown，可以分段，不要标题。gist 是你这次发言浓缩成的一句话（不超过 30 个字），会显示在你头顶的气泡里，要像你会脱口而出的话。cites 列出你引用的文献：资料里的写 source 编号；不在资料里的写 title、year 和 doi（或 url），之后会去核实，核实不到会标「待核实」。\n输出：{{\"gist\": \"…\", \"text\": \"…\", \"replies\": [{{\"to\": \"…\", \"kind\": \"object\", \"point\": \"…\"}}], \"to_you\": \"\", \"stance\": \"hold\", \"shift\": \"\", \"cites\": [{{\"source\": 2, \"title\": \"\", \"year\": \"\", \"doi\": \"\", \"url\": \"\"}}]}}"));
    prompt
}

/// The focuses as a guest or the host is told them: each by its id, where it stands and where each guest stands on it.
fn focuses_in_words(ledger: &[Crux], guests: &[Guest]) -> String {
    let name = |id: usize| if id == YOU { "提问者".to_string() } else { guests.iter().find(|guest| guest.id == id).map_or_else(|| "一位已离席的嘉宾".to_string(), |guest| guest.name.clone()) };
    ledger.iter().filter(|crux| crux.status != Status::Dropped).map(|crux| {
        let mut line = format!("- [{}] 焦点 {}：{}（{}", crux.id, crux.letter, crux.question, crux.status.label());
        if let Some(axis) = &crux.axis { line.push_str(&format!("；两端：0＝{}，100＝{}", axis.left, axis.right)) }
        line.push('）');
        if !crux.resolution.is_empty() { line.push_str(&format!("结论：{}", crux.resolution)) }
        let standing: Vec<String> = crux.standing().iter().map(|position| format!("{}{}：{}", name(position.guest), position.at.map_or(String::new(), |at| format!("（{at}）")), position.text)).collect();
        if !standing.is_empty() { line.push_str(&format!("\n    各方：{}", standing.join("；"))) }
        line
    }).collect::<Vec<_>>().join("\n")
}

/// The host sums a round up.
pub fn digest_prompt(job: &Job) -> String {
    let round = job.rounds.last().cloned().unwrap_or_default();
    let names = job.guests.iter().map(|guest| format!("「{}」", guest.name)).collect::<Vec<_>>().join("、");
    let next = match job.aim {
        Aim::Insight => "下一轮最值得追问的 3 个问题（第一个是你最推荐的）：可以逼问一个分歧的根据、请人举反例、或检验一个假设。",
        Aim::Action => "下一轮最值得讨论的 3 个问题（第一个是你最推荐的）：可以是执行中的一步、一个风险、或一条验收标准。",
    };
    let before = ledger::fold(&job.rounds[..job.rounds.len().saturating_sub(1)]);
    let focuses = if before.is_empty() { "（还没有。这一轮整理出最初的焦点。）".to_string() } else { focuses_in_words(&before, &job.guests) };
    format!("讨论的问题：{}\n嘉宾：{}\n\n讨论到现在：\n{}\n\n到上一轮为止的讨论焦点（方括号里是 id）：\n{}\n\n请整理第 {} 轮（议题：{}）。\nsummary 用两三句话说这一轮推进了什么。\ncruxes 是讨论焦点的变化：焦点是一个具体的、能分出高下的分歧问题（如「主峰位置能读出染色质状态吗？」），不是笼统的话题。只写这一轮新出现的焦点，和这一轮有变化的旧焦点；旧焦点沿用它的 id，不要换个说法另起一个；新焦点的 id 用两三个英文词加连字符（如 scale-vs-position）。status：open（仍在争）、converging（渐趋一致）、settled（已达成共识，resolution 写结论）、dropped（并入别的焦点，或不值得再谈）。同时仍在争（open 和 converging）的焦点不超过 4 个：多了就把已经谈透的标 settled，或把重复的标 dropped。raisedBy 写最先提出它的嘉宾名字，由提问者的话引出的写「你」，你自己归纳出来的写「主持人」。settleBy 写用什么证据、数据或实验能分出高下。分歧确实是两头的（更像 A 还是更像 B），写 axis 的 left 和 right（各不超过 12 个字），positions 里的 at 是 0（完全站 left）到 100（完全站 right）；分歧不是两头的，就不写 axis 和 at。positions 只写这一轮表态或改了立场的人：guest 写嘉宾名字（提问者写「你」），text 一句话（不超过 40 个字），move 是 new（第一次表态）、held（坚持）、shifted（调整）、conceded（让步）。\neffects 标出每位嘉宾这一轮的发言对哪个焦点起了什么作用：crux 写焦点 id，kind 是 raise（提出）、deepen（深化）、oppose（质疑）、concede（采纳对方）、settle（促成共识）、support（补充依据）。\nmoves 写每位嘉宾这一轮是坚持原看法（holds 为 true）还是调整了（false），note 一句话说为什么。open 列出提到了但还没展开的问题。next 是{}{}\n输出：{{\"summary\": \"…\", \"cruxes\": [{{\"id\": \"scale-vs-position\", \"question\": \"…\", \"status\": \"open\", \"raisedBy\": \"…\", \"axis\": {{\"left\": \"…\", \"right\": \"…\"}}, \"settleBy\": \"…\", \"resolution\": \"\", \"positions\": [{{\"guest\": \"…\", \"at\": 20, \"text\": \"…\", \"move\": \"new\"}}]}}], \"effects\": [{{\"guest\": \"…\", \"crux\": \"scale-vs-position\", \"kind\": \"oppose\"}}], \"moves\": [{{\"guest\": \"…\", \"holds\": true, \"note\": \"…\"}}], \"open\": [\"…\"], \"next\": [\"…\"]}}", job.plan.question, names, transcript(&job.rounds, &job.guests, round.n), focuses, round.n, round.topic, next, language_note(&job.plan))
}

/// The host writes the report.
pub fn report_prompt(job: &Job, refs: &[Cite]) -> String {
    let guests = job.guests.iter().map(guest_in_words).collect::<Vec<_>>().join("\n");
    let mut said = String::new();
    for round in &job.rounds {
        said.push_str(&format!("\n【第 {} 轮：{}】\n", round.n, round.topic));
        for words in &round.words { said.push_str(&format!("提问者原话：「{words}」\n")) }
        for speech in &round.speeches {
            let name = job.guests.iter().find(|guest| guest.id == speech.guest).map_or("？", |guest| guest.name.as_str());
            said.push_str(&format!("[R{}·{}] {}\n", round.n, name, speech.text));
        }
        if let Some(digest) = &round.digest { said.push_str(&format!("主持人小结：{}\n", digest.summary)) }
    }
    // Each reference with the S-number the speeches cite it by, so the writer can turn one into the other.
    let refs = if refs.is_empty() { "（没有核实到的文献：报告里不要写文献编号。）".to_string() } else { refs.iter().enumerate().map(|(n, cite)| format!("[{}]{} {}", n + 1, cite.source.map_or(String::new(), |s| format!("（发言里的 S{s}）")), cite_words(cite, &job.sources))).collect::<Vec<_>>().join("\n") };
    let sections = match job.aim {
        Aim::Insight => "## 总体判断\n## 已有共识\n## 核心分歧（每个分歧：各方立场、分歧的原因与背后的假设）\n## 用什么证据或实验能检验这些分歧\n## 尚未展开的问题",
        Aim::Action => "## 建议\n## 执行步骤\n## 潜在风险与局限\n## 适用前提与中止条件\n## 已有共识\n## 仍需权衡的分歧\n## 后续验证方法",
    };
    let ledger = ledger::fold(&job.rounds);
    let focuses = if ledger.is_empty() { String::new() } else { format!("\n\n主持人整理的讨论焦点（写报告时可以用「焦点 A」这样指称）：\n{}", focuses_in_words(&ledger, &job.guests)) };
    let mut prompt = format!("讨论的问题：{}\n\n嘉宾：\n{}\n\n讨论记录：{}{}\n\n已核实的文献（引用时写 [编号]；发言里的 [S3] 若对应下面某一条，就写成那一条的编号，没有对应的不引用）：\n{}\n\n把这场讨论写成一篇{}，按下面几节写，每节都要有实在内容：\n{}\n「核心分歧」或「仍需权衡的分歧」里放一张多维对比表（Markdown 表格：行是比较的维度，列是嘉宾）。每条结论后面用 [R2·名字] 标出依据的发言，引用文献用上面的 [编号]；待核实的文献不要写进报告。每节的要点尽量写成列表，一条一个判断。不要写标题、作者和参考文献表，这些会另外加上。{}", job.plan.question, guests, said, focuses, refs, job.aim.label(), sections, language_note(&job.plan));
    if let Some(report) = job.report.as_ref().filter(|_| !job.amend.trim().is_empty()) {
        prompt.push_str(&format!("\n\n这篇报告已经写过一版：\n<<<\n{}\n>>>\n提问者要求这样修改：「{}」\n只按他的要求改，其余部分尽量保持原样；改完输出整篇报告。", report.body, job.amend.trim()));
    }
    prompt
}

// ---- reading the answers

fn strings(item: &Value, name: &str, most: usize) -> Vec<String> {
    item[name].as_array().into_iter().flatten().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).take(most).collect()
}

fn number(value: &Value) -> Option<usize> {
    value.as_u64().map(|n| n as usize).or_else(|| value.as_str().and_then(|s| s.trim().trim_start_matches(['S', 's']).parse().ok()))
}

fn cites_of(item: &Value, name: &str, sources: &[Source], most: usize) -> Vec<Cite> {
    item[name].as_array().into_iter().flatten().filter_map(|cite| {
        let source = number(&cite["source"]).filter(|n| *n >= 1 && *n <= sources.len());
        let cite = Cite { source, title: text(cite, "title"), year: cite["year"].as_u64().map(|year| year.to_string()).unwrap_or_else(|| text(cite, "year")), doi: crate::model::normalize_doi(&text(cite, "doi")), url: text(cite, "url"), ..Default::default() };
        (cite.source.is_some() || !cite.title.is_empty() || !cite.doi.is_empty()).then_some(cite)
    }).take(most).collect()
}

fn guest_of(item: &Value, sources: &[Source]) -> Option<Guest> {
    let guest = Guest { name: clipped(&text(item, "name"), 16), role: text(item, "role"), stance: text(item, "stance"), intro: clipped(&text(item, "intro"), INTRO), works: cites_of(item, "works", sources, MOST_WORKS), ..Default::default() };
    (!guest.name.is_empty() && !guest.stance.is_empty()).then_some(guest)
}

/// The host's queries: of the web when it may be searched, else of the databases alone.
pub fn read_queries(reply: &str, web: bool, kinds: &[String]) -> Result<(String, Vec<(String, String)>), String> {
    let reply = object(reply)?;
    let queries: Vec<(String, String)> = reply["queries"].as_array().into_iter().flatten().map(|query| (text(query, "source").to_lowercase(), text(query, "query"))).filter(|(source, query)| !query.is_empty() && ((source == "web" && web) || kinds.contains(source))).take(6).collect();
    if queries.is_empty() { return Err("模型没有给出检索式。".into()) }
    Ok((clipped(&text(&reply, "title"), 30), queries))
}

pub fn read_cast(reply: &str, sources: &[Source], seats: usize) -> Result<(Aim, Vec<Guest>), String> {
    let reply = object(reply)?;
    let mut guests: Vec<Guest> = vec![];
    for guest in reply["guests"].as_array().into_iter().flatten().filter_map(|item| guest_of(item, sources)) {
        if !guests.iter().any(|other| other.name == guest.name) { guests.push(guest) }
    }
    guests.truncate(seats.max(LEAST_SEATS));
    if guests.len() < LEAST_SEATS { return Err("模型没有请到足够的嘉宾。".into()) }
    let aim = if text(&reply, "aim").eq_ignore_ascii_case("action") { Aim::Action } else { Aim::Insight };
    Ok((aim, guests))
}

pub fn read_guest(reply: &str, sources: &[Source]) -> Result<Guest, String> {
    guest_of(&object(reply)?, sources).ok_or_else(|| "模型没有写出这位嘉宾。".into())
}

pub fn read_speech(reply: &str, sources: &[Source]) -> Result<Speech, String> {
    let reply = object(reply)?;
    let text_of = text(&reply, "text");
    if text_of.is_empty() { return Err("嘉宾没有说出话来。".into()) }
    let gist = text(&reply, "gist");
    let gist = if gist.is_empty() { clipped(&text_of, GIST) } else { clipped(&gist, GIST) };
    let replies = reply["replies"].as_array().into_iter().flatten().map(|item| Reply { to: text(item, "to"), point: text(item, "point"), kind: Retort::read(&text(item, "kind")) }).filter(|reply| !reply.to.is_empty() && !reply.point.is_empty()).take(4).collect();
    let stance = match text(&reply, "stance").to_lowercase().as_str() {
        "shift" | "shifts" | "change" => Stance::Shifts,
        _ => Stance::Holds,
    };
    Ok(Speech { gist, text: text_of, replies, stance, shift: text(&reply, "shift"), cites: cites_of(&reply, "cites", sources, MOST_CITES), to_you: text(&reply, "to_you"), ..Default::default() })
}

/// The person, as a model names them where a guest's name could stand.
fn is_you(name: &str) -> bool {
    matches!(name.trim().trim_matches(['「', '」', '"', '“', '”']).to_lowercase().as_str(), "你" | "提问者" | "用户" | "you" | "user" | "the person" | "asker")
}

/// The focuses a summing up names: each with its guests named as the table knows them (the person as `YOU`), at
/// most `MOST_CRUXES`.
fn cruxes_of(reply: &Value, table: &Roundtable) -> Vec<CruxPatch> {
    const MOST_CRUXES: usize = 8;
    let status = |word: &str| match word.trim().to_lowercase().as_str() {
        "converging" => Status::Converging,
        "settled" | "agreed" | "resolved" => Status::Settled,
        "dropped" | "merged" => Status::Dropped,
        _ => Status::Open,
    };
    let took = |word: &str| match word.trim().to_lowercase().as_str() {
        "held" | "hold" => Took::Held,
        "shifted" | "shift" => Took::Shifted,
        "conceded" | "concede" => Took::Conceded,
        _ => Took::New,
    };
    reply["cruxes"].as_array().into_iter().flatten().filter_map(|item| {
        let raiser = text(item, "raisedBy");
        let raised_by = if is_you(&raiser) { Raiser::You } else { table.guest_named(&raiser).map_or(Raiser::Host, Raiser::Guest) };
        let axis = Some(Axis { left: clipped(&text(&item["axis"], "left"), 16), right: clipped(&text(&item["axis"], "right"), 16) }).filter(|axis| !axis.left.is_empty() && !axis.right.is_empty());
        let positions = item["positions"].as_array().into_iter().flatten().filter_map(|position| {
            let who = text(position, "guest");
            let guest = if is_you(&who) { YOU } else { table.guest_named(&who)? };
            let at = number(&position["at"]).map(|at| at.min(100) as u8).filter(|_| axis.is_some());
            Some(Position { guest, round: 0, at, text: clipped(&text(position, "text"), 80), took: took(&text(position, "move")) })
        }).collect();
        let patch = CruxPatch { id: text(item, "id"), question: text(item, "question"), status: status(&text(item, "status")), raised_by, axis, settle_by: text(item, "settleBy"), resolution: text(item, "resolution"), positions };
        (!patch.id.is_empty() || !patch.question.is_empty()).then_some(patch)
    }).take(MOST_CRUXES).collect()
}

fn effects_of(reply: &Value, table: &Roundtable) -> Vec<Effect> {
    reply["effects"].as_array().into_iter().flatten().filter_map(|item| {
        let kind = match text(item, "kind").to_lowercase().as_str() {
            "deepen" | "push" => Push::Deepen,
            "oppose" => Push::Oppose,
            "concede" => Push::Concede,
            "settle" => Push::Settle,
            "support" | "premise" => Push::Support,
            _ => Push::Raise,
        };
        let crux = text(item, "crux");
        Some(Effect { guest: table.guest_named(&text(item, "guest"))?, crux: crux.trim_start_matches("crux:").to_string(), kind }).filter(|effect| !effect.crux.is_empty())
    }).take(16).collect()
}

/// The host's summing up, its guests named as the table knows them.
pub fn read_digest(reply: &str, guests: &[Guest]) -> Result<Digest, String> {
    let reply = object(reply)?;
    let table = Roundtable { guests: guests.to_vec(), ..Default::default() };
    let summary = text(&reply, "summary");
    if summary.is_empty() { return Err("主持人没有写出小结。".into()) }
    let splits = reply["splits"].as_array().into_iter().flatten().map(|split| Split { point: text(split, "point"), sides: split["sides"].as_array().into_iter().flatten().filter_map(|side| Some(Side { guest: table.guest_named(&text(side, "guest"))?, position: text(side, "position") })).collect() }).filter(|split| !split.point.is_empty()).take(5).collect();
    let mut moves: Vec<Move> = vec![];
    for item in reply["moves"].as_array().into_iter().flatten() {
        let Some(guest) = table.guest_named(&text(item, "guest")) else { continue };
        if !moves.iter().any(|other| other.guest == guest) { moves.push(Move { guest, holds: item["holds"].as_bool().unwrap_or(true), note: text(item, "note") }) }
    }
    Ok(Digest { summary, consensus: strings(&reply, "consensus", 6), splits, cruxes: cruxes_of(&reply, &table), effects: effects_of(&reply, &table), moves, open: strings(&reply, "open", 5), next: strings(&reply, "next", 3) })
}

/// The report as written: Markdown, without a title of its own over it.
pub fn read_report(reply: &str) -> Result<String, String> {
    let body = reply.trim().trim_start_matches("```markdown").trim_start_matches("```").trim_end_matches("```").trim();
    // A title the model put over it all the same.
    let body = match body.strip_prefix("# ") {
        Some(rest) => rest.split_once('\n').map_or("", |(_, rest)| rest).trim(),
        None => body,
    };
    if body.chars().count() < 80 { return Err("主持人没有写出报告。".into()) }
    Ok(body.to_string())
}

// ---- doing a step

/// Look up what a work or a citation says it is: a source of the searches stands; a DOI or a title is asked of Crossref.
fn check(cite: &Cite, sources: &[Source], fetch: Fetch) -> Result<Cite, String> {
    let mut cite = cite.clone();
    if cite.source.is_some_and(|n| n >= 1 && n <= sources.len()) {
        cite.checked = Checked::Verified;
        return Ok(cite);
    }
    if cite.title.is_empty() && cite.doi.is_empty() {
        cite.checked = Checked::Unverified;
        return Ok(cite);
    }
    // As a reference list would have it: the DOI is asked by first, the title after.
    let entry = if cite.doi.is_empty() { format!("{}. {}", cite.title, cite.year) } else { format!("{}. {}. https://doi.org/{}", cite.title, cite.year, cite.doi) };
    match reflist::known(&entry, fetch) {
        Ok(Some(record)) => {
            cite.checked = Checked::Verified;
            cite.record = record_line(&record);
            cite.record_doi = record.doi.clone();
            if cite.title.is_empty() { cite.title = record.title.clone() }
            if cite.year.is_empty() { cite.year = record.year.map(|year| year.to_string()).unwrap_or_default() }
        }
        Ok(None) => cite.checked = Checked::Unverified,
        Err(error) => return Err(error),
    }
    Ok(cite)
}

fn record_line(record: &Paper) -> String {
    let first = author_names(&record.authors).into_iter().next().map(|(family, _)| family).unwrap_or_default();
    [first, record.title.clone(), record.journal.clone(), record.year.map(|year| year.to_string()).unwrap_or_default()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Look up every work of the guests, `MOST_WORKS` each. What the network kept from being asked stays unchecked.
fn check_works(guests: &mut [Guest], sources: &[Source], fetch: Fetch, report: &dyn Fn(Progress)) {
    let total: usize = guests.iter().map(|guest| guest.works.len()).sum();
    let mut done = 0;
    for guest in guests.iter_mut() {
        for work in guest.works.iter_mut() {
            report(Progress::Checking(done, total));
            done += 1;
            if let Ok(checked) = check(work, sources, fetch) { *work = checked }
        }
    }
}

/// Search: the web through `search`, a database by its own ranking. What each came to, and what was found.
fn searched(queries: &[(String, String)], outside: &Outside, report: &dyn Fn(Progress)) -> (Vec<Searched>, Vec<Source>) {
    let (mut ran, mut found): (Vec<Searched>, Vec<Source>) = (vec![], vec![]);
    let keep = |source: Source, found: &mut Vec<Source>| {
        let same = |other: &Source| (!source.url.is_empty() && source.url == other.url) || (!source.doi.is_empty() && source.doi.eq_ignore_ascii_case(&other.doi)) || title_key(&source.title) == title_key(&other.title);
        if found.len() < MOST_SOURCES && !source.title.is_empty() && !found.iter().any(same) { found.push(Source { n: found.len() + 1, ..source }) }
    };
    for (from, query) in queries {
        report(Progress::Searching(query.clone()));
        if from == "web" {
            let Some(search) = outside.search else { continue };
            match search("", &websearch::Query { query: query.chars().take(120).collect(), count: WEB_HITS, content: false }) {
                Ok(hits) => {
                    ran.push(Searched { source: "web".into(), query: query.clone(), total: None, got: hits.hits.len(), error: String::new() });
                    for hit in hits.hits { keep(Source { title: hit.title, url: hit.url, site: hit.site, year: hit.date.chars().take(4).collect(), summary: hit.summary, from: "web".into(), ..Default::default() }, &mut found) }
                }
                Err(error) => ran.push(Searched { source: "web".into(), query: query.clone(), error, ..Default::default() }),
            }
            continue;
        }
        match sources::search_ranked(from, query, PAPER_HITS, outside.fetch) {
            Ok(hits) => {
                ran.push(Searched { source: from.clone(), query: query.clone(), total: hits.total, got: hits.papers.len(), error: hits.stopped.unwrap_or_default() });
                for paper in hits.papers {
                    let url = if paper.doi.is_empty() { paper.url.clone() } else { format!("https://doi.org/{}", paper.doi) };
                    keep(Source { title: paper.title.clone(), url, doi: paper.doi.clone(), site: paper.journal.clone(), year: paper.year.map(|year| year.to_string()).unwrap_or_default(), summary: paper.abstract_text.clone(), from: from.clone(), ..Default::default() }, &mut found);
                }
            }
            Err(error) => ran.push(Searched { source: from.clone(), query: query.clone(), error, ..Default::default() }),
        }
    }
    (ran, found)
}

/// Do one step. Its result goes back to the record by `Roundtable::finish`.
pub fn work(job: &Job, outside: &Outside, report: &dyn Fn(Progress)) -> Outcome {
    let spent = Cell::new(Spent::default());
    let asked = |model: &str, system: &str, prompt: &str| -> Result<(String, String, bool), String> {
        let answer = (outside.ask)(model, system, prompt);
        let mut now = spent.get();
        now.add(Spent { requests: 1, sent: system.chars().count() + prompt.chars().count(), received: answer.as_ref().map_or(0, |answer| answer.0.chars().count()) });
        spent.set(now);
        answer
    };
    let host = |prompt: &str| asked("", HOST, prompt).map(|answer| answer.0);
    let came = match job.kind {
        Kind::Cast => {
            report(Progress::Asking);
            let web = outside.search.is_some();
            let prompt = cast_queries_prompt(job, web);
            Came::Cast(twice(|| host(&prompt), |reply| read_queries(reply, web, &job.plan.sources)).and_then(|(title, queries)| {
                let (ran, found) = searched(&queries, outside, report);
                // Nothing ran and the network is why: of the moment, tried again.
                if found.is_empty() && !ran.is_empty() && ran.iter().all(|query| !query.error.is_empty()) { return Err(ran[0].error.clone()) }
                report(Progress::Asking);
                let prompt = cast_prompt(job, &found);
                let (aim, mut guests) = twice(|| host(&prompt), |reply| read_cast(reply, &found, job.plan.seats))?;
                check_works(&mut guests, &found, outside.fetch, report);
                Ok(Cast { title, aim, searched: ran, sources: found, guests })
            }))
        }
        Kind::Guest => {
            report(Progress::Asking);
            let prompt = guest_prompt(job);
            Came::Guest(twice(|| host(&prompt), |reply| read_guest(reply, &job.sources)).map(|guest| {
                let mut guests = vec![guest];
                check_works(&mut guests, &job.sources, outside.fetch, report);
                guests.remove(0)
            }))
        }
        Kind::Speak if !job.papers.is_empty() => {
            report(Progress::Asking);
            let prompt = ranking::prompt(job);
            let ask = || asked(&job.guest.model, ranking::SYSTEM, &prompt).and_then(|(answer, _, stood_in)| {
                if stood_in { Err(ranking::INVALID.into()) } else { Ok(answer) }
            });
            Came::Speak(twice(ask, |reply| ranking::ballot(job, reply)))
        }
        Kind::Speak => {
            report(Progress::Asking);
            let (system, prompt) = (persona(&job.guest, &job.plan), speak_prompt(job));
            let by = Cell::new((String::new(), false));
            let ask = || asked(&job.guest.model, &system, &prompt).map(|(answer, model, stood_in)| {
                by.set((model, stood_in));
                answer
            });
            Came::Speak(twice(ask, |reply| read_speech(reply, &job.sources)).map(|speech| {
                let (by, stood_in) = by.take();
                Speech { guest: job.guest.id, by, stood_in, ..speech }
            }))
        }
        Kind::Check => {
            let total: usize = job.cites.iter().map(|(_, cites)| cites.len()).sum();
            let mut done = 0;
            let checked = job.cites.iter().map(|(guest, cites)| {
                let cites = cites.iter().map(|cite| {
                    report(Progress::Checking(done, total));
                    done += 1;
                    if cite.checked != Checked::Unchecked { return cite.clone() }
                    // The network kept it from being asked: unchecked, and said so.
                    check(cite, &job.sources, outside.fetch).unwrap_or_else(|_| cite.clone())
                }).collect();
                (*guest, cites)
            }).collect();
            Came::Check(checked)
        }
        Kind::Digest => {
            report(Progress::Asking);
            let prompt = digest_prompt(job);
            Came::Digest(twice(|| host(&prompt), |reply| read_digest(reply, &job.guests)))
        }
        Kind::Report => {
            report(Progress::Asking);
            let table = Roundtable { rounds: job.rounds.clone(), guests: job.guests.clone(), sources: job.sources.clone(), ..Default::default() };
            let prompt = report_prompt(job, &table.references());
            Came::Report(twice(|| asked("", WRITER, &prompt).map(|answer| answer.0), read_report))
        }
    };
    Outcome { came, spent: spent.get() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn cast_reply(n: usize) -> String {
        let guests: Vec<String> = (1..=n).map(|i| format!(r#"{{"name": "派别{i}", "role": "角色{i}", "stance": "立场{i}", "intro": "我是派别{i}，我信数据。", "works": [{{"source": 1, "title": ""}}, {{"title": "A made-up work", "year": "2020"}}]}}"#)).collect();
        format!(r#"好的：{{"aim": "insight", "guests": [{}]}}"#, guests.join(","))
    }

    fn speech_reply(to: &str) -> String {
        format!(r#"{{"gist": "没有对照组就别说话", "text": "我认为批次效应被高估了。", "replies": [{{"to": "{to}", "kind": "object", "point": "你的基准不公平"}}], "stance": "hold", "cites": [{{"source": 1}}, {{"title": "Nowhere to be found", "year": "2019"}}]}}"#)
    }

    fn digest_reply() -> String {
        r#"{"summary": "两派在基准上争执。", "consensus": ["要有对照"], "splits": [{"point": "基准是否公平", "sides": [{"guest": "派别1", "position": "不公平"}, {"guest": "「派别2」", "position": "公平"}]}], "cruxes": [{"id": "peak", "question": "基准是否公平？", "status": "open", "raisedBy": "你", "axis": {"left": "不公平", "right": "公平"}, "settleBy": "换一组基准再比", "positions": [{"guest": "派别1", "at": 20, "text": "不公平", "move": "new"}, {"guest": "你", "text": "我看不公平"}, {"guest": "没这个人", "text": "?"}]}], "effects": [{"guest": "派别1", "crux": "peak", "kind": "oppose"}], "moves": [{"guest": "派别1", "holds": true, "note": "坚持"}, {"guest": "派别2", "holds": false, "note": "让步"}], "open": ["成本"], "next": ["基准怎样才算公平？", "举个反例"]}"#.into()
    }

    /// A model that answers each question by what it asks, and remembers what it was asked.
    fn model(asked: &RefCell<Vec<(String, String)>>) -> impl Fn(&str, &str, &str) -> Result<(String, String, bool), String> + '_ {
        move |model: &str, system: &str, prompt: &str| {
            asked.borrow_mut().push((model.to_string(), prompt.to_string()));
            let answer = if prompt.contains("\"queries\"") {
                r#"{"title": "批次效应之争", "queries": [{"source": "web", "query": "batch effect debate"}, {"source": "europepmc", "query": "batch effect"}, {"source": "pubmed", "query": "not offered"}]}"#.to_string()
            } else if prompt.contains("\"guests\"") {
                cast_reply(3)
            } else if prompt.contains("想再请一位嘉宾") {
                r#"{"name": "临床一线", "role": "临床医生", "stance": "能不能用最重要", "intro": "我只关心病人。", "works": []}"#.to_string()
            } else if system.contains("做嘉宾") {
                speech_reply("派别2")
            } else if prompt.contains("\"moves\"") {
                digest_reply()
            } else {
                "## 总体判断\n\n两派各有道理 [R1·派别1]，基准需要重做 [1]。这一段要写得足够长，才算一份报告；再多写一些字，让它超过八十个字符。\n\n## 已有共识\n\n要有对照组，这一点大家都同意 [R1·派别2]。".to_string()
            };
            Ok((answer, format!("model:{model}"), false))
        }
    }

    fn fetch(url: &str) -> Result<String, String> {
        if url.contains("europepmc") { return Ok(r#"{"hitCount": 1, "resultList": {"result": [{"title": "Batch effects in single-cell data", "doi": "10.1/batch", "pubYear": "2021", "journalTitle": "Nat Methods", "abstractText": "We compare."}]}}"#.into()) }
        // Crossref knows nothing.
        Ok(r#"{"message": {"items": []}}"#.into())
    }

    fn search(_: &str, query: &websearch::Query) -> Result<websearch::Found, String> {
        Ok(websearch::Found { engine: &websearch::ENGINES[0], hits: vec![websearch::Hit { title: format!("A page on {}", query.query), url: "https://example.org/a".into(), summary: "Some say.".into(), ..Default::default() }] })
    }

    fn run_all(table: &mut Roundtable, outside: &Outside) {
        while let Some(job) = table.next_job() {
            let outcome = work(&job, outside, &|_| {});
            table.finish(job.step, outcome);
        }
    }

    #[test]
    fn the_host_casts_guests_from_what_it_found_and_waits_for_the_person() {
        let asked = RefCell::new(vec![]);
        let ask = model(&asked);
        let outside = Outside { fetch: &fetch, search: Some(&search), ask: &ask };
        let mut table = Roundtable::new(Plan { question: "批次效应是不是被高估了？".into(), seats: 3, ..Default::default() });
        run_all(&mut table, &outside);
        assert_eq!(table.title, "批次效应之争");
        // The web page and the database's record, a query of a database not offered left out.
        assert_eq!(table.sources.iter().map(|source| (source.n, source.from.as_str())).collect::<Vec<_>>(), vec![(1, "web"), (2, "europepmc")]);
        assert_eq!(table.searched.len(), 2);
        assert_eq!(table.seated().map(|guest| guest.name.as_str()).collect::<Vec<_>>(), vec!["派别1", "派别2", "派别3"]);
        // A work that is a source stands; one Crossref does not know waits to be verified.
        assert_eq!(table.guests[0].works.iter().map(|work| work.checked).collect::<Vec<_>>(), vec![Checked::Verified, Checked::Unverified]);
        assert_eq!(table.awaiting(), Some(Wait::Cast));
        assert!(table.rounds.is_empty() && table.queue().is_empty());
    }

    #[test]
    fn a_paused_table_talks_a_round_sums_it_up_and_waits_for_the_next() {
        let asked = RefCell::new(vec![]);
        let ask = model(&asked);
        let outside = Outside { fetch: &fetch, search: Some(&search), ask: &ask };
        let mut table = Roundtable::new(Plan { question: "批次效应是不是被高估了？".into(), seats: 3, ..Default::default() });
        run_all(&mut table, &outside);
        // A guest of the person's own, another sent away, a model chosen for one.
        let own = table.add_guest("一位临床医生").unwrap();
        table.send_away(3, true);
        table.set_model(1, "m2");
        assert!(!table.confirm(), "not while the new guest is on its way");
        run_all(&mut table, &outside);
        assert_eq!(table.guest(own).map(|guest| guest.name.as_str()), Some("临床一线"));
        table.interject("别忘了成本");
        assert!(table.confirm());
        assert_eq!(table.rounds[0].topic, "批次效应是不是被高估了？");
        // The first round each alone and at once: every guest can speak now.
        assert_eq!(table.queue().len(), 3);
        run_all(&mut table, &outside);
        let round = &table.rounds[0];
        assert_eq!(round.speeches.iter().map(|speech| speech.guest).collect::<Vec<_>>(), vec![1, 2, own]);
        assert_eq!(round.speeches[0].by, "model:m2");
        // What the person said before the table opened went to every guest, as they wrote it.
        assert!(round.words == ["别忘了成本"]);
        assert!(asked.borrow().iter().filter(|(_, prompt)| prompt.contains("现在是第 1 轮")).all(|(_, prompt)| prompt.contains("「别忘了成本」")));
        // A source of the searches stands, a title nobody knows waits.
        assert_eq!(round.speeches[0].cites.iter().map(|cite| cite.checked).collect::<Vec<_>>(), vec![Checked::Verified, Checked::Unverified]);
        let digest = round.digest.as_ref().unwrap();
        assert_eq!(digest.splits[0].sides.iter().map(|side| side.guest).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(digest.moves.iter().map(|m| (m.guest, m.holds)).collect::<Vec<_>>(), vec![(1, true), (2, false)]);
        assert_eq!(table.awaiting(), Some(Wait::Next));
        // The next round asks what the host proposed, in turn.
        assert!(table.next_round("", Angle::Free, false));
        assert_eq!(table.rounds[1].topic, "基准怎样才算公平？");
        assert_eq!(table.queue().len(), 1, "one guest at a time after the first round");
        let job = table.next_job().unwrap();
        assert!(speak_prompt(&job).contains("至少点名回应"));
        let outcome = work(&job, &outside, &|_| {});
        table.finish(job.step, outcome);
        let job = table.next_job().unwrap();
        assert!(speak_prompt(&job).contains("这一轮在你之前已经发言的"));
        table.finish(job.step, work(&job, &outside, &|_| {}));
        run_all(&mut table, &outside);
        assert!(table.conclude());
        run_all(&mut table, &outside);
        let report = table.report.as_ref().unwrap();
        assert!(report.body.starts_with("## 总体判断"));
        assert_eq!(table.references().len(), 1, "only what was verified, once");
        assert!(table.done() && table.awaiting().is_none());
    }

    #[test]
    fn an_auto_table_goes_on_by_itself_and_writes_the_report() {
        let asked = RefCell::new(vec![]);
        let ask = model(&asked);
        let outside = Outside { fetch: &fetch, search: None, ask: &ask };
        let mut table = Roundtable::new(Plan { question: "怎么设计对照实验？".into(), pace: Pace::Auto, rounds: 2, seats: 2, ..Default::default() });
        run_all(&mut table, &outside);
        // No web search lent: the databases alone.
        assert!(table.sources.iter().all(|source| source.from == "europepmc"));
        assert!(table.confirm());
        // Opened, it talks every round it was set to and writes the report with nothing more asked.
        run_all(&mut table, &outside);
        assert_eq!(table.rounds.len(), 2);
        assert!(table.report.is_some() && table.closing);
    }

    #[test]
    fn what_fails_is_said_and_waits_again() {
        let fails = Cell::new(true);
        let asked = RefCell::new(vec![]);
        let good = model(&asked);
        let ask = |model: &str, system: &str, prompt: &str| if fails.get() && system.contains("做嘉宾") { Err("模型服务返回 400".to_string()) } else { good(model, system, prompt) };
        let outside = Outside { fetch: &fetch, search: Some(&search), ask: &ask };
        let mut table = Roundtable::new(Plan { question: "Q".into(), seats: 2, ..Default::default() });
        run_all(&mut table, &outside);
        table.confirm();
        run_all(&mut table, &outside);
        assert_eq!(table.failed().len(), 2);
        assert_eq!(table.failed()[0].error, "模型服务返回 400");
        // The round was summed up without them; tried again, it is summed up anew.
        fails.set(false);
        assert!(table.retry());
        run_all(&mut table, &outside);
        assert_eq!(table.rounds[0].speeches.len(), 2);
        assert!(table.failed().is_empty() && table.awaiting() == Some(Wait::Next));
    }

    #[test]
    fn a_step_the_network_kept_from_coming_waits() {
        let ask = |_: &str, _: &str, _: &str| -> Result<(String, String, bool), String> { Err("网络请求失败：连接超时".to_string()) };
        let outside = Outside { fetch: &fetch, search: None, ask: &ask };
        let mut table = Roundtable::new(Plan { question: "Q".into(), ..Default::default() });
        let job = table.next_job().unwrap();
        let outcome = work(&job, &outside, &|_| {});
        assert!(outcome.unreached().is_some());
        table.put_back(job.step, outcome);
        assert_eq!(table.steps[0].state, State::Waiting);
        // Kept while it worked, read back it waits.
        table.next_job();
        assert_eq!(table.clone().resumed().steps[0].state, State::Waiting);
    }

    #[test]
    fn rounds_take_turns_round_the_table_ask_their_way_and_the_report_is_changed_as_asked() {
        let asked = RefCell::new(vec![]);
        let ask = model(&asked);
        let outside = Outside { fetch: &fetch, search: None, ask: &ask };
        let mut table = Roundtable::new(Plan { question: "Q".into(), seats: 3, ..Default::default() });
        run_all(&mut table, &outside);
        // Said before the table opens, and one of it taken back: the rest goes to round 1.
        table.interject("别忘了成本");
        table.interject("说错了");
        table.unsay(1);
        table.set_aim(Aim::Action);
        assert!(table.confirm());
        assert_eq!((table.rounds[0].words.clone(), table.aim), (vec!["别忘了成本".to_string()], Aim::Action));
        run_all(&mut table, &outside);
        // Round 2 begins one further along the table, round 3 one further again.
        assert!(table.next_round("你们的前提是什么？", Angle::Assumptions, true));
        assert_eq!(table.order(2), vec![2, 3, 1]);
        let job = table.next_job().unwrap();
        assert_eq!(job.guest.id, 2);
        let prompt = speak_prompt(&job);
        assert!(prompt.contains("查默认前提") && prompt.contains("[peak] 焦点 A"), "the angle and the focuses so far are told");
        table.finish(job.step, work(&job, &outside, &|_| {}));
        run_all(&mut table, &outside);
        assert_eq!(table.rounds[1].speeches.iter().map(|speech| speech.guest).collect::<Vec<_>>(), vec![2, 3, 1], "in the order they spoke");
        assert!(table.rounds[1].own && table.rounds[1].angle == Angle::Assumptions);
        assert!(table.next_round("", Angle::Free, true));
        assert_eq!((table.order(3), table.rounds[2].own), (vec![3, 1, 2], false), "the host's proposal is not the person's own");
        // The speeches say what they do to whom; the summing up names the focuses, the person among those on them.
        let speech = &table.rounds[0].speeches[0];
        assert_eq!((speech.retort(), speech.replies[0].kind), (Some(Retort::Object), Retort::Object));
        let ledger = table.ledger();
        assert_eq!(ledger.iter().map(|crux| (crux.letter.as_str(), crux.id.as_str())).collect::<Vec<_>>(), vec![("A", "peak")]);
        assert!(ledger[0].yours() && ledger[0].positions.iter().any(|position| position.guest == 1 && position.at == Some(20)));
        assert_eq!(table.rounds[0].digest.as_ref().unwrap().effects[0], Effect { guest: 1, crux: "peak".into(), kind: Push::Oppose });
        run_all(&mut table, &outside);
        assert!(table.conclude());
        run_all(&mut table, &outside);
        // The person asks for a change: the report is written again from the one there was, and is a draft again.
        table.confirm_report(true);
        assert!(table.amend("核心分歧第 1 条写得更具体"));
        assert!(!table.report.as_ref().unwrap().confirmed);
        let job = table.next_job().unwrap();
        let prompt = report_prompt(&job, &[]);
        assert!(prompt.contains("这篇报告已经写过一版") && prompt.contains("核心分歧第 1 条写得更具体"));
        table.finish(job.step, work(&job, &outside, &|_| {}));
        assert!(table.amending.is_empty() && table.report.is_some());
    }

    #[test]
    fn guests_are_spread_over_the_services_until_the_table_opens() {
        let mut table = Roundtable { guests: (1..=4).map(|id| Guest { id, name: format!("派{id}"), ..Default::default() }).collect(), ..Default::default() };
        table.guests[2].model = "mine".into();
        let models = vec![String::new(), "deepseek".to_string(), "kimi".to_string()];
        table.spread(&[1, 2, 3, 4], &models);
        let chosen: Vec<&str> = table.guests.iter().map(|guest| guest.model.as_str()).collect();
        assert_eq!(chosen, ["", "deepseek", "mine", ""]);
        // One service alone is nothing to spread; an open table keeps what it has.
        let mut alone = Roundtable { guests: vec![Guest { id: 1, ..Default::default() }, Guest { id: 2, ..Default::default() }], ..Default::default() };
        alone.spread(&[1, 2], &[String::new()]);
        assert!(alone.guests.iter().all(|guest| guest.model.is_empty()));
        alone.confirmed = true;
        alone.spread(&[1, 2], &models);
        assert!(alone.guests.iter().all(|guest| guest.model.is_empty()));
    }

    #[test]
    fn guests_are_named_as_the_table_knows_them_and_lines_are_short() {
        let guests = vec![Guest { id: 1, name: "先看数据派".into(), ..Default::default() }, Guest { id: 2, name: "机制派".into(), ..Default::default() }];
        let table = Roundtable { guests, ..Default::default() };
        assert_eq!((table.guest_named("「先看数据派」"), table.guest_named("机制"), table.guest_named("谁")), (Some(1), Some(2), None));
        let speech = read_speech(&format!(r#"{{"text": "说了很多。", "gist": "{}"}}"#, "很".repeat(60)), &[]).unwrap();
        assert_eq!((speech.gist.chars().count(), speech.stance), (GIST + 1, Stance::Holds));
        assert!(read_speech(r#"{"gist": "x"}"#, &[]).is_err());
        assert!(read_report("# 标题\n\n## 总体判断\n\n太短").is_err());
        assert!(read_report(&format!("# 标题\n\n## 总体判断\n\n{}", "长".repeat(90))).unwrap().starts_with("## 总体判断"));
    }
}
