//! 引文核查: a sentence of a paper held against what the works it cites say. The person selects the sentence in the PDF
//! (`citeref::Cited::selected` reads what it cites); each work is taken into the library unless it is there, and its full
//! text looked for. Where none is to be had the check waits for the person to bring the PDF, for days if need be, so it
//! is kept in the library. Once the texts are there the assistant is asked (`Check::question`, the command `NAME`), with
//! the works cited handed over whole (`ai::Scope::Cited`).
//!
//! The command with nothing after it, or with no more than a paper, is of every citation of a text: `whole` reads it so,
//! and `WHOLE` is then what the assistant is asked, with the tools that go through a paper's citations or a manuscript's
//! (`tools::cited`). Nothing waits there: what the library holds is checked at once, the rest is offered to be taken in.
//!
//! What stands here is the record and where each work stands; the looking up is `tools::add_reference`'s, the waiting and
//! the asking the window's (`cite_check.rs` there).

use crate::model::{Paper, new_id};
use crate::reflist::{self, Entry};
use crate::store::Store;
use crate::time::now_iso;
use anyhow::Result;
use rusqlite::params;
use serde::{Deserialize, Serialize};

/// The command the assistant is asked with (`ai::SLASH`).
pub const NAME: &str = "citecheck";
/// The most works one check takes in: a selection that cites more is of more than a sentence.
pub const MOST: usize = 20;

/// What the command works on when nothing follows its name.
pub const ALONE: &str = "这次对话正在读的那篇文献；在写作页的对话里，是正在写的这份稿件。都不是时，先问用户要核查哪一篇";

/// What is asked of the assistant for every citation of a text (`{}`: which text).
pub const WHOLE: &str = "逐条核查一篇论文里的每一处引用是否合理：被引的文献有没有说过这件事，能不能支持引用它的那句话。要核查的是：{}。

做法：
1. 这是一次完整的整篇核查。自动逐批执行到所有可读条目和复核都处理完毕。取出引用。文献库里的文献用 read_citations，写作页的稿件用 read_manuscript_citations；从头一批一批取，第一次用 resume=true 从未完成处读取，按第 3 步保存并自动接着取。需要重查已完成的条目时用 from 和 details=true，不传 resume。不要自己从正文里找引用：读到的正文里没有上标的编号，会漏。跨页、跨栏的句子可能只取到半句，看不明白时用 read_fulltext 读那一页；取到的其实不是引用（作者单位的编号、公式的编号）时，照样列出这一处，写「不是引用」。
2. 逐处核对这一批。先看每条引用在句子里要支持哪一点：编号紧跟着哪半句，就该支持哪半句；几篇一起引时，各自支持其中一份就够。有全文的（fullText）看 candidates 里它自己的原文：已经把这一点说清楚的，直接下结论；没有候选、fair 为 false、只说到一部分，或者句子里有数字、条件、因果、比较而候选没有对上时，再到被引文献里查：用 find_passages（句子和文献不是同一种语言时，在 queries 里给出文献语言的检索词）、search_fulltext 或 read_fulltext。要查几篇时在同一步里一起调用。只有摘要的（abstract），摘要全文在 abstracts 里。若标有 published，提交时填 published=true、page=0。
按每篇文献的 focus 和原句拆开论断。区分作者自己的结果、类比对象和已有工作，不能要求被引文献报告本稿的新数据。matches 是页文本（可能是表格或图注），anchors 是线索。实体编号、单位和区间要对到同一对象，查清表头、脚注、比较组和方向。possibleSecondary 为转引线索，读 context 与前后句，区分文中引用前人的估计和本文结果。checkContext 或候选缺少关键实体时先查完整编号及别名，不能据检索未命中断言全文未提及。需要看图例、颜色或行列时用 inspect_citation_page 核实指定页，查 supplements 里的副表用 read_table，PDF 附件用 resourceId。版本存疑（versionWarning）或怀疑原文不符时，可用 check_published_abstract 核查发表版摘要，遵守用户的联网限制。未取得发表版不能声称已查过。只有题录或文字乱码时也可用同一工具找摘要，补到后用 resume=true 重新取最新 revision。
3. 每批先核实证据并简短列出逐项依据，随即调用 record_citation_checks，传原目标 manuscript 或 paperId、revision、results 数组。每项填 n 和 verdict（supported 支持、partial 部分支持、secondary 转引、missing 未找到依据、contradicted 相反、uncertain 无法判断），有疑问填 reason。evidence 数组逐篇填本句 cites 的 source 序号（从 1 开始，与 P 标签无关）、page、quote 连续的逐字短摘录。摘要填 page=0，不能只给标题。只看过摘要要标明，缺证据用 uncertain。工具会直接返回下一批 citations，无需另调读取。deferred 的编号已经单独排入复核，只处理返回的 citations，不要重复提交旧批次。若工具明确报本批未保存，先修正报错。带 review 的条目是二次复核，包括摘录可定位但归属或编号可疑的支持项。先看 review.reason、uncheckedSources 和 reviewFor，核对新增上下文和原始结果，再填 reviewed=true，给最终判断和理由。无法验证时标 uncertain，仅提交能逐字定位的证据，不要反复重试同一摘录。没有 citations 时查 progress.finishedReadable，勿把 pendingReview 当成已核对。收到下一批时直接核对并保存，不要求用户回复或确认。仅以工具返回的进度为准，progress.finishedReadable 为 false 时不能结束。输出过长时缩小批次，优先保存已有判断。

