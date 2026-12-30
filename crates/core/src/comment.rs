//! 批注: remarks on words of a manuscript, as in Word's review. One is
//! about a quotation of its section (`quote`) and is found again by what
//! the quotation says, so it stays with its words while the text around
//! them is written on; when the words are changed it says so and is no
//! longer anchored. A comment comes with a Word file (`FILE`: it stays in
//! that file, here it is only read and marked as dealt with), is written by
//! the person, or is the assistant's.
//!
//! The assistant reviews a section the way a reader with a pen would
//! (`review_prompt` / `parse_review`): each remark names the words it is
//! about, and may propose words to put in their place (`suggestion`).
//! Only the person takes a proposal: the text is changed in the editor,
//! and the comment then stands on the new words and keeps what they
//! replaced (`Comment::taken`), which is what a reader of the exported Word
//! file sees as the reason for a change. Taking it back restores both.
//!
//! A review knows what the reviews before it came to (`Earlier`, `earlier`):
//! the proposals taken, the remarks dealt with, those the person put away
//! (`review_past`, kept when a comment of the assistant's is removed) and
//! those that still wait. So a second review does not say again what was
//! turned down nor rewrite the words the first one wrote, and it has a way
//! to end: every remark says whether it must be seen to (`Remark::optional`),
//! the answer says whether the text is ready (`Review::ready`), and a review
//! after others, with nothing asked for, keeps only what must be seen to.

use crate::model::new_id;
use crate::store::Store;
use crate::time::now_iso;
use anyhow::{Result, bail};
use rusqlite::params;
use serde::Serialize;
use serde_json::Value;
use std::ops::Range;

pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS manuscript_comments (
    id TEXT PRIMARY KEY NOT NULL,
    manuscript_id TEXT NOT NULL REFERENCES manuscripts(id) ON DELETE CASCADE,
    section_id TEXT NOT NULL REFERENCES manuscript_sections(id) ON DELETE CASCADE,
    -- The words it is about, as they stand in the section; empty for one about the section as a whole.
    quote TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL DEFAULT '',
    author TEXT NOT NULL DEFAULT '',
    -- file, person or assistant.
    origin TEXT NOT NULL,
    -- The assistant's: what it would put in place of the quote; empty for a remark.
    suggestion TEXT NOT NULL DEFAULT '',
    -- What the quote replaced, once a suggestion was taken.
    replaced TEXT NOT NULL DEFAULT '',
    -- open, applied (its suggestion was taken) or done (dealt with).
    state TEXT NOT NULL DEFAULT 'open',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_manuscript_comments ON manuscript_comments(manuscript_id, section_id);
-- What became of a remark of the assistant's whose comment was removed, for the reviews after it.
CREATE TABLE IF NOT EXISTS review_past (
    id TEXT PRIMARY KEY NOT NULL,
    manuscript_id TEXT NOT NULL REFERENCES manuscripts(id) ON DELETE CASCADE,
    section_id TEXT NOT NULL REFERENCES manuscript_sections(id) ON DELETE CASCADE,
    -- taken, dealt or declined.
    fate TEXT NOT NULL,
    -- The words it was about as they stood when it was removed, and for one taken what they replaced.
    quote TEXT NOT NULL DEFAULT '',
    was TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL DEFAULT '',
    suggestion TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_review_past ON review_past(section_id);
"#;

/// Where a comment is from.
pub const FILE: &str = "file";
pub const PERSON: &str = "person";
pub const ASSISTANT: &str = "assistant";
/// Another member's change, come back in a 稿件往返包, waiting as a proposal (`roundtrip`): `Comment::member` is
/// theirs, `Comment::proposal` what kind of change it is.
pub const MEMBER: &str = "member";

/// Where a comment stands.
pub const OPEN: &str = "open";
pub const APPLIED: &str = "applied";
pub const DONE: &str = "done";

/// Who the assistant's comments are by, in the manuscript and in an exported file.
pub const ASSISTANT_NAME: &str = "Wisp Study 助手";

/// The most remarks one review is asked for.
pub const MAX_REMARKS: usize = 12;

/// The most earlier remarks a review is told of, the latest first.
pub const MAX_EARLIER: usize = 40;

/// The longest text one review reads, in bytes: a section of a paper is shorter, a whole thesis chapter is to be reviewed in parts.
pub const REVIEW_LIMIT: usize = 36_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    pub manuscript_id: String,
    pub section_id: String,
    pub quote: String,
    pub body: String,
    pub author: String,
    /// `FILE`, `PERSON` or `ASSISTANT`.
    pub origin: String,
    pub suggestion: String,
    pub replaced: String,
    /// `OPEN`, `APPLIED` or `DONE`.
    pub state: String,
    pub created_at: String,
    /// The member whose change it is (`MEMBER`), else empty.
    pub member: String,
    /// What kind of change of theirs it stands for (`roundtrip::EDIT`, …); empty for any other comment.
    pub proposal: String,
    /// The blocks of theirs it brings, by their words: `[[words, block id], …]` as JSON, so taken they keep the
    /// ids they have in the other's copy.
    pub blocks: String,
    /// How much a remark of the assistant's weighs: `OPTIONAL` for one it called better changed and not wrong
    /// unchanged (`Remark::optional`), else empty.
    pub weight: String,
}

/// A comment's `weight` for a remark the text may stay as it is of.
pub const OPTIONAL: &str = "optional";

impl Comment {
    /// The assistant itself said the text may stay as it is: a change for the person to take one by one, never with the rest.
    pub fn optional(&self) -> bool {
        self.weight == OPTIONAL
    }

    /// A proposal that waits and is no matter of taste: what taking every change at once takes.
    pub fn must(&self) -> bool {
        self.proposes() && !self.optional()
    }

    /// A proposal waits for the person: there are words to put in place of the quote.
    pub fn proposes(&self) -> bool {
        self.state == OPEN && !self.suggestion.is_empty()
    }

    /// The comment once its proposal is in the text: it is about the new words, and keeps the old.
    pub fn taken(&self) -> Comment {
        Comment { quote: self.suggestion.clone(), replaced: self.quote.clone(), suggestion: String::new(), state: APPLIED.into(), ..self.clone() }
    }

    /// The comment once the old words are back: its proposal waits again.
    pub fn taken_back(&self) -> Comment {
        Comment { quote: self.replaced.clone(), suggestion: self.quote.clone(), replaced: String::new(), state: OPEN.into(), ..self.clone() }
    }

    /// What a reader of the exported file is told: the remark, and what is proposed while that waits.
    pub fn said(&self) -> String {
        let mut said = self.body.trim().to_string();
        if self.proposes() {
            if !said.is_empty() { said.push('\n') }
            said.push_str(&format!("建议改为：{}", self.suggestion.trim()));
        }
        said
    }
}

/// A remark of the assistant's as it was read off its answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Remark {
    /// The words it is about, as the text has them.
    pub quote: String,
    pub body: String,
    /// What to put in their place; empty for a remark that changes nothing.
    pub suggestion: String,
    /// The assistant itself said the text may stay as it is: better changed, not wrong unchanged.
    pub optional: bool,
}

