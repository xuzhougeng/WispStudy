//! 整理: memories that say one thing twice, or contradict each other, put to the person, who takes or leaves each
//! proposal (`memory.rs`). Nothing here writes until the person has pressed: a merge taken forgets the sentences it
//! joins the way 忘掉 does (a file of 关于我 into `memory/removed/`, a library's row into `removed/forgotten-memories.md`)
//! and keeps the sentence they became; a contradiction is settled by the one the person keeps.
//!
//! What can be counted is counted: two memories of one scope with the same words but for spaces, case and punctuation
//! are a merge found with no model (`duplicates`). What only a reader can see, two wordings of one thing and two
//! things that cannot both be done, a model proposes (`prompt`, `read`), and what it proposes is checked: a merge only
//! within one scope, of memories not already in another proposal, and a merged sentence that says nothing its
//! sentences did not, as far as a program can tell (`novel`: a number, a word in Latin letters, a quoted name). What
//! a program cannot tell is for the person, who sees the sentences and the one they become side by side, with what of
//! theirs the merged one leaves out (`Proposal::lost`).

use crate::memory::{self, Memory, Scope};
use crate::store::Store;
use anyhow::Result;
use serde_json::Value;
use std::path::Path;

/// What a proposal asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// These say one thing: keep this one sentence in their place.
    Merge(String),
    /// These cannot all be done: keep one of them.
    Conflict,
}

/// One proposal: what it asks and of which memories, as they were when it was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub kind: Kind,
    pub items: Vec<Memory>,
    /// Found with no model: the same words (`duplicates`).
    pub counted: bool,
    /// Numbers and words in Latin letters the sentences have and the merged one has not: for the person to look at.
    pub lost: Vec<String>,
}

/// What a tidy came to: the proposals to put to the person, and those of the model refused, each with why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tidy {
    pub proposals: Vec<Proposal>,
    pub refused: Vec<String>,
}

/// The memories a tidy looks at: those on, of 关于我 and of the library, in the order the model is shown them.
pub fn looked_at(mine: &[Memory], library: &[Memory]) -> Vec<Memory> {
    mine.iter().chain(library).filter(|memory| !memory.off && !memory.text.trim().is_empty()).cloned().collect()
}

/// Two memories of one scope that are the same words but for spaces, case and punctuation, as merges into the oldest
/// one's words: no model is asked what a program can see.
pub fn duplicates(memories: &[Memory]) -> Vec<Proposal> {
    let mut out: Vec<Proposal> = vec![];
    let mut taken = vec![false; memories.len()];
    for (i, memory) in memories.iter().enumerate() {
        if taken[i] { continue }
        let key = memory::same_key(&memory.text);
        if key.is_empty() { continue }
        let mut items = vec![memory.clone()];
        for (j, other) in memories.iter().enumerate().skip(i + 1) {
            if !taken[j] && other.scope == memory.scope && memory::same_key(&other.text) == key {
                taken[j] = true;
                items.push(other.clone());
            }
        }
        if items.len() < 2 { continue }
        taken[i] = true;
        items.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        let text = items[0].text.clone();
        out.push(Proposal { kind: Kind::Merge(text), items, counted: true, lost: vec![] });
    }
    out
}

/// The request that asks a model for the rest: the instructions and the memories, numbered, with their scopes.
pub fn prompt(memories: &[Memory]) -> (String, String) {
    let system = "你在帮用户整理给助手的「记忆」。每条记忆是用户让助手以后一直照做的一句话。找出两种情况：\n\
        1. 几条说的是同一件事（包括说法不同、意思相同的）：合成一句。合成的一句只用这几条里有的内容：不加新的事实、数字、名称或要求，也不丢掉其中任何一项要求。\n\
        2. 几条互相矛盾、不能同时照做：只指出来，不要合成，由用户决定留哪一条。\n\
        说的是不同的事、只是相关的，不要合并。范围不同（关于我、关于文献库）的不要合并。没有把握的不要提。\n\
        只输出一个 JSON 数组，不加别的文字，例如：[{\"kind\":\"merge\",\"items\":[1,3],\"text\":\"合成的一句\"},{\"kind\":\"conflict\",\"items\":[2,5]}]。什么都没有就输出 []。".to_string();
    let listed: Vec<String> = memories.iter().enumerate().map(|(n, memory)| format!("{}. （{}）{}", n + 1, if memory.scope == Scope::Me { "关于我" } else { "关于文献库" }, memory.text)).collect();
    (system, format!("记忆：\n{}", listed.join("\n")))
}

