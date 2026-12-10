//! The conversations of every library on the shelf as one list, for the assistant's page of the home side: each
//! library's latest, and those that say the words looked for. A conversation found by what was said in it comes
//! with the place (`SaidAt`): the thing asked or answered that holds the words, and the words about them on one
//! line, so the list can show them and the conversation can be opened there. A library is read from its folder on
//! a connection of its own; nothing is written.
//!
//! And one conversation as it was said (`read`, the tool `read_conversation`), for an agent outside the window that is
//! to go on from it: it reads the papers and their texts through the other tools, and only what was said about them is
//! nowhere else.

use crate::ai::{self, Said, Source};
use crate::libraries::LibraryInfo;
use crate::mention::{self, Named};
use crate::store::{ConversationInfo, Store};
use anyhow::{Result, bail};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

/// How far before the first word found an excerpt begins, and how long it is at most, in columns (a Chinese
/// letter is two): a line of a list, which cuts what its width does not hold.
const BEFORE: usize = 24;
const EXCERPT: usize = 240;

/// Where a conversation says the words looked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SaidAt {
    /// Its place among the conversation's items (`ai::Transcript::items`).
    pub item: usize,
    /// It was answered, not asked.
    pub answer: bool,
    /// The words about the first one found, on one line, `…` where it was cut.
    pub excerpt: String,
    /// The words found, as ranges of `excerpt`, in its order and apart.
    pub marks: Vec<Range<usize>>,
}

/// The words of a search: apart by spaces, Latin letters in lower case (they are found in any case).
pub fn words(typed: &str) -> Vec<String> {
    typed.split_whitespace().map(str::to_ascii_lowercase).collect()
}

/// How many of `words` (as `words` gives them) `text` holds.
pub fn holds(text: &str, words: &[String]) -> usize {
    let text = text.to_ascii_lowercase();
    words.iter().filter(|word| text.contains(word.as_str())).count()
}

fn columns(c: char) -> usize {
    if c.is_ascii() { 1 } else { 2 }
}

/// One line of `text` about the first of `words` in it: from a little before that word (at the start of a word,
/// where one begins near), `…` where the text was cut, and where the words stand in the line. A text that holds
/// none of them gives its beginning.
pub fn excerpt(text: &str, words: &[String]) -> (String, Vec<Range<usize>>) {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // Lower case of Latin letters alone keeps every byte where it was.
    let lower = line.to_ascii_lowercase();
    let first = words.iter().filter(|word| !word.is_empty()).filter_map(|word| lower.find(word.as_str())).min();
    let mut start = first.unwrap_or(0);
    let mut room = BEFORE;
    while start > 0 {
        let Some(c) = line[..start].chars().next_back() else { break };
        if columns(c) > room { break }
        room -= columns(c);
        start -= c.len_utf8();
    }
    if start > 0 && let Some(space) = line[start..first.unwrap_or(start)].find(' ') { start += space + 1 }
    let (mut end, mut room) = (start, EXCERPT);
    for c in line[start..].chars() {
        if columns(c) > room { break }
        room -= columns(c);
        end += c.len_utf8();
    }
    let lead = if start > 0 { "…" } else { "" };
    let shown = format!("{lead}{}{}", &line[start..end], if end < line.len() { "…" } else { "" });
    let mut marks: Vec<Range<usize>> = vec![];
    for word in words.iter().filter(|word| !word.is_empty()) {
        let mut from = start;
        while let Some(at) = lower[from..end].find(word.as_str()) {
            let found = from + at..from + at + word.len();
            from = found.end;
            marks.push(found.start - start + lead.len()..found.end - start + lead.len());
        }
    }
    marks.sort_by_key(|mark| (mark.start, mark.end));
    // Two words found over one another are one mark.
    let mut apart: Vec<Range<usize>> = vec![];
    for mark in marks {
        match apart.last_mut() {
            Some(last) if mark.start <= last.end => last.end = last.end.max(mark.end),
            _ => apart.push(mark),
        }
    }
    (shown, apart)
}

/// The place a thing said is: `text` as it was kept, read as it is shown (an answer without its Markdown, a
/// question with the things it names by their names and its quoted passages without their marks).
pub fn said_at(item: usize, answer: bool, text: &str, words: &[String]) -> SaidAt {
    let shown = if answer { crate::markdown::plain(text) } else { crate::mention::readable(text).lines().map(|line| line.strip_prefix("> ").unwrap_or(line)).collect::<Vec<_>>().join("\n") };
    let (excerpt, marks) = excerpt(&shown, words);
    SaidAt { item, answer, excerpt, marks }
}

/// A conversation of a library on the shelf, as the list across them shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Talk {
    /// The library it is in (or the conversation not yet made one): its id and name.
    pub library: String,
    pub library_name: String,
    pub info: ConversationInfo,
    /// Where it says the words looked for: none in a list of the latest, and for one found by its name or its
    /// paper's title alone.
    pub said: Option<SaidAt>,
}

impl Talk {
    fn of(info: &LibraryInfo, conversation: ConversationInfo, said: Option<SaidAt>) -> Talk {
        Talk { library: info.id.clone(), library_name: info.name.clone(), info: conversation, said }
    }
}

/// The latest conversations of the library `info`, at most `most`: the library's own and those with a paper still
/// in it (`Store::list_all_conversations`, what its 历史 lists under 全部对话).
pub fn latest(info: &LibraryInfo, most: usize) -> Result<Vec<Talk>> {
    let store = Store::open(&info.dir)?;
    Ok(store.list_all_conversations()?.into_iter().take(most).map(|conversation| Talk::of(info, conversation, None)).collect())
}

/// The conversations of `info` that say every word of `typed`, the latest first, each with where it says them
/// (`Store::conversations_saying`). Of a library, those `latest` would list; a conversation not yet made a library
/// is one thing to the person, so it gives one at most, the latest that says the words, whatever it is with (its
/// manuscript too).
pub fn saying(info: &LibraryInfo, typed: &str) -> Result<Vec<Talk>> {
    let store = Store::open(&info.dir)?;
    let mut found = store.conversations_saying(typed)?;
    if found.is_empty() { return Ok(vec![]) }
    let listed = if info.draft { store.list_every_conversation()? } else { store.list_all_conversations()? };
    let talks = listed.into_iter().filter_map(|conversation| found.remove(&conversation.id).map(|said| Talk::of(info, conversation, said)));
    Ok(if info.draft { talks.take(1).collect() } else { talks.collect() })
}

/// The conversations of `info` (opened as `store`) that say every word of `typed`, the latest first, each with where it
/// says them, but for `except` (the conversation asking): those the window's assistant may look back on. Of a library,
/// those some 历史 of the window lists (`Store::list_shown_conversations`: a manuscript's too, a paper's in the trash
/// not); of a conversation not yet made a library, every one it holds, as its own 历史 lists them.
pub fn recalled(store: &Store, info: &LibraryInfo, typed: &str, except: &str) -> Result<Vec<Talk>> {
    let mut found = store.conversations_saying(typed)?;
    found.remove(except);
    if found.is_empty() { return Ok(vec![]) }
    let listed = if info.draft { store.list_every_conversation()? } else { store.list_shown_conversations()? };
    Ok(listed.into_iter().filter_map(|conversation| found.remove(&conversation.id).map(|said| Talk::of(info, conversation, said))).collect())
}

/// One list of several libraries', the latest first, at most `most`; of two spoken in at the same moment, the one
/// of the library earlier in `lists` goes first.
pub fn merged(lists: Vec<Vec<Talk>>, most: usize) -> Vec<Talk> {
    let mut all: Vec<Talk> = lists.into_iter().flatten().collect();
    all.sort_by(|a, b| b.info.updated_at.cmp(&a.info.updated_at));
    all.truncate(most);
    all
}

/// How much of a conversation `read` gives when not told, and the least and most it can be told: characters of what was
/// said (questions, answers, the lines of the tools), which is what a caller's model then has to read.
pub const READ_CHARS: usize = 20_000;
pub const READ_MIN: usize = 1_000;
pub const READ_MAX: usize = 100_000;

fn length(said: &Said) -> usize {
    match said {
        Said::User { text, .. } | Said::Answer { text } => text.chars().count(),
        Said::Tool { call, result, .. } => call.chars().count() + result.chars().count(),
    }
}

/// What a library knows of the things a conversation names, looked up once for all it says.
struct Names<'a> {
    store: &'a Store,
    dir: &'a Path,
    sources: &'a [Source],
    /// The paper of every citation key, made when the first mention is met.
    keys: Option<mention::Keys>,
    /// The attachments `S1`, `S2`, … of the papers cited so far, by their ids.
    attachments: HashMap<String, Vec<String>>,
}