/// What became of a remark the assistant made in an earlier review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Its proposal was taken: the text says what it proposed.
    Taken,
    /// The person marked it as dealt with.
    Dealt,
    /// The person put it away with the words as they were.
    Declined,
    /// It still waits for the person.
    Waiting,
}

impl Fate {
    fn key(self) -> &'static str {
        match self {
            Fate::Taken => "taken",
            Fate::Dealt => "dealt",
            Fate::Declined => "declined",
            Fate::Waiting => "waiting",
        }
    }

    fn of(key: &str) -> Fate {
        match key {
            "taken" => Fate::Taken,
            "dealt" => Fate::Dealt,
            "waiting" => Fate::Waiting,
            _ => Fate::Declined,
        }
    }
}

/// A remark of an earlier review, as the next one is told of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Earlier {
    pub fate: Fate,
    /// The words it is about as the text has them now: for one taken, the words that came.
    pub quote: String,
    /// What those words replaced, for one taken.
    pub was: String,
    pub body: String,
    /// What it proposed and the text does not say.
    pub suggestion: String,
}

impl Earlier {
    /// What became of a comment of the assistant's, by where it stands.
    pub fn of(comment: &Comment) -> Earlier {
        let taken = !comment.replaced.is_empty();
        let fate = if taken { Fate::Taken } else if comment.state == DONE { Fate::Dealt } else { Fate::Waiting };
        Earlier { fate, quote: comment.quote.clone(), was: comment.replaced.clone(), body: comment.body.clone(), suggestion: if taken { String::new() } else { comment.suggestion.clone() } }
    }
}

/// What a review of `text` (a section, or what is selected of it) is told of the reviews before it: the
/// assistant's comments of the section (`comments`) and those removed (`past`, `Store::remarks_put_away`),
/// the latest first, and only those whose words the text still holds. Words written anew since have no past:
/// a review of them is a first one.
pub fn earlier(text: &str, comments: &[Comment], past: &[Earlier]) -> Vec<Earlier> {
    let standing = |one: &Earlier| !one.quote.trim().is_empty() && locate(text, &one.quote, None).is_some();
    let mut list: Vec<Earlier> = comments.iter().filter(|comment| comment.origin == ASSISTANT).map(Earlier::of).chain(past.iter().cloned()).filter(standing).collect();
    list.reverse();
    list.truncate(MAX_EARLIER);
    list
}

/// A review as it was read off the assistant's answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Review {
    pub remarks: Vec<Remark>,
    /// Remarks left out because the text does not hold their quotation.
    pub lost: usize,
    /// Remarks left out of a review after others because the assistant itself said the text may stay as it is.
    pub held: usize,
    /// The assistant holds the text to be ready: nothing in it must be seen to.
    pub ready: bool,
}

/// A text without what a model may write differently from the page: spaces, and the two forms of quotation marks. With it, where each character stood.
fn bare(text: &str) -> (String, Vec<usize>) {
    let (mut out, mut at) = (String::new(), vec![]);
    for (offset, c) in text.char_indices() {
        if c.is_whitespace() { continue }
        let c = match c {
            '“' | '”' | '„' | '«' | '»' => '"',
            '‘' | '’' => '\'',
            c => c,
        };
        at.push(offset);
        out.push(c);
    }
    at.push(text.len());
    (out, at)
}