/// What the model answered, checked, after the merges found with no model: the proposals in that order, none of a
/// memory twice.
pub fn read(answer: &str, memories: &[Memory]) -> Tidy {
    let mut tidy = Tidy { proposals: duplicates(memories), refused: vec![] };
    let mut used: Vec<String> = tidy.proposals.iter().flat_map(|proposal| proposal.items.iter().map(|memory| memory.id.clone())).collect();
    let given: Vec<Value> = match json_array(answer) {
        Some(given) => given,
        None => {
            if !answer.trim().is_empty() { tidy.refused.push("回答不是一个 JSON 数组".into()) }
            return tidy;
        }
    };
    for proposal in given {
        let numbers: Vec<usize> = proposal["items"].as_array().map(|items| items.iter().filter_map(|item| item.as_u64().map(|n| n as usize).or_else(|| item.as_str().and_then(|s| s.trim().parse().ok()))).collect()).unwrap_or_default();
        let mut picked: Vec<usize> = vec![];
        for n in numbers {
            if n >= 1 && n <= memories.len() && !picked.contains(&(n - 1)) { picked.push(n - 1) }
        }
        if picked.len() < 2 {
            tidy.refused.push("提议的记忆不到两条".into());
            continue;
        }
        let items: Vec<Memory> = picked.iter().map(|&n| memories[n].clone()).collect();
        if items.iter().any(|memory| used.contains(&memory.id)) {
            tidy.refused.push("其中一条已在别的提议里".into());
            continue;
        }
        let kind = match proposal["kind"].as_str().unwrap_or_default().trim() {
            "merge" => {
                if items.iter().any(|memory| memory.scope != items[0].scope) {
                    tidy.refused.push("把关于我和关于文献库的合在了一起".into());
                    continue;
                }
                let text = match memory::cleaned(proposal["text"].as_str().unwrap_or_default()) {
                    Ok(text) => text,
                    Err(_) => {
                        tidy.refused.push("没有合成的一句".into());
                        continue;
                    }
                };
                let from: Vec<&str> = items.iter().map(|memory| memory.text.as_str()).collect();
                let added = novel(&text, &from);
                if !added.is_empty() {
                    tidy.refused.push(format!("合成的一句多出了原句里没有的「{}」", added.join("、")));
                    continue;
                }
                Kind::Merge(text)
            }
            "conflict" => Kind::Conflict,
            other => {
                tidy.refused.push(format!("不认识的提议「{other}」"));
                continue;
            }
        };
        let lost = match &kind {
            Kind::Merge(text) => items.iter().flat_map(|memory| novel(&memory.text, &[text.as_str()])).fold(vec![], |mut all, word| {
                if !all.contains(&word) { all.push(word) }
                all
            }),
            Kind::Conflict => vec![],
        };
        used.extend(items.iter().map(|memory| memory.id.clone()));
        tidy.proposals.push(Proposal { kind, items, counted: false, lost });
    }
    tidy
}

/// The first JSON array in a text: the whole of it, or between the first `[` and the last `]` (a model's fences and
/// words around it left out).
fn json_array(text: &str) -> Option<Vec<Value>> {
    let text = text.trim();
    if let Ok(Value::Array(items)) = serde_json::from_str(text) { return Some(items) }
    let (start, end) = (text.find('[')?, text.rfind(']')?);
    if end <= start { return None }
    match serde_json::from_str(&text[start..=end]) {
        Ok(Value::Array(items)) => Some(items),
        _ => None,
    }
}

/// Words in Latin letters a merged sentence may have that none of its sentences had: they add nothing.
const GLUE: [&str; 22] = ["a", "an", "the", "and", "or", "of", "to", "in", "on", "at", "by", "for", "with", "as", "is", "are", "be", "not", "no", "do", "use", "all"];