impl Names<'_> {
    /// What `text` cites: the paper, the page and the sentence, each only where the citation says it.
    fn cited(&mut self, text: &str) -> Result<Vec<Value>> {
        let mut out = vec![];
        for citation in ai::citations(text) {
            let mut row = json!({"label": citation.label});
            let source = self.sources.iter().find(|source| source.label.eq_ignore_ascii_case(&citation.label));
            if let Some(source) = source {
                row["paperId"] = json!(source.paper_id);
                if !source.library.is_empty() { row["library"] = json!(source.library) }
            }
            if let Some(n) = citation.file {
                row["file"] = json!(format!("S{n}"));
                if let Some(id) = source.filter(|source| source.library.is_empty()).map(|source| source.paper_id.clone()) && let Some(file) = self.attachment(&id, n)? { row["resourceId"] = json!(file) }
            }
            // No page is no page: never 0.
            if let Some(page) = citation.page.filter(|page| *page > 0) { row["page"] = json!(page) }
            if !citation.quote.is_empty() { row["quote"] = json!(citation.quote) }
            out.push(row);
        }
        Ok(out)
    }

    /// The attachment a paper's `S<n>` is, as the window counts them now.
    fn attachment(&mut self, paper: &str, n: usize) -> Result<Option<String>> {
        if !self.attachments.contains_key(paper) {
            let files = self.store.paper_files(paper)?.into_iter().filter(|f| f.kind != "fulltext" && f.format == "pdf").map(|f| f.id).collect();
            self.attachments.insert(paper.to_string(), files);
        }
        Ok(self.attachments[paper].get(n.wrapping_sub(1)).cloned())
    }

    /// What `text` names with @, each as `mention::readable` writes it there, with the ids it stands for.
    fn mentioned(&mut self, text: &str) -> Result<Vec<Value>> {
        let tokens = mention::tokens(text);
        if tokens.is_empty() { return Ok(vec![]) }
        if self.keys.is_none() {
            let (papers, trash) = (self.store.list_papers()?, self.store.list_trash()?);
            let index = crate::cite::Index::new(&papers, trash.iter().map(|entry| &entry.paper), &self.store.cite_keys()?);
            self.keys = Some(mention::Keys::new(&index, &papers));
        }
        let mut out: Vec<Value> = vec![];
        for token in tokens {
            let mut row = json!({"text": mention::readable(&text[token.range.clone()])});
            match token.named {
                Named::Other { kind: mention::FIGURE, value } => {
                    let Some(figure) = mention::figure_named(&mention::decode(value)) else { continue };
                    row["kind"] = json!("figure");
                    row["paperId"] = json!(figure.paper);
                    row["resourceId"] = json!(figure.file);
                }
                Named::Other { kind, value } if mention::KINDS.contains(&kind) => {
                    row["kind"] = json!(kind);
                    row["id"] = json!(mention::decode(value));
                }
                named => {
                    row["kind"] = json!("paper");
                    if let Some(id) = self.keys.as_ref().and_then(|keys| keys.paper(&named)) { row["paperId"] = json!(id) }
                }
            }
            if !out.contains(&row) { out.push(row) }
        }
        Ok(out)
    }

    /// A file that went with a question: by its path in the library's folder when it is there (a long text pasted,
    /// which `read_text_file` reads by it), else by the path it was handed in from.
    fn file(&self, entry: &str) -> Value {
        let path = crate::pasted::resolve(self.dir, entry);
        let inside = path.strip_prefix(self.dir).ok().map(|rest| rest.iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join("/"));
        let mut row = json!({"path": inside.clone().unwrap_or_else(|| entry.to_string()), "inLibrary": inside.is_some()});
        if !path.is_file() { row["missing"] = json!(true) }
        row
    }

    /// The thing said as a row, with at most `room` characters of its text.
    fn row(&mut self, conversation: &str, question: usize, said: &Said, room: usize) -> Result<Value> {
        let cut = |text: &str| -> (String, usize) {
            let count = text.chars().count();
            if count <= room { (text.to_string(), 0) } else { (text.chars().take(room).collect(), count - room) }
        };
        let mut row = match said {
            Said::User { text, images, files, .. } => {
                let (kept, left) = cut(text);
                let mut row = json!({"role": "user", "text": mention::readable(&kept)});
                if left > 0 { row["cutChars"] = json!(left) }
                let (cited, named) = (self.cited(&kept)?, self.mentioned(&kept)?);
                if !cited.is_empty() { row["citations"] = json!(cited) }
                if !named.is_empty() { row["mentions"] = json!(named) }
                if !images.is_empty() {
                    row["images"] = images.iter().map(|id| Ok(match self.store.conversation_image_info(conversation, id)? {
                        Some((media_type, bytes)) => json!({"id": id, "mediaType": media_type, "bytes": bytes}),
                        None => json!({"id": id, "missing": true}),
                    })).collect::<Result<Vec<Value>>>()?.into();
                }
                if !files.is_empty() { row["files"] = files.iter().map(|entry| self.file(entry)).collect::<Vec<_>>().into() }
                row
            }
            Said::Answer { text } => {
                let (kept, left) = cut(text);
                let mut row = json!({"role": "assistant", "text": kept});
                if left > 0 { row["cutChars"] = json!(left) }
                let cited = self.cited(&kept)?;
                if !cited.is_empty() { row["citations"] = json!(cited) }
                row
            }
            // What the window wrote of it: which tool, on what, and a line of what came back. One stopped has no result.
            Said::Tool { call, result, failed, .. } => {
                let mut row = json!({"role": "tool", "call": call});
                if !result.is_empty() { row["result"] = json!(result) }
                if *failed { row["failed"] = json!(true) }
                row
            }
        };
        row["question"] = json!(question);
        Ok(row)
    }
}

/// What a conversation is about, as it is kept under: nothing is the library, a manuscript's id that manuscript, else the
/// paper, or several read side by side (their ids with `+` between).
fn about(store: &Store, kept: &str) -> Result<Value> {
    if kept.is_empty() { return Ok(json!({"kind": "library"})) }
    if let Some((title, removed)) = store.db.query_row("SELECT title, removed_at <> '' FROM manuscripts WHERE id = ?1", [kept], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))).optional()? {
        let mut row = json!({"kind": "manuscript", "manuscriptId": kept, "title": title});
        if removed { row["missing"] = json!(true) }
        return Ok(row);
    }
    let papers: Vec<Value> = kept.split('+').map(|id| match store.get_paper(id) {
        Ok(paper) => json!({"paperId": paper.id, "title": paper.title}),
        Err(_) => json!({"paperId": id, "missing": true}),
    }).collect();
    Ok(json!({"kind": "paper", "papers": papers}))
}

/// What was said as its questions: each with what came after it, until the next. Counted by the questions, as
/// `notes::sources` does: something said before the first is the first's.
fn turns_of(items: &[Said]) -> Vec<Vec<&Said>> {
    let mut turns: Vec<Vec<&Said>> = vec![];
    for item in items {
        let begun = turns.last().is_some_and(|turn| turn.iter().any(|said| matches!(said, Said::User { .. })));
        if turns.is_empty() || (begun && matches!(item, Said::User { .. })) { turns.push(vec![]) }
        if let Some(turn) = turns.last_mut() { turn.push(item) }
    }
    turns
}

/// The conversation `id` of the library `info` as it was said: the questions `wanted` (one-based, as
/// `notes::sources` counts them; none is all of them) with their answers, at most `most` characters of them. What does
/// not fit is named in `omitted`, never left out in silence: of a conversation asked for whole the latest questions are
/// kept, since going on from it begins there, and of questions asked for by number the first. A question is given with
/// the whole of its answer; one longer than `most` by itself loses the lines of its tools, then the end of its text.
pub fn read(store: &Store, info: &LibraryInfo, id: &str, wanted: &[usize], most: usize) -> Result<Value> {
    let (Some(listed), Some(conversation)) = (store.conversation_info(id)?, store.conversation(id)?) else {
        bail!("文献库「{}」里没有这次对话：{id}。对话只在它所在的文献库里，换一个文献库时用 library 指定；list_note_sources 列出一个文献库或一篇文献的对话 ID。", info.name)
    };
    let transcript = &conversation.transcript;
    if transcript.items.is_empty() && listed.questions > 0 { bail!("这次对话的内容读不出来，可能是更新版本的 Wisp Study 保存的。") }
    let turns = turns_of(&transcript.items);
    let count = turns.len();
    if let Some(out) = wanted.iter().find(|n| **n == 0 || **n > count) { bail!("这次对话有 {count} 个问题，没有第 {out} 个。") }
    let asked: Vec<usize> = (1..=count).filter(|n| wanted.is_empty() || wanted.contains(n)).collect();
    let (mut given, mut used): (Vec<usize>, usize) = (vec![], 0);
    let order: Vec<usize> = if wanted.is_empty() { asked.iter().rev().copied().collect() } else { asked.clone() };
    for n in order {
        let long: usize = turns[n - 1].iter().map(|said| length(said)).sum();
        if !given.is_empty() && used + long > most { break }
        used += long;
        given.push(n);
    }
    given.sort_unstable();
    let omitted: Vec<usize> = asked.iter().copied().filter(|n| !given.contains(n)).collect();

    let mut names = Names { store, dir: &info.dir, sources: &transcript.sources, keys: None, attachments: HashMap::new() };
    let (mut messages, mut left, mut tools_omitted) = (vec![], if used > most { most } else { usize::MAX }, 0);
    let mut labels: HashSet<String> = HashSet::new();
    for &n in &given {
        for said in &turns[n - 1] {
            // Only a question too long by itself is cut, and it is then the only one given.
            if used > most && matches!(said, Said::Tool { .. }) {
                tools_omitted += 1;
                continue;
            }
            let row = names.row(&conversation.id, n, said, left)?;
            if left != usize::MAX { left = left.saturating_sub(length(said)) }
            for key in ["text", "call"] { labels.extend(row[key].as_str().map(ai::labels_in).unwrap_or_default()) }
            messages.push(row);
        }
    }
    let cut: usize = messages.iter().filter_map(|row| row["cutChars"].as_u64()).sum::<u64>() as usize;
    // The papers the labels of these messages stand for, and no others.
    let sources: Vec<&Source> = transcript.sources.iter().filter(|source| labels.contains(&source.label.to_ascii_uppercase())).collect();
    let mut out = json!({
        "id": conversation.id, "title": listed.title, "library": {"id": info.id, "name": info.name}, "about": about(store, &conversation.paper_id)?,
        "createdAt": conversation.created_at, "updatedAt": conversation.updated_at,
        "questions": count, "messages": messages, "sources": sources, "omitted": omitted,
    });
    let mut notes = vec![];
    if !omitted.is_empty() { notes.push(format!("篇幅所限，没有返回 omitted 里的 {} 个问题和它们的回答；要读时把序号填进 questions，或调大 maxChars。", omitted.len())) }
    if tools_omitted > 0 { notes.push(format!("这个问题的问答超过了 maxChars，省去了 {tools_omitted} 条工具调用记录。")) }
    if cut > 0 { notes.push(format!("文字截去了末尾共 {cut} 字（见各条的 cutChars）；调大 maxChars（最大 {READ_MAX}）可以读全。")) }
    if !notes.is_empty() { out["note"] = json!(notes.concat()) }
    Ok(out)
}

