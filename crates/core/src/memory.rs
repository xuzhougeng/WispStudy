//! 记忆: what the person asked the assistant to keep to, in a sentence each, in one of two homes. 关于我 (`Scope::Me`)
//! goes with the person into every library: one Markdown file a memory in a `memory/` folder beside the settings file,
//! which the person may open and change by hand (as the skills are kept, `skill.rs`), never exported or shared with a
//! library. 关于这个文献库 (`Scope::Library`) goes with the library: a row of its own database (`memories`), with who
//! made it, so that in a shared library every member is given what any of them asked it to keep to. A manuscript's own
//! requirements are no memory: they are its `requirement`, and every other thing the app knows of the person has a home
//! of its own (术语表, a library's topic and criteria, the skills), each said once.
//!
//! A memory is written only on the person's action: one they typed in 设置 › 记忆, or one the assistant proposed on a
//! card (`offer::KINDS`, `remember`) and they took. A memory forgotten is not deleted: a library's is written into
//! `removed/forgotten-memories.md` of the library folder first, one of 关于我 moves into `memory/removed/`.
//!
//! What a conversation is given (`snapshot`) is taken when its context is built and stays as it was through it: it
//! goes after the documents (`ai::Context::memory`), so that a memory changed has the next conversation read the
//! documents from the service's cache all the same. A memory made in the middle of a conversation is told with the
//! next question (`told_later`) and is in the snapshot of the next conversation.
//!
//! A memory the person marked 写作时也带上 (`Memory::writing`) is also given to the actions of 写作 on a passage (润色,
//! 仿写, 换个说法, 译成…: `for_writing`); which memories those are is the person's to say, never guessed. Memories that
//! say one thing twice or contradict each other are put to the person by 整理 (`tidy.rs`), which writes nothing either.

use crate::store::Store;
use crate::time::now_iso;
use anyhow::{Context as _, Result, anyhow, bail};
use rusqlite::{OptionalExtension, params};
use std::path::{Path, PathBuf};

/// The table, made with the library's own. An older build leaves it alone.
pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS memories (
    -- `model::new_id`: the same in every copy of the library, so that a record of it can name it.
    id TEXT PRIMARY KEY NOT NULL,
    -- One sentence.
    body TEXT NOT NULL,
    -- Where it was said: the library, the conversation, the paper of a paper's conversation and the place among the
    -- conversation's items (`Origin`), apart by `|`; empty for one typed in 设置.
    origin TEXT NOT NULL DEFAULT '',
    -- Who made it (`Settings::member`): a shared library gives every member what any of them made.
    member TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    -- When a conversation was last given it; empty until then.
    used_at TEXT NOT NULL DEFAULT '',
    -- Kept but given to no conversation.
    off INTEGER NOT NULL DEFAULT 0
);
"#;

/// The folder 关于我 is kept in, beside the settings file.
pub const FOLDER: &str = "memory";
/// Where a forgotten memory goes: under `FOLDER` for 关于我, in the library folder for a library's.
const REMOVED: &str = "removed";
const FORGOTTEN: &str = "forgotten-memories.md";

/// The most a memory says, in characters: a memory is one sentence to keep to, not a note.
pub const LONGEST: usize = 400;

/// About how many tokens (`compact::text_tokens`) of memories a conversation is given at most. Those past it are
/// left out, the ones used least lately first (`snapshot`), and 设置 › 记忆 says how many.
pub const ROOM: usize = 1_500;

/// About how many tokens of memories an action of 写作 on a passage is given at most (`for_writing`): a request of a
/// paragraph or two, whose instructions are not to outweigh it.
pub const WRITING_ROOM: usize = 400;

/// How many days without being given or made a memory goes before 设置 › 记忆 shows it faded and at the end
/// (`Memory::stale`). Nothing is switched off or forgotten for it.
pub const STALE_DAYS: i64 = 60;

/// Which home a memory has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    /// 关于我: the person, in every library.
    #[default]
    Me,
    /// 关于这个文献库: the library it is kept in.
    Library,
}

impl Scope {
    /// How a card's button names it (`offer`).
    pub fn key(self) -> &'static str {
        match self {
            Scope::Me => "me",
            Scope::Library => "library",
        }
    }

    pub fn from_key(key: &str) -> Option<Scope> {
        match key.trim() {
            "me" => Some(Scope::Me),
            "library" => Some(Scope::Library),
            _ => None,
        }
    }
}

/// Where a memory was said: the thing said in a conversation that the card was under.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    /// The library's id (a conversation of the home page is one too, not yet made a library).
    pub library: String,
    pub conversation: String,
    /// The paper of a paper's conversation; empty for the library's own.
    pub paper: String,
    /// The place among the conversation's items (`ai::Transcript::items`, the window's messages).
    pub item: usize,
}

impl Origin {
    fn write(&self) -> String {
        format!("{}|{}|{}|{}", self.library, self.conversation, self.paper, self.item)
    }

    fn read(text: &str) -> Option<Origin> {
        let mut parts = text.trim().split('|');
        let (library, conversation, paper, item) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if library.is_empty() || conversation.is_empty() { return None }
        Some(Origin { library: library.into(), conversation: conversation.into(), paper: paper.into(), item: item.trim().parse().ok()? })
    }
}

/// One memory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// The file's name without `.md` for 关于我, the row's id for a library's.
    pub id: String,
    pub scope: Scope,
    pub text: String,
    /// Where it was said; none for one typed in 设置 (or written into the folder by hand).
    pub origin: Option<Origin>,
    /// Who made it (`Settings::member`); empty when not known.
    pub by: String,
    pub created_at: String,
    /// When a conversation was last given it; empty until then.
    pub used_at: String,
    pub off: bool,
    /// 写作时也带上: given to the actions of 写作 on a passage too (`for_writing`), as the person set it.
    pub writing: bool,
}