/// Where `quote` stands in `text`: as written, the place nearest to `near` when there are several; else by its
/// characters alone, so a line break or a curled quotation mark the model wrote differently does not lose it.
pub fn locate(text: &str, quote: &str, near: Option<usize>) -> Option<Range<usize>> {
    let quote = quote.trim();
    if quote.is_empty() { return None }
    let places: Vec<usize> = text.match_indices(quote).map(|(at, _)| at).collect();
    if let Some(at) = places.iter().copied().min_by_key(|at| near.map_or(*at, |near| at.abs_diff(near))) { return Some(at..at + quote.len()) }
    let ((plain, offsets), (wanted, _)) = (bare(text), bare(quote));
    if wanted.chars().count() < 4 { return None }
    let found = plain.find(&wanted)?;
    let (first, last) = (plain[..found].chars().count(), plain[..found + wanted.len()].chars().count());
    // To the end of the last character, not to the start of the next: spaces after the quotation are not part of it.
    let end = text[offsets[last - 1]..].chars().next().map_or(text.len(), |c| offsets[last - 1] + c.len_utf8());
    Some(offsets[first]..end)
}

/// What the assistant is told and asked for a review of `text` (a section, or what is selected of it).
/// `wish` is what the person wants looked at, `theirs` the comments of others on this text (the words, who, what was said),
/// `earlier` what the reviews before this one came to (`earlier`), `reply_in` the language to remark in.
pub fn review_prompt(language: &str, section: &str, text: &str, wish: &str, theirs: &[(String, String, String)], earlier: &[Earlier], reply_in: &str) -> Result<(String, String), String> {
    let text = text.trim();
    if text.is_empty() { return Err("这一节还没有文字可以审阅。".into()) }
    if text.len() > REVIEW_LIMIT { return Err("这一节太长，一次审阅不完：先选中其中几段，再让助手审阅。".into()) }
    let language = crate::ai::language_name(language);
    let system = format!(
        "你是学术写作的审稿助手，像在 Word 的审阅模式里那样，给用户正在写的稿件加批注。稿件语言是{language}。\n\
规则：\n\
1. 每条批注针对稿件里的一处原文。`quote` 必须从稿件中逐字摘出：不改一个字，不跨段落，尽量短但能唯一定位（一句或半句）。\n\
2. `comment` 用{reply_in}写，一两句话：指出问题，或说明这处改了什么、为什么改。\n\
3. 需要改文字时给出 `replacement`：用来整体替换 quote 的文字，用稿件的语言（{language}）写；只提醒、不改文字时给空字符串。要补充内容时，quote 取要接着写的那一句，replacement 是那一句加上补充的内容。替换之后，这一句要和前后没有动的文字接得上，不重复它们已经说过的话。\n\
4. 不要编造文献、数据和引用；原文里的引用标记（如 [@Zhang2024]、(Zhang et al., 2021)、[1]）原样保留。没有依据的补充要在 comment 里说明需要作者核实。\n\
5. 每条批注用 `weight` 标明轻重。`must`：不改就有错或会误导读者（事实、数据、逻辑、语法、歧义、缺少必要的依据、不符合用户的要求）。`optional`：改了更好，不改也行（措辞、语序、简洁、文风）。拿不准就标 `optional`。\n\
6. 各条批注的 quote 不要重叠。最多 {MAX_REMARKS} 条，先说最要紧的。审阅是为了让稿件定稿，不是每次都要找出问题：没有值得说的，`remarks` 就是空的。\n\
7. `verdict` 是对这段文字的总体判断：`ready` 是没有必须改的地方了，可以定稿；`revise` 是还有必须改的。\n\
8. 只输出一个 JSON 对象，不要其他文字、不要代码块标记：{{\"verdict\": \"ready 或 revise\", \"remarks\": [{{\"quote\": \"…\", \"comment\": \"…\", \"replacement\": \"…\", \"weight\": \"must 或 optional\"}}]}}"
    );
    let wish = wish.trim();
    let mut message = format!("这一节的名称：{}\n", if section.trim().is_empty() { "（未命名）" } else { section.trim() });
    message.push_str(&format!("用户的要求：{}\n", if !wish.is_empty() { wish } else if earlier.is_empty() { "通读这一节，指出最值得改的地方：逻辑是否连贯、表述是否准确简洁、论据和细节是否充分。能直接改好的给出修改。" } else { "复审：看看还有没有必须改的地方。" }));
    if !theirs.is_empty() {
        message.push_str("\n合作者已经在稿件上留了这些批注，请优先回应（能改的给出修改，quote 可以取批注所指的原文）：\n");
        for (quote, author, body) in theirs {
            message.push_str(&format!("- {}对「{}」说：{}\n", if author.is_empty() { "合作者" } else { author }, clipped(quote), body.replace('\n', " ")));
        }
    }
    if !earlier.is_empty() {
        message.push_str("\n这段文字你已经审过。下面是你之前的批注和用户对每一条的处理，这一次是复审：\n\
- 用户采纳的修改是用户已经接受的文字：不要改回去，也不要把它再润色一遍。只有它在现在的上下文里确实出了错（和前后重复、语病、前后矛盾），才可以再提，并标 must。\n\
- 用户没有采纳的批注，保持原样是用户的决定：不要再提，换一种说法、换一段引文再提也不行。\n\
- 用户标为已处理的、还在等用户处理的批注：不要重复。\n");
        message.push_str(if wish.is_empty() { "- 复审只提之前没有发现的、必须改的问题（must）。可改可不改的不要再提。没有这样的问题，remarks 就是空的，verdict 是 ready。\n" } else { "- 用户这次有具体的要求，按要求来；上面几条仍然算数。\n" });
        for (fate, head) in [(Fate::Taken, "用户采纳的修改"), (Fate::Declined, "用户没有采纳的批注"), (Fate::Dealt, "用户标为已处理的批注"), (Fate::Waiting, "还在等用户处理的批注")] {
            let of: Vec<&Earlier> = earlier.iter().filter(|one| one.fate == fate).collect();
            if of.is_empty() { continue }
            message.push_str(&format!("\n{head}：\n"));
            for one in of {
                let body = one.body.replace('\n', " ");
                message.push_str(&match fate {
                    Fate::Taken => format!("- 「{}」改成了现在的「{}」。当时的理由：{body}\n", clipped(&one.was), clipped(&one.quote)),
                    _ if one.suggestion.is_empty() => format!("- 「{}」：{body}\n", clipped(&one.quote)),
                    _ => format!("- 「{}」：{body}（建议改为「{}」）\n", clipped(&one.quote), clipped(&one.suggestion)),
                });
            }
        }
    }
    message.push_str(&format!("\n稿件：\n{text}"));
    Ok((system, message))
}