// ---- an earlier conversation named in a question

/// How much of an earlier conversation a question that names it carries (`quoted`), in characters of what was asked
/// and answered: one conversation's at most, and all those of one question together. What a question carries stays in
/// its conversation and is sent again with every request after it, so this is well under what a tool reads at once
/// (`WINDOW_READ`, whose result `compact` may cut later, as it never cuts a question): the questions are all there to
/// see what was talked about, the answers by their beginnings, and the rest is read with `read_conversation`, a
/// question at a time.
pub const QUOTED_CHARS: usize = 3_000;
pub const QUOTED_ALL: usize = 6_000;
/// The conversations of one question that are given with what they said; one named after these is named only, with
/// the tool that reads it.
pub const QUOTED_MOST: usize = 8;
/// How much of a question is given of a conversation too long to give whole, and of one with many questions.
const QUOTED_QUESTION: usize = 200;
const QUOTED_QUESTION_SHORT: usize = 80;
/// The least of an answer worth giving: with less room than this for each, the latest answers have it and the earlier
/// ones are left to the tool.
const QUOTED_ANSWER: usize = 160;

/// The room the conversation named `at`-th (from 0) of `named` in one question has: they share `QUOTED_ALL`, none
/// more than `QUOTED_CHARS`, and those after `QUOTED_MOST` have none.
pub fn quoted_room(named: usize, at: usize) -> usize {
    if at >= QUOTED_MOST { return 0 }
    (QUOTED_ALL / named.clamp(1, QUOTED_MOST)).min(QUOTED_CHARS)
}

/// The first `chars` characters of `text`, ending before a word or a citation's brackets it would cut in two: a label
/// cut short would read as another paper's (`[P12 p.5 "…` as `[P1`).
fn head(text: &str, chars: usize) -> &str {
    let Some((end, _)) = text.char_indices().nth(chars) else { return text };
    let mut kept = &text[..end];
    if text[end..].starts_with(|c: char| c.is_ascii_alphanumeric()) { kept = kept.trim_end_matches(|c: char| c.is_ascii_alphanumeric()) }
    if let Some(open) = kept.rfind('[') && !kept[open..].contains(']') && kept.len() - open <= 400 { kept = &kept[..open] }
    kept.trim_end()
}

/// What of each question and its answer (`said`, in the order asked) goes into `room` characters. All of it when it
/// fits. Else the questions come first, each by its beginning (shorter ones when there are many; the latest that fit
/// when even those do not), since they say what was talked about and are what `read_conversation` is asked for by;
/// what room they leave is shared among the answers, a short answer leaving its share to the longer ones, and with too
/// little for each (`QUOTED_ANSWER`) the latest answers have it: a conversation ends where it got to.
fn fit(said: &[(String, String)], room: usize) -> Vec<mention::TalkTurn> {
    let long = |text: &str| text.chars().count();
    let turn = |n: usize, question: &str, answer: &str| mention::TalkTurn { number: n + 1, question: question.to_string(), question_left: long(&said[n].0) - long(question), answer: answer.to_string(), answer_left: long(&said[n].1) - long(answer) };
    if said.iter().map(|(question, answer)| long(question) + long(answer)).sum::<usize>() <= room { return said.iter().enumerate().map(|(n, (question, answer))| turn(n, question, answer)).collect() }
    let asked = |most: usize| -> Vec<&str> { said.iter().map(|(question, _)| head(question, most)).collect() };
    let mut questions = asked(QUOTED_QUESTION);
    if questions.iter().map(|question| long(question)).sum::<usize>() > room * 3 / 5 { questions = asked(QUOTED_QUESTION_SHORT) }
    // The latest questions that fit; the last one always.
    let (mut first, mut used) = (said.len().saturating_sub(1), 0);
    for (n, question) in questions.iter().enumerate().rev() {
        if n + 1 < said.len() && used + long(question) > room { break }
        used += long(question);
        first = n;
    }
    let listed = said.len() - first;
    let left = room.saturating_sub(used);
    // The answers given: all of those listed, or the latest as many as have `QUOTED_ANSWER` each.
    let given = if listed > 0 && left / listed >= QUOTED_ANSWER { listed } else { left / QUOTED_ANSWER };
    let mut order: Vec<usize> = (said.len() - given.min(listed)..said.len()).collect();
    order.sort_by_key(|&n| long(&said[n].1));
    let mut most = vec![0; said.len()];
    let mut left = left;
    for (done, &n) in order.iter().enumerate() {
        most[n] = long(&said[n].1).min(left / (order.len() - done));
        left -= most[n];
    }
    (first..said.len()).map(|n| turn(n, questions[n], head(&said[n].1, most[n]))).collect()
}

/// The conversation `id` of `info` (opened as `store`) as a question of another conversation names it with @
/// (`mention::CONVERSATION`): what it is, and of what was asked and answered in it at most `room` characters (`fit`;
/// none with no room, which names it and leaves all of it to `read_conversation`). The lines of its tools are left
/// out. Its labels are written as the asking conversation's, the papers they name joining `sources` (`relabel`; `own`
/// is that conversation's library). None when no 历史 of the window lists it any more (removed, or its paper in the
/// trash): its token then stays the words it is.
pub fn quoted(store: &Store, info: &LibraryInfo, id: &str, room: usize, own: &str, sources: &mut Vec<Source>) -> Result<Option<mention::TalkSeen>> {
    let listed = if info.draft { store.conversation_info(id)? } else { store.shown_conversation(id)? };
    let (Some(listed), Some(conversation)) = (listed, store.conversation(id)?) else { return Ok(None) };
    let transcript = &conversation.transcript;
    let said: Vec<(String, String)> = turns_of(&transcript.items)
        .into_iter()
        .map(|turn| {
            let question = turn.iter().find_map(|said| match said { Said::User { text, .. } => Some(mention::readable(text.trim())), _ => None }).unwrap_or_default();
            // An answer given in pieces around its tools is one answer.
            let answer: Vec<&str> = turn.iter().filter_map(|said| match said { Said::Answer { text } if !text.trim().is_empty() => Some(text.trim()), _ => None }).collect();
            (question, answer.join("\n\n"))
        })
        .collect();
    let turns = if room == 0 { vec![] } else { fit(&said, room) };
    let mut value = json!({"title": listed.title, "messages": turns.iter().flat_map(|turn| [json!({"text": turn.question}), json!({"text": turn.answer})]).collect::<Vec<_>>(), "sources": []});
    relabel(&mut value, &transcript.sources, (&info.id, &info.name), own, sources);
    let text = |n: usize| value["messages"][n]["text"].as_str().unwrap_or_default().to_string();
    let turns = turns.into_iter().enumerate().map(|(n, turn)| mention::TalkTurn { question: text(2 * n), answer: text(2 * n + 1), ..turn }).collect();
    let cited = value["sources"].as_array().into_iter().flatten().filter_map(|row| Some((row["label"].as_str()?.to_string(), row["title"].as_str()?.to_string()))).collect();
    let labelled = (info.id == own).then_some(sources.as_slice());
    Ok(Some(mention::TalkSeen {
        id: conversation.id.clone(),
        title: mention::readable(value["title"].as_str().unwrap_or_default()),
        about: about_said(&about(store, &conversation.paper_id)?, labelled),
        day: crate::time::date_text(&conversation.updated_at),
        questions: said.len().max(listed.questions),
        turns,
        cited,
    }))
}

// ---- a paper's conversation gone on with in the library's

/// What the first question still sent of a paper's conversation says once that conversation is gone on with in the
/// library's (在助手里接着聊): which paper(s) it was with, each by its title and, where the conversation cites it, its
/// label (`papers`: label, empty without one, and title). 「这篇文献」 in what was said then means them, and nothing
/// else says so where the library's assistant reads the whole library.
pub fn carried_note(papers: &[(String, String)]) -> String {
    let named: Vec<String> = papers.iter().map(|(label, title)| {
        let title = mention::cut(title, 120);
        if label.is_empty() { format!("《{title}》") } else { format!("[{label}]《{title}》") }
    }).collect();
    let (with, meant) = match named.len() {
        0 => return String::new(),
        1 => (format!("文献{}", named[0]), "「这篇文献」「本文」「它」"),
        _ => (format!("{}这几篇文献（对读）", named.join("、")), "「这几篇」「它们」"),
    };
    format!("【说明】下面这段对话原先是在{with}的提问里进行的：其中说的{meant}指的就是它，当时读的也是它的全文。现在转到文献库的助手里接着进行，范围是整个文献库；要再看它的全文，用工具去读。")
}