每一处这样写，开头都是「第 n 处（第 p 页）」，稿件写节名：
- 没有问题的写一行：所引的编号或文献、结论、一处原文摘录。
- 有问题的写一段：这句话要它支持什么；结论；原文摘录；原文和这句话差在哪里（研究对象、实验条件、数字、相关还是因果、说得有多肯定）；怎么改，是改句子还是改引哪一篇（转引的，写出原文引的是哪一篇）。
结论只用这几种：支持、部分支持、转引（原文是在转述别人的结果，不是它自己的发现）、没有找到依据、与原文相反、无法判断。

4. 能核对的都核对完后，看第一批结果里的 unchecked：不在文献库里的（notInLibrary），直接调用 import_cited_works 把它们收进来并找全文，一次最多 30 条，多的在同一步里分几次调用；界面会先问用户同不同意，不用在对话里再问。收进来以后，用 read_citations 的 numbers 取引用它们的句子，接着核对。用户不同意，就不要再收。稿件引用的文献都在文献库里，没有文字的列出来，请用户添加 PDF。
5. 最后严格照工具最新 progress 的 total、checked、counts、basis、pendingReview、remaining、unavailable、needsAttention、incompleteSources 汇总，逐项照录数字，不自行心算。fullText 表示材料可用，不代表看过全文。needsAttention 为复核仍未通过校验的编号，逐项说明原因并列为未核对，不能计入已核对或声称全部通过。incompleteSources 中的编号须标明来源核查不全。有问题的按严重程度列出第几处和一句话的原因；没有核对的按原因列出编号（不在文献库、没有全文也没有摘要、参考文献表里没有认出），疑似手打的引用（typed）有几处也写上。没有核对的只说没有核对，不要凭印象判断。