impl Memory {
    /// What `snapshot` ranks by: the latest of when it was made and when it was last given.
    pub fn lately(&self) -> &str {
        if self.used_at > self.created_at { &self.used_at } else { &self.created_at }
    }

    /// Not given to a conversation nor made for `STALE_DAYS` before `now`: 设置 › 记忆 shows it faded, after the others.
    pub fn stale(&self, now: &str) -> bool {
        let (now, last) = (crate::time::millis(now), crate::time::millis(self.lately()));
        now > 0 && last > 0 && now - last > STALE_DAYS * 24 * 3600 * 1000
    }
}

/// The memories of one scope as 设置 › 记忆 lists them: the newest first, those gone stale (`Memory::stale`) after.
pub fn listed(memories: &mut [Memory], now: &str) {
    memories.sort_by(|a, b| a.stale(now).cmp(&b.stale(now)).then_with(|| b.created_at.cmp(&a.created_at)).then_with(|| a.id.cmp(&b.id)));
}

/// A memory's words as they are kept: on one line, without what surrounds them; an error for none or too many.
pub fn cleaned(text: &str) -> Result<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() { bail!("记忆不能是空的。") }
    if text.chars().count() > LONGEST { bail!("一条记忆是一句以后照做的话，最多 {LONGEST} 个字；长的说明请写进技能。") }
    Ok(text)
}

/// A memory's words with nothing but their letters and digits, lower case: two memories of the same key say the
/// same words (`tidy::duplicates`), and a memory a model copied is found by it (`same_words`).
pub fn same_key(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The memory a model meant by words it copied from the snapshot (`offer::Action::other` of `replace_memory`): the
/// one of the same words (`same_key`), else the one alone whose words hold them or are held by them. None when no
/// memory is meant, or more than one could be.
pub fn same_words<'a>(memories: &'a [Memory], said: &str) -> Option<&'a Memory> {
    let key = same_key(said);
    if key.chars().count() < 2 { return None }
    if let Some(same) = memories.iter().find(|memory| same_key(&memory.text) == key) { return Some(same) }
    let near: Vec<&Memory> = memories.iter().filter(|memory| {
        let theirs = same_key(&memory.text);
        theirs.chars().count() >= 4 && key.chars().count() >= 4 && (theirs.contains(&key) || key.contains(&theirs))
    }).collect();
    if near.len() == 1 { Some(near[0]) } else { None }
}

// ---- 关于我: Markdown files beside the settings

/// The folder 关于我 is kept in.
pub fn folder(settings_file: &Path) -> PathBuf {
    settings_file.parent().unwrap_or(Path::new(".")).join(FOLDER)
}

/// A memory's file as a memory: the front matter between `---` lines (`created`, `used`, `off`, `by`, `from`), then its
/// words. A file written by hand without any is a memory made then, its words the whole file.
pub fn parse(id: &str, text: &str) -> Memory {
    let text = text.trim_start_matches('\u{feff}');
    let mut memory = Memory { id: id.to_string(), scope: Scope::Me, ..Default::default() };
    let body = match text.strip_prefix("---").and_then(|rest| rest.split_once("\n---")) {
        Some((front, body)) => {
            for line in front.lines() {
                let Some((key, value)) = line.split_once(':') else { continue };
                let value = value.trim().trim_matches(['"', '\'']);
                match key.trim() {
                    "created" => memory.created_at = value.into(),
                    "used" => memory.used_at = value.into(),
                    "off" => memory.off = value == "true",
                    "by" => memory.by = value.into(),
                    "writing" => memory.writing = value == "true",
                    "from" => memory.origin = Origin::read(value),
                    _ => {}
                }
            }
            // The rest of the closing line of dashes is not part of the words.
            body.split_once('\n').map_or("", |(_, rest)| rest)
        }
        None => text,
    };
    memory.text = body.split_whitespace().collect::<Vec<_>>().join(" ");
    memory
}

/// A memory as its file says it.
pub fn render(memory: &Memory) -> String {
    let mut out = format!("---\ncreated: {}\n", memory.created_at);
    if !memory.used_at.is_empty() { out.push_str(&format!("used: {}\n", memory.used_at)) }
    if memory.off { out.push_str("off: true\n") }
    if memory.writing { out.push_str("writing: true\n") }
    if !memory.by.is_empty() { out.push_str(&format!("by: {}\n", memory.by)) }
    if let Some(origin) = &memory.origin { out.push_str(&format!("from: {}\n", origin.write())) }
    out.push_str(&format!("---\n{}\n", memory.text));
    out
}

fn file_of(dir: &Path, id: &str) -> Result<PathBuf> {
    // An id is a file's name in the folder, never a way out of it.
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') { bail!("没有这条记忆。") }
    let file = dir.join(format!("{id}.md"));
    if !file.is_file() { bail!("没有这条记忆：它的文件已经不在了。") }
    Ok(file)
}

/// 关于我: every memory in `dir`, the newest first; a file without words is none.
pub fn mine(dir: &Path) -> Vec<Memory> {
    let mut out: Vec<Memory> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|entry| {
        let path = entry.path();
        if !path.is_file() || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("md")) { return None }
        let id = path.file_stem()?.to_string_lossy().into_owned();
        let mut memory = parse(&id, &std::fs::read_to_string(&path).ok()?);
        // One written by hand without a date is as old as its file.
        if memory.created_at.is_empty() { memory.created_at = entry.metadata().and_then(|meta| meta.modified()).map(crate::time::iso_at).unwrap_or_default() }
        (!memory.text.is_empty()).then_some(memory)
    }).collect();
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Keep a memory of 关于我, given to 写作 too when `writing`. The same words kept already are that memory, used again
/// if it was off and given to 写作 if asked now.
pub fn add_mine(dir: &Path, text: &str, origin: Option<Origin>, by: &str, writing: bool) -> Result<Memory> {
    let text = cleaned(text)?;
    if let Some(mut same) = mine(dir).into_iter().find(|memory| memory.text == text) {
        if same.off || (writing && !same.writing) {
            change_mine(dir, &same.id, |memory| (memory.off, memory.writing) = (false, memory.writing || writing))?;
            (same.off, same.writing) = (false, same.writing || writing);
        }
        return Ok(same)
    }
    std::fs::create_dir_all(dir).with_context(|| format!("无法创建记忆文件夹 {}", dir.display()))?;
    let memory = Memory { id: crate::model::new_id("m"), scope: Scope::Me, text, origin, by: by.trim().to_string(), created_at: now_iso(), writing, ..Default::default() };
    std::fs::write(dir.join(format!("{}.md", memory.id)), render(&memory)).context("无法保存记忆")?;
    Ok(memory)
}