// ---- looking back from a conversation of the window

/// How many conversations `search_conversations` gives at most, the latest: a model that wants another looks with
/// other words.
pub const FOUND_MOST: usize = 8;

/// How much of a conversation the window's assistant reads when not told (`read_here`), in characters: what it reads
/// stays in its conversation, sent again with every request after, so it is less than `READ_CHARS` for an agent
/// outside, and a question found by `search_conversations` is read by its number.
pub const WINDOW_READ: usize = 8_000;

/// The conversation a tool that looks back on the others (`tools::PAST`) is called from: the window's assistant, in
/// the conversation `conversation` (empty before its first question was kept) of the library `info` (or a
/// conversation of the home page, which is one not yet on the shelf), whose papers are cited by the labels of
/// `sources`. A paper an earlier conversation named joins `sources` under a label of this one.
pub struct Here<'a> {
    pub root: &'a Path,
    pub info: &'a LibraryInfo,
    pub conversation: &'a str,
    pub sources: &'a mut Vec<Source>,
}

impl Here<'_> {
    /// The libraries it looks back in, its own first: a library's assistant keeps to its own; the home page's reads
    /// every library on the shelf and every other conversation of the home page, as 最近对话 there lists them all, and
    /// writes nothing in any of them (the rule of `tools::ACROSS`).
    fn reach(&self) -> Vec<LibraryInfo> {
        let mut all = vec![self.info.clone()];
        if self.info.draft { all.extend(crate::libraries::list(self.root).into_iter().filter(|info| info.id != self.info.id)) }
        all
    }
}

/// A tool of `tools::PAST` called by the window's assistant from `here`: `search_conversations` in the libraries it
/// reaches, never giving the conversation it is in, and `read_conversation` of one of them, `WINDOW_READ` characters
/// unless told. What they give cites by this conversation's labels (`relabel`), so an old `P3` is never copied into a
/// new answer as a paper it no longer is. A tool's error is a sentence for the model.
pub fn call_here(here: &mut Here, name: &str, args: &Value) -> Result<Value, String> {
    let args = crate::tools::fitted(name, args)?;
    let words = |e: anyhow::Error| format!("{e:#}");
    let reach = here.reach();
    match name {
        "search_conversations" => {
            let typed = args["query"].as_str().unwrap_or("").trim().to_string();
            if typed.is_empty() { return Err("请给出要找的词（query），例如「生长素 运输」。".into()) }
            let mut stores = vec![];
            for info in &reach {
                // One that cannot be opened now (a library being moved, a newer database) is passed over: the rest are looked through.
                if let Ok(store) = Store::open(&info.dir) { stores.push((store, info)) }
            }
            let opened: Vec<(&Store, &LibraryInfo)> = stores.iter().map(|(store, info)| (store, *info)).collect();
            search(&opened, &typed, here.conversation, &here.info.id, Some(here.sources)).map_err(words)
        }
        "read_conversation" => {
            let id = args["id"].as_str().unwrap_or("").trim();
            if id.is_empty() { return Err("read_conversation 需要参数 id：search_conversations 给出的对话 ID。".into()) }
            if id == here.conversation { return Err("这就是正在进行的这次对话，它说过的都在上面，不用读。".into()) }
            let wanted: Vec<usize> = args["questions"].as_array().map(|items| items.iter().filter_map(|n| n.as_u64().and_then(|n| usize::try_from(n).ok())).collect()).unwrap_or_default();
            let most = args["maxChars"].as_u64().map_or(WINDOW_READ, |n| (n as usize).clamp(READ_MIN, READ_MAX));
            for info in &reach {
                let Ok(store) = Store::open(&info.dir) else { continue };
                let seen = if info.draft { store.conversation_info(id) } else { store.shown_conversation(id) };
                if seen.map_err(words)?.is_none() { continue }
                return read_here(&store, info, id, &wanted, most, &here.info.id, here.sources).map_err(words);
            }
            Err(format!("没有找到这次对话：{id}。以前的对话的 ID 用 search_conversations 查。"))
        }
        _ => Err(format!("{name} 不是读以前的对话的工具。")),
    }
}

/// What a conversation is about, in a few words for a row of `search`; a paper of the asking conversation's own library
/// with its label there (`sources`), by which the answer cites it.
fn about_said(about: &Value, sources: Option<&[Source]>) -> String {
    let title = |row: &Value| {
        let label = sources.and_then(|sources| sources.iter().find(|s| s.library.is_empty() && Some(s.paper_id.as_str()) == row["paperId"].as_str())).map_or_else(String::new, |s| format!("[{}]", s.label));
        row["title"].as_str().map_or_else(|| "（已不在库里）".to_string(), |title| format!("《{title}》{label}"))
    };
    match about["kind"].as_str() {
        Some("manuscript") => format!("写稿件{}", title(about)),
        Some("paper") => {
            let papers: Vec<String> = about["papers"].as_array().into_iter().flatten().map(title).collect();
            if papers.len() > 1 { format!("对读 {}", papers.join("、")) } else { format!("关于文献{}", papers.concat()) }
        }
        _ => "文献库的对话".into(),
    }
}

/// The conversations of `libraries` (each opened, its own first) that say every word of `typed`, but for `except`: the
/// latest `FOUND_MOST`, each with what it is about and, where it says the words, which question that was and the words
/// about them (`SaidAt::excerpt`). `own` is the id of the library asking; a row of another says which it is. With
/// `sources` (the window's assistant) the labels of an excerpt are written as that conversation's (`relabel`); without
/// (an agent outside), as they were said.
pub fn search(libraries: &[(&Store, &LibraryInfo)], typed: &str, except: &str, own: &str, mut sources: Option<&mut Vec<Source>>) -> Result<Value> {
    let lists = libraries.iter().map(|(store, info)| recalled(store, info, typed, except)).collect::<Result<Vec<_>>>()?;
    let all = merged(lists, usize::MAX);
    let total = all.len();
    let mut rows = vec![];
    for talk in all.into_iter().take(FOUND_MOST) {
        let Some((store, info)) = libraries.iter().find(|(_, info)| info.id == talk.library) else { continue };
        let labelled = sources.as_deref().filter(|_| talk.library == own).map(Vec::as_slice);
        let mut row = json!({"id": talk.info.id, "title": talk.info.title, "updatedAt": talk.info.updated_at, "about": about_said(&about(store, &talk.info.paper_id)?, labelled), "questions": talk.info.questions});
        if talk.library != own { row["library"] = json!(talk.library_name) }
        let conversation = store.conversation(&talk.info.id)?.unwrap_or_default();
        if let Some(said) = &talk.said {
            // Counted as `read` counts them: the question it was asked in, or answered under.
            let question = conversation.transcript.items.iter().take(said.item + 1).filter(|item| matches!(item, Said::User { .. })).count().max(1);
            row["question"] = json!(question);
            row["said"] = json!(if said.answer { "回答" } else { "提问" });
            row["excerpt"] = json!(said.excerpt);
        }
        if let Some(sources) = sources.as_deref_mut() { relabel(&mut row, &conversation.transcript.sources, (&info.id, &info.name), own, sources) }
        rows.push(row);
    }
    let mut out = json!({"query": typed, "total": total, "conversations": rows});
    if total == 0 {
        out["note"] = json!("以前的对话里没有同时说到这些词的。可以换一个说法或少用几个词再找；仍然没有，就如实告诉用户没有找到，不要凭印象编。");
    } else if total > FOUND_MOST {
        out["note"] = json!(format!("共有 {total} 次对话说到这些词，这里只列出最近的 {FOUND_MOST} 次；要找更早的，换更具体的词。"));
    }
    Ok(out)
}

/// `read` for the window's assistant: the conversation `id` of `info` (opened as `store`) with its labels written as the
/// asking conversation's (`relabel`; `own` is its library's id), and without what that conversation does not need: the
/// citations listed apart (the text has them, and `sources` says each label's paper) and the library when it is its own.
pub fn read_here(store: &Store, info: &LibraryInfo, id: &str, wanted: &[usize], most: usize, own: &str, sources: &mut Vec<Source>) -> Result<Value> {
    let mut out = read(store, info, id, wanted, most)?;
    let old: Vec<Source> = serde_json::from_value(out["sources"].take()).unwrap_or_default();
    for message in out["messages"].as_array_mut().into_iter().flatten() {
        if let Some(row) = message.as_object_mut() { row.remove("citations"); }
    }
    if info.id == own && let Some(row) = out.as_object_mut() { row.remove("library"); }
    relabel(&mut out, &old, (&info.id, &info.name), own, sources);
    let here = if info.id == own { "" } else { info.id.as_str() };
    ai::add_labels_of(&mut out, sources, here);
    Ok(out)
}

/// The keys of what was said, in a result of `search` or `read`, whose text may cite by a label.
const SAID: [&str; 5] = ["text", "call", "result", "excerpt", "label"];