要求：摘录写成 [P3 p.5 \"逐字的一句原文\"]，必须逐字出自那一页，不翻译、不改写、不把几处拼成一句；界面会拿它和原文逐字比对；原句只在方括号里写一次，外面不再抄。「没有找到依据」要在查过全文之后才能说，并说明查了哪些部分。只有摘要的，摘录写成 [P3 \"摘要里的一句原文\"]，说明依据只是摘要；摘要里没有提到，或者只说到这句话的一部分，都写「无法判断」，不算有问题；摘要说的和这句话不一致，才算有问题。一句话引了几篇而有的没有核对时，缺的那一点可能出自没有核对的那几篇，也写「无法判断」。有疑点也要记录并继续其余条目。中断后用 resume=true 从已保存的进度恢复。";

/// The text whose every citation is to be checked, when what follows the command names no more than that: nothing, the
/// words for all of it, or papers alone (`[@Wu2025]`, `P3`). `None` for a sentence, which is checked by itself.
pub fn whole(argument: &str) -> Option<&str> {
    let argument = argument.trim();
    if argument.is_empty() || ["全文", "全部", "整篇", "这篇", "all"].contains(&argument.to_lowercase().as_str()) { return Some(ALONE) }
    let label = |word: &str| word.strip_prefix(['P', 'p']).is_some_and(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()));
    let papers = crate::mention::tokens(argument).iter().all(|token| matches!(token.named, crate::mention::Named::Paper(_)));
    let rest = crate::mention::without(argument);
    (papers && rest.split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、')).filter(|word| !word.is_empty()).all(label)).then_some(argument)
}

pub(crate) const SCHEMA: &str = r#"
-- Whole-paper results and lookup cache, independent of chat history.
CREATE TABLE IF NOT EXISTS citation_verdicts (
    target TEXT NOT NULL,
    n INTEGER NOT NULL,
    fingerprint TEXT NOT NULL,
    result TEXT NOT NULL,
    PRIMARY KEY (target, n)
);
CREATE TABLE IF NOT EXISTS citation_abstracts (
    doi TEXT PRIMARY KEY NOT NULL,
    paper_id TEXT NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    body TEXT NOT NULL,
    fetched INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS citation_paper_removed AFTER DELETE ON papers
BEGIN
    DELETE FROM citation_verdicts WHERE target=OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS citation_draft_removed AFTER DELETE ON manuscripts
BEGIN
    DELETE FROM citation_verdicts WHERE target=OLD.id;
END;
-- Pending single-citation questions.
CREATE TABLE IF NOT EXISTS cite_checks (
    id TEXT PRIMARY KEY NOT NULL,
    paper_id TEXT NOT NULL REFERENCES papers(id) ON DELETE CASCADE,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL
);
"#;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Check {
    pub id: String,
    /// The paper the sentence stands in, and the 1-based page it begins on.
    pub paper: String,
    pub page: usize,
    /// As it reads, its numbers in square brackets.
    pub sentence: String,
    pub refs: Vec<Ref>,
}

/// A work the sentence cites.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ref {
    /// The number it is cited by; none where the paper cites by author and year.
    pub number: Option<u32>,
    /// Its entry as the paper's list writes it; empty when it could not be cut out of the list.
    pub entry: String,
    /// The paper of the library it was found to be; empty until it was looked up.
    pub paper: String,
    /// It was looked up, and an open full text looked for: not done again by itself.
    pub looked: bool,
    /// Why nothing came of that.
    pub reason: String,
}

/// Where a work stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Its entry could not be cut out of the paper's list: there is nothing to look it up by.
    Unlisted,
    /// To be looked up.
    Due,
    Working,
    /// Looked up, and not in the library: no record of it, or it is in the trash.
    Missing,
    /// In the library without a full text: the person's to bring.
    NoText,
    /// Its file gave no text.
    Unreadable,
    /// Its file is being read.
    Reading,
    Ready,
}

impl State {
    /// It goes on by itself.
    pub fn moving(self) -> bool {
        matches!(self, State::Due | State::Working | State::Reading)
    }

    /// The person can do something about it.
    pub fn wants(self) -> bool {
        matches!(self, State::Missing | State::NoText | State::Unreadable)
    }
}

/// The paper of `papers` each work is: the one it was found to be, else the one its entry names.
pub fn held<'a>(refs: &[Ref], papers: &'a [Paper]) -> Vec<Option<&'a Paper>> {
    let entries: Vec<Entry> = refs.iter().map(|cited| Entry { text: cited.entry.clone(), doi: crate::lookup::find_doi(&cited.entry).unwrap_or_default(), ..Default::default() }).collect();
    let of = |id: &str| papers.iter().find(|paper| !id.is_empty() && paper.id == id);
    refs.iter().zip(reflist::holding(&entries, papers)).map(|(cited, named)| of(&cited.paper).or_else(|| of(&named?))).collect()
}

impl Ref {
    /// `working`: it is being looked up; `reading`: the text of its file is being read.
    pub fn state(&self, held: Option<&Paper>, working: bool, reading: bool) -> State {
        match held {
            _ if working => State::Working,
            Some(_) if reading => State::Reading,
            Some(paper) if paper.fulltext == "stored" => State::Ready,
            Some(paper) if paper.fulltext == "textless" => State::Unreadable,
            _ if !self.looked && !self.entry.is_empty() => State::Due,
            Some(_) => State::NoText,
            None if self.entry.is_empty() => State::Unlisted,
            None => State::Missing,
        }
    }
}