/// Words on one line, short enough to be one of a list.
fn clipped(words: &str) -> String {
    let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 160 { line } else { format!("{}…", line.chars().take(160).collect::<String>()) }
}

/// The JSON a model's answer holds: the first value in it that is a review, or a list of objects. A model may
/// write words around it, fence it as code, or cite `[1]` before it.
fn answered(reply: &str) -> Option<Value> {
    reply.char_indices().filter(|(_, c)| matches!(c, '{' | '[')).take(40).find_map(|(at, _)| {
        let value = serde_json::Deserializer::from_str(&reply[at..]).into_iter::<Value>().next()?.ok()?;
        // An object that is the answer and not one remark of an answer cut short, which would read as a review with nothing to say.
        let whole = value.as_object().is_some_and(|answer| answer.contains_key("remarks") || answer.contains_key("verdict")) || value.as_array().is_some_and(|list| list.iter().all(Value::is_object));
        whole.then_some(value)
    })
}

/// The review in a model's answer, each remark with its quotation as `text` has it. `earlier` is what the reviews
/// before it came to: a remark on words one of those still waits on is left out, the words can hold one proposal;
/// and where nothing was asked for (`wished`), a review after others keeps only what must be seen to (`Review::held`).
pub fn parse_review(reply: &str, text: &str, earlier: &[Earlier], wished: bool) -> Result<Review, String> {
    let answer = answered(reply).ok_or("模型的回答不是要求的格式。")?;
    // A list alone is a review too: models were asked for one before, and some still answer so.
    let list: Vec<Value> = answer.as_array().or_else(|| answer["remarks"].as_array()).cloned().unwrap_or_default();
    let waiting: Vec<Range<usize>> = earlier.iter().filter(|one| one.fate == Fate::Waiting).filter_map(|one| locate(text, &one.quote, None)).collect();
    let (mut remarks, lost) = remarks_among(&list, text, waiting);
    let must = remarks.iter().any(|remark| !remark.optional);
    let ready = !must && answer["verdict"].as_str().is_none_or(|verdict| !verdict.trim().eq_ignore_ascii_case("revise"));
    let before = remarks.len();
    if !earlier.is_empty() && !wished { remarks.retain(|remark| !remark.optional) }
    Ok(Review { held: before - remarks.len(), remarks, lost: lost.len(), ready })
}

/// The remarks of a list a model wrote (`quote`, `comment`, `replacement`, `weight`), each with its quotation as
/// `text` has it; and the quotations of those left out because the text does not hold them. Kept only where
/// found: a remark on words that are not there would be a remark on nothing.
pub fn remarks_in(list: &[Value], text: &str) -> (Vec<Remark>, Vec<String>) {
    remarks_among(list, text, vec![])
}