/// The labels an earlier conversation cited by, as the conversation asking's: each paper of `old` (that conversation's
/// sources) whose label `value` names is found among `sources` as the library `home` (its id and name, the one that
/// conversation is in) holds it, or joins them under a label after the highest in use (`ai::add_sources_of`), and
/// every label written in what was said (`SAID`, and the conversation's title) is written as its label here; `sources`
/// in `value` is then those papers by their labels here. `own` is the asking conversation's library: a paper of it is
/// its own (`Source::library` empty), any other is read elsewhere. A label cited that the earlier conversation itself
/// did not know is written `P?`: it named no paper then, and must not name one now.
pub fn relabel(value: &mut Value, old: &[Source], home: (&str, &str), own: &str, sources: &mut Vec<Source>) {
    let mut named: HashSet<String> = HashSet::new();
    let mut cited: HashSet<String> = HashSet::new();
    walk_said(value, true, &mut |text| {
        named.extend(ai::labels_in(text));
        cited.extend(ai::citations(text).into_iter().map(|citation| citation.label.to_ascii_uppercase()));
        None
    });
    let mut map: HashMap<String, String> = HashMap::new();
    let mut given: Vec<Value> = vec![];
    for source in old {
        let label = source.label.to_ascii_uppercase();
        if !named.contains(&label) || map.contains_key(&label) { continue }
        let (library, name) = if source.library.is_empty() { home } else { (source.library.as_str(), source.library_name.as_str()) };
        let (library, name) = if library == own { ("", "") } else { (library, name) };
        if !sources.iter().any(|s| s.paper_id == source.paper_id && s.library == library) {
            ai::add_sources_of(sources, library, name, &[(source.paper_id.clone(), source.title.clone())]);
        }
        let Some(now) = sources.iter().find(|s| s.paper_id == source.paper_id && s.library == library) else { continue };
        map.insert(label, now.label.clone());
        let mut row = json!({"label": now.label, "title": now.title});
        if !now.library_name.is_empty() { row["libraryName"] = json!(now.library_name) }
        given.push(row);
    }
    for label in cited { map.entry(label).or_insert_with(|| "P?".into()); }
    if !map.is_empty() { walk_said(value, true, &mut |text| Some(relabelled(text, &map))) }
    if let Some(row) = value.as_object_mut() && row.contains_key("sources") { row.insert("sources".into(), Value::Array(given)); }
}