/// Whether nothing is to be waited for: every work that can be had has its text. One that cannot be looked up is no
/// reason to wait, unless there is no other.
pub fn ready(states: &[State]) -> bool {
    states.contains(&State::Ready) && states.iter().all(|state| matches!(state, State::Ready | State::Unlisted))
}

impl Check {
    /// The question as the person's box would have it: where the sentence stands, the sentence, and each work by its
    /// number. `citing` names the paper it stands in and `works` each of `refs` that is in the library, as `@` names them.
    pub fn question(&self, citing: &str, works: &[Option<String>], english: bool) -> String {
        let ask = if english { format!("Check the citations of this sentence from {citing}, page {}:", self.page) } else { format!("核查 {citing} 第 {} 页这句话的引用：", self.page) };
        let quoted = |text: &str| if english { format!("“{}”", text.replace(['“', '”'], "\"")) } else { format!("“{}”", text.replace(['“', '”'], "'")) };
        let refs = self.refs.iter().enumerate().map(|(at, cited)| {
            let number = cited.number.map_or(String::new(), |number| format!("[{number}] "));
            match works.get(at).and_then(Option::as_ref) {
                Some(named) => format!("{number}{named}"),
                None if cited.entry.is_empty() => format!("{number}{}", if english { "(not read off the reference list)" } else { "（参考文献表里没有认出这一条）" }),
                None => format!("{number}{}{}", quoted(&cited.entry), if english { " (not in the library)" } else { "（不在文献库里）" }),
            }
        });
        format!("/{NAME} {ask}\n\n{}\n\n{}", quoted(&self.sentence), refs.collect::<Vec<_>>().join("\n"))
    }
}

impl Store {
    /// The checks that wait, the newest first.
    pub fn cite_checks(&self) -> Result<Vec<Check>> {
        let mut stmt = self.db.prepare("SELECT body FROM cite_checks WHERE paper_id NOT IN (SELECT paper_id FROM trashed_papers) ORDER BY created_at DESC, rowid DESC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.iter().filter_map(|body| serde_json::from_str(body).ok()).collect())
    }

    /// Keep a check, under an id of its own when it has none. Those of the same sentence before it go.
    pub fn save_cite_check(&mut self, check: &mut Check) -> Result<()> {
        if check.id.is_empty() {
            for had in self.cite_checks()?.iter().filter(|had| had.paper == check.paper && had.page == check.page && had.sentence == check.sentence) { self.drop_cite_check(&had.id)? }
            check.id = new_id("CK");
        }
        self.db.execute(
            "INSERT INTO cite_checks(id, paper_id, body, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET body = excluded.body",
            params![check.id, check.paper, serde_json::to_string(check)?, now_iso()],
        )?;
        Ok(())
    }

    pub fn drop_cite_check(&mut self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM cite_checks WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(id: &str, title: &str, fulltext: &str) -> Paper {
        Paper { id: id.into(), title: title.into(), fulltext: fulltext.into(), ..Default::default() }
    }

    fn of<'a>(cited: &Ref, papers: &'a [Paper]) -> Option<&'a Paper> {
        held(std::slice::from_ref(cited), papers).pop().flatten()
    }

    #[test]
    fn a_work_goes_from_its_entry_to_its_text() {
        let mut cited = Ref { number: Some(6), entry: "Shaw, R. A root atlas of rice and maize. Mol. Plant 14, 384–394 (2021).".into(), ..Default::default() };
        assert_eq!(cited.state(of(&cited, &[]), false, false), State::Due);
        assert_eq!(cited.state(None, true, false), State::Working);
        // In the library already, by its title: looked for an open text once, then the person's.
        let held = [paper("a", "A root atlas of rice and maize", "linked")];
        assert_eq!(of(&cited, &held).unwrap().id, "a");
        assert_eq!(cited.state(of(&cited, &held), false, false), State::Due);
        cited.looked = true;
        assert_eq!(cited.state(of(&cited, &held), false, false), State::NoText);
        assert_eq!(cited.state(None, false, false), State::Missing);
        let held = [paper("a", "A root atlas of rice and maize", "stored")];
        assert_eq!((cited.state(of(&cited, &held), false, true), cited.state(of(&cited, &held), false, false)), (State::Reading, State::Ready));
        // Found under a title the entry does not say.
        cited.paper = "b".into();
        assert_eq!(cited.state(of(&cited, &[held[0].clone(), paper("b", "Another title", "textless")]), false, false), State::Unreadable);
        let unlisted = Ref { number: Some(7), ..Default::default() };
        assert_eq!(unlisted.state(of(&unlisted, &held), false, false), State::Unlisted);
        assert!(ready(&[State::Ready, State::Unlisted]) && !ready(&[State::Unlisted]) && !ready(&[State::Ready, State::NoText]) && !ready(&[]));
    }

