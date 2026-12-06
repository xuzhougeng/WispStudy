//! A card the assistant puts under its answer (the tool `offer_action`): a sentence and a few buttons, each one of a
//! fixed set of things the window knows how to do. Nothing runs when the card is offered; a button runs only when
//! the person presses it. Outside the window (the command line, MCP) there is no card: the result says so.

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

/// The kinds of button, with what each does, as the tool's schema tells the model. Five keep something the person
/// said for every time from now on (`Action::keeps`), each in the one home it has: 术语表, the manuscript's
/// requirement, the library's screening goal, and the memories for what has no other, a new one or one in the place
/// of a memory that said the same thing or the opposite (`replace_memory`: a kind of its own, with the memory it
/// replaces required, not `remember` told apart by an optional argument).
pub const KINDS: [(&str, &str); 9] = [
    ("reply", "替用户说一句话：按下后把 text 作为用户的下一句发出，用来给出几个可选的下一步"),
    ("glossary_term", "记进术语表：用户要一个术语以后都这样译。zh 是中文的一边，other 是另一种语言的一边（只在文献库里）"),
    ("manuscript_requirement", "记成这份稿件的要求：用户对正在写的这份稿件提出以后一直照做的要求。text 是一句要求（只在写稿件的对话里）"),
    ("screening_criteria", "加进筛选标准：用户说这个文献库收什么、不收什么。text 是一句标准（只在文献库里）"),
    ("remember", "记住：用户要你以后一直照做、又不属于上面三处的事。text 是一句以后照做的话，scope 是 me（关于用户本人）或 library（只关于这个文献库）"),
    ("replace_memory", "替换一条记忆：用户这次说的和已有的一条记忆是同一件事或正相反。replaces 照抄那一条，text 是替换后的一句"),
    ("promote_library", "建成文献库：打开把这次对话建成文献库的对话框（只在还没有建文献库的对话里）"),
    ("find_pdfs", "找全文：为还没有全文的文献找开放获取的 PDF（只在文献库里）"),
    ("open_page", "打开文献库的一个页面：page 是 screen（筛选）、write（写作）、figures（图片库）、extract（提取）、sources（检索）或 papers（文献列表）（只在文献库里）"),
];

/// The kinds that keep something for every time from now on: the card has 「只这一次」 beside them.
pub const KEEPING: [&str; 5] = ["glossary_term", "manuscript_requirement", "screening_criteria", "remember", "replace_memory"];

/// The pages `open_page` may name.
pub const PAGES: [&str; 6] = ["screen", "write", "figures", "extract", "sources", "papers"];

/// The most buttons one card holds.
pub const MOST: usize = 3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    /// The sentence on the card.
    pub text: String,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Action {
    /// One of `KINDS`.
    pub kind: String,
    /// The button's words; empty for the kind's own (the window's label).
    pub label: String,
    /// For `reply`, what is said; for `open_page`, the page; for `remember`, `replace_memory`,
    /// `manuscript_requirement` and `screening_criteria`, the sentence to keep to; for `glossary_term`, the Chinese
    /// side of the row.
    pub arg: String,
    /// For `remember`, which home the memory is to have (`memory::Scope::key`); empty for the others.
    pub scope: String,
    /// For `glossary_term`, the other side of the row; for `replace_memory`, the memory replaced as the model copied
    /// it (the window finds it, `memory::same_words`); empty for the others.
    pub other: String,
    /// For `remember` and `replace_memory`: proposed for 写作 too (`memory::Memory::writing`). Only what the card's
    /// switch starts at: the person sets it before pressing.
    pub writing: bool,
}

impl Action {
    /// Whether it keeps something for every time from now on (`KEEPING`).
    pub fn keeps(&self) -> bool {
        KEEPING.contains(&self.kind.as_str())
    }
}