/// Every text of what was said in `value` (`SAID`; and its `title` at the top, a conversation's first question), handed
/// to `each`, and written back where it gives one.
fn walk_said(value: &mut Value, top: bool, each: &mut dyn FnMut(&str) -> Option<String>) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|item| walk_said(item, false, each)),
        Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                match item {
                    Value::String(text) if SAID.contains(&key.as_str()) || (top && key == "title") => {
                        if let Some(new) = each(text) { *text = new }
                    }
                    // A paper's title and what a conversation is about are no one's words.
                    Value::Object(_) | Value::Array(_) if !matches!(key.as_str(), "sources" | "about") => walk_said(item, false, each),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// `text` with every label `map` holds (upper-cased) written as it says: the labels `ai::labels_in` reads, a `P` and
/// digits standing as a word of their own, in brackets or bare.
fn relabelled(text: &str, map: &HashMap<String, String>) -> String {
    let bytes = text.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let (mut out, mut from, mut at) = (String::with_capacity(text.len()), 0, 0);
    while at < bytes.len() {
        let b = bytes[at];
        if matches!(b, b'P' | b'p') && (at == 0 || !word(bytes[at - 1])) {
            let digits = bytes[at + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 0 && !bytes.get(at + 1 + digits).is_some_and(|&b| word(b)) && let Some(now) = map.get(&format!("P{}", &text[at + 1..at + 1 + digits])) {
                out.push_str(&text[from..at]);
                out.push_str(now);
                at += 1 + digits;
                from = at;
                continue;
            }
        }
        at += 1;
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{Said, Transcript};
    use crate::model::Paper;
    use crate::store::Conversation;

    fn looked(typed: &str) -> Vec<String> {
        words(typed)
    }

    #[test]
    fn an_excerpt_is_one_line_about_the_first_word_found() {
        // Short enough: all of it, the lines joined, every word marked in any case.
        let (line, marks) = excerpt("Auxin moves\n\ndown the root.\nAUXIN again", &looked("auxin root"));
        assert_eq!(line, "Auxin moves down the root. AUXIN again");
        assert_eq!(marks.iter().map(|mark| &line[mark.clone()]).collect::<Vec<_>>(), ["Auxin", "root", "AUXIN"]);
        // Far into a long text: cut before it at the start of a word, and after it.
        let long = format!("{} the PIN1 carrier matters {}", "word ".repeat(40), "tail ".repeat(80));
        let (line, marks) = excerpt(&long, &looked("pin1"));
        assert!(line.starts_with("…word ") && line.ends_with('…'), "{line}");
        assert_eq!(&line[marks[0].clone()], "PIN1");
        assert!(line.find("PIN1").unwrap() < 40 && line.chars().count() <= EXCERPT + 2, "{line}");
        // Chinese: a letter is two columns, and a cut is never inside one.
        let chinese = format!("{}生长素在根毛里的运输{}", "前文".repeat(30), "后文".repeat(90));
        let (line, marks) = excerpt(&chinese, &looked("生长素 运输"));
        assert!(line.starts_with('…') && line.ends_with('…'));
        assert_eq!(marks.iter().map(|mark| &line[mark.clone()]).collect::<Vec<_>>(), ["生长素", "运输"]);
        assert!(line.chars().count() <= EXCERPT / 2 + 2);
        // Words over one another are one mark; a text without them gives its beginning.
        let (line, marks) = excerpt("root hairs", &looked("root roo oot"));
        assert_eq!((marks.len(), marks[0].clone()), (1, 0..4), "{line}");
        let (line, marks) = excerpt("nothing of it here", &looked("auxin"));
        assert_eq!((line.as_str(), marks.len()), ("nothing of it here", 0));
        assert_eq!(excerpt("", &looked("auxin")).0, "");
    }

    #[test]
    fn what_was_said_is_read_as_it_is_shown() {
        // An answer without its Markdown.
        let said = said_at(2, true, "## Findings\n\n- **Auxin** is carried by `PIN1`.", &looked("auxin pin1"));
        assert_eq!((said.item, said.answer), (2, true));
        assert_eq!(said.marks.iter().map(|mark| &said.excerpt[mark.clone()]).collect::<Vec<_>>(), ["Auxin", "PIN1"]);
        assert!(!said.excerpt.contains('*') && !said.excerpt.contains('`') && !said.excerpt.contains('#'), "{}", said.excerpt);
        // A question's quoted passage without its marks.
        let said = said_at(0, false, "> the root hair grows\n\nwhy does it grow?", &looked("grows"));
        assert_eq!(said.excerpt, "the root hair grows why does it grow?");
        assert!(!said.answer);
        assert_eq!(holds("The Root HAIR", &looked("root hair leaf")), 2);
    }

    fn library(name: &str, draft: bool) -> LibraryInfo {
        let dir = std::env::temp_dir().join(format!("wisp-test-talks-{name}-{}", crate::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        LibraryInfo { id: format!("L-{name}"), name: name.into(), draft, dir, ..Default::default() }
    }

    fn save(store: &mut Store, about: &str, question: &str, answer: &str, at: &str) -> String {
        let transcript = Transcript { items: vec![Said::User { text: question.into(), images: vec![], files: vec![], prompt: String::new() }, Said::Answer { text: answer.into() }], ..Default::default() };
        let mut conversation = Conversation { paper_id: about.into(), transcript, ..Default::default() };
        store.save_conversation(&mut conversation).unwrap();
        store.set_conversation_time(&conversation.id, at).unwrap();
        conversation.id
    }

    #[test]
    fn the_conversations_of_several_libraries_are_one_list() {
        let (roots, leaves, draft) = (library("roots", false), library("leaves", false), library("draft", true));
        let (first, second, third, beside) = {
            let mut store = Store::open(&roots.dir).unwrap();
            let paper = store.add_paper(Paper { title: "Root hairs".into(), ..Default::default() }).unwrap();
            let first = save(&mut store, "", "what carries auxin?", "PIN1 carries auxin out of the cell", "2026-11-01T08:00:00Z");
            let second = save(&mut store, &paper.id, "how were the hairs measured?", "under a microscope", "2026-11-03T08:00:00Z");
            let mut leaves_store = Store::open(&leaves.dir).unwrap();
            let third = save(&mut leaves_store, "", "stomata and auxin", "they open with light", "2026-11-02T08:00:00Z");
            // A conversation not yet a library: with the library, and beside a manuscript of its own.
            let mut draft_store = Store::open(&draft.dir).unwrap();
            save(&mut draft_store, "", "an idea about cytokinin", "worth a look", "2026-11-04T08:00:00Z");
            let beside = save(&mut draft_store, "M-1", "tighten the abstract on auxin", "done", "2026-11-05T08:00:00Z");
            (first, second, third, beside)
        };
        let shelf = [&roots, &leaves];
        let all = merged(shelf.iter().map(|info| latest(info, 10).unwrap()).collect(), 10);
        assert_eq!(all.iter().map(|talk| (talk.library_name.as_str(), talk.info.id.as_str())).collect::<Vec<_>>(), [("roots", second.as_str()), ("leaves", third.as_str()), ("roots", first.as_str())]);
        assert_eq!(all[0].info.about, "Root hairs");
        assert!(all.iter().all(|talk| talk.said.is_none()));
        // The latest of each, and of them all.
        assert_eq!(latest(&roots, 1).unwrap().len(), 1);
        assert_eq!(merged(shelf.iter().map(|info| latest(info, 10).unwrap()).collect(), 2).len(), 2);
        // Found by what was said, with the place: the answer of the first, the question of the third.
        let found = merged([&roots, &leaves, &draft].iter().map(|info| saying(info, "AUXIN").unwrap()).collect(), 10);
        assert_eq!(found.iter().map(|talk| talk.info.id.as_str()).collect::<Vec<_>>(), [beside.as_str(), third.as_str(), first.as_str()]);
        let said = found[2].said.as_ref().unwrap();
        assert_eq!((said.item, said.answer), (0, false));
        assert_eq!(&said.excerpt[said.marks[0].clone()], "auxin");
        // The one that holds more of the words, where two things said hold some.
        let both = saying(&roots, "pin1 auxin").unwrap();
        assert_eq!((both.len(), both[0].said.as_ref().map(|said| (said.item, said.answer))), (1, Some((1, true))));
        // By the paper's title alone: found, with no place in it; a word of the search that was said has one.
        let titled = saying(&roots, "root").unwrap();
        assert_eq!((titled.len(), titled[0].info.id.as_str(), titled[0].said.is_none()), (1, second.as_str(), true));
        assert_eq!(saying(&roots, "root hairs").unwrap()[0].said.as_ref().map(|said| said.item), Some(0));
        // A conversation not yet a library is one row, the latest that says the words.
        assert_eq!(saying(&draft, "cytokinin").unwrap().len(), 1);
        assert!(saying(&draft, "stomata").unwrap().is_empty() && saying(&roots, "  ").unwrap().is_empty());
        for info in [roots, leaves, draft] { std::fs::remove_dir_all(info.dir).ok(); }
    }

    fn asked(text: &str) -> Said {
        Said::User { text: text.into(), images: vec![], files: vec![], prompt: String::new() }
    }

    fn kept(store: &mut Store, about: &str, items: Vec<Said>, sources: Vec<Source>) -> String {
        let mut conversation = Conversation { paper_id: about.into(), transcript: Transcript { items, sources, ..Default::default() }, ..Default::default() };
        store.save_conversation(&mut conversation).unwrap();
        conversation.id
    }

    #[test]
    fn a_conversation_is_read_as_it_was_said() {
        let info = library("read", false);
        let mut store = Store::in_memory(&info.dir).unwrap();
        let paper = store.add_paper(Paper { title: "Root hairs".into(), authors: "Zhang, Wei".into(), year: Some(2024), ..Default::default() }).unwrap();
        let supplement = info.dir.join("s1.pdf");
        std::fs::write(&supplement, "%PDF-1.4").unwrap();
        let supplement = store.import_file(&paper.id, &supplement, "supplement").unwrap();
        let pasted = crate::pasted::save(&info.dir, "a long log").unwrap();
        let sources = vec![
            Source { label: "P1".into(), paper_id: paper.id.clone(), title: "Root hairs".into(), ..Default::default() },
            Source { label: "P2".into(), paper_id: "P-there".into(), title: "Leaves".into(), library: "L-other".into(), library_name: "叶".into() },
            Source { label: "P3".into(), paper_id: "P-unnamed".into(), title: "Not named".into(), library: "L-other".into(), library_name: "叶".into() },
        ];
        let id = kept(&mut store, &paper.id, vec![
            Said::User { text: "[P1 p.2 \"Hairs grow.\"]\n[@Zhang2024] 的这句怎么看？".into(), images: vec!["I1".into(), "I2".into()], files: vec![pasted.relative.clone(), "/elsewhere/draft.docx".into()], prompt: "发给模型的话".into() },
            Said::Tool { call: "检索全文：root hair".into(), result: "3 条结果".into(), failed: false, images: vec![], input: String::new(), output: String::new() },
            Said::Tool { call: "阅读全文：P2".into(), result: "没有保存全文".into(), failed: true, images: vec![], input: String::new(), output: String::new() },
            Said::Answer { text: "它们会长 [P1 p.5 \"They elongate.\"]，补充材料也说 [P1 S1 p.4]，另见 [P2] 和 [P1 p.0]、[P9]。".into() },
            asked("那叶子呢？"),
            Said::Answer { text: "没有提到。".into() },
        ], sources);
        store.save_conversation_image(&id, "I1", "image/png", &[1, 2, 3]).unwrap();
        let got = read(&store, &info, &id, &[], READ_CHARS).unwrap();
        assert_eq!((got["id"].as_str(), got["library"]["id"].as_str(), got["questions"].as_u64()), (Some(id.as_str()), Some("L-read"), Some(2)));
        assert_eq!(got["about"], json!({"kind": "paper", "papers": [{"paperId": paper.id, "title": "Root hairs"}]}));
        assert!(got["title"].as_str().unwrap().contains("怎么看"));
        let messages = got["messages"].as_array().unwrap();
        assert_eq!(messages.iter().map(|m| (m["role"].as_str().unwrap(), m["question"].as_u64().unwrap())).collect::<Vec<_>>(), [("user", 1), ("tool", 1), ("tool", 1), ("assistant", 1), ("user", 2), ("assistant", 2)]);
        // The question: as it reads, the passage it was about, the paper it names, and what went with it, by where it is.
        let question = &messages[0];
        assert!(question["text"].as_str().unwrap().ends_with("@Zhang2024 的这句怎么看？"), "{question}");
        assert_eq!(question["citations"], json!([{"label": "P1", "paperId": paper.id, "page": 2, "quote": "Hairs grow."}]));
        assert_eq!(question["mentions"], json!([{"text": "@Zhang2024", "kind": "paper", "paperId": paper.id}]));
        assert_eq!(question["images"], json!([{"id": "I1", "mediaType": "image/png", "bytes": 3}, {"id": "I2", "missing": true}]));
        assert_eq!(question["files"], json!([{"path": pasted.relative, "inLibrary": true}, {"path": "/elsewhere/draft.docx", "inLibrary": false, "missing": true}]));
        assert!(!got.to_string().contains("发给模型的话"));
        // What the tools did is a record.
        assert_eq!(messages[1], json!({"role": "tool", "question": 1, "call": "检索全文：root hair", "result": "3 条结果"}));
        assert_eq!(messages[2]["failed"], true);
        // The answer's citations, each with what it says and nothing it does not.
        assert_eq!(messages[3]["citations"], json!([
            {"label": "P1", "paperId": paper.id, "page": 5, "quote": "They elongate."},
            {"label": "P1", "paperId": paper.id, "file": "S1", "resourceId": supplement.id, "page": 4},
            {"label": "P2", "paperId": "P-there", "library": "L-other"},
            {"label": "P1", "paperId": paper.id},
            {"label": "P9"},
        ]));
        assert!(messages[5].get("citations").is_none() && messages[4].get("images").is_none());
        // The papers it names, not every one the conversation knew.
        assert_eq!(got["sources"].as_array().unwrap().iter().map(|s| (s["label"].as_str().unwrap(), s["libraryName"].as_str())).collect::<Vec<_>>(), [("P1", None), ("P2", Some("叶"))]);
        assert!(got["omitted"] == json!([]) && got.get("note").is_none());
        // What went with it was not copied anywhere, and the conversation is as it was.
        assert_eq!(std::fs::read_dir(info.dir.join(crate::pasted::FOLDER)).unwrap().count(), 1);
        assert_eq!(store.conversation(&id).unwrap().unwrap().transcript.items.len(), 6);
        std::fs::remove_dir_all(info.dir).ok();
    }

    #[test]
    fn a_long_conversation_is_given_in_part_and_says_so() {
        let info = library("long", false);
        let mut store = Store::in_memory(&info.dir).unwrap();
        let long = |c: &str| c.repeat(600);
        let items = (1..=4).flat_map(|n| [asked(&format!("第 {n} 问")), Said::Answer { text: long("答") }]).collect();
        let id = kept(&mut store, "", items, vec![]);
        let numbers = |got: &Value| got["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").map(|m| m["question"].as_u64().unwrap()).collect::<Vec<_>>();
        // Whole, it is the latest questions that stay, in the order they were asked, and the rest are named.
        let got = read(&store, &info, &id, &[], 1300).unwrap();
        assert_eq!((numbers(&got), got["omitted"].clone(), got["questions"].as_u64(), got["about"]["kind"].as_str()), (vec![3, 4], json!([1, 2]), Some(4), Some("library")));
        assert!(got["note"].as_str().unwrap().contains("omitted"));
        // The numbers of `omitted`, as they are, read the rest; of those asked for, the first stay.
        let rest = read(&store, &info, &id, &[1, 2], 1300).unwrap();
        assert!(numbers(&rest) == [1, 2] && rest["omitted"] == json!([]) && rest.get("note").is_none());
        assert_eq!((numbers(&read(&store, &info, &id, &[4, 1, 3], 1300).unwrap()), read(&store, &info, &id, &[4, 1, 3], 1300).unwrap()["omitted"].clone()), (vec![1, 3], json!([4])));
        // One question longer than that by itself: its tools' lines go, then the end of its text, and both are counted.
        let one = kept(&mut store, "", vec![asked("问"), Said::Tool { call: "检索全文".into(), result: String::new(), failed: false, images: vec![], input: String::new(), output: String::new() }, Said::Answer { text: long("甲") }, Said::Answer { text: long("乙") }], vec![]);
        let cut = read(&store, &info, &one, &[], 1000).unwrap();
        let messages = cut["messages"].as_array().unwrap();
        assert_eq!(messages.iter().map(|m| m["text"].as_str().unwrap().chars().count()).collect::<Vec<_>>(), [1, 600, 399]);
        assert_eq!((messages[1].get("cutChars"), messages[2]["cutChars"].as_u64()), (None, Some(201)));
        assert!(cut["note"].as_str().unwrap().contains("1 条工具调用") && cut["note"].as_str().unwrap().contains("201"));
        assert_eq!(read(&store, &info, &one, &[], 2000).unwrap()["messages"].as_array().unwrap().len(), 4);
        // A number the conversation does not have.
        for out in [0, 5] { assert!(read(&store, &info, &id, &[out], 1300).unwrap_err().to_string().contains("4 个问题")) }
        std::fs::remove_dir_all(info.dir).ok();
    }

    fn source(label: &str, paper: &str, title: &str) -> Source {
        Source { label: label.into(), paper_id: paper.into(), title: title.into(), ..Default::default() }
    }

    #[test]
    fn an_earlier_conversation_cites_by_the_labels_of_this_one() {
        // The earlier one called Root hairs P3 and Leaves P7; here Root hairs is P7 and Leaves is not known yet.
        let old = vec![source("P3", "P-root", "Root hairs"), source("P7", "P-leaf", "Leaves"), source("P8", "P-unsaid", "Unsaid")];
        let mut here = vec![source("P7", "P-root", "Root hairs"), source("P9", "P-other", "Other")];
        let mut value = json!({
            "title": "P3 讲了什么？",
            "messages": [
                {"role": "assistant", "text": "根毛会伸长 [P3 p.5 \"They elongate.\"]，叶片见 **P7**；P450 和 p53、MP3 不是标签，[P2] 当时就指不到。"},
                {"role": "tool", "call": "阅读全文：P3", "result": "读了 2 页"},
            ],
            "about": {"kind": "paper", "papers": [{"paperId": "P-root", "title": "P3 in the title of a paper"}]},
            "sources": [],
        });
        relabel(&mut value, &old, ("L-1", "根"), "L-1", &mut here);
        let text = value["messages"][0]["text"].as_str().unwrap();
        // Swapped in one pass: the old P3 is P7 here, and the old P7 a new label after the highest in use.
        assert_eq!(text, "根毛会伸长 [P7 p.5 \"They elongate.\"]，叶片见 **P10**；P450 和 p53、MP3 不是标签，[P?] 当时就指不到。");
        assert_eq!((value["title"].as_str(), value["messages"][1]["call"].as_str()), (Some("P7 讲了什么？"), Some("阅读全文：P7")));
        assert_eq!(here.last().unwrap(), &source("P10", "P-leaf", "Leaves"));
        // A paper's title is no one's words; the papers it named, by their labels here, and only those.
        assert_eq!(value["about"]["papers"][0]["title"], "P3 in the title of a paper");
        assert_eq!(value["sources"], json!([{"label": "P7", "title": "Root hairs"}, {"label": "P10", "title": "Leaves"}]));
        // Read from the home page, a library's paper is one read elsewhere: the library goes with its label.
        let mut home = vec![];
        let mut value = json!({"excerpt": "见 [P3]"});
        relabel(&mut value, &old, ("L-1", "根"), "D-home", &mut home);
        assert_eq!((value["excerpt"].as_str(), home[0].library.as_str(), home[0].library_name.as_str()), (Some("见 [P1]"), "L-1", "根"));
        // And a paper the earlier conversation had read in another library keeps that library, or is this one's own.
        let mut mine = vec![];
        let elsewhere = vec![Source { library: "L-2".into(), library_name: "叶".into(), ..source("P1", "P-x", "X") }];
        let mut value = json!({"text": "[P1]"});
        relabel(&mut value, &elsewhere, ("D-old", "草稿"), "L-2", &mut mine);
        assert_eq!((value["text"].as_str(), mine[0].library.as_str()), (Some("[P1]"), ""));
    }

    #[test]
    fn the_window_looks_back_on_what_its_history_shows() {
        let info = library("back", false);
        let mut store = Store::open(&info.dir).unwrap();
        let kept_paper = store.add_paper(Paper { title: "Kept".into(), ..Default::default() }).unwrap();
        let binned = store.add_paper(Paper { title: "Binned".into(), ..Default::default() }).unwrap();
        let manuscript = store.create_manuscript("稿件", "zh").unwrap();
        let gone = store.create_manuscript("删掉的稿件", "zh").unwrap();
        let ids: Vec<String> = [("", "2026-11-01"), (kept_paper.id.as_str(), "2026-11-02"), (binned.id.as_str(), "2026-11-03"), (manuscript.id.as_str(), "2026-11-04"), (gone.id.as_str(), "2026-11-05"), ("", "2026-11-06")]
            .iter().map(|(about, day)| save(&mut store, about, "说到 zeitgeber 的问题", "zeitgeber 是授时因子", &format!("{day}T08:00:00Z"))).collect();
        store.trash_paper(&binned.id).unwrap();
        store.remove_manuscript(&gone.id).unwrap();
        // The library's, a paper's, a manuscript's; not the paper in the trash, not the manuscript taken out, not the one asking.
        let found: Vec<String> = recalled(&store, &info, "zeitgeber", &ids[5]).unwrap().into_iter().map(|talk| talk.info.id).collect();
        assert_eq!(found, [ids[3].clone(), ids[1].clone(), ids[0].clone()]);
        assert!(store.shown_conversation(&ids[2]).unwrap().is_none() && store.shown_conversation(&ids[3]).unwrap().is_some());
        std::fs::remove_dir_all(info.dir).ok();
    }

    #[test]
    fn each_assistant_reaches_its_own_conversations() {
        let root = std::env::temp_dir().join(format!("wisp-test-reach-{}", crate::model::new_id("T")));
        let roots = crate::libraries::create(&root, "根", "", "blue").unwrap();
        let leaves = crate::libraries::create(&root, "叶", "", "blue").unwrap();
        let home = crate::libraries::create_draft(&root, "首页").unwrap();
        let (asking, earlier, other) = {
            let mut store = Store::open(&roots.dir).unwrap();
            let paper = store.add_paper(Paper { title: "Root hairs".into(), ..Default::default() }).unwrap();
            let asking = save(&mut store, "", "上次说的 zeitgeber 是什么？", "", "2026-11-03T08:00:00Z");
            let earlier = kept(&mut store, "", vec![asked("zeitgeber 在根里？"), Said::Answer { text: "是，见 [P4 p.2 \"Clocks tick.\"]".into() }], vec![source("P4", &paper.id, "Root hairs")]);
            let other = save(&mut Store::open(&leaves.dir).unwrap(), "", "叶里的 zeitgeber", "光", "2026-11-02T08:00:00Z");
            (asking, earlier, other)
        };
        // Inside a library: its own, not the one asking, not another library's.
        let mut sources = vec![source("P1", "P-something", "Something")];
        let mut here = Here { root: &root, info: &roots, conversation: &asking, sources: &mut sources };
        let found = call_here(&mut here, "search_conversations", &json!({"query": "zeitgeber"})).unwrap();
        assert_eq!(found["conversations"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap()).collect::<Vec<_>>(), [earlier.as_str()]);
        assert_eq!((found["conversations"][0]["question"].as_u64(), found["conversations"][0].get("library")), (Some(1), None));
        assert!(call_here(&mut here, "read_conversation", &json!({"id": other})).unwrap_err().contains("没有找到这次对话"));
        assert!(call_here(&mut here, "read_conversation", &json!({"id": asking})).unwrap_err().contains("正在进行"));
        // Read: the citation is this conversation's label, a new one; the citations listed apart are gone.
        let read = call_here(&mut here, "read_conversation", &json!({"id": earlier})).unwrap();
        assert_eq!(read["messages"][1]["text"], "是，见 [P2 p.2 \"Clocks tick.\"]");
        assert!(read["messages"][1].get("citations").is_none() && read.get("library").is_none());
        assert_eq!(read["sources"], json!([{"label": "P2", "title": "Root hairs"}]));
        assert_eq!(sources.iter().map(|s| (s.label.as_str(), s.library.as_str())).collect::<Vec<_>>(), [("P1", ""), ("P2", "")]);
        // From the home page: every library's, each saying which; read with the library along with the label.
        let mut sources = vec![];
        let mut here = Here { root: &root, info: &home, conversation: "", sources: &mut sources };
        let found = call_here(&mut here, "search_conversations", &json!({"query": "zeitgeber"})).unwrap();
        let rows: Vec<(&str, &str)> = found["conversations"].as_array().unwrap().iter().map(|row| (row["id"].as_str().unwrap(), row["library"].as_str().unwrap())).collect();
        assert_eq!(rows.len(), 3);
        assert!(rows.contains(&(other.as_str(), "叶")) && rows.contains(&(earlier.as_str(), "根")));
        let read = call_here(&mut here, "read_conversation", &json!({"id": earlier})).unwrap();
        assert_eq!((read["library"]["name"].as_str(), read["sources"][0]["libraryName"].as_str()), (Some("根"), Some("根")));
        assert_eq!((sources[0].library.as_str(), sources[0].label.as_str()), (roots.id.as_str(), "P1"));
        // Nothing found is said, with what to do.
        let mut sources = vec![];
        let mut here = Here { root: &root, info: &roots, conversation: "", sources: &mut sources };
        assert!(call_here(&mut here, "search_conversations", &json!({"query": "从来没说过"})).unwrap()["note"].as_str().unwrap().contains("不要凭印象编"));
        assert!(call_here(&mut here, "search_conversations", &json!({})).unwrap_err().contains("query"));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn what_a_conversation_is_about_and_one_that_cannot_be_read() {
        let info = library("about", false);
        let mut store = Store::in_memory(&info.dir).unwrap();
        let first = store.add_paper(Paper { title: "One".into(), ..Default::default() }).unwrap();
        // Several papers side by side, one of them gone since.
        let beside = kept(&mut store, &format!("{}+P-gone", first.id), vec![asked("比较这两篇")], vec![]);
        assert_eq!(read(&store, &info, &beside, &[], READ_CHARS).unwrap()["about"], json!({"kind": "paper", "papers": [{"paperId": first.id, "title": "One"}, {"paperId": "P-gone", "missing": true}]}));
        let manuscript = store.create_manuscript("稿件", "zh").unwrap();
        let writing = kept(&mut store, &manuscript.id, vec![asked("写引言")], vec![]);
        assert_eq!(read(&store, &info, &writing, &[], READ_CHARS).unwrap()["about"], json!({"kind": "manuscript", "manuscriptId": manuscript.id, "title": "稿件"}));
        // One no build here can read is said, not given as empty.
        store.db.execute("UPDATE conversations SET body = '{\"items\":[{\"kind\":\"later\"}]}' WHERE id = ?1", [&writing]).unwrap();
        assert!(read(&store, &info, &writing, &[], READ_CHARS).unwrap_err().to_string().contains("读不出来"));
        assert!(read(&store, &info, "C-none", &[], READ_CHARS).unwrap_err().to_string().contains("没有这次对话"));
        std::fs::remove_dir_all(info.dir).ok();
    }

    #[test]
    fn a_short_conversation_named_in_a_question_is_given_whole() {
        let info = library("quoted", false);
        let mut store = Store::in_memory(&info.dir).unwrap();
        let root = store.add_paper(Paper { title: "Root hairs".into(), ..Default::default() }).unwrap();
        let leaf = store.add_paper(Paper { title: "Leaves".into(), ..Default::default() }).unwrap();
        let id = kept(
            &mut store,
            &root.id,
            vec![
                asked("它讲了什么？"),
                Said::Answer { text: "先查一下。".into() },
                Said::Tool { call: "阅读全文：P1".into(), result: "读了 2 页".into(), failed: false, images: vec![], input: String::new(), output: String::new() },
                Said::Answer { text: "根毛会伸长 [P1 p.5 \"They elongate.\"]。".into() },
                asked("和 [@Li2019] 比呢？"),
                Said::Answer { text: "叶片不同，见 P2。".into() },
            ],
            vec![source("P1", &root.id, "Root hairs"), source("P2", &leaf.id, "Leaves")],
        );
        // Here the leaves' paper is P1 already, and the root hairs' not known.
        let mut here = vec![source("P1", &leaf.id, "Leaves")];
        let seen = quoted(&store, &info, &id, QUOTED_CHARS, &info.id, &mut here).unwrap().unwrap();
        assert!(seen.whole());
        assert_eq!((seen.id.as_str(), seen.title.as_str(), seen.questions), (id.as_str(), "它讲了什么？", 2));
        // The pieces of an answer are one answer, the tool's line is left out, and the labels are this conversation's.
        assert_eq!(seen.turns[0], mention::TalkTurn { number: 1, question: "它讲了什么？".into(), question_left: 0, answer: "先查一下。\n\n根毛会伸长 [P2 p.5 \"They elongate.\"]。".into(), answer_left: 0 });
        assert_eq!((seen.turns[1].question.as_str(), seen.turns[1].answer.as_str()), ("和 @Li2019 比呢？", "叶片不同，见 P1。"));
        assert_eq!(seen.cited, vec![("P2".to_string(), "Root hairs".to_string()), ("P1".to_string(), "Leaves".to_string())]);
        assert_eq!(here.last().unwrap(), &source("P2", &root.id, "Root hairs"));
        // What it was about is said with the label the paper has here.
        assert_eq!(seen.about, "关于文献《Root hairs》[P2]");
        let note = mention::note(&[mention::Thing::Talk(seen.clone())]);
        assert!(note.contains(&format!("以前的对话「它讲了什么？」（ID {id}，关于文献《Root hairs》[P2]")) && note.contains("共 2 问）：下面是它的全部问答。"), "{note}");
        assert!(note.contains("第 2 问：和 @Li2019 比呢？\n答：叶片不同，见 P1。\n>>>") && note.contains("[P2] Root hairs；[P1] Leaves") && !note.contains("read_conversation"), "{note}");
        assert_eq!(mention::resolve("接着 [@conversation:C-1] 说", |_| Some(mention::Thing::Talk(seen.clone())), false).0, "接着 以前的对话「它讲了什么？」 说");
        // With no room it is named only; one that no 历史 lists is not found.
        let named = quoted(&store, &info, &id, 0, &info.id, &mut here).unwrap().unwrap();
        assert!(named.turns.is_empty() && mention::note(&[mention::Thing::Talk(named)]).contains(&format!("用 read_conversation 读（id 填 {id}）")));
        store.trash_paper(&root.id).unwrap();
        assert!(quoted(&store, &info, &id, QUOTED_CHARS, &info.id, &mut here).unwrap().is_none());
        assert!(quoted(&store, &info, "C-none", QUOTED_CHARS, &info.id, &mut here).unwrap().is_none());
        std::fs::remove_dir_all(info.dir).ok();
    }

    #[test]
    fn a_long_conversation_named_in_a_question_keeps_to_its_room() {
        let info = library("fitted", false);
        let mut store = Store::in_memory(&info.dir).unwrap();
        // Twelve questions, each answered at length: some 24,000 characters in all.
        let mut items = vec![];
        for n in 1..=12 {
            items.push(asked(&format!("第{n}个问题：{}", "问".repeat(30))));
            items.push(Said::Answer { text: format!("回答{n}。{}", "答".repeat(if n == 3 { 40 } else { 2_000 })) });
        }
        let id = kept(&mut store, "", items, vec![]);
        let mut here = vec![];
        let seen = quoted(&store, &info, &id, QUOTED_CHARS, &info.id, &mut here).unwrap().unwrap();
        assert!(!seen.whole() && seen.given() <= QUOTED_CHARS && seen.given() > QUOTED_CHARS * 9 / 10, "{}", seen.given());
        // Every question is there whole, every answer by its beginning with what is left of it; a short answer is whole
        // and leaves its share to the others.
        assert_eq!(seen.turns.len(), 12);
        assert!(seen.turns.iter().all(|turn| turn.question_left == 0 && turn.answer.starts_with(&format!("回答{}。", turn.number))));
        assert_eq!(seen.turns[2].answer_left, 0);
        assert!(seen.turns[0].answer.chars().count() > QUOTED_ANSWER && seen.turns[0].answer_left + seen.turns[0].answer.chars().count() == 2_004);
        let note = mention::note(&[mention::Thing::Talk(seen)]);
        assert!(note.contains("下面只是摘录") && note.contains("（后面还有") && note.contains(&format!("用 read_conversation 读（id 填 {id}，questions 填")), "{note}");
        // With little room the questions stay and the latest answers have what is left.
        let seen = quoted(&store, &info, &id, 1_000, &info.id, &mut here).unwrap().unwrap();
        assert!(seen.given() <= 1_000 && seen.turns.len() == 12);
        assert!(seen.turns[0].answer.is_empty() && seen.turns[0].answer_left == 2_004 && seen.turns[11].answer.chars().count() >= QUOTED_ANSWER);
        assert!(mention::note(&[mention::Thing::Talk(seen)]).contains("答：（2004 字，没有摘录）"));
        // With less than the questions take, the earliest are left out and said to be.
        let seen = quoted(&store, &info, &id, 200, &info.id, &mut here).unwrap().unwrap();
        assert!(seen.given() <= 200 && seen.turns.len() < 12 && seen.turns.last().unwrap().number == 12);
        assert!(mention::note(&[mention::Thing::Talk(seen.clone())]).contains(&format!("（更早的 {} 问没有列出。）", 12 - seen.turns.len())));
        // The conversations of one question share what one question may carry, and those past the most have none.
        assert_eq!((quoted_room(1, 0), quoted_room(2, 1), quoted_room(4, 3), quoted_room(20, 7), quoted_room(20, 8)), (3_000, 3_000, 1_500, 750, 0));
        std::fs::remove_dir_all(info.dir).ok();
    }

    #[test]
    fn a_conversation_carried_over_says_which_paper_it_was_with() {
        let one = carried_note(&[("P1".into(), "Root  hairs".into())]);
        assert!(one.contains("在文献[P1]《Root hairs》的提问里进行的") && one.contains("「这篇文献」"), "{one}");
        // One the conversation never cited has no label to go by; several were read side by side.
        let several = carried_note(&[(String::new(), "Root hairs".into()), ("P2".into(), "Leaves".into())]);
        assert!(several.contains("在《Root hairs》、[P2]《Leaves》这几篇文献（对读）的提问里") && several.contains("「这几篇」"), "{several}");
        assert_eq!(carried_note(&[]), "");
    }

    #[test]
    fn a_cut_never_ends_inside_a_label() {
        assert_eq!(head("见 [P12 p.5 \"x\"] 和别的", 5), "见");
        assert_eq!(head("根毛 P12 很长", 5), "根毛");
        assert_eq!(head("根毛 [P1] 很长", 7), "根毛 [P1]");
        assert_eq!(head("短", 5), "短");
        // What is given cites no paper it did not: the label cut off names none here.
        let said = vec![("问".to_string(), format!("{}[P12 p.5]{}", "答".repeat(295), "完".repeat(4_000)))];
        let turns = fit(&said, 300);
        assert_eq!((turns[0].answer.chars().count(), turns[0].answer_left), (295, 4_009));
    }
}