    #[test]
    fn the_question_names_the_sentence_and_each_work() {
        let check = Check { page: 2, sentence: "Roots “grow” toward water [6,7,8].".into(), refs: vec![Ref { number: Some(6), entry: "Shaw".into(), ..Default::default() }, Ref { number: Some(7), entry: "Li, W. Roots.".into(), ..Default::default() }, Ref { number: Some(8), ..Default::default() }], ..Default::default() };
        let asked = check.question("[@Wu2025]", &[Some("[@Shaw2021]".into()), None, None], false);
        assert_eq!(asked, "/citecheck 核查 [@Wu2025] 第 2 页这句话的引用：\n\n“Roots 'grow' toward water [6,7,8].”\n\n[6] [@Shaw2021]\n[7] “Li, W. Roots.”（不在文献库里）\n[8] （参考文献表里没有认出这一条）");
        // The command takes it, and the answer is in the person's language, whatever the sentence's is.
        assert!(matches!(crate::ai::read_input(&asked, &[], &[], &[]), Ok(crate::ai::Input::Ask(prompt)) if prompt.contains("toward water") && !prompt.contains("{}")));
        assert_eq!(crate::ai::reply_language(&asked, &[], false), None);
        let asked = check.question("[@Wu2025]", &[Some("[@Shaw2021]".into()), None, None], true);
        assert!(crate::ai::reply_language(&asked, &[], true).is_some_and(|said| said.contains("English")));
    }

    #[test]
    fn with_no_sentence_every_citation_is_checked() {
        let read = |typed: &str| match crate::ai::read_input(typed, &[], &[], &[]) { Ok(crate::ai::Input::Ask(prompt)) => prompt, other => panic!("{other:?}") };
        for typed in ["/citecheck", "/citecheck  ", "/citecheck 全文"] { assert!(read(typed).contains(ALONE) && read(typed).contains("read_citations"), "{typed}") }
        assert!(read("/citecheck [@Wu2025]").contains("要核查的是：[@Wu2025]。") && read("/citecheck P3").contains("要核查的是：P3。"));
        assert!(read("/citecheck").contains("progress.finishedReadable") && !read("/citecheck").contains("告诉用户回复"));
        // A sentence is checked by itself, the paper it is from named or not.
        for typed in ["/citecheck Roots grow toward water [6].", "/citecheck [@Wu2025] 第 2 页：Roots grow [6]", "/citecheck [@tag:root]", "/citecheck PIN1"] {
            assert!(!read(typed).contains("read_citations") && read(typed).contains("核查下面这处引用"), "{typed}");
        }
    }

    #[test]
    fn checks_are_kept_until_they_are_asked() {
        let mut store = Store::in_memory(std::path::Path::new("")).unwrap();
        let id = store.import_papers(vec![paper("", "The paper that cites", "")]).unwrap().added[0].id.clone();
        let mut one = Check { paper: id.clone(), page: 1, sentence: "One [1].".into(), refs: vec![Ref { number: Some(1), ..Default::default() }], ..Default::default() };
        let mut two = Check { sentence: "Two [2].".into(), ..one.clone() };
        store.save_cite_check(&mut one).unwrap();
        store.save_cite_check(&mut two).unwrap();
        two.refs[0].looked = true;
        store.save_cite_check(&mut two).unwrap();
        assert_eq!(store.cite_checks().unwrap(), [two.clone(), one.clone()]);
        // The same sentence again takes the place of the one that waits.
        let mut again = Check { id: String::new(), ..one.clone() };
        store.save_cite_check(&mut again).unwrap();
        assert_eq!(store.cite_checks().unwrap(), [again.clone(), two.clone()]);
        store.drop_cite_check(&again.id).unwrap();
        store.trash_paper(&id).unwrap();
        assert!(store.cite_checks().unwrap().is_empty());
    }
}