/// What `text` says that none of `from` does, as far as a program can tell: its numbers, its words in Latin letters
/// (but the glue of a sentence, and a word's plural), and what it puts between quotation marks. Empty when nothing.
pub fn novel(text: &str, from: &[&str]) -> Vec<String> {
    let said: String = from.join("\n");
    let lower = said.to_lowercase();
    let numbers = |text: &str| -> Vec<String> {
        let mut out = vec![];
        let mut run = String::new();
        for c in text.chars().chain(std::iter::once(' ')) {
            if c.is_ascii_digit() || (c == '.' && !run.is_empty()) { run.push(c) } else if !run.is_empty() {
                out.push(run.trim_end_matches('.').to_string());
                run.clear();
            }
        }
        out
    };
    let words = |text: &str| -> Vec<String> { text.split(|c: char| !c.is_ascii_alphabetic()).filter(|word| word.len() >= 2).map(str::to_lowercase).collect() };
    let known_numbers = numbers(&said);
    let known_words = words(&lower);
    let mut out: Vec<String> = vec![];
    let mut add = |word: String| if !out.contains(&word) { out.push(word) };
    for number in numbers(text) {
        if !known_numbers.contains(&number) { add(number) }
    }
    for word in words(text) {
        let plural_of = |a: &str, b: &str| a.strip_suffix('s') == Some(b) || a.strip_suffix("es") == Some(b);
        if GLUE.contains(&word.as_str()) || known_words.iter().any(|known| *known == word || plural_of(known, &word) || plural_of(&word, known)) { continue }
        add(word);
    }
    for (open, close) in [('「', '」'), ('“', '”'), ('『', '』'), ('"', '"')] {
        let mut rest = text;
        while let Some(at) = rest.find(open) {
            let after = &rest[at + open.len_utf8()..];
            let Some(end) = after.find(close) else { break };
            let quoted = after[..end].trim();
            if !quoted.is_empty() && !said.contains(quoted) { add(quoted.to_string()) }
            rest = &after[end + close.len_utf8()..];
        }
    }
    out
}