/// `remarks_in`, with the places already spoken for (`taken`): a remark on words of one of them is left out.
fn remarks_among(list: &[Value], text: &str, mut taken: Vec<Range<usize>>) -> (Vec<Remark>, Vec<String>) {
    let field = |item: &Value, names: &[&str]| names.iter().find_map(|name| item[*name].as_str()).unwrap_or("").trim().to_string();
    let (mut remarks, mut lost): (Vec<Remark>, Vec<String>) = (vec![], vec![]);
    for item in list.iter().take(MAX_REMARKS * 2) {
        let (quote, body, suggestion) = (field(item, &["quote", "原文"]), field(item, &["comment", "批注"]), field(item, &["replacement", "改为", "suggestion"]));
        if quote.is_empty() || (body.is_empty() && suggestion.is_empty()) { continue }
        // The quotation as the text has it, within one paragraph; one that overlaps an earlier remark's would be changed twice.
        let Some(found) = locate(text, &quote, None).filter(|found| !text[found.clone()].contains('\n')) else {
            lost.push(quote);
            continue;
        };
        if taken.iter().any(|other| other.start < found.end && found.start < other.end) { continue }
        let quote = text[found.clone()].to_string();
        let suggestion = if suggestion == quote { String::new() } else { suggestion.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n\n") };
        // A proposal to leave the words as they are, with nothing said about them, is no remark.
        if body.is_empty() && suggestion.is_empty() { continue }
        // Only what the assistant itself called optional is: a remark with no weight said is one to look at.
        let optional = matches!(field(item, &["weight", "轻重"]).to_lowercase().as_str(), "optional" | "可选" | "建议");
        taken.push(found);
        remarks.push(Remark { quote, body, suggestion, optional });
        if remarks.len() == MAX_REMARKS { break }
    }
    (remarks, lost)
}

const COLUMNS: &str = "id, manuscript_id, section_id, quote, body, author, origin, suggestion, replaced, state, created_at, member, proposal, blocks, weight";

fn read_comment(r: &rusqlite::Row) -> rusqlite::Result<Comment> {
    Ok(Comment { id: r.get(0)?, manuscript_id: r.get(1)?, section_id: r.get(2)?, quote: r.get(3)?, body: r.get(4)?, author: r.get(5)?, origin: r.get(6)?, suggestion: r.get(7)?, replaced: r.get(8)?, state: r.get(9)?, created_at: r.get(10)?, member: r.get(11)?, proposal: r.get(12)?, blocks: r.get(13)?, weight: r.get(14)? })
}

pub(crate) fn insert_comment(db: &rusqlite::Connection, comment: &Comment) -> rusqlite::Result<()> {
    db.execute(
        &format!("INSERT INTO manuscript_comments({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)"),
        params![comment.id, comment.manuscript_id, comment.section_id, comment.quote, comment.body, comment.author, comment.origin, comment.suggestion, comment.replaced, comment.state, comment.created_at, comment.member, comment.proposal, comment.blocks, comment.weight],
    )?;
    Ok(())
}

impl Store {
    /// A manuscript's comments, in the order they were made.
    pub fn comments(&self, manuscript_id: &str) -> Result<Vec<Comment>> {
        let mut stmt = self.db.prepare(&format!("SELECT {COLUMNS} FROM manuscript_comments WHERE manuscript_id = ?1 ORDER BY created_at, rowid"))?;
        Ok(stmt.query_map([manuscript_id], read_comment)?.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The person's or the assistant's comment on words of a section.
    pub fn add_comment(&mut self, manuscript_id: &str, section_id: &str, quote: &str, body: &str, author: &str, origin: &str) -> Result<Comment> {
        if body.trim().is_empty() { bail!("批注还没有写内容。") }
        let comment = Comment { id: new_id("C"), manuscript_id: manuscript_id.into(), section_id: section_id.into(), quote: quote.trim().into(), body: body.trim().into(), author: author.trim().into(), origin: origin.into(), state: OPEN.into(), created_at: now_iso(), ..Default::default() };
        insert_comment(&self.db, &comment)?;
        Ok(comment)
    }

    /// The remarks of one review of the assistant's, kept together or not at all.
    pub fn add_remarks(&mut self, manuscript_id: &str, section_id: &str, remarks: &[Remark]) -> Result<Vec<Comment>> {
        let now = now_iso();
        let made: Vec<Comment> = remarks.iter().map(|remark| Comment { id: new_id("C"), manuscript_id: manuscript_id.into(), section_id: section_id.into(), quote: remark.quote.clone(), body: remark.body.clone(), author: ASSISTANT_NAME.into(), origin: ASSISTANT.into(), suggestion: remark.suggestion.clone(), state: OPEN.into(), created_at: now.clone(), weight: if remark.optional { OPTIONAL.into() } else { String::new() }, ..Default::default() }).collect();
        let tx = self.db.transaction()?;
        for comment in &made { insert_comment(&tx, comment)? }
        tx.commit()?;
        Ok(made)
    }

    /// Keep a comment as it now is: its words, what it proposes or replaced, where it stands.
    pub fn save_comment(&mut self, comment: &Comment) -> Result<()> {
        let was: Option<(String, String)> = rusqlite::OptionalExtension::optional(self.db.query_row("SELECT origin, state FROM manuscript_comments WHERE id = ?1", [&comment.id], |r| Ok((r.get(0)?, r.get(1)?))))?;
        // Another member's proposal taken back: their words no longer count for them (署名).
        if let Some((origin, state)) = was && origin == MEMBER && state == APPLIED && comment.state == OPEN { self.proposal_taken_back(&comment.id)? }
        let changed = self.db.execute("UPDATE manuscript_comments SET quote = ?2, body = ?3, suggestion = ?4, replaced = ?5, state = ?6 WHERE id = ?1", params![comment.id, comment.quote, comment.body, comment.suggestion, comment.replaced, comment.state])?;
        if changed == 0 { bail!("这条批注已经不在了。") }
        Ok(())
    }

    /// Put a comment away as the person does it (the × of its card). One of the assistant's leaves what became
    /// of it for the reviews after (`review_past`): taken, dealt with, or declined with the words as they were.
    pub fn put_comment_away(&mut self, id: &str) -> Result<()> {
        let found: Option<Comment> = rusqlite::OptionalExtension::optional(self.db.query_row(&format!("SELECT {COLUMNS} FROM manuscript_comments WHERE id = ?1"), [id], read_comment))?;
        let Some(comment) = found.filter(|comment| comment.origin == ASSISTANT && !comment.quote.trim().is_empty()) else { return self.remove_comment(id) };
        let mut past = Earlier::of(&comment);
        if past.fate == Fate::Waiting { past.fate = Fate::Declined }
        let tx = self.db.transaction()?;
        tx.execute("INSERT INTO review_past(id, manuscript_id, section_id, fate, quote, was, body, suggestion, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", params![new_id("RP"), comment.manuscript_id, comment.section_id, past.fate.key(), past.quote, past.was, past.body, past.suggestion, now_iso()])?;
        tx.execute("DELETE FROM manuscript_comments WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// What became of the assistant's remarks on a section whose comments were put away, in the order they were.
    pub fn remarks_put_away(&self, section_id: &str) -> Result<Vec<Earlier>> {
        let mut stmt = self.db.prepare("SELECT fate, quote, was, body, suggestion FROM review_past WHERE section_id = ?1 ORDER BY created_at, rowid")?;
        let read = stmt.query_map([section_id], |r| Ok(Earlier { fate: Fate::of(&r.get::<_, String>(0)?), quote: r.get(1)?, was: r.get(2)?, body: r.get(3)?, suggestion: r.get(4)? }))?;
        Ok(read.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Remove a comment of the person's or the assistant's. One that came with a Word file stays: it is that file's.
    pub fn remove_comment(&mut self, id: &str) -> Result<()> {
        let origin: Option<String> = rusqlite::OptionalExtension::optional(self.db.query_row("SELECT origin FROM manuscript_comments WHERE id = ?1", [id], |r| r.get(0)))?;
        if origin.as_deref() == Some(FILE) { bail!("这条批注是随 Word 文件来的，会留在文件里；处理完可以标为已处理。") }
        self.db.execute("DELETE FROM manuscript_comments WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_quotation_is_found_as_written_or_by_its_characters() {
        let text = "Roots grow down. Roots grow “deep” into\nthe soil. Roots grow down.";
        assert_eq!(locate(text, "Roots grow down.", None), Some(0..16));
        assert_eq!(locate(text, "Roots grow down.", Some(60)), Some(text.len() - 16..text.len()));
        // The model wrote straight quotation marks and one line.
        let found = locate(text, "grow \"deep\" into the soil", None).unwrap();
        assert_eq!(&text[found], "grow “deep” into\nthe soil");
        assert_eq!(locate(text, "leaves", None), None);
        assert_eq!(locate(text, "  ", None), None);
        assert_eq!(locate("单细胞 时空组学的方法", "单细胞时空组学", None).map(|found| &"单细胞 时空组学的方法"[found]), Some("单细胞 时空组学"));
    }

    #[test]
    fn a_review_is_read_with_its_quotations_checked() {
        let text = "Roots grow down into the soil.\n\nRoot hairs take up water. They are short-lived.";
        let reply = "```json\n[{\"quote\": \"Roots grow down\", \"comment\": \"太笼统\", \"replacement\": \"Primary roots grow downward\"},\n {\"quote\": \"grow down into\", \"comment\": \"与上一条重叠\", \"replacement\": \"x\"},\n {\"quote\": \"Leaves are green\", \"comment\": \"不在文中\", \"replacement\": \"\"},\n {\"quote\": \"They are short-lived.\", \"comment\": \"需要引用\", \"replacement\": \"They are short-lived.\"},\n {\"quote\": \"soil.\\n\\nRoot hairs\", \"comment\": \"跨段\"},\n {\"quote\": \"\", \"comment\": \"没有原文\"}]\n```";
        let read = parse_review(reply, text, &[], false).unwrap();
        assert_eq!(read.remarks, [Remark { quote: "Roots grow down".into(), body: "太笼统".into(), suggestion: "Primary roots grow downward".into(), optional: false }, Remark { quote: "They are short-lived.".into(), body: "需要引用".into(), suggestion: String::new(), optional: false }]);
        assert_eq!((read.lost, read.held, read.ready), (2, 0, false));
        assert_eq!(parse_review("[]", text, &[], false).unwrap(), Review { ready: true, ..Default::default() });
        assert!(parse_review("我觉得写得很好。", text, &[], false).is_err());
        let (system, message) = review_prompt("en", "Introduction", text, "", &[("the soil".into(), "Li".into(), "which soil?".into())], &[], "中文").unwrap();
        assert!(system.contains("稿件语言是英文") && system.contains("用中文写") && message.contains("Li对「the soil」说：which soil?") && message.ends_with(text));
        assert!(message.contains("通读这一节") && !message.contains("复审"));
        assert!(review_prompt("en", "x", "  ", "", &[], &[], "中文").is_err());
        assert!(review_prompt("en", "x", &"长".repeat(REVIEW_LIMIT), "", &[], &[], "中文").is_err());
    }

    #[test]
    fn an_answer_says_how_much_each_remark_weighs_and_whether_the_text_is_ready() {
        let text = "Roots grow down into the soil.\n\nRoot hairs take up water. They are short-lived.";
        // Words around the answer, and a citation in them that is no answer.
        let reply = "See [1] and [@Dolan1994]. Here it is:\n{\"verdict\": \"revise\", \"remarks\": [{\"quote\": \"Roots grow down\", \"comment\": \"哪种根？\", \"replacement\": \"\", \"weight\": \"must\"}, {\"quote\": \"take up water\", \"comment\": \"可以更简洁\", \"replacement\": \"absorb water\", \"weight\": \"optional\"}]}\nDone.";
        let read = parse_review(reply, text, &[], false).unwrap();
        assert_eq!(read.remarks.iter().map(|remark| (remark.quote.as_str(), remark.optional)).collect::<Vec<_>>(), [("Roots grow down", false), ("take up water", true)]);
        assert!(!read.ready);
        // Nothing that must be seen to: ready, whatever else was remarked; but not against the model's own word.
        let only = "{\"verdict\": \"ready\", \"remarks\": [{\"quote\": \"take up water\", \"comment\": \"可以更简洁\", \"replacement\": \"absorb water\", \"weight\": \"optional\"}]}";
        let read = parse_review(only, text, &[], false).unwrap();
        assert_eq!((read.remarks.len(), read.held, read.ready), (1, 0, true));
        assert!(!parse_review(&only.replace("ready", "revise"), text, &[], false).unwrap().ready);
        assert!(parse_review("{\"verdict\": \"ready\", \"remarks\": []}", text, &[], false).unwrap().ready);
        // An answer cut short is no review with nothing to say.
        assert!(parse_review("{\"verdict\": \"revise\", \"remarks\": [{\"quote\": \"Roots grow down\", \"comment\": \"哪种根？\", \"replacement\": \"\", \"weight\": \"must\"}, {\"quote\": \"take up", text, &[], false).is_err());
    }

    #[test]
    fn a_review_after_others_knows_what_they_came_to() {
        let text = "Primary roots grow downward into the soil.\n\nRoot hairs take up water. They are short-lived.";
        let comment = |quote: &str, replaced: &str, suggestion: &str, state: &str, origin: &str| Comment { quote: quote.into(), replaced: replaced.into(), suggestion: suggestion.into(), body: "说明".into(), state: state.into(), origin: origin.into(), ..Default::default() };
        let comments = [
            comment("Primary roots grow downward", "Roots grow down", "", APPLIED, ASSISTANT),
            comment("take up water", "", "absorb water", OPEN, ASSISTANT),
            comment("the soil", "", "", DONE, ASSISTANT),
            // The person's own, and one whose words are gone from the text.
            comment("short-lived", "", "", OPEN, PERSON),
            comment("Leaves are green", "", "", OPEN, ASSISTANT),
        ];
        let past = [Earlier { fate: Fate::Declined, quote: "They are short-lived.".into(), was: String::new(), body: "需要引用".into(), suggestion: String::new() }, Earlier { fate: Fate::Declined, quote: "gone words".into(), was: String::new(), body: "x".into(), suggestion: String::new() }];
        let earlier = earlier(text, &comments, &past);
        assert_eq!(earlier.iter().map(|one| (one.fate, one.quote.as_str())).collect::<Vec<_>>(), [(Fate::Declined, "They are short-lived."), (Fate::Dealt, "the soil"), (Fate::Waiting, "take up water"), (Fate::Taken, "Primary roots grow downward")]);
        // Selected words alone: only what was said of them.
        assert_eq!(super::earlier("Root hairs take up water.", &comments, &past).len(), 1);
        let (_, message) = review_prompt("en", "Introduction", text, "", &[], &earlier, "中文").unwrap();
        assert!(message.contains("用户的要求：复审") && message.contains("复审只提之前没有发现的、必须改的问题"));
        assert!(message.contains("用户采纳的修改：\n- 「Roots grow down」改成了现在的「Primary roots grow downward」。当时的理由：说明\n"));
        assert!(message.contains("用户没有采纳的批注：\n- 「They are short-lived.」：需要引用\n") && message.contains("还在等用户处理的批注：\n- 「take up water」：说明（建议改为「absorb water」）\n") && message.contains("用户标为已处理的批注：\n- 「the soil」：说明\n"));
        // Something asked for: the wish stands, and nothing is held back for being optional.
        let (_, wished) = review_prompt("en", "Introduction", text, "压缩到两句", &[], &earlier, "中文").unwrap();
        assert!(wished.contains("用户的要求：压缩到两句") && wished.contains("用户这次有具体的要求") && !wished.contains("复审只提"));
        let reply = "{\"verdict\": \"revise\", \"remarks\": [{\"quote\": \"take up water\", \"comment\": \"又说一遍\", \"replacement\": \"absorb water\", \"weight\": \"must\"}, {\"quote\": \"Root hairs\", \"comment\": \"可以换个词\", \"replacement\": \"Hairs\", \"weight\": \"optional\"}, {\"quote\": \"into the soil\", \"comment\": \"与下文矛盾\", \"replacement\": \"\", \"weight\": \"must\"}]}";
        // Words a remark still waits on hold no second one; what may stay as it is is held back.
        let read = parse_review(reply, text, &earlier, false).unwrap();
        assert_eq!((read.remarks.iter().map(|remark| remark.quote.as_str()).collect::<Vec<_>>(), read.held, read.ready), (vec!["into the soil"], 1, false));
        assert_eq!(parse_review(reply, text, &earlier, true).unwrap().remarks.len(), 2);
        let read = parse_review("{\"verdict\": \"ready\", \"remarks\": [{\"quote\": \"Root hairs\", \"comment\": \"可以换个词\", \"replacement\": \"Hairs\", \"weight\": \"optional\"}]}", text, &earlier, false).unwrap();
        assert_eq!((read.remarks.len(), read.held, read.ready), (0, 1, true));
    }

    #[test]
    fn a_remark_keeps_its_weight_and_a_matter_of_taste_is_not_taken_with_the_rest() {
        let mut store = Store::in_memory(Path::new("/tmp/wisp-comment-test")).unwrap();
        let manuscript = store.create_manuscript("Draft", "en").unwrap();
        let section = manuscript.sections[1].id.clone();
        let made = store.add_remarks(&manuscript.id, &section, &[Remark { quote: "Roots".into(), body: "主语不清".into(), suggestion: "Primary roots".into(), ..Default::default() }, Remark { quote: "soil".into(), body: "可以更简洁".into(), suggestion: "ground".into(), optional: true }]).unwrap();
        assert_eq!(made.iter().map(|comment| (comment.must(), comment.optional())).collect::<Vec<_>>(), [(true, false), (false, true)]);
        // Kept with the comment, and through a proposal taken and taken back.
        let kept = store.comments(&manuscript.id).unwrap();
        assert_eq!(kept.iter().map(|comment| comment.weight.as_str()).collect::<Vec<_>>(), ["", OPTIONAL]);
        assert!(kept[1].taken().optional() && kept[1].taken().taken_back().optional() && !kept[1].taken().must());
    }

    #[test]
    fn comments_are_kept_taken_and_taken_back() {
        let mut store = Store::in_memory(Path::new("/tmp/wisp-comment-test")).unwrap();
        let manuscript = store.create_manuscript("Draft", "en").unwrap();
        let section = manuscript.sections[1].id.clone();
        let mine = store.add_comment(&manuscript.id, &section, " grow down ", "Say how fast.", "Xu", PERSON).unwrap();
        assert!(store.add_comment(&manuscript.id, &section, "x", "  ", "Xu", PERSON).is_err());
        let made = store.add_remarks(&manuscript.id, &section, &[Remark { quote: "Roots".into(), body: "更具体".into(), suggestion: "Primary roots".into(), ..Default::default() }, Remark { quote: "soil".into(), body: "哪种土？".into(), ..Default::default() }]).unwrap();
        assert!(made[0].proposes() && !made[1].proposes());
        assert_eq!(made[0].said(), "更具体\n建议改为：Primary roots");
        let taken = made[0].taken();
        assert_eq!((taken.quote.as_str(), taken.replaced.as_str(), taken.suggestion.as_str(), taken.state.as_str()), ("Primary roots", "Roots", "", APPLIED));
        assert_eq!(taken.said(), "更具体");
        store.save_comment(&taken).unwrap();
        assert_eq!(store.comments(&manuscript.id).unwrap().iter().map(|c| (c.quote.as_str(), c.state.as_str())).collect::<Vec<_>>(), [("grow down", OPEN), ("Primary roots", APPLIED), ("soil", OPEN)]);
        assert_eq!(taken.taken_back(), made[0]);
        store.remove_comment(&mine.id).unwrap();
        // Put away, a remark of the assistant's leaves what became of it; the person's own leaves nothing.
        let own = store.add_comment(&manuscript.id, &section, "down", "mine", "Xu", PERSON).unwrap();
        store.put_comment_away(&own.id).unwrap();
        assert!(store.remarks_put_away(&section).unwrap().is_empty());
        store.put_comment_away(&made[1].id).unwrap();
        store.put_comment_away(&taken.id).unwrap();
        assert_eq!(store.remarks_put_away(&section).unwrap(), [Earlier { fate: Fate::Declined, quote: "soil".into(), was: String::new(), body: "哪种土？".into(), suggestion: String::new() }, Earlier { fate: Fate::Taken, quote: "Primary roots".into(), was: "Roots".into(), body: "更具体".into(), suggestion: String::new() }]);
        assert!(store.comments(&manuscript.id).unwrap().is_empty());
        let again = store.add_remarks(&manuscript.id, &section, &[Remark { quote: "Roots".into(), body: "更具体".into(), ..Default::default() }]).unwrap();
        store.save_comment(&again[0].taken()).unwrap();
        store.add_comment(&manuscript.id, &section, "grow down", "Say how fast.", "Xu", PERSON).unwrap();
        // One that came with a file stays; a section removed takes its comments along.
        let theirs = Comment { id: "C-file".into(), manuscript_id: manuscript.id.clone(), section_id: section.clone(), body: "from Word".into(), origin: FILE.into(), state: OPEN.into(), created_at: now_iso(), ..Default::default() };
        insert_comment(&store.db, &theirs).unwrap();
        assert!(store.remove_comment("C-file").is_err() && store.put_comment_away("C-file").is_err());
        assert_eq!(store.comments(&manuscript.id).unwrap().len(), 3);
        store.remove_section(&section).unwrap();
        assert!(store.comments(&manuscript.id).unwrap().is_empty() && store.remarks_put_away(&section).unwrap().is_empty());
    }
}