/// Change a memory of 关于我 by what its file says now: read, changed, written back, so that a hand's change to the
/// rest of the file meanwhile is kept.
fn change_mine(dir: &Path, id: &str, change: impl FnOnce(&mut Memory)) -> Result<()> {
    let file = file_of(dir, id)?;
    let mut memory = parse(id, &std::fs::read_to_string(&file).context("无法读取记忆")?);
    change(&mut memory);
    std::fs::write(&file, render(&memory)).context("无法保存记忆")?;
    Ok(())
}

pub fn set_mine_text(dir: &Path, id: &str, text: &str) -> Result<()> {
    let text = cleaned(text)?;
    change_mine(dir, id, |memory| memory.text = text)
}

pub fn set_mine_off(dir: &Path, id: &str, off: bool) -> Result<()> {
    change_mine(dir, id, |memory| memory.off = off)
}

pub fn set_mine_writing(dir: &Path, id: &str, writing: bool) -> Result<()> {
    change_mine(dir, id, |memory| memory.writing = writing)
}

/// Forget a memory of 关于我: its file moves into `removed/` of the folder, under a name no earlier one there has.
pub fn forget_mine(dir: &Path, id: &str) -> Result<PathBuf> {
    let file = file_of(dir, id)?;
    let aside = dir.join(REMOVED);
    std::fs::create_dir_all(&aside).context("无法创建记忆的 removed 文件夹")?;
    let mut to = aside.join(format!("{id}.md"));
    let mut n = 1;
    while to.exists() {
        n += 1;
        to = aside.join(format!("{id}-{n}.md"));
    }
    std::fs::rename(&file, &to).context("无法移走记忆")?;
    Ok(to)
}

/// Say that a conversation was given these memories of 关于我 now. A file is written only on a new day: what is ranked
/// by is the day, and a file the person may have open is not written under them with every question.
pub fn used_mine(dir: &Path, ids: &[&str], now: &str) -> Result<()> {
    let day = |at: &str| at.get(..10).unwrap_or(at).to_string();
    for id in ids {
        let Ok(file) = file_of(dir, id) else { continue };
        let memory = parse(id, &std::fs::read_to_string(&file).unwrap_or_default());
        if day(&memory.used_at) == day(now) { continue }
        change_mine(dir, id, |memory| memory.used_at = now.to_string())?;
    }
    Ok(())
}

// ---- 关于这个文献库: rows of the library's database

fn row(r: &rusqlite::Row) -> rusqlite::Result<Memory> {
    Ok(Memory { id: r.get(0)?, scope: Scope::Library, text: r.get(1)?, origin: Origin::read(&r.get::<_, String>(2)?), by: r.get(3)?, created_at: r.get(4)?, used_at: r.get(5)?, off: r.get(6)?, writing: r.get(7)? })
}

// `writing` came with 整理 and 写作时也带上, a column added to the table (`store::ADDED_COLUMNS`).
const COLUMNS: &str = "id, body, origin, member, created_at, used_at, off, writing";