/// The arguments' schema, for the tool's entry in the catalog.
pub fn properties() -> Value {
    let kinds: Vec<&str> = KINDS.iter().map(|(kind, _)| *kind).collect();
    let described: Vec<String> = KINDS.iter().map(|(kind, what)| format!("{kind}：{what}")).collect();
    json!({
        "text": {"type": "string", "description": "卡片上的一句话：说明为什么请用户决定，例如「这次对话收进了 126 篇文献，建成文献库后会出现在首页。」"},
        "actions": {
            "type": "array",
            "description": format!("1 到 {MOST} 个按钮，最推荐的放第一个。kind 只能是：{}。", described.join("；")),
            "items": {"type": "object", "properties": {
                "kind": {"type": "string", "enum": kinds},
                "label": {"type": "string", "description": "按钮上的字，四五个字；省略时用这种按钮的默认名称。"},
                "text": {"type": "string", "description": "reply 时按下后发出的那句话，用用户的口吻；remember、replace_memory、manuscript_requirement、screening_criteria 时要记下的那一句。"},
                "scope": {"type": "string", "enum": ["me", "library"], "description": "remember 时这条记忆关于谁：me 是用户本人（在所有文献库里照做），library 是这个文献库。"},
                "replaces": {"type": "string", "description": "replace_memory 时被替换的那条记忆，照抄。"},
                "writing": {"type": "boolean", "description": "remember、replace_memory 时：这是写作上的习惯，写作里润色、换个说法、译成…时也照做。"},
                "zh": {"type": "string", "description": "glossary_term 时术语的中文。"},
                "other": {"type": "string", "description": "glossary_term 时它在另一种语言里的说法。"},
                "page": {"type": "string", "enum": PAGES, "description": "open_page 时要打开的页面。"}
            }, "required": ["kind"]}
        }
    })
}

/// The tool's arguments as an offer, or why they are not one.
pub fn parse(args: &Value) -> Result<Offer> {
    let text = args["text"].as_str().unwrap_or_default().trim().to_string();
    if text.is_empty() { bail!("需要 text：卡片上的一句话。") }
    let given = args["actions"].as_array().ok_or_else(|| anyhow!("需要 actions：1 到 {MOST} 个按钮。"))?;
    if given.is_empty() || given.len() > MOST { bail!("actions 需要 1 到 {MOST} 个按钮，现在是 {} 个。", given.len()) }
    let mut actions = vec![];
    for action in given {
        // The other side of a glossary row; empty for every other kind.
        let mut pair = String::new();
        let kind = action["kind"].as_str().unwrap_or_default().trim();
        if !KINDS.iter().any(|(known, _)| *known == kind) { bail!("没有这种按钮：「{kind}」。kind 只能是 {}。", KINDS.iter().map(|(kind, _)| *kind).collect::<Vec<_>>().join("、")) }
        let label = action["label"].as_str().unwrap_or_default().trim().to_string();
        let arg = match kind {
            "reply" => {
                let said = action["text"].as_str().unwrap_or_default().trim();
                if said.is_empty() { bail!("reply 按钮需要 text：按下后发出的那句话。") }
                said.to_string()
            }
            "remember" => {
                let said = action["text"].as_str().unwrap_or_default();
                crate::memory::cleaned(said).map_err(|err| anyhow!("remember 按钮需要 text：一句以后照做的话。{err}"))?
            }
            "replace_memory" => {
                let said = crate::memory::cleaned(action["text"].as_str().unwrap_or_default()).map_err(|err| anyhow!("replace_memory 按钮需要 text：替换后的一句。{err}"))?;
                let old = action["replaces"].as_str().unwrap_or_default().trim().trim_start_matches(['-', ' ']).trim();
                if old.is_empty() { bail!("replace_memory 按钮需要 replaces：照抄被替换的那条记忆。") }
                pair = old.to_string();
                said
            }
            "manuscript_requirement" | "screening_criteria" => {
                let said = action["text"].as_str().unwrap_or_default();
                crate::memory::cleaned(said).map_err(|err| anyhow!("{kind} 按钮需要 text：要加进去的一句。{err}"))?
            }
            "glossary_term" => {
                let (zh, other) = term(action)?;
                pair = other;
                zh
            }
            "open_page" => {
                let page = action["page"].as_str().unwrap_or_default().trim();
                if !PAGES.contains(&page) { bail!("open_page 按钮需要 page，只能是 {}。", PAGES.join("、")) }
                page.to_string()
            }
            _ => String::new(),
        };
        let scope = if kind == "remember" {
            let named = action["scope"].as_str().unwrap_or("me");
            crate::memory::Scope::from_key(named).ok_or_else(|| anyhow!("remember 按钮的 scope 只能是 me 或 library。"))?.key().to_string()
        } else { String::new() };
        // A reply without words of its own is labelled by what it says.
        let label = if label.is_empty() && kind == "reply" { arg.clone() } else { label };
        // A model may write the flag as a word.
        let writing = matches!(kind, "remember" | "replace_memory") && (action["writing"].as_bool() == Some(true) || action["writing"].as_str() == Some("true"));
        actions.push(Action { kind: kind.to_string(), label, arg, scope, other: pair, writing });
    }
    Ok(Offer { text, actions })
}