/// A merge taken: the merged sentence kept in the scope of its memories (given to 写作 if any of them was, made where
/// the oldest of them that came from a conversation was said), and every one of them forgotten (`memory::forget_mine`,
/// `Store::forget_memory`). A memory already of those words is kept as the one. `dir` is the folder of 关于我, `store`
/// the library's for a merge of its memories.
pub fn merge(proposal: &Proposal, dir: &Path, store: Option<&mut Store>, by: &str) -> Result<Memory> {
    let Kind::Merge(text) = &proposal.kind else { anyhow::bail!("这条提议不是合并。") };
    let text = memory::cleaned(text)?;
    let scope = proposal.items.first().map(|memory| memory.scope).unwrap_or_default();
    let writing = proposal.items.iter().any(|memory| memory.writing);
    let origin = proposal.items.iter().filter(|memory| memory.origin.is_some()).min_by(|a, b| a.created_at.cmp(&b.created_at)).and_then(|memory| memory.origin.clone());
    // Made before any goes: a merge that cannot be kept forgets nothing.
    let kept = match (scope, store) {
        (Scope::Me, _) => memory::add_mine(dir, &text, origin, by, writing)?,
        (Scope::Library, Some(store)) => {
            let kept = store.add_memory(&text, origin, by, writing)?;
            for memory in proposal.items.iter().filter(|memory| memory.id != kept.id) { store.forget_memory(&memory.id)? }
            return Ok(kept);
        }
        (Scope::Library, None) => anyhow::bail!("关于文献库的记忆要在文献库里整理。"),
    };
    for memory in proposal.items.iter().filter(|memory| memory.id != kept.id) { memory::forget_mine(dir, &memory.id)?; }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(id: &str, scope: Scope, text: &str) -> Memory {
        Memory { id: id.into(), scope, text: text.into(), created_at: format!("2026-01-0{}T00:00:00.000Z", id.len() % 9 + 1), ..Default::default() }
    }

    #[test]
    fn the_same_words_are_merged_with_no_model() {
        let memories = [memory("a", Scope::Me, "回答用英文。"), memory("bb", Scope::Me, "回答 用英文"), memory("ccc", Scope::Library, "回答用英文"), memory("dddd", Scope::Me, "回答用中文")];
        let found = duplicates(&memories);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].items.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a", "bb"]);
        assert_eq!((found[0].kind.clone(), found[0].counted), (Kind::Merge("回答用英文。".into()), true));
    }

    #[test]
    fn what_a_model_proposes_is_checked() {
        let memories = [
            memory("a", Scope::Me, "数字和单位之间加一个空格"),
            memory("bb", Scope::Me, "写作时数字与单位间留空格"),
            memory("ccc", Scope::Me, "回答用英文"),
            memory("dddd", Scope::Me, "回答用中文"),
            memory("eeeee", Scope::Library, "只看 2015 年以后的研究"),
            memory("ffffff", Scope::Me, "参考文献用 APA 格式"),
        ];
        let answer = "```json\n[{\"kind\":\"merge\",\"items\":[1,2],\"text\":\"写作时数字和单位之间加一个空格\"},{\"kind\":\"conflict\",\"items\":[\"3\",4]},{\"kind\":\"merge\",\"items\":[5,6],\"text\":\"x\"},{\"kind\":\"merge\",\"items\":[1,6],\"text\":\"y\"},{\"kind\":\"merge\",\"items\":[6]}]\n```";
        let tidy = read(answer, &memories);
        assert_eq!(tidy.proposals.len(), 2);
        assert_eq!(tidy.proposals[0].kind, Kind::Merge("写作时数字和单位之间加一个空格".into()));
        assert_eq!((tidy.proposals[1].kind.clone(), tidy.proposals[1].items.len()), (Kind::Conflict, 2));
        // Two scopes in one merge, a memory in two proposals, and one memory alone are refused, each said why.
        assert_eq!(tidy.refused.len(), 3);
        assert!(tidy.refused[0].contains("关于我和关于文献库") && tidy.refused[1].contains("别的提议") && tidy.refused[2].contains("不到两条"));
        // A merged sentence that says more than its sentences is refused.
        let more = read("[{\"kind\":\"merge\",\"items\":[1,2],\"text\":\"只看 2016 年以后的研究\"}]", &[memory("a", Scope::Me, "只看 2015 年以后的研究"), memory("bb", Scope::Me, "只看近十年的研究")]);
        assert!(more.proposals.is_empty() && more.refused[0].contains("2016"));
        assert!(read("没有", &memories).refused[0].contains("JSON"));
        assert!(read("[]", &memories).refused.is_empty());
    }

    #[test]
    fn what_a_merge_adds_and_leaves_out_is_found() {
        assert!(novel("参考文献用 APA 第七版格式", &["参考文献的格式用 APA 第七版"]).is_empty());
        assert_eq!(novel("参考文献最多 60 条，用 Vancouver 格式", &["参考文献最多 50 条", "用 APA 格式"]), ["60", "vancouver"]);
        assert!(novel("Use British spelling in all manuscripts", &["use British spelling", "manuscript 都用英式拼写"]).is_empty());
        assert_eq!(novel("称呼我为「王老师」", &["称呼我为老师"]), ["王老师"]);
        // What the sentences said and the merged one does not is for the person to see.
        let tidy = read("[{\"kind\":\"merge\",\"items\":[1,2],\"text\":\"参考文献最多 50 条\"}]", &[memory("a", Scope::Me, "参考文献最多 50 条"), memory("bb", Scope::Me, "投 Cell 时参考文献不超过 50 条")]);
        assert_eq!(tidy.proposals[0].lost, ["cell"]);
    }

    #[test]
    fn a_merge_taken_forgets_its_sentences_and_keeps_one() {
        let dir = std::env::temp_dir().join(format!("wisp-tidy-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let a = memory::add_mine(&dir, "数字和单位之间加一个空格", None, "", true).unwrap();
        let b = memory::add_mine(&dir, "写作时数字与单位间留空格", None, "", false).unwrap();
        let c = memory::add_mine(&dir, "回答用英文", None, "", false).unwrap();
        let proposal = Proposal { kind: Kind::Merge("写作时数字和单位之间加一个空格".into()), items: vec![a.clone(), b.clone()], counted: false, lost: vec![] };
        let kept = merge(&proposal, &dir, None, "me").unwrap();
        let now: Vec<Memory> = memory::mine(&dir);
        assert_eq!(now.len(), 2);
        assert!(now.iter().any(|m| m.id == kept.id && m.writing) && now.iter().any(|m| m.id == c.id));
        assert_eq!(std::fs::read_dir(dir.join("removed")).unwrap().count(), 2);
        // One of the sentences already the merged words is kept as the one.
        let d = memory::add_mine(&dir, "回答用英文。", None, "", false).unwrap();
        let same = Proposal { kind: Kind::Merge("回答用英文".into()), items: vec![c.clone(), d], counted: true, lost: vec![] };
        assert_eq!(merge(&same, &dir, None, "me").unwrap().id, c.id);
        assert_eq!(memory::mine(&dir).len(), 2);
        // A library's in its store, forgotten into the library's removed folder.
        let library = dir.join("library");
        let mut store = Store::open(&library).unwrap();
        let x = store.add_memory("只看人体研究", None, "", false).unwrap();
        let y = store.add_memory("只收患者的研究", None, "", false).unwrap();
        let both = Proposal { kind: Kind::Merge("只看人体或患者的研究".into()), items: vec![x, y], counted: false, lost: vec![] };
        assert!(merge(&both, &dir, None, "").is_err());
        let kept = merge(&both, &dir, Some(&mut store), "").unwrap();
        assert_eq!(store.memories().unwrap().iter().map(|m| m.id.clone()).collect::<Vec<_>>(), [kept.id]);
        assert!(std::fs::read_to_string(library.join("removed").join("forgotten-memories.md")).unwrap().contains("只收患者的研究"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