impl Store {
    /// The library's memories, the newest first.
    pub fn memories(&self) -> Result<Vec<Memory>> {
        let mut stmt = self.db.prepare(&format!("SELECT {COLUMNS} FROM memories ORDER BY created_at DESC, id"))?;
        let rows = stmt.query_map([], row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    fn memory(&self, id: &str) -> Result<Memory> {
        self.db.query_row(&format!("SELECT {COLUMNS} FROM memories WHERE id = ?1"), [id], row).optional()?.ok_or_else(|| anyhow!("没有这条记忆。"))
    }

    /// Keep a memory of the library, made by `by`, given to 写作 too when `writing`. The same words kept already are
    /// that memory, used again if it was off and given to 写作 if asked now.
    pub fn add_memory(&mut self, text: &str, origin: Option<Origin>, by: &str, writing: bool) -> Result<Memory> {
        let text = cleaned(text)?;
        let same: Option<String> = self.db.query_row("SELECT id FROM memories WHERE body = ?1", [&text], |r| r.get(0)).optional()?;
        if let Some(id) = same {
            self.db.execute("UPDATE memories SET off = 0, writing = MAX(writing, ?2) WHERE id = ?1", params![id, writing])?;
            return self.memory(&id)
        }
        let id = crate::model::new_id("m");
        self.db.execute("INSERT INTO memories (id, body, origin, member, created_at, writing) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![id, text, origin.as_ref().map(Origin::write).unwrap_or_default(), by.trim(), now_iso(), writing])?;
        self.memory(&id)
    }

    pub fn set_memory_writing(&mut self, id: &str, writing: bool) -> Result<()> {
        if self.db.execute("UPDATE memories SET writing = ?2 WHERE id = ?1", params![id, writing])? == 0 { bail!("没有这条记忆。") }
        Ok(())
    }

    pub fn set_memory_text(&mut self, id: &str, text: &str) -> Result<()> {
        let text = cleaned(text)?;
        if self.db.execute("UPDATE memories SET body = ?2 WHERE id = ?1", params![id, text])? == 0 { bail!("没有这条记忆。") }
        Ok(())
    }

    pub fn set_memory_off(&mut self, id: &str, off: bool) -> Result<()> {
        if self.db.execute("UPDATE memories SET off = ?2 WHERE id = ?1", params![id, off])? == 0 { bail!("没有这条记忆。") }
        Ok(())
    }

    /// Forget a memory of the library: its words are written into `removed/forgotten-memories.md` first (a memory
    /// that cannot be set aside is not forgotten either), then the row goes.
    pub fn forget_memory(&mut self, id: &str) -> Result<()> {
        let memory = self.memory(id)?;
        let dir = self.root().join(REMOVED);
        std::fs::create_dir_all(&dir).context("无法创建 removed 文件夹")?;
        let file = dir.join(FORGOTTEN);
        let head = if file.exists() { "" } else { "# 忘掉的记忆\n\n这个文献库在「设置 › 记忆」里忘掉的记忆，每行一条：忘掉的时间、记下的时间，和它的话。\n\n" };
        let line = format!("{head}- {} · {} · {}\n", now_iso(), memory.created_at, memory.text);
        use std::io::Write as _;
        std::fs::OpenOptions::new().create(true).append(true).open(&file).and_then(|mut out| out.write_all(line.as_bytes())).context("无法记下忘掉的记忆")?;
        self.db.execute("DELETE FROM memories WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Say that a conversation was given these memories of the library now.
    pub fn used_memories(&mut self, ids: &[&str], now: &str) -> Result<()> {
        for id in ids {
            self.db.execute("UPDATE memories SET used_at = ?2 WHERE id = ?1", params![id, now])?;
        }
        Ok(())
    }
}

// ---- what a conversation is given

/// What a conversation is given of the memories, taken once when its context is built.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// The block that goes after the documents (`ai::Context::memory`): the memories, and when the assistant is to
    /// propose one; empty when memory is off.
    pub text: String,
    /// The memories it holds, 关于我 first, each scope oldest first.
    pub given: Vec<Memory>,
    /// The memories on that were left out for lack of room.
    pub left_out: usize,
}

/// The memories a conversation is given and the block they are given in. `library` is the library's memories, `None`
/// for a conversation of the home page, which is given 关于我 alone. `manuscript` is true for the conversation that
/// writes a manuscript, which has the manuscript's requirement to keep a requirement in. On while not `room`: those
/// on are taken the latest first (`Memory::lately`: made or last given) while they fit in `room` tokens, and written
/// down by scope, each the oldest first, so that one made since comes at the end of the block.
pub fn snapshot(mine: &[Memory], library: Option<&[Memory]>, manuscript: bool, room: usize) -> Snapshot {
    let mut on: Vec<&Memory> = mine.iter().chain(library.unwrap_or_default()).filter(|memory| !memory.off && !memory.text.trim().is_empty()).collect();
    on.sort_by(|a, b| b.lately().cmp(a.lately()).then_with(|| b.created_at.cmp(&a.created_at)).then_with(|| a.id.cmp(&b.id)));
    let (mut given, mut left_out, mut taken) = (vec![], 0, 0);
    for memory in on {
        let cost = crate::compact::text_tokens(&memory.text) + 2;
        if taken + cost > room {
            left_out += 1;
            continue;
        }
        taken += cost;
        given.push(memory.clone());
    }
    given.sort_by(|a, b| (a.scope == Scope::Library).cmp(&(b.scope == Scope::Library)).then_with(|| a.created_at.cmp(&b.created_at)).then_with(|| a.id.cmp(&b.id)));
    Snapshot { text: block(&given, Homes { library: library.is_some(), manuscript }), given, left_out }
}

/// Where a conversation can keep what the person said for every time from now on, besides the memories (`offer::KEEPING`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Homes {
    /// In a library: its 术语表 and its screening goal, and its memories.
    pub library: bool,
    /// The conversation that writes a manuscript: the manuscript's requirement.
    pub manuscript: bool,
}

/// The block a conversation is given: the memories, then when to propose keeping something, and where each kind of
/// thing goes. A home the conversation has not (`Homes`) is not offered: what would go there is done and not kept.
fn block(given: &[Memory], homes: Homes) -> String {
    let mut out = String::from("## 记忆\n\n");
    if given.is_empty() {
        out.push_str("用户还没有让你记住什么。\n");
    } else {
        out.push_str("下面是用户让你记住、以后照做的约定（用户在「设置 › 记忆」里可以修改）。回答时照做；和这次的问题无关的不必提起，也不要复述它们。用户这次的话和某一条相反时，以这次的话为准。\n");
        for scope in [Scope::Me, Scope::Library] {
            let lines: Vec<&Memory> = given.iter().filter(|memory| memory.scope == scope).collect();
            if lines.is_empty() { continue }
            out.push_str(&format!("\n{}：\n", if scope == Scope::Me { "关于用户本人" } else { "关于这个文献库" }));
            for memory in lines { out.push_str(&format!("- {}\n", memory.text)) }
        }
    }
    out.push_str("\n用户要你以后一直照做某件事（「以后都……」「记住……」「每次都……」「我习惯……」），而上面还没有这一条时，先照做并回答，再用 offer_action 在回答下面放一张卡片，只放一个按钮。这件事有自己的去处时记到那里，不要记成记忆：\n");
    // A memory said again, or turned round, replaces the one there: two of one thing are what 整理 has to undo.
    if !given.is_empty() { out.push_str("- 上面已有一条说的是同一件事（这次要改它）或和它正相反：kind 为 replace_memory，replaces 照抄上面那一条，text 写成替换后的一句；不要另加一条。\n") }
    let mut kept_nowhere = vec![];
    if homes.library {
        out.push_str("- 一个术语以后怎么译（「X 都译成 Y」）：kind 为 glossary_term，zh 写中文术语，other 写另一种语言的说法。\n");
    } else {
        kept_nowhere.push("术语的译法");
    }
    if homes.manuscript {
        out.push_str("- 对正在写的这份稿件的要求（拼写、人称、时态、格式、投稿期刊的习惯）：kind 为 manuscript_requirement，text 写成一句要求。\n");
    } else {
        kept_nowhere.push("某篇稿件的要求");
    }
    if homes.library {
        out.push_str("- 这个文献库收什么、不收什么（纳入或排除哪些研究）：kind 为 screening_criteria，text 写成一句标准。\n");
    } else {
        kept_nowhere.push("文献库收什么不收什么");
    }
    let scopes = if homes.library { "scope 为 me（关于用户本人，在所有文献库里都照做：回答的语言、称呼、写作和回答的习惯）或 library（只关于这个文献库：研究的范围、用语、关心的问题）" } else { "scope 为 me（关于用户本人，在所有文献库里都照做：回答的语言、称呼、写作和回答的习惯）" };
    out.push_str(&format!("- 都不是：kind 为 remember，text 写成一句以后照做的话（不超过一句，例如「回答用英文，术语后括注中文」），{scopes}。\n"));
    if !kept_nowhere.is_empty() { out.push_str(&format!("这次对话里没有地方记{}：这类要求只照做，不提议，也不要记成 remember。\n", kept_nowhere.join("、"))) }
    out.push_str("卡片上的话说明会记到哪里。只对这一次的要求不要提议。记不记由用户决定：按钮按下之前什么都没有记，回答里不要说已经记住、记下、记进或加进了，也不要说「我会记住」。\n");
    out
}

/// Words with which a person says something for every time from now on (「以后都……」「记住……」), in Chinese and
/// English, as `cue` looks for them. A time (「2015 年以后」) has some of them too: the note says to leave that be.
const CUES: [&str; 11] = ["以后", "今后", "往后", "记住", "每次", "一律", "我习惯", "from now on", "remember", "every time", "always"];

/// Whether a question's words may say something for every time from now on (`CUES`). Told only at the end of the
/// system prompt (`snapshot`), a model that thinks little answered as told and put up no card (`memory_probe --effort
/// low`); reminded with the question, it put the card up before the answer and then took what it had thought for the
/// answer, leaving the question unanswered. So an answer to such words that ends with no card offered is followed by
/// one more step, `CUE_NOTE`, whose text is not shown (`chat_run`). The model still judges whether it is such a thing,
/// and what to keep; the person still decides.
pub fn cue(question: &str) -> bool {
    let lower = question.to_lowercase();
    CUES.iter().any(|cue| lower.contains(cue))
}

/// The step after an answer of `cue`. It names no words the model might say in the card's stead: a model told what to
/// say of the button said it and called nothing (`a_conversation_with_memories_is_told_to_replace_one_said_again`).
pub const CUE_NOTE: &str = "（系统提示）回答已经写完，这一步只决定要不要放卡片。用户上一句话里如果有要你以后一直照做的事（不只是这一次）：调用 offer_action 放一张卡片，由用户决定记不记，按钮照「记忆」一节选；不放卡片就什么也没有记下。如果只是对这一次的要求，或「以后」只是说时间（例如「2015 年以后发表的」），或「记忆」一节说这次对话里没有地方记这一类，就不调用。这一步写的文字用户看不到：不要重复回答。";

/// What the next question of a conversation says of a memory made while it went on: its snapshot was taken before.
pub fn told_later(made: &[Memory]) -> Option<String> {
    if made.is_empty() { return None }
    let lines: Vec<String> = made.iter().map(|memory| format!("- {}（{}）", memory.text, if memory.scope == Scope::Me { "关于用户本人" } else { "关于这个文献库" })).collect();
    Some(format!("（系统提示）用户刚刚让你记住了下面的约定，从这一问起照做：\n{}", lines.join("\n")))
}

/// What an action of 写作 on a passage is given of the memories (`versions::Ask::memories`): those on that the person
/// marked 写作时也带上, 关于我 first and each scope the oldest first, as many as fit in `WRITING_ROOM`. The order is
/// that of when each was made, never of when it was last given, so that a memory not marked, changed, switched off or
/// forgotten leaves every request of 写作 as it was, and with none marked a request is what it was before memories
/// were given to 写作 at all.
pub fn for_writing(mine: &[Memory], library: &[Memory]) -> Vec<String> {
    let mut marked: Vec<&Memory> = mine.iter().chain(library).filter(|memory| memory.writing && !memory.off && !memory.text.trim().is_empty()).collect();
    marked.sort_by(|a, b| (a.scope == Scope::Library).cmp(&(b.scope == Scope::Library)).then_with(|| a.created_at.cmp(&b.created_at)).then_with(|| a.id.cmp(&b.id)));
    let mut taken = 0;
    let mut out: Vec<String> = vec![];
    for memory in marked {
        let cost = crate::compact::text_tokens(&memory.text) + 2;
        if taken + cost > WRITING_ROOM { break }
        // One said in both scopes is said once.
        if out.contains(&memory.text) { continue }
        taken += cost;
        out.push(memory.text.clone());
    }
    out
}

/// The lines an action of 写作 adds for the memories it is given (`for_writing`): empty for none, so that a request
/// without any is the one of before.
pub fn writing_said(memories: &[String]) -> String {
    if memories.is_empty() { return String::new() }
    let listed: Vec<String> = memories.iter().map(|memory| format!("- {memory}")).collect();
    format!("用户让你在写作时一直照做的约定。适用于这段文字的每一条都要照做，每个版本都是，哪怕因此要多改几处；不适用的不管（例如英文的拼写之于中文）：\n{}", listed.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wisp-memory-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        dir
    }

    #[test]
    fn words_are_one_sentence_on_one_line() {
        assert_eq!(cleaned("  回答用英文，\n 术语后括注中文  ").unwrap(), "回答用英文， 术语后括注中文");
        assert!(cleaned(" \n ").is_err());
        assert!(cleaned(&"长".repeat(LONGEST + 1)).unwrap_err().to_string().contains("最多"));
    }

    #[test]
    fn a_file_says_what_it_holds_and_reads_back() {
        let memory = Memory { id: "m-1".into(), scope: Scope::Me, text: "回答用英文".into(), origin: Some(Origin { library: "lib-1".into(), conversation: "c-2".into(), paper: String::new(), item: 4 }), by: "member-x".into(), created_at: "2026-12-01T08:00:00.000Z".into(), used_at: "2026-12-02T08:00:00.000Z".into(), off: true, writing: true };
        assert_eq!(parse("m-1", &render(&memory)), memory);
        // A file written by hand is its words, on one line.
        let typed = parse("hand", "称呼我为王老师。\n不要用表情符号。\n");
        assert_eq!((typed.text.as_str(), typed.origin, typed.off), ("称呼我为王老师。 不要用表情符号。", None, false));
        // A place that names no conversation is none.
        assert_eq!(Origin::read("lib||p|3"), None);
        assert_eq!(Origin::read("lib|c|p|3").unwrap().paper, "p");
    }

    #[test]
    fn mine_are_kept_as_files_and_forgotten_into_removed() {
        let dir = temp("mine");
        let first = add_mine(&dir, "回答用英文", None, "me", false).unwrap();
        let again = add_mine(&dir, " 回答用英文 ", None, "me", false).unwrap();
        assert_eq!(first.id, again.id);
        let second = add_mine(&dir, "称呼我为王老师", Some(Origin { library: "l".into(), conversation: "c".into(), paper: String::new(), item: 1 }), "me", false).unwrap();
        // One written into the folder by hand is one too; a file of something else is not.
        std::fs::write(dir.join("by-hand.md"), "不要用表情符号\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let all = mine(&dir);
        assert_eq!(all.len(), 3);
        assert!(all.iter().any(|memory| memory.id == "by-hand" && memory.text == "不要用表情符号" && !memory.created_at.is_empty()));
        set_mine_text(&dir, &second.id, "称呼我为李老师").unwrap();
        set_mine_off(&dir, &first.id, true).unwrap();
        let all = mine(&dir);
        assert!(all.iter().any(|memory| memory.text == "称呼我为李老师" && memory.origin.is_some()));
        assert!(all.iter().any(|memory| memory.id == first.id && memory.off));
        // The same words again turn it back on.
        assert!(!add_mine(&dir, "回答用英文", None, "me", false).unwrap().off);
        let aside = forget_mine(&dir, &second.id).unwrap();
        assert!(aside.starts_with(dir.join(REMOVED)) && aside.is_file());
        assert_eq!(mine(&dir).len(), 2);
        // An id never leads out of the folder.
        assert!(forget_mine(&dir, "../settings").is_err());
        assert!(set_mine_text(&dir, &first.id, " ").is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn used_is_written_once_a_day() {
        let dir = temp("used");
        let memory = add_mine(&dir, "回答用英文", None, "", false).unwrap();
        used_mine(&dir, &[&memory.id], "2026-12-06T08:00:00.000Z").unwrap();
        used_mine(&dir, &[&memory.id], "2026-12-06T20:00:00.000Z").unwrap();
        assert_eq!(mine(&dir)[0].used_at, "2026-12-06T08:00:00.000Z");
        used_mine(&dir, &[&memory.id, "gone"], "2026-12-07T08:00:00.000Z").unwrap();
        assert_eq!(mine(&dir)[0].used_at, "2026-12-07T08:00:00.000Z");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_library_keeps_its_own_with_who_made_them() {
        let dir = temp("library");
        let mut store = Store::open(&dir).unwrap();
        let made = store.add_memory("纳入标准只看单细胞测序的研究", Some(Origin { library: "lib".into(), conversation: "c".into(), paper: "p".into(), item: 2 }), "member-a", false).unwrap();
        assert_eq!((made.scope, made.by.as_str(), made.origin.as_ref().map(|o| o.item)), (Scope::Library, "member-a", Some(2)));
        assert_eq!(store.add_memory("纳入标准只看单细胞测序的研究", None, "member-b", false).unwrap().id, made.id);
        store.set_memory_text(&made.id, "只看单细胞和空间转录组的研究").unwrap();
        store.set_memory_off(&made.id, true).unwrap();
        let kept = store.memories().unwrap();
        assert_eq!((kept.len(), kept[0].text.as_str(), kept[0].off), (1, "只看单细胞和空间转录组的研究", true));
        store.used_memories(&[&made.id], "2026-12-06T08:00:00.000Z").unwrap();
        assert_eq!(store.memories().unwrap()[0].used_at, "2026-12-06T08:00:00.000Z");
        store.forget_memory(&made.id).unwrap();
        assert!(store.memories().unwrap().is_empty());
        let set_aside = std::fs::read_to_string(dir.join(REMOVED).join(FORGOTTEN)).unwrap();
        assert!(set_aside.contains("只看单细胞和空间转录组的研究"));
        assert!(store.forget_memory(&made.id).is_err() && store.set_memory_off("none", true).is_err());
        drop(store);
        // The table stays with the library's folder.
        let mut store = Store::open(&dir).unwrap();
        store.add_memory("用语：根毛而不是根须", None, "", false).unwrap();
        drop(store);
        assert_eq!(Store::open(&dir).unwrap().memories().unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    fn memory(id: &str, scope: Scope, text: &str, created: &str, used: &str) -> Memory {
        Memory { id: id.into(), scope, text: text.into(), created_at: created.into(), used_at: used.into(), ..Default::default() }
    }

    #[test]
    fn a_snapshot_holds_what_is_on_within_its_room() {
        let mine = [memory("a", Scope::Me, "回答用英文", "2026-12-01", ""), Memory { off: true, ..memory("b", Scope::Me, "停用的一条", "2026-12-02", "") }];
        let library = [memory("c", Scope::Library, "用语：根毛", "2026-11-01", "2026-12-05")];
        let shot = snapshot(&mine, Some(&library), false, ROOM);
        assert_eq!(shot.given.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert_eq!(shot.left_out, 0);
        assert!(shot.text.contains("关于用户本人：\n- 回答用英文\n") && shot.text.contains("关于这个文献库：\n- 用语：根毛\n") && !shot.text.contains("停用"));
        assert!(shot.text.contains("kind 为 remember") && shot.text.contains("library（"));
        // The home page is given 关于我 alone, and told only of it.
        let home = snapshot(&mine, None, false, ROOM);
        assert!(home.given.iter().all(|m| m.scope == Scope::Me) && !home.text.contains("library（"));
        // Nothing kept yet: still told how to propose one.
        let none = snapshot(&[], Some(&[]), false, ROOM);
        assert!(none.given.is_empty() && none.text.contains("还没有让你记住") && none.text.contains("remember"));
    }

    #[test]
    fn a_conversation_is_told_only_of_the_homes_it_has() {
        // A library's conversation: its glossary and its screening goal, no manuscript.
        let library = snapshot(&[], Some(&[]), false, ROOM).text;
        assert!(library.contains("kind 为 glossary_term") && library.contains("kind 为 screening_criteria") && !library.contains("kind 为 manuscript_requirement"));
        assert!(library.contains("没有地方记某篇稿件的要求"));
        // The conversation that writes: the manuscript's requirement too.
        let writing = snapshot(&[], Some(&[]), true, ROOM).text;
        assert!(writing.contains("kind 为 manuscript_requirement") && writing.contains("kind 为 glossary_term") && !writing.contains("没有地方记"));
        // The home page: memories about the person alone.
        let home = snapshot(&[], None, false, ROOM).text;
        assert!(!home.contains("glossary_term") && !home.contains("screening_criteria") && !home.contains("manuscript_requirement"));
        assert!(home.contains("没有地方记术语的译法、某篇稿件的要求、文献库收什么不收什么"));
    }

    #[test]
    fn past_its_room_the_least_used_lately_are_left_out() {
        // Each about 102 tokens (a hundred letters and the two of its line).
        let long = |c: char| c.to_string().repeat(100);
        let all = [memory("old", Scope::Me, &long('甲'), "2026-01-01", ""), memory("used", Scope::Me, &long('乙'), "2026-01-02", "2026-12-05"), memory("new", Scope::Me, &long('丙'), "2026-12-01", "")];
        let shot = snapshot(&all, Some(&[]), false, 210);
        // Taken by when last made or given; written down by when made.
        assert_eq!(shot.given.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["used", "new"]);
        assert_eq!(shot.left_out, 1);
        // The same memories make the same block: a conversation after another is read from the cache.
        assert_eq!(snapshot(&all, Some(&[]), false, 210).text, shot.text);
    }

    #[test]
    fn a_memory_for_writing_is_marked_in_both_homes() {
        let dir = temp("writing");
        let made = add_mine(&dir, "用英式拼写", None, "", true).unwrap();
        assert!(mine(&dir)[0].writing && render(&mine(&dir)[0]).contains("writing: true"));
        set_mine_writing(&dir, &made.id, false).unwrap();
        assert!(!mine(&dir)[0].writing);
        // Said again for 写作, the same memory is marked; said again without, it stays as it is.
        assert!(add_mine(&dir, "用英式拼写", None, "", true).unwrap().writing && add_mine(&dir, "用英式拼写", None, "", false).unwrap().writing);
        let mut store = Store::open(&dir.join("library")).unwrap();
        let ours = store.add_memory("不用 we", None, "", false).unwrap();
        assert!(!ours.writing && store.add_memory("不用 we", None, "", true).unwrap().writing);
        store.set_memory_writing(&ours.id, false).unwrap();
        assert!(!store.memories().unwrap()[0].writing);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn writing_is_given_only_what_the_person_marked() {
        let marked = |id: &str, scope: Scope, text: &str, created: &str| Memory { writing: true, ..memory(id, scope, text, created, "") };
        let mine = [marked("b", Scope::Me, "数字和单位之间留一个空格", "2026-02-01"), marked("a", Scope::Me, "用英式拼写", "2026-01-01"), memory("c", Scope::Me, "回答用英文", "2026-01-15", ""), Memory { off: true, ..marked("d", Scope::Me, "停用的", "2026-01-02") }];
        let library = [marked("e", Scope::Library, "不用 we", "2025-12-01"), marked("f", Scope::Library, "用英式拼写", "2026-03-01")];
        // 关于我 first, each the oldest first; one switched off or not marked is not given, one said in both scopes once.
        assert_eq!(for_writing(&mine, &library), ["用英式拼写", "数字和单位之间留一个空格", "不用 we"]);
        assert_eq!(writing_said(&[]), "");
        assert!(writing_said(&for_writing(&mine, &library)).ends_with("- 用英式拼写\n- 数字和单位之间留一个空格\n- 不用 we"));
        // Past its room, the latest made are left out.
        let many: Vec<Memory> = (0..30).map(|n| marked(&format!("m{n:02}"), Scope::Me, &format!("第 {n} 条写作习惯，写得长一点，好占地方"), &format!("2026-01-{:02}", n % 28 + 1))).collect();
        let given = for_writing(&many, &[]);
        assert!(given.len() < 30 && given.iter().map(|text| crate::compact::text_tokens(text) + 2).sum::<usize>() <= WRITING_ROOM);
    }

    /// A translation is kept under its text and the instructions it was made with (`store::translation_key`): a change
    /// to the instructions asks for every translation anew. The memories go into 写作's actions on a passage, whose
    /// answers are not kept, and only those marked for 写作; the translations beside a manuscript (`bilingual`) carry
    /// none. So a memory not marked, changed, added, switched off or forgotten changes no request of 写作 and no key of
    /// a translation kept, and a memory marked changes 写作's requests and still no key.
    #[test]
    fn a_memory_changed_leaves_every_translation_kept_where_it_was() {
        use crate::ai::{Assist, assist_prompt, translation_prompt};
        use crate::store::translation_key;
        let sentence = "Roots grow slower in compacted soil.";
        // The key a translation beside a manuscript is kept under (`write_translate::translate_key`), with its glossary and requirement.
        let key = || translation_key(sentence, translation_prompt(&crate::bilingual::prompt_for("zh", sentence, &[("root".into(), "根".into())], "用简体中文")));
        let asked = |mine: &[Memory]| {
            let ask = crate::versions::Ask { memories: for_writing(mine, &[]), requirement: "用简体中文".into(), ..Default::default() };
            [Assist::Polish, Assist::Reword, Assist::Translate].map(|assist| assist_prompt(&assist, "en", sentence, &[], &[], &ask).unwrap())
        };
        let before = vec![Memory { writing: true, ..memory("w", Scope::Me, "用英式拼写", "2026-01-01", "") }, memory("x", Scope::Me, "回答用英文", "2026-01-02", "")];
        let (requests, kept) = (asked(&before), key());
        // Not for 写作: changed, switched off, another added, forgotten.
        let changed = vec![before[0].clone(), memory("x", Scope::Me, "回答用中文", "2026-01-02", "2026-12-01")];
        let off = vec![before[0].clone(), Memory { off: true, ..before[1].clone() }];
        let added = [before.clone(), vec![memory("y", Scope::Me, "称呼我为王老师", "2026-12-05", "")]].concat();
        let forgotten = vec![before[0].clone()];
        for mine in [changed, off, added, forgotten] {
            assert_eq!(asked(&mine), requests);
            assert_eq!(key(), kept);
        }
        // For 写作: its requests change, the translations kept do not.
        let rewritten = vec![Memory { text: "用美式拼写".into(), ..before[0].clone() }, before[1].clone()];
        assert!(asked(&rewritten).iter().zip(&requests).all(|(now, then)| now != then));
        assert_eq!(key(), kept);
        // With none marked, a request is what it was before memories went to 写作.
        let unmarked = vec![Memory { writing: false, ..before[0].clone() }];
        let none = crate::versions::Ask { requirement: "用简体中文".into(), ..Default::default() };
        assert_eq!(asked(&unmarked)[0], assist_prompt(&Assist::Polish, "en", sentence, &[], &[], &none).unwrap());
    }

    #[test]
    fn a_memory_long_unused_is_stale_and_listed_last() {
        let now = "2026-12-06T00:00:00.000Z";
        let old = memory("old", Scope::Me, "很久以前的", "2026-01-01T00:00:00.000Z", "2026-09-01T00:00:00.000Z");
        let used = memory("used", Scope::Me, "最近用过的", "2026-01-01T00:00:00.000Z", "2026-12-01T00:00:00.000Z");
        let new = memory("new", Scope::Me, "新记下的", "2026-11-30T00:00:00.000Z", "");
        assert!(old.stale(now) && !used.stale(now) && !new.stale(now) && !memory("x", Scope::Me, "x", "", "").stale(now));
        let mut all = [old, used, new];
        listed(&mut all, now);
        assert_eq!(all.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["new", "used", "old"]);
    }

    #[test]
    fn a_memory_copied_by_a_model_is_found() {
        let all = [memory("a", Scope::Me, "回答用英文，术语后括注中文", "", ""), memory("b", Scope::Library, "只看 2015 年以后的研究", "", ""), memory("c", Scope::Me, "回答不超过三句话", "", "")];
        assert_eq!(same_words(&all, "回答用英文，术语后括注中文。").map(|m| m.id.as_str()), Some("a"));
        assert_eq!(same_words(&all, "只看2015年以后的研究").map(|m| m.id.as_str()), Some("b"));
        // Words held in one alone are that one; in two, or in none, no one.
        assert_eq!(same_words(&all, "术语后括注中文").map(|m| m.id.as_str()), Some("a"));
        assert_eq!(same_words(&all, "回答"), None);
        assert_eq!(same_words(&all, "称呼我为王老师"), None);
    }

    #[test]
    fn a_conversation_with_memories_is_told_to_replace_one_said_again() {
        let none = snapshot(&[], Some(&[]), false, ROOM).text;
        assert!(!none.contains("replace_memory"));
        let some = snapshot(&[memory("a", Scope::Me, "回答用英文", "2026-01-01", "")], Some(&[]), false, ROOM).text;
        assert!(some.contains("kind 为 replace_memory，replaces 照抄上面那一条"));
        // What it is told to say is no sentence of its own: a model said 「按下面的按钮」 and called nothing.
        assert!(!some.contains("按下面的按钮"));
    }

    #[test]
    fn a_memory_made_meanwhile_is_told_with_the_next_question() {
        assert_eq!(told_later(&[]), None);
        let said = told_later(&[memory("a", Scope::Library, "用语：根毛", "", "")]).unwrap();
        assert!(said.contains("- 用语：根毛（关于这个文献库）"));
    }

    #[test]
    fn words_for_every_time_bring_the_note_and_others_do_not() {
        for said in ["以后回答都先给结论。库里哪几篇研究根？", "记住：我只看拟南芥", "From now on, answer in English.", "Remember that I work on roots", "今后术语都括注英文"] {
            assert!(cue(said), "{said}");
        }
        for said in ["库里哪几篇研究的是根？", "这次用英文回答就好", "讲 VHL 的那篇是哪一年发表的？"] {
            assert!(!cue(said), "{said}");
        }
        // It tells the model to call, and gives it no sentence to say in place of the call.
        assert!(CUE_NOTE.contains("offer_action") && !CUE_NOTE.contains("按下面的按钮"));
    }
}