/// A glossary row a `glossary_term` button carries: its Chinese side and the other. Either may come in either field,
/// as the glossary's own fields take them; one side must be Chinese and the other not.
fn term(action: &Value) -> Result<(String, String)> {
    let side = |key: &str| action[key].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let (a, b) = (side("zh"), side("other"));
    if a.is_empty() || b.is_empty() { bail!("glossary_term 按钮需要 zh 和 other：术语的中文和它在另一种语言里的说法。") }
    if a.chars().count() > 60 || b.chars().count() > 60 { bail!("glossary_term 的两边各是一个术语，不是句子。") }
    let chinese = |text: &str| text.chars().any(crate::structure::is_cjk);
    match (chinese(&a), chinese(&b)) {
        (true, false) => Ok((a, b)),
        (false, true) => Ok((b, a)),
        _ => bail!("术语表的一行是一个中文术语和它在另一种语言里的说法：zh 写中文，other 写另一种语言。"),
    }
}

/// What the tool answers: the offer is checked, and nothing was done.
pub fn offered(args: &Value) -> Result<Value> {
    let offer = parse(args)?;
    Ok(json!({
        "offered": offer.actions.len(),
        "next": "在 Wisp Study 的窗口里，这张卡片显示在你这条回答的下面，用户按下按钮才会执行，现在什么都没有做。不要说已经做了，也不要在回答里把这些选项再问一遍；回答简短收尾即可。通过命令行或 MCP 调用时没有卡片：请用文字告诉用户这些选项。",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offer_holds_only_buttons_the_window_knows() {
        let offer = parse(&json!({"text": " 收进了 3 篇。 ", "actions": [{"kind": "promote_library"}, {"kind": "reply", "text": "再找几篇综述"}, {"kind": "open_page", "page": "screen", "label": "去筛选"}]})).unwrap();
        assert_eq!(offer.text, "收进了 3 篇。");
        assert_eq!(offer.actions.iter().map(|a| (a.kind.as_str(), a.label.as_str(), a.arg.as_str())).collect::<Vec<_>>(), [("promote_library", "", ""), ("reply", "再找几篇综述", "再找几篇综述"), ("open_page", "去筛选", "screen")]);
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "delete_library"}]})).unwrap_err().to_string().contains("没有这种按钮"));
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "reply"}]})).unwrap_err().to_string().contains("需要 text"));
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "open_page", "page": "settings"}]})).is_err());
        assert!(parse(&json!({"text": "x", "actions": []})).is_err());
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "find_pdfs"}, {"kind": "find_pdfs"}, {"kind": "find_pdfs"}, {"kind": "find_pdfs"}]})).is_err());
        assert!(parse(&json!({"actions": [{"kind": "find_pdfs"}]})).unwrap_err().to_string().contains("需要 text"));
        assert_eq!(offered(&json!({"text": "x", "actions": [{"kind": "find_pdfs"}]})).unwrap()["offered"], 1);
    }

    #[test]
    fn what_has_a_home_of_its_own_is_offered_for_that_home() {
        let offer = parse(&json!({"text": "x", "actions": [{"kind": "glossary_term", "zh": " 根毛 ", "other": "root hair"}]})).unwrap();
        assert_eq!((offer.actions[0].arg.as_str(), offer.actions[0].other.as_str(), offer.actions[0].keeps()), ("根毛", "root hair", true));
        // The two sides given the other way round are a row all the same.
        let turned = parse(&json!({"text": "x", "actions": [{"kind": "glossary_term", "zh": "niche", "other": "微环境"}]})).unwrap();
        assert_eq!((turned.actions[0].arg.as_str(), turned.actions[0].other.as_str()), ("微环境", "niche"));
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "glossary_term", "zh": "根毛"}]})).unwrap_err().to_string().contains("zh 和 other"));
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "glossary_term", "zh": "root", "other": "hair"}]})).unwrap_err().to_string().contains("中文"));
        let asked = parse(&json!({"text": "x", "actions": [{"kind": "manuscript_requirement", "text": " 用美式拼写 "}, {"kind": "screening_criteria", "text": "只收人体研究"}]})).unwrap();
        assert_eq!(asked.actions.iter().map(|a| (a.kind.as_str(), a.arg.as_str(), a.keeps())).collect::<Vec<_>>(), [("manuscript_requirement", "用美式拼写", true), ("screening_criteria", "只收人体研究", true)]);
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "screening_criteria"}]})).unwrap_err().to_string().contains("需要 text"));
        assert!(!parse(&json!({"text": "x", "actions": [{"kind": "find_pdfs"}]})).unwrap().actions[0].keeps());
        // Every kind the tool names is described, and every keeping kind is a kind.
        assert!(KEEPING.iter().all(|keeping| KINDS.iter().any(|(kind, _)| kind == keeping)));
    }

    #[test]
    fn a_memory_offered_carries_its_sentence_and_its_home() {
        let offer = parse(&json!({"text": "以后都用英文回答？", "actions": [{"kind": "remember", "text": " 回答用英文 ", "scope": "me"}]})).unwrap();
        assert_eq!((offer.actions[0].arg.as_str(), offer.actions[0].scope.as_str()), ("回答用英文", "me"));
        // Said of no one, it is about the person.
        assert_eq!(parse(&json!({"text": "x", "actions": [{"kind": "remember", "text": "用语：根毛"}]})).unwrap().actions[0].scope, "me");
        assert_eq!(parse(&json!({"text": "x", "actions": [{"kind": "remember", "text": "用语：根毛", "scope": "library"}]})).unwrap().actions[0].scope, "library");
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "remember"}]})).unwrap_err().to_string().contains("需要 text"));
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "remember", "text": "y", "scope": "everyone"}]})).unwrap_err().to_string().contains("scope"));
        // 写作时也带上 is proposed with it, and is nothing on any other kind.
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "remember", "text": "用英式拼写", "writing": true}]})).unwrap().actions[0].writing);
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "remember", "text": "用英式拼写", "writing": "true"}]})).unwrap().actions[0].writing);
        assert!(!parse(&json!({"text": "x", "actions": [{"kind": "remember", "text": "回答用英文"}]})).unwrap().actions[0].writing);
        assert!(!parse(&json!({"text": "x", "actions": [{"kind": "screening_criteria", "text": "只收人体研究", "writing": true}]})).unwrap().actions[0].writing);
    }

    #[test]
    fn a_memory_said_again_replaces_the_one_there() {
        let offer = parse(&json!({"text": "x", "actions": [{"kind": "replace_memory", "replaces": "- 回答用英文", "text": "回答用中文", "writing": false}]})).unwrap();
        assert_eq!((offer.actions[0].arg.as_str(), offer.actions[0].other.as_str(), offer.actions[0].keeps()), ("回答用中文", "回答用英文", true));
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "replace_memory", "text": "回答用中文"}]})).unwrap_err().to_string().contains("replaces"));
        assert!(parse(&json!({"text": "x", "actions": [{"kind": "replace_memory", "replaces": "回答用英文"}]})).unwrap_err().to_string().contains("需要 text"));
    }
}
