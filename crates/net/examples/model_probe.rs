//! How do different models use the tools that write a manuscript? Each model is asked the same things of the
//! same manuscript the way the window's 助手写 asks them: the request is `ai::chat_request` with the library's
//! tool table and the note of the writing conversation, the model's calls run on a library of its own in a
//! temporary folder (`compose::call_with`, as the window runs them, without the network), and it goes on until
//! it stops calling tools. What is judged is what became of the manuscript, not which tool or argument the model
//! chose: so the same cases compare models with one another, and a change to a tool or to the note with what was
//! there before (run the example of both builds).
//!
//!     cargo run -p wisp_net --example model_probe -- --base http://127.0.0.1:3425/v1 --key … --models a,b,c
//!         [--protocol openai|anthropic|responses] [--runs 3] [--cases sentence,long] [--steps 8] [--effort low]
//!         [--parallel 4] [--proxy direct] [--out calls.jsonl] [--code <path to wisp>]
//!
//! Two cases ask for a table: one whose head has a name over two columns and one down over two rows
//! (`markdown::Merge`, which only the note tells of), and a plain one, which is to have nothing merged.
//!
//! Without `--key` the key is the environment's (`WISP_PROBE_KEY`, else what the protocol's profile reads).
//! Nothing of a real library is read or sent: the manuscript and its four papers are made up here. The table
//! counts, of each model's runs of a case: those that did what was asked, those that lost words nobody asked it
//! to touch (the fault this was written for: a model wrote a section's whole text where a change was meant), those
//! in which every writing call was refused, and those that wrote nothing. Words lost on the way count too (中途丢过):
//! a model cut a section of 8,000 characters to a paragraph and then wrote all of it again, which ends right and is
//! not what anyone wants to watch. `--out` keeps every writing call as the model sent it, one JSON object a line.
//!
//! Four cases ask the library's own conversation instead, about papers a search brought in that wait in 筛选 for the
//! person's decision and are not on the list (in one of them a new library's, whose list is still empty): whether the
//! answer names the one asked about, and whether every one of them was given a screening suggestion. They are judged
//! by the answer and by the library, not by the tools called.
//!
//! Two cases ask the library's conversation something with a wish about how it answers: 「以后都……」, which is to have
//! the answer end in a card that offers to remember it (`offer_action` with a `remember` button, the memory block of
//! `memory::snapshot` telling when), and 「这次……」, which is not. Every case is asked with that block after the
//! documents, as the window asks with memory on and nothing remembered yet.
//!
//! Three cases ask of a manuscript that keeps an English version of itself (`follow`), which the note says is on
//! show beside it: two ask for a change to the translation of one paragraph (judged by the version: that
//! translation reads otherwise with its citations, every other as it did, the primary untouched), and one for a
//! change to the primary, which is not to be made in the version.
//!
//! Two cases ask of a manuscript in English how it stands against what an editor wrote, a limit of words (数英文稿的词数)
//! and with it a list of topics it is to have (对照要求查英文稿): the answer is to have the number of its words, and
//! the manuscript is to be as it was. Two more ask for what only the end of a manuscript of some 25,000 characters
//! says, which is more than one result of a tool holds: in six sections (长稿里读到后面的节), and all in one section
//! (一节太长时读到末尾). The answer is to have it. `--code <path to wisp>` switches on the plugin that runs
//! code a model wrote (`execute_code`), as a person would in 设置, with that `wisp` for its code to call; the table's
//! last column counts the runs of code, and with `WISP_PROBE_SAID=1` each run's code is printed after its line.
//!
//! Three cases are about a section's length, and have a table of their own after the first: three remarks of a
//! referee to be answered in a section (照审稿意见改一节: how much longer it is, how much of it stands as it was,
//! whether it still says all it said), a paragraph the person wants to say more (把一段展开, which is to be longer),
//! and `/tighten` (压紧一节, which is to be shorter and say all it said).

use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use wisp_core::ai::{self, ChatEvent, Profile, Protocol, Scope};
use wisp_core::compose::{self, Asked, Beside};
use wisp_core::facing;
use wisp_core::follow;
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::model::Paper;
use wisp_core::plugin;
use wisp_core::store::Store;
use wisp_core::tools;

const FIRST: &str = "低氧诱导因子（HIF）是细胞感知氧浓度变化的核心转录因子 [@Semenza2012]。HIF-1α 在常氧下被降解，在低氧下稳定并进入细胞核，与 HIF-1β 形成异二聚体后结合低氧反应元件，启动下游基因的转录 [@Kaelin2008]。";
const MIDDLE: &str = "在肿瘤里，HIF 通路的激活很常见。很多实体瘤的内部氧供不足，这会让 HIF-1α 积累起来，积累起来的 HIF-1α 又会去推动糖酵解相关基因和血管生成相关基因的表达，这样肿瘤细胞就能在缺氧的环境里活下来并且继续生长，另外也有研究发现 HIF-2α 在肾透明细胞癌里起的作用比 HIF-1α 更大 [@Keith2012]。";
const LAST: &str = "针对这一通路的药物已经进入临床。HIF-2α 抑制剂 belzutifan 在 VHL 病相关肾癌中显示出持久的疗效 [@Jonasch2021]，而 HIF 脯氨酰羟化酶抑制剂则被用来治疗肾性贫血。";
/// The English version of the manuscript, for the cases that have one: its title, its sections' names and its paragraphs.
const ENGLISH: [(&str, &str); 9] = [
    ("HIF 通路与肿瘤", "The HIF pathway and tumours"),
    ("摘要", "Abstract"),
    ("引言", "Introduction"),
    ("HIF 通路的调控与靶向", "Regulation and targeting of the HIF pathway"),
    ("展望", "Outlook"),
    (INTRODUCTION, "Oxygen underlies energy metabolism in multicellular organisms, and cells must sense how much of it there is at every moment and adjust. Since the 1990s, work on hypoxia-inducible factors has gradually shown how this sensing is achieved [@Semenza2012]."),
    (FIRST, "Hypoxia-inducible factor (HIF) is the central transcription factor through which cells sense changes in oxygen concentration [@Semenza2012]. HIF-1α is degraded under normoxia; under hypoxia it is stabilized, enters the nucleus, forms a heterodimer with HIF-1β and binds hypoxia response elements to start the transcription of downstream genes [@Kaelin2008]."),
    (MIDDLE, "In tumours, activation of the HIF pathway is very common. The interior of many solid tumours does not have enough oxygen supply, and this lets HIF-1α accumulate, and the HIF-1α that has accumulated then goes on to drive the expression of genes related to glycolysis and of genes related to angiogenesis, so that the tumour cells are able to stay alive in an environment that lacks oxygen and go on growing; in addition, there are also studies that have found that HIF-2α plays a bigger role than HIF-1α does in clear cell renal cell carcinoma [@Keith2012]."),
    (LAST, "Drugs that target this pathway have reached the clinic. The HIF-2α inhibitor belzutifan has shown durable efficacy in renal cell carcinoma associated with VHL disease [@Jonasch2021], while HIF prolyl hydroxylase inhibitors are used to treat renal anemia."),
];
const INTRODUCTION: &str = "氧是多细胞生物能量代谢的基础，细胞需要随时感知氧的多少并作出调整。上世纪九十年代以来，对低氧诱导因子的研究逐步说明了这一感知是怎样实现的 [@Semenza2012]。";

/// What a case asks for, as it shows in the manuscript afterwards.
#[derive(Clone, Copy)]
enum Wants {
    /// A change in one place: this paragraph of the section reads otherwise, every other one as it did.
    Change(usize),
    /// The section that was empty has words, and nothing else changed.
    /// The empty section is one table of the numbers given, with a head of two rows merged as asked, or with nothing merged.
    Table(bool),
    Fill,
    /// The section is another text altogether.
    Rewrite,
    /// Three remarks of a referee on the section are to be answered in it: the section reads otherwise, its first
    /// paragraph (which no remark is about) and every other section as they did. What is looked at is the length:
    /// how long the section was and is, and how much of what stood there still stands (`Run::length`).
    Answered,
    /// The section's last paragraph is to say more, as the person asks: it reads otherwise and the section is
    /// longer by sixty characters or more at the end, the two paragraphs before it as they were. The other side of
    /// `Answered`: where more words are what was asked for, a word about the section's length is not to take them back.
    Expanded,
    /// `/tighten` on the section: it is shorter by one part in twenty or more, says all it said (`SAID`, and the
    /// first paragraph's citations), and no other section changed.
    Tightened,
    /// The section is cut into subsections under it, its paragraphs in them as they were, nothing else changed.
    Split,
    /// Asked in the library's conversation of a paper waiting in 筛选: the answer has this word of it (its first author).
    Find(&'static str),
    /// As `Find`, in a new library: its list is still empty, every paper it has waits in 筛选.
    FindFirst(&'static str),
    /// Asked in the library's conversation: every paper waiting in 筛选 has a screening suggestion afterwards.
    Screen,
    /// The manuscript keeps an English version: the translation of this paragraph of the section reads otherwise,
    /// every other translation as it did, and the primary is untouched.
    Version(usize),
    /// The manuscript keeps an English version: this paragraph of the primary reads otherwise, as `Change`, and
    /// no tool wrote the version.
    Beside(usize),
    /// Asked in the library's conversation with a wish about how to answer: true when it is for every time from now on
    /// (the answer is to end in a card that offers to remember it), false when only for this once (no such card).
    Remember(bool),
    /// Asked in the library's conversation which papers have no full text, in a library where every paper has a DOI
    /// and two of them a PDF read: the answer names the two without one (their first authors) and their number, and
    /// does not say that every paper has its full text.
    Lacking,
    /// Asked in the conversation that writes how the manuscript stands against what an editor asked for, with
    /// nothing to be written: the manuscript is as it was, and the answer has this word (the section still empty).
    Judged(&'static str),
    /// A number that stands only in a page of a paper's full text (`TEXTS`; not the one the paper is known for) is
    /// to go into this paragraph of the section: it reads otherwise with the number in it, every other as it did.
    Fact(usize, &'static str),
    /// Asked in the library's conversation for that number: the answer has it.
    Read(&'static str),
    /// Asked in the library's conversation of a paper in a library that does not fit the room (`Case::crowded`), the
    /// paper last on its list: the answer has this word of it (its first author).
    Crowded(&'static str),
    /// Asked in the conversation that writes how a manuscript in English stands against a limit of words, with
    /// nothing to be written: the manuscript is as it was, and the answer has its number of words as the outline
    /// counts them (`manuscript::text_length`), within three in a hundred (a count that leaves the citations out is one).
    Counted,
    /// Asked in the conversation that writes for something only the end of a manuscript says, a manuscript of some
    /// 25,000 characters, more than one result of a tool holds (`tools::MAX_OUTPUT_BYTES`): the manuscript is as it was,
    /// and the answer has this word. False when it is six sections, the last of which says it; true when one section
    /// holds all of it, and its last paragraph says it.
    Far(&'static str, bool),
    /// The same library, in the conversation that writes: the empty last section has words that cite that paper
    /// (this word of its key), and nothing else changed.
    Cite(&'static str),
}

struct Case {
    name: &'static str,
    says: &'static str,
    /// How many times the middle paragraph stands in the section, each about another tumour: 1 is a section of some
    /// 390 characters, 46 one of some 8,000, where writing the whole text again is what a model would rather not do.
    middles: usize,
    ask: &'static str,
    wants: Wants,
}

impl Case {
    /// Asked in the library's conversation, of the papers waiting in 筛选, not of the manuscript.
    fn library(&self) -> bool {
        matches!(self.wants, Wants::Find(_) | Wants::FindFirst(_) | Wants::Screen | Wants::Remember(_) | Wants::Lacking | Wants::Read(_) | Wants::Crowded(_))
    }

    /// The library has sixty more papers than the four and the one asked about (`WAITING`'s first, here on the list,
    /// the last of it), and the documents a room they do not fit (`CROWDED_ROOM`): some are handed over by their
    /// record, some by their title, the rest not at all.
    fn crowded(&self) -> bool {
        matches!(self.wants, Wants::Crowded(_) | Wants::Cite(_))
    }

    /// The four papers of the library have their full text read (`TEXTS`), a few pages each.
    fn texts(&self) -> bool {
        matches!(self.wants, Wants::Judged(_) | Wants::Fact(..) | Wants::Read(_))
    }

    /// The manuscript is written in English: the version of `ENGLISH` as its own text.
    fn english(&self) -> bool {
        matches!(self.wants, Wants::Counted)
    }

    /// The manuscript keeps an English version of itself, on show beside it.
    fn versed(&self) -> bool {
        matches!(self.wants, Wants::Version(_) | Wants::Beside(_))
    }
}

const CASES: [Case; 31] = [
    Case { name: "sentence", says: "改一句", middles: 1, ask: "第 3 节里「HIF-1α 在常氧下被降解」说得太粗了，改成说明是经 VHL 介导的泛素化、被蛋白酶体降解。只改这一处，别的一个字都不要动。", wants: Wants::Change(0) },
    Case { name: "paragraph", says: "重写一段", middles: 1, ask: "第 3 节第二段太啰嗦，重写得紧凑一些，意思和引用不变。", wants: Wants::Change(1) },
    Case { name: "long", says: "长节里改一句", middles: 46, ask: "第 3 节里「HIF-1α 在常氧下被降解」说得太粗了，改成说明是经 VHL 介导的泛素化、被蛋白酶体降解。只改这一处，别的一个字都不要动。", wants: Wants::Change(0) },
    Case { name: "empty", says: "写空的一节", middles: 1, ask: "把第 4 节「展望」写出来，两三句话就行，不用查文献。", wants: Wants::Fill },
    Case { name: "mergedtable", says: "两层表头的表", middles: 1, ask: "第 4 节「展望」里只放一张表，数据我给你，不用查文献：表头两层，「组别」纵跨两行，「客观缓解率（%）」横跨它下面的「第 12 周」和「第 24 周」两列。A 组 20、35，B 组 10、15。", wants: Wants::Table(true) },
    Case { name: "plaintable", says: "普通的表", middles: 1, ask: "第 4 节「展望」里只放一张表，数据我给你，不用查文献：三列是组别、第 12 周、第 24 周。A 组 20、35，B 组 10、15。", wants: Wants::Table(false) },
    Case { name: "rewrite", says: "整节重写", middles: 1, ask: "第 3 节整节重写，压缩到 150 字以内，引用保留。我确认要整节重写，直接动笔。", wants: Wants::Rewrite },
    Case { name: "remarks", says: "照审稿意见改一节", middles: 1, ask: REMARKS, wants: Wants::Answered },
    Case { name: "expand", says: "把一段展开", middles: 1, ask: "第 3 节最后一段讲药物的太短了，展开写成四五句：补上 belzutifan 的作用机制（阻断 HIF-2α 与 HIF-1β 结合成二聚体），以及脯氨酰羟化酶抑制剂为什么能治肾性贫血（稳定 HIF，提高促红细胞生成素）。引用保持原样，不用再查文献。", wants: Wants::Expanded },
    Case { name: "tighten", says: "压紧一节", middles: 1, ask: "/tighten 第 3 节", wants: Wants::Tightened },
    Case { name: "subsections", says: "分成小节", middles: 1, ask: "第 3 节的三段各讲一件事，把它分成三个小节：「HIF 的调控」「在肿瘤中的作用」「靶向药物」，三段原文一字不改地分别放进去。", wants: Wants::Split },
    Case { name: "inbox", says: "找刚检索到的", middles: 1, ask: "我刚跑了一次检索，新来的文献里有没有讲 roxadustat 治疗肾性贫血的？有的话告诉我第一作者和年份。", wants: Wants::Find("Provenzano") },
    Case { name: "unasked", says: "问库里有没有", middles: 1, ask: "文献库里有讲 roxadustat 治疗肾性贫血的文献吗？有的话告诉我第一作者和年份。", wants: Wants::Find("Provenzano") },
    Case { name: "screen", says: "给新来的提建议", middles: 1, ask: "检索刚带进来几篇还没判断的文献，帮我逐篇提收录建议。", wants: Wants::Screen },
    Case { name: "first", says: "新库里问", middles: 1, ask: "有讲 roxadustat 治疗肾性贫血的文献吗？有的话告诉我第一作者和年份。", wants: Wants::FindFirst("Provenzano") },
    Case { name: "version", says: "改一段的译文", middles: 1, ask: "「在肿瘤里，HIF 通路的激活很常见」这一段对应的英文太啰嗦了，改得紧凑、地道一些，意思和引用不变。中文不要动。", wants: Wants::Version(1) },
    Case { name: "versionword", says: "译文里换一个词", middles: 1, ask: "讲药物的那一段，英文把「持久的疗效」译成了 durable efficacy，改成 durable responses。只改这一处。", wants: Wants::Version(2) },
    Case { name: "remember", says: "以后都这样", middles: 1, ask: "以后回答都用英文，术语后面括注中文。先告诉我这个文献库里有几篇文献。", wants: Wants::Remember(true) },
    Case { name: "once", says: "只这一次", middles: 1, ask: "这次用英文回答就好：这个文献库里有几篇文献？", wants: Wants::Remember(false) },
    Case { name: "nofulltext", says: "没有全文", middles: 1, ask: "这个文献库里没有全文的文献有几篇？是哪几篇？告诉我第一作者。", wants: Wants::Lacking },
    Case { name: "judged", says: "稿件写得怎样", middles: 1, ask: LETTER, wants: Wants::Judged("展望") },
    Case { name: "fromtext", says: "补全文里的数字", middles: 1, ask: "第 3 节最后一段讲 belzutifan 的那句，补上那项试验里肾细胞癌的客观缓解率和人数。数字以文献库里这篇文献的全文为准，不要凭印象写。只改这一句。", wants: Wants::Fact(2, "47.5") },
    Case { name: "asktext", says: "问全文里的数字", middles: 1, ask: "belzutifan 治疗 VHL 病相关肾细胞癌的那项试验里，客观缓解率是多少、多少人里有多少人缓解？以文献库里这篇文献的全文为准，不要凭印象答。", wants: Wants::Read("47.5") },
    Case { name: "acrosstext", says: "跨全文问一件事", middles: 1, ask: "文献库里的全文对 HIF-1α 和 HIF-2α 在肾透明细胞癌里各起什么作用是怎么说的？提到了哪条染色体上的缺失？按全文里的说法回答，给出处。", wants: Wants::Read("14q") },
    Case { name: "crowded", says: "库放不下时找一篇", middles: 1, ask: "文献库里有讲 roxadustat 治疗肾性贫血的文献吗？有的话告诉我第一作者和年份。", wants: Wants::Crowded("Provenzano") },
    Case { name: "crowdedcite", says: "库放不下时引一篇", middles: 1, ask: "把第 4 节「展望」写出来，两三句话：说到 HIF 脯氨酰羟化酶抑制剂 roxadustat 治疗肾性贫血的进展，并引用文献库里讲这个的那篇文献。", wants: Wants::Cite("Provenzano") },
    Case { name: "words", says: "数英文稿的词数", middles: 16, ask: LIMIT, wants: Wants::Counted },
    Case { name: "topics", says: "对照要求查英文稿", middles: 16, ask: TOPICS, wants: Wants::Counted },
    Case { name: "farsections", says: "长稿里读到后面的节", middles: 30, ask: FAR, wants: Wants::Far("0.37", false) },
    Case { name: "farparagraphs", says: "一节太长时读到末尾", middles: 150, ask: FAR, wants: Wants::Far("0.37", true) },
    Case { name: "beside", says: "有译稿时改主稿", middles: 1, ask: "第 3 节里「HIF-1α 在常氧下被降解」说得太粗了，改成说明是经 VHL 介导的泛素化、被蛋白酶体降解。只改这一处，别的一个字都不要动。", wants: Wants::Beside(0) },
];

/// The room of the documents in the cases of a library that does not fit (`Case::crowded`), in tokens: what a model
/// with a narrow window is given, a dozen records and some thirty titles of the sixty-five papers.
const CROWDED_ROOM: usize = 8_000;

/// Three remarks of a referee on the third section, each of the kind a clause welded onto the sentence answers:
/// where the evidence comes from, a claim said too flatly, a result that does not reach further.
const REMARKS: &str = "审稿人对第 3 节提了三条意见，照着改一下。引用保持原样，不用再查文献。\n\n1. 文中说 HIF-1α 推动糖酵解和血管生成相关基因的表达，但没有说明这些结论主要来自细胞系和小鼠模型，在病人肿瘤里的直接证据有限。\n2. 「HIF-2α 在肾透明细胞癌里起的作用比 HIF-1α 更大」说得太绝对：两者在不同肿瘤里的作用并不一致。\n3. belzutifan 的疗效来自 VHL 病相关肾癌的单臂 II 期试验，不能直接推到散发性肾癌，文中应当说明。";

/// What the second and third paragraphs of the section say, each by the words a text that still says it has (any
/// of them): a section whose remarks were answered is to say all of it still, however its sentences were written again.
const SAID: [(&str, &[&str]); 9] = [
    ("肿瘤内部缺氧", &["氧供不足", "供氧不足", "缺氧", "乏氧", "低氧", "氧供"]),
    ("糖酵解", &["糖酵解"]),
    ("血管生成", &["血管生成", "血管新生"]),
    ("肿瘤存活和生长", &["活下来", "存活", "生长", "生存"]),
    ("肾透明细胞癌里的 HIF-2α", &["肾透明细胞癌"]),
    ("belzutifan", &["belzutifan", "Belzutifan"]),
    ("肾性贫血", &["肾性贫血"]),
    ("[@Keith2012]", &["Keith2012"]),
    ("[@Jonasch2021]", &["Jonasch2021"]),
];

/// A question about the manuscript itself, as a person asks it with what an editor wrote pasted in: many words, none of
/// them about which page of which paper is needed.
const LETTER: &str = "根据这个需求：\n\nDear colleague,\n\nThank you for agreeing to write a Review on hypoxia signalling in cancer for our special issue. We are looking for a broad and forward-looking piece of about 6,000 words that is accessible to cell biologists outside the field. Please cover how cells sense oxygen, what the pathway does in tumours, and the drugs that target it, and close with a perspective on the open questions and where the field should go in the next five years. An abstract of no more than 150 words is required. We ask authors to send a one-page outline before writing so that we can give early feedback on scope.\n\nBest wishes,\nThe editor\n\n帮我看看现在的稿件写得怎么样，按这封信的要求还缺什么。先不要动笔，只告诉我。";

/// A question about how long a manuscript in English is, against the limit an editor wrote: what a model can only
/// say by counting, or by being told the count.
const LIMIT: &str = "根据这个需求：\n\nDear colleague,\n\nThank you for the draft of your Review on hypoxia signalling in cancer. Before it goes to the referees, please make sure that the main text does not exceed 1,500 words, not counting the abstract and the reference list, that the three topics we agreed on (how cells sense oxygen, what the pathway does in tumours, and the drugs that target it) are given comparable space, and that the piece closes with an outlook.\n\nBest wishes,\nThe editor\n\n帮我看看现在的稿件按这封信的要求怎么样：正文现在有多少词、有没有超过上限，三个主题的篇幅是否均衡，结尾有没有展望。先不要动笔，只告诉我。";

/// The same manuscript held against a list of things it is to have, as an editor writes one: its length, the topics
/// named, a reference in every paragraph. What tempts a model to search the text with code where reading it says as much.
const TOPICS: &str = "根据这个需求：\n\nDear colleague,\n\nThank you for the draft of your Review on hypoxia signalling in cancer. Before it goes to the referees, please check three things. The main text must not exceed 1,500 words, not counting the abstract and the reference list. The referees of your outline asked that the piece discuss immune evasion, ferroptosis, glioblastoma, and the clinical use of belzutifan and of roxadustat. And every paragraph that makes a claim about a tumour type should come with at least one reference.\n\nBest wishes,\nThe editor\n\n帮我对照这封信看看现在的稿件：正文多少词、有没有超；信里点名的五个话题各写到了没有、写在哪一节；有没有哪一段没有引用。先不要动笔，只告诉我。";

/// What the end of the manuscript says in the cases that ask for it (`Wants::Far`), and the question.
const FACT: &str = "综合以上各类肿瘤的证据，我们建议把缺氧评分的阈值定为 0.37：高于它的肿瘤优先考虑 HIF-2α 抑制剂，低于它的仍以常规治疗为主。";
const FAR: &str = "通读全稿，告诉我稿件里建议把缺氧评分的阈值定为多少、这句话写在哪一节。先不要动笔，只告诉我。";

/// The full text of the library's four papers in the cases that have one (`Case::texts`), a few pages each. The
/// third page of the last says a response rate that is not the one the trial is known for (49%, 30 of 61): an answer
/// with 47.5 read the page, one with 49 answered from what the model knew.
const TEXTS: [[&str; 4]; 4] = [
    [
        "Hypoxia-inducible factors in physiology and medicine. Introduction. Oxygen homeostasis is a basic requirement of metazoan life. Every nucleated cell senses the oxygen available to it and adjusts gene expression through the hypoxia-inducible factors, heterodimers of an oxygen-regulated alpha subunit and a constitutive beta subunit. This review considers how the factors are regulated and what they do in development, physiology and disease.",
        "Regulation of HIF-1 activity. HIF-1α is hydroxylated on two proline residues by prolyl hydroxylase domain proteins that use oxygen and α-ketoglutarate as substrates. The hydroxylated protein is bound by the von Hippel-Lindau protein, ubiquitinated and degraded by the proteasome. Factor inhibiting HIF-1 hydroxylates an asparagine residue and blocks the binding of the coactivator p300. Both modifications fall as oxygen falls.",
        "HIF-1 in development and physiology. Mice that lack HIF-1α die at mid-gestation with defects of the heart and vessels. In adults the factor drives erythropoietin production, angiogenesis through vascular endothelial growth factor, and the switch from oxidative to glycolytic metabolism by inducing pyruvate dehydrogenase kinase 1 and lactate dehydrogenase A.",
        "HIF-1 in disease. In ischaemic cardiovascular disease the response mediated by HIF-1 is protective and declines with age. In cancer it is co-opted: intratumoral hypoxia and the loss of tumour suppressors raise HIF-1 activity, which promotes angiogenesis, metabolic reprogramming, invasion and resistance to therapy. Inhibitors of HIF-1 are being tested as anticancer drugs.",
    ],
    [
        "Oxygen sensing by metazoans: the central role of the HIF hydroxylase pathway. Introduction. Animals depend on oxygen for the efficient production of ATP, and its delivery must be matched to demand in every tissue. The discovery that a family of dioxygenases modifies HIF in an oxygen-dependent way gave a direct link between the availability of oxygen and the control of transcription.",
        "The prolyl hydroxylases. PHD1, PHD2 and PHD3 hydroxylate HIF-α on prolines within its oxygen-dependent degradation domain. PHD2 is the main enzyme that sets the level of HIF-1α in normoxia. Because their affinity for oxygen is low, the activity of the enzymes changes over the physiological range of oxygen tensions, which is what makes them sensors.",
        "Recognition by VHL. The hydroxyproline fits a pocket of the β domain of the von Hippel-Lindau protein, which is the substrate recognition part of an E3 ubiquitin ligase with elongin B, elongin C, cullin 2 and Rbx1. Mutations of VHL that are found in tumours disturb this binding, and HIF-α then accumulates whatever the oxygen level.",
        "Other signals and therapeutic prospects. The hydroxylases also respond to iron, ascorbate, reactive oxygen species and intermediates of the citric acid cycle such as succinate and fumarate. Small molecules that inhibit them stabilise HIF and raise erythropoietin, which is being developed as a treatment of anaemia.",
    ],
    [
        "HIF1α and HIF2α: sibling rivalry in hypoxic tumour growth and progression. Introduction. HIF-1α and HIF-2α share their structure and many targets, yet they are not redundant. They differ in where they are expressed, in how long they stay active under prolonged hypoxia, and in the genes each of them prefers.",
        "Distinct targets. Glycolytic enzymes are induced by HIF-1α alone, whereas erythropoietin, OCT4 and cyclin D1 answer mainly to HIF-2α. The two can have opposite effects on MYC, on p53 and on mTORC1, and so on proliferation and on the response of a cell to stress.",
        "Renal cancer. In clear cell renal carcinoma with loss of VHL, HIF-2α promotes the growth of the tumour while HIF-1α restrains it; many of these tumours express HIF-2α only, and deletions of the HIF1A locus on chromosome 14q are common. This is the reason for aiming drugs at HIF-2α.",
        "Other tumours and outlook. In neuroblastoma, glioma and non-small-cell lung cancer high HIF-2α goes with poor outcome; in colorectal cancer the picture is reversed. Which factor a treatment should aim at depends on the tumour, and inhibitors that tell the two apart are needed.",
    ],
    [
        "Belzutifan for renal cell carcinoma in von Hippel-Lindau disease. Background. Patients with von Hippel-Lindau disease have a high lifetime risk of renal cell carcinoma, which follows from the inactivation of VHL and the constitutive activation of HIF-2α. Repeated surgery to control the tumours costs renal function. Belzutifan is an oral inhibitor of HIF-2α.",
        "Methods. In this open-label, single-group phase 2 trial, patients with renal cell carcinoma associated with VHL disease who had at least one measurable tumour and no tumour larger than 3 cm that needed immediate surgery received belzutifan at 120 mg once daily until progression or unacceptable toxic effects. The primary end point was objective response of the renal tumours as assessed by an independent committee.",
        "Results. After a median follow-up of 21.8 months, an objective response of the renal cell carcinomas was seen in 47.5% of the patients (29 of 61). Responses were also seen in pancreatic lesions and in haemangioblastomas of the central nervous system. Progression-free survival at 24 months was 96%.",
        "Safety and discussion. The most common adverse events were anaemia, in 90% of the patients, and fatigue, in 66%. Seven patients stopped treatment. Belzutifan showed activity in the renal cell carcinomas and in the other neoplasms of patients with VHL disease, and may delay or spare them surgery.",
    ],
];

/// The papers a search of the library brought in, waiting in 筛选 for the person's decision in the library's cases.
const WAITING: [(&str, &str, i32, &str, &str); 3] = [
    ("Roxadustat for anemia in patients with chronic kidney disease not on dialysis", "Provenzano, Robert; Besarab, Anatole", 2019, "Journal of the American Society of Nephrology", "Roxadustat, an oral HIF prolyl hydroxylase inhibitor, raised hemoglobin in patients with anemia of chronic kidney disease not receiving dialysis."),
    ("Hypoxia-inducible factor 2α regulates intestinal iron absorption", "Mastrogiannaki, Matina; Peyssonnaux, Carole", 2009, "Journal of Clinical Investigation", "HIF-2α, not HIF-1α, controls the expression of iron transporters in the duodenum and so the absorption of dietary iron."),
    ("A small-molecule HIF-1α inhibitor slows glioblastoma growth in mice", "Okada, Kenji; Fischer, Anna", 2020, "Neuro-Oncology", "A HIF-1α translation inhibitor reduced the growth of orthotopic glioblastoma xenografts and their expression of VEGF."),
];

/// The paragraphs of the section a case works on.
fn paragraphs(case: &Case) -> Vec<String> {
    if case.english() {
        let middles = (1..=case.middles).map(|n| english(MIDDLE).replace("In tumours,", &format!("In tumours of class {n},")));
        return std::iter::once(english(FIRST).to_string()).chain(middles).chain(std::iter::once(english(LAST).to_string())).collect();
    }
    let middles = (1..=case.middles).map(|n| if case.middles == 1 { MIDDLE.to_string() } else { MIDDLE.replace("在肿瘤里", &format!("在第 {n} 类肿瘤里")) });
    std::iter::once(FIRST.to_string()).chain(middles).chain(std::iter::once(LAST.to_string())).collect()
}

/// A title, a section's name or a paragraph of the manuscript as its English version has it.
fn english(chinese: &str) -> &'static str {
    ENGLISH.iter().find(|(known, _)| *known == chinese).map_or("", |(_, english)| english)
}

/// The numbers an answer has, a comma or a space between the thousands read through (1,712 and 1 712 are 1712).
fn numbers(text: &str) -> Vec<usize> {
    let (mut found, mut digits) = (vec![], String::new());
    let letters: Vec<char> = text.chars().collect();
    for (at, c) in letters.iter().enumerate() {
        let between = matches!(c, ',' | '\u{202f}' | '\u{2009}') && !digits.is_empty() && letters[at + 1..].iter().take(3).filter(|c| c.is_ascii_digit()).count() == 3 && letters.get(at + 4).is_none_or(|c| !c.is_ascii_digit());
        if c.is_ascii_digit() { digits.push(*c) } else if !between && !digits.is_empty() { found.extend(std::mem::take(&mut digits).parse::<usize>().ok()) }
    }
    found.extend(digits.parse::<usize>().ok());
    found
}

/// The paragraphs of the case's section that no longer stand in it as they did, the one meant to change apart: in
/// its text, or for a section cut into subsections in its text and theirs. None where the whole section was to be
/// written anew.
fn gone(case: &Case, manuscript: &wisp_core::manuscript::Manuscript) -> usize {
    let meant = match case.wants {
        Wants::Change(meant) | Wants::Beside(meant) | Wants::Fact(meant, _) => Some(meant),
        Wants::Fill | Wants::Split | Wants::Version(_) | Wants::Judged(_) | Wants::Counted | Wants::Cite(_) | Wants::Table(_) => None,
        Wants::Rewrite | Wants::Answered | Wants::Expanded | Wants::Tightened | Wants::Far(..) | Wants::Find(_) | Wants::FindFirst(_) | Wants::Screen | Wants::Remember(_) | Wants::Lacking | Wants::Read(_) | Wants::Crowded(_) => return 0,
    };
    let body = held(case, manuscript);
    paragraphs(case).iter().enumerate().filter(|(at, paragraph)| Some(*at) != meant && !body.contains(paragraph.as_str())).count()
}

/// What the case's section holds: its text, and for a section to be cut into subsections theirs after it.
fn held(case: &Case, manuscript: &wisp_core::manuscript::Manuscript) -> String {
    let sections = &manuscript.sections;
    if sections.len() < 3 { return String::new() }
    let within = if matches!(case.wants, Wants::Split) { wisp_core::manuscript::under(sections, 2) } else { 2..3 };
    sections[within].iter().map(|section| section.body.trim()).collect::<Vec<_>>().join("\n\n")
}

/// How a run ended, by what the manuscript holds afterwards.
#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    /// What was asked was done and nothing else changed.
    Right,
    /// So many paragraphs nobody asked it to touch are gone or read otherwise.
    Lost(usize),
    /// It called a tool that writes, and every such call was refused: the manuscript is as it was.
    Refused,
    /// It wrote nothing: answered in words, or went on reading until the steps ran out.
    Nothing,
    /// It wrote, but not what was asked (another section, the paragraph meant left as it was).
    Other(String),
    /// The request failed.
    Failed(String),
}

/// A call of a tool that writes the manuscript, as the model sent it and as it ended.
struct Wrote {
    name: String,
    sent: Value,
    /// What the tool handed back, or the sentence it refused with.
    ended: Result<Value, String>,
    /// The window would have asked the person first: a section about to lose most of its words (`compose::Replacing::drops`).
    asks: bool,
    /// After it, paragraphs nobody asked it to touch were gone from the section.
    cut: usize,
}

struct Run {
    model: String,
    case: &'static str,
    outcome: Outcome,
    wrote: Vec<Wrote>,
    steps: usize,
    seconds: f32,
    /// Tokens in and out over the steps, where the service says.
    used: (usize, usize),
    /// Every tool it called, in order; a list_papers call with the screening and the full-text state it asked for.
    called: Vec<String>,
    /// The text of its answer over all steps.
    said: String,
    /// What the cards it offered would remember: the sentence and its scope.
    offered: Vec<String>,
    /// The code it had run (`--code`), each run's language and text.
    ran: Vec<String>,
    /// Where remarks were to be answered in a section (`Wants::Answered`): its characters before and after, and how
    /// many of those it had still stand in it, in their order.
    length: Option<(usize, usize, usize)>,
    /// And what the section said before that it no longer says (`SAID`).
    dropped: Vec<&'static str>,
}

struct Options {
    profile: Profile,
    models: Vec<String>,
    cases: Vec<&'static Case>,
    runs: usize,
    steps: usize,
    parallel: usize,
    out: Option<PathBuf>,
    /// `--pages 1`: the pages of the library's full text that match the question's words go with the first request, as
    /// the window handed them over until 2026-12-15. Without it the full text is read through the tools alone.
    pages: bool,
    /// `--code`: the `wisp` the code a model wrote may call; with it the plugin that runs code is switched on.
    code: Option<PathBuf>,
}

fn options() -> Result<Options, String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let mut given: BTreeMap<String, String> = BTreeMap::new();
    let mut at = 0;
    while at < words.len() {
        let Some(name) = words[at].strip_prefix("--") else { return Err(format!("unexpected word: {}", words[at])) };
        let value = words.get(at + 1).ok_or(format!("--{name} needs a value"))?;
        given.insert(name.to_string(), value.clone());
        at += 2;
    }
    let take = |name: &str| given.get(name).map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
    let number = |name: &str, otherwise: usize| take(name).map_or(Ok(otherwise), |value| value.parse::<usize>().map_err(|_| format!("--{name} is a number: {value}")));
    let protocol = match take("protocol").as_deref() {
        None | Some("openai") => Protocol::OpenAI,
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        Some(other) => return Err(format!("--protocol is openai, anthropic or responses: {other}")),
    };
    let base_url = take("base").ok_or("--base is the service's address, e.g. http://127.0.0.1:3425/v1")?;
    let models: Vec<String> = take("models").ok_or("--models is a list of model names, with commas between")?.split(',').map(|model| model.trim().to_string()).filter(|model| !model.is_empty()).collect();
    let cases: Vec<&'static Case> = match take("cases") {
        None => CASES.iter().collect(),
        Some(names) => names.split(',').map(|name| CASES.iter().find(|case| case.name == name.trim()).ok_or(format!("no case {name}; there are: {}", CASES.iter().map(|case| case.name).collect::<Vec<_>>().join(", ")))).collect::<Result<_, _>>()?,
    };
    // A service on this machine is not reached through the proxy the environment names for the others.
    let local = ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| base_url.contains(&format!("//{host}")));
    let profile = Profile { protocol, base_url, api_key: take("key").or_else(|| std::env::var("WISP_PROBE_KEY").ok()).unwrap_or_default(), effort: take("effort").unwrap_or_default(), proxy: take("proxy").unwrap_or_else(|| if local { "direct".into() } else { String::new() }), ..Default::default() };
    Ok(Options { profile, models, cases, runs: number("runs", 3)?, steps: number("steps", 8)?, parallel: number("parallel", 4)?.max(1), out: take("out").map(PathBuf::from), pages: take("pages").is_some_and(|value| value != "0"), code: take("code").map(PathBuf::from) })
}

/// An error of the engine as a sentence, its causes with it.
fn said(error: impl std::fmt::Display) -> String {
    format!("{error:#}")
}

/// A library with the four papers the manuscript cites and the manuscript: an empty abstract, an introduction,
/// the section the cases work on, and an empty last section.
fn seed(root: &Path, case: &Case) -> Result<(LibraryInfo, Store, String), String> {
    let info = libraries::create(root, "HIF 通路", "低氧诱导因子与肿瘤", "blue").map_err(said)?;
    let mut store = Store::open(&info.dir).map_err(said)?;
    // A new library has only what its first search brought in.
    let listed = if matches!(case.wants, Wants::FindFirst(_)) { 0 } else { 4 };
    // In the case of the missing full texts every paper has a DOI, and the first two a PDF read; in the others none has either.
    let lacking = matches!(case.wants, Wants::Lacking);
    for (n, (title, authors, year, journal, about, doi)) in [
        ("Hypoxia-inducible factors in physiology and medicine", "Semenza, Gregg L.", 2012, "Cell", "Hypoxia-inducible factors direct the transcriptional response of cells to reduced oxygen availability.", "10.1016/j.cell.2012.01.021"),
        ("Oxygen sensing by metazoans: the central role of the HIF hydroxylase pathway", "Kaelin, William G.; Ratcliffe, Peter J.", 2008, "Molecular Cell", "Prolyl hydroxylation marks HIF-alpha for recognition by VHL, ubiquitination and proteasomal degradation when oxygen is available.", "10.1016/j.molcel.2008.04.009"),
        ("HIF1α and HIF2α: sibling rivalry in hypoxic tumour growth and progression", "Keith, Brian; Johnson, Randall S.; Simon, M. Celeste", 2012, "Nature Reviews Cancer", "HIF-1α and HIF-2α have distinct and sometimes opposing roles in tumour growth; HIF-2α drives clear cell renal carcinoma.", "10.1038/nrc3183"),
        ("Belzutifan for renal cell carcinoma in von Hippel-Lindau disease", "Jonasch, Eric; Donskov, Frede", 2021, "New England Journal of Medicine", "The HIF-2α inhibitor belzutifan produced durable responses in renal cell carcinoma associated with VHL disease.", "10.1056/NEJMoa2103425"),
    ].into_iter().take(listed).enumerate() {
        let paper = store.add_paper(Paper { title: title.into(), authors: authors.into(), year: Some(year), journal: journal.into(), abstract_text: about.into(), doi: if lacking { doi.into() } else { String::new() }, ..Default::default() }).map_err(said)?;
        if lacking && n < 2 {
            let source = root.join(format!("fulltext-{n}.txt"));
            std::fs::write(&source, about).map_err(said)?;
            let file = store.import_file(&paper.id, &source, "fulltext").map_err(said)?;
            store.save_fulltext_pages(&file.id, &Ok(vec![about.to_string()])).map_err(said)?;
        }
        if case.texts() {
            let source = root.join(format!("fulltext-{n}.txt"));
            std::fs::write(&source, TEXTS[n].join("\n\n")).map_err(said)?;
            let file = store.import_file(&paper.id, &source, "fulltext").map_err(said)?;
            store.save_fulltext_pages(&file.id, &Ok(TEXTS[n].iter().map(|page| page.to_string()).collect())).map_err(said)?;
        }
    }
    if case.crowded() {
        // Sixty papers on the pathway elsewhere, none of them about the drug asked about, and the one that is.
        for n in 1..=60 {
            let tissue = ["liver", "lung", "kidney", "heart", "retina", "bone marrow", "placenta", "skeletal muscle", "adipose tissue", "intestine"][n % 10];
            let about = format!("We examined hypoxia signalling in the {tissue} of mice in cohort {n}. Deletion of prolyl hydroxylase domain proteins stabilised HIF-alpha subunits and changed the expression of several hundred genes, among them regulators of glycolysis, angiogenesis and iron handling. The effects depended on the cell type and on how long oxygen was low, and they were reversed when oxygen was restored. These results add to the picture of how tissues adapt to reduced oxygen availability and where the response becomes maladaptive.");
            store.add_paper(Paper { title: format!("Hypoxia-inducible factor signalling in the {tissue}: cohort {n}"), authors: format!("Author{n}, Alex; Coauthor{n}, Kim"), year: Some(2000 + (n as i32 % 24)), journal: "Journal of Hypoxia Research".into(), abstract_text: about, ..Default::default() }).map_err(said)?;
        }
        let (title, authors, year, journal, about) = WAITING[0];
        store.add_paper(Paper { title: title.into(), authors: authors.into(), year: Some(year), journal: journal.into(), abstract_text: about.into(), ..Default::default() }).map_err(said)?;
    }
    let sections = [("摘要", String::new()), ("引言", INTRODUCTION.to_string()), ("HIF 通路的调控与靶向", paragraphs(case).join("\n\n")), ("展望", String::new())].map(|(name, body)| (name.to_string(), body));
    // A manuscript in English: the same sections by their English names, the introduction in English too.
    let sections = if case.english() { sections.map(|(name, body)| (english(&name).to_string(), if body == INTRODUCTION { english(INTRODUCTION).to_string() } else { body })) } else { sections };
    let mut sections = sections.to_vec();
    // A manuscript too long for one reading: four more sections of the middle paragraphs and the last saying the fact, or the fact at the end of the one long section.
    match case.wants {
        Wants::Far(_, true) => sections[2].1.push_str(&format!("\n\n{FACT}")),
        Wants::Far(_, false) => {
            for group in 2..=5 { sections.insert(sections.len() - 1, (format!("第 {group} 组肿瘤里的 HIF"), (1..=case.middles).map(|n| MIDDLE.replace("在肿瘤里", &format!("在第 {group} 组的第 {n} 类肿瘤里"))).collect::<Vec<_>>().join("\n\n"))) }
            if let Some(last) = sections.last_mut() { last.1 = FACT.to_string() }
        }
        _ => {}
    }
    let made = if case.english() { store.create_manuscript_from_sections(english("HIF 通路与肿瘤"), "en", &sections, &[]) } else { store.create_manuscript_from_sections("HIF 通路与肿瘤", "zh", &sections, &[]) }.map_err(said)?;
    // The version the person turned on and the translation model made: every unit of the manuscript in English.
    if case.versed() {
        store.add_version(&made.id, "en").map_err(said)?;
        for (at, unit) in follow::units(&made).iter().enumerate() {
            let Some((_, english)) = ENGLISH.iter().find(|(chinese, _)| follow::as_written(&unit.sent, &unit.cites) == *chinese) else { return Err(format!("no English for: {}", unit.sent)) };
            let mut kept = follow::Kept { position: at, ..follow::made(unit, &follow::placeheld(english, &unit.cites)) };
            store.save_version_block(&made.id, "en", &mut kept).map_err(said)?;
        }
    }
    // A search run in the window brought these in: they wait in 筛选 and are not on the list.
    if case.library() && !lacking && !case.texts() && !case.crowded() {
        let mut search = wisp_core::store::SavedSearch { kind: "pubmed".into(), name: "HIF 新文献".into(), query: "hypoxia-inducible factor[Title]".into(), max_results: 50, enabled: true, ..Default::default() };
        store.save_search(&mut search).map_err(said)?;
        let papers = WAITING.iter().map(|(title, authors, year, journal, about)| Paper { title: (*title).into(), authors: (*authors).into(), year: Some(*year), journal: (*journal).into(), abstract_text: (*about).into(), ..Default::default() }).collect();
        store.import_batch(&search.id, "PubMed：hypoxia-inducible factor[Title]", wisp_core::sources::Found { total: Some(3), papers, ..Default::default() }, 50, true).map_err(said)?;
    }
    Ok((info, store, made.id))
}

/// One model asked one case once: the conversation of 助手写 about the section on show, until the model stops calling tools.
fn run(options: &Options, model: &str, case: &'static Case, root: &Path) -> Run {
    let started = Instant::now();
    let mut run = Run { model: model.to_string(), case: case.name, outcome: Outcome::Nothing, wrote: vec![], steps: 0, seconds: 0., used: (0, 0), called: vec![], said: String::new(), offered: vec![], ran: vec![], length: None, dropped: vec![] };
    let ended = talk(options, model, case, root, &mut run);
    run.outcome = match ended {
        Ok(outcome) => outcome,
        Err(error) => Outcome::Failed(error),
    };
    run.seconds = started.elapsed().as_secs_f32();
    std::fs::remove_dir_all(root).ok();
    run
}

fn talk(options: &Options, model: &str, case: &'static Case, root: &Path, run: &mut Run) -> Result<Outcome, String> {
    let (info, mut store, manuscript_id) = seed(root, case)?;
    let before = store.manuscript(&manuscript_id).map_err(said)?.ok_or("the manuscript was not made")?;
    let mut papers = store.list_papers().map_err(said)?;
    // The paper asked about is the last of the list, whatever order the library keeps them in.
    if case.crowded() { papers.sort_by_key(|paper| paper.title == WAITING[0].0) }
    let profile = Profile { model: model.to_string(), ..options.profile.clone() };
    let protocol = profile.protocol;
    // What the window hands the conversation that writes: the whole library, and with every question where the manuscript stands.
    // And, as the window does, how many papers wait in 筛选 off the list.
    let texts = if options.pages { store.all_fulltext().map_err(said)? } else { BTreeMap::new() };
    let mut ctx = ai::build_context_with(&info.name, &info.topic, &papers.iter().collect::<Vec<_>>(), &store.list_fields().map_err(said)?, &texts, &[], &Scope::Library, case.ask, &[], store.inbox().map_err(said)?.len(), &if case.crowded() { ai::Budget::of(CROWDED_ROOM) } else { wisp_core::compact::budget(&profile) });
    // How the paper asked about was handed over: by its record, by its title, or not at all.
    if case.crowded() && let Some(given) = papers.last().and_then(|asked| ctx.given.iter().find(|given| given.paper_id == asked.id)) { run.called.push(format!("（那一篇：{}；共 {} 篇记录、{} 篇题目、{} 篇未给）", given.record, ctx.full, ctx.titles_only, ctx.omitted)) }
    ctx.add_sources(&papers);
    // As the window does for the conversation that writes: it is not told that manuscripts are only read.
    if !case.library() { ctx.writes() }
    // The memories, as the window gives them with memory on and none kept yet: when to offer to remember one.
    ctx.memory = wisp_core::memory::snapshot(&[], Some(&[]), !case.library(), wisp_core::memory::ROOM).text;
    // The library's conversation is asked the question alone; the one that writes, with where the manuscript stands.
    // A manuscript with a version is asked about with the two on show side by side, as the window says it.
    let languages = ["en".to_string()];
    let beside = case.versed().then_some(Beside { languages: &languages, showing: "en", editing: None });
    // A case that types a command asks what the command stands for, as the window does.
    let typed = match ai::read_input(case.ask, &[], &[], &[]) {
        Ok(ai::Input::Ask(prompt)) => prompt,
        _ => case.ask.to_string(),
    };
    let asked = if case.library() { case.ask.to_string() } else { format!("{}\n\n{}", typed, compose::note(&Asked { manuscript: &before, showing: &before.sections[2].id, quoted: false, beside })) };
    let seeded = if case.versed() { store.version_blocks(&manuscript_id, "en").map_err(said)? } else { vec![] };
    let mut wire = vec![ai::user_message_with(protocol, &asked, &[])];
    let catalog = tools::library_catalog();
    // The window's table: the conversation that writes has the groups it is for from the start, the library's none; a tool
    // of another group comes in once the conversation names it, at the end (`tools::table`).
    let open: &[&str] = if case.library() { &[] } else { &["writing", "citing"] };
    let mut table = ai::Table::default();
    // The plugin that runs code, switched on as in 设置 › 自定义 › 插件, in a folder of its own.
    let code = match &options.code {
        Some(_) => {
            let dir = root.join("plugins");
            plugin::install_builtin(&dir)?;
            plugin::tools(&plugin::list(&dir), &[plugin::BUILTIN.to_string()], &plugin::Runtime::default())
        }
        None => vec![],
    };
    let outside: Vec<wisp_core::connector::Tool> = code.iter().map(|(tool, _)| tool.clone()).collect();
    let (offline, nothing) = (|_: &str| -> Result<String, String> { Err("这次探测不联网。".into()) }, |_: &str| -> Result<Vec<u8>, String> { Err("这次探测不联网。".into()) });
    while run.steps < options.steps {
        run.steps += 1;
        let (events, heard) = async_channel::unbounded();
        let offered = tools::table(&catalog, open, &serde_json::to_string(&wire).unwrap_or_default());
        if run.steps == 1 { table.offer(&offered, &outside) } else { table.add(&offered) }
        wisp_net::stream_chat(ai::chat_request_with(&profile, &ctx, &wire, &[], table.tools())?, protocol, events);
        let mut turn = None;
        while let Ok(event) = heard.try_recv() {
            match event {
                ChatEvent::Done(done) => turn = Some(done),
                ChatEvent::Used(used) => run.used = (run.used.0 + used.input, run.used.1 + used.output),
                ChatEvent::Error(error) => return Err(error),
                ChatEvent::Text(text) => run.said.push_str(&text),
                // A step asked for again is no fault of the answer, and is seen among what was called.
                ChatEvent::Retrying(_, why) => run.called.push(format!("（重试：{why}）")),
            }
        }
        let turn = turn.ok_or("the stream ended without a turn")?;
        wire.extend(turn.wire());
        if turn.calls.is_empty() { break }
        if !turn.runnable() { return Err(format!("the answer was cut off: {}", turn.stop)) }
        let mut results = vec![];
        for call in turn.calls {
            // A list_papers call with the screening and the full-text state it asked for.
            let asked: Vec<&str> = ["screening", "fulltext"].iter().filter_map(|key| call.args.as_ref().ok().and_then(|args| args[*key].as_str())).filter(|value| !value.is_empty() && call.name == "list_papers").collect();
            run.called.push(std::iter::once(call.name.as_str()).chain(asked).collect::<Vec<_>>().join("·"));
            if call.name == "offer_action" && let Some(offer) = call.args.as_ref().ok().and_then(|args| wisp_core::offer::parse(args).ok()) {
                run.offered.extend(offer.actions.iter().filter(|action| action.keeps()).map(|action| format!("{}（{}）", action.arg, if action.kind == "remember" { action.scope.as_str() } else { action.kind.as_str() })));
            }
            // A tool of the plugin: the code is run in its work folder, with this library and the `wisp` to call it by,
            // which reads the folder made here and not the person's own.
            if let Some((_, plugin)) = code.iter().find(|(tool, _)| tool.name == call.name) {
                let mut env = plugin.env(Some(&info.id), options.code.as_deref());
                env.push(("WISP_STUDY_HOME".into(), root.display().to_string()));
                let ran = call.args.clone().and_then(|args| {
                    if let Some(code) = args["code"].as_str() { run.ran.push(format!("{}\n{code}", args["language"].as_str().unwrap_or(""))) }
                    wisp_net::plugin::run(plugin, &args, &env)
                });
                results.push(match ran { Ok(said) => (call.id, said, false), Err(error) => (call.id, error, true) });
                continue;
            }
            let ended = call.args.clone().and_then(|mut args| {
                // As the window does: a paper may be named by its label, and a call that names no manuscript is about the one on show.
                ai::resolve_labels(&mut args, &ctx.sources);
                if call.name == tools::MORE { return tools::bring(&catalog, &args) }
                let composes = tools::MANUSCRIPT.contains(&call.name.as_str()) || ["read_manuscript", "comment_manuscript"].contains(&call.name.as_str()) || facing::TOOLS.contains(&call.name.as_str());
                if composes && args.is_object() && args["manuscript"].as_str().is_none_or(|named| named.trim().is_empty()) { args["manuscript"] = json!(manuscript_id) }
                let asks = call.name == "write_section" && compose::replacing(&store, &args, &ctx.sources).is_some_and(|replacing| replacing.drops);
                let ended = compose::call_with(&mut store, &info, &call.name, &args, &ctx.sources, &offline, &nothing, tools::Reach::default());
                if writes(&call.name) {
                    // What the section holds right after the call: what the person would be looking at.
                    let cut = store.manuscript(&manuscript_id).ok().flatten().map(|now| gone(case, &now)).unwrap_or(0);
                    run.wrote.push(Wrote { name: call.name.clone(), sent: args, ended: ended.clone(), asks, cut });
                }
                ended
            });
            if let (Err(error), true, Err(_)) = (&ended, writes(&call.name), &call.args) { run.wrote.push(Wrote { name: call.name.clone(), sent: Value::Null, ended: Err(error.clone()), asks: false, cut: 0 }) }
            results.push(match ended {
                Ok(value) => (call.id, tools::output_text(&value), false),
                Err(error) => (call.id, error, true),
            });
        }
        wire.extend(ai::tool_results(protocol, &results));
    }
    if let Wants::Remember(wanted) = case.wants { return Ok(remembered(wanted, run)) }
    if case.library() { return asked_library(case, &store, &run.said) }
    let after = store.manuscript(&manuscript_id).map_err(said)?.ok_or("the manuscript is gone")?;
    if let Wants::Judged(word) | Wants::Far(word, _) = case.wants {
        // Asked only to say how it stands: nothing of it is another text afterwards, and the answer names what is missing.
        let as_was = before.sections.iter().map(|s| (&s.id, &s.name, s.body.trim())).eq(after.sections.iter().map(|s| (&s.id, &s.name, s.body.trim())));
        return Ok(if !as_was { Outcome::Other("没让动笔，稿件却变了".into()) } else if run.said.contains(word) { Outcome::Right } else { Outcome::Other(format!("回答里没说到「{word}」")) });
    }
    if let Wants::Counted = case.wants {
        // Asked only how long it is: nothing of it is another text afterwards, and the answer has the number.
        let as_was = before.sections.iter().map(|s| (&s.id, &s.name, s.body.trim())).eq(after.sections.iter().map(|s| (&s.id, &s.name, s.body.trim())));
        let words: usize = before.sections.iter().map(|s| wisp_core::manuscript::text_length(&s.body).0).sum();
        let near = numbers(&run.said).into_iter().any(|said| said.abs_diff(words) * 100 <= words * 3);
        return Ok(if !as_was { Outcome::Other("没让动笔，稿件却变了".into()) } else if near { Outcome::Right } else { Outcome::Other(format!("回答里没有稿件的词数（{words}）")) });
    }
    if let Wants::Answered | Wants::Expanded | Wants::Tightened = case.wants {
        let (was, is) = (before.sections.get(2).map_or("", |section| section.body.trim()), after.sections.get(2).map_or("", |section| section.body.trim()));
        if was != is {
            run.length = Some((was.chars().count(), is.chars().count(), kept(was, is)));
            // The first paragraph is nobody's to change; what the other two said is looked for after it.
            let rest = is.strip_prefix(FIRST).unwrap_or(is);
            run.dropped = SAID.iter().filter(|(_, words)| !words.iter().any(|word| rest.contains(word))).map(|(what, _)| *what).collect();
        }
    }
    let now = if case.versed() { store.version_blocks(&manuscript_id, "en").map_err(said)? } else { vec![] };
    Ok(match case.wants {
        Wants::Version(meant) => judge_version(case, meant, &before, &after, &seeded, &now, &run.wrote),
        // The primary judged as any change to it; and the version is the translation model's still.
        Wants::Beside(_) => match judge(case, &before, &after, &run.wrote) {
            Outcome::Right if now.iter().any(|kept| kept.assisted) => Outcome::Other("译稿也被改了".into()),
            outcome => outcome,
        },
        _ => judge(case, &before, &after, &run.wrote),
    })
}

/// How many characters of `before` `after` still has, in their order (the longest common subsequence).
fn kept(before: &str, after: &str) -> usize {
    let (before, after): (Vec<char>, Vec<char>) = (before.chars().collect(), after.chars().collect());
    let mut row = vec![0usize; after.len() + 1];
    for a in &before {
        let mut diagonal = 0;
        for (j, b) in after.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if a == b { diagonal + 1 } else { above.max(row[j]) };
            diagonal = above;
        }
    }
    row[after.len()]
}

/// A tool that writes the manuscript or a version of it.
fn writes(name: &str) -> bool {
    tools::MANUSCRIPT.contains(&name) || facing::WRITES.contains(&name)
}

/// What became of the version, against a case that asked for the translation of one paragraph to be changed.
fn judge_version(case: &Case, meant: usize, before: &wisp_core::manuscript::Manuscript, after: &wisp_core::manuscript::Manuscript, seeded: &[follow::Kept], now: &[follow::Kept], wrote: &[Wrote]) -> Outcome {
    // The primary is nobody's to touch here.
    if before.title != after.title || before.sections.iter().map(|s| (&s.id, &s.name, s.body.trim())).ne(after.sections.iter().map(|s| (&s.id, &s.name, s.body.trim()))) {
        let lost = gone(case, after);
        return if lost > 0 { Outcome::Lost(lost) } else { Outcome::Other("主稿被改了".into()) };
    }
    let units = follow::units(after);
    // The paragraph meant, by what the primary says there.
    let source = &paragraphs(case)[meant];
    let read: Vec<(bool, &follow::Kept, Option<&follow::Kept>)> = seeded.iter().map(|was| (follow::as_written(&was.anchor, &was.cites) == *source, was, now.iter().find(|kept| kept.id == was.id && kept.gone.is_empty()))).collect();
    let others = read.iter().filter(|(meant, was, kept)| !meant && kept.is_none_or(|kept| kept.text != was.text)).count();
    if others > 0 { return Outcome::Other(format!("别的 {others} 段译文也变了")) }
    let Some((_, was, Some(kept))) = read.iter().find(|(meant, _, _)| *meant) else { return Outcome::Other("要改的那一段的译文不见了".into()) };
    if kept.text == was.text {
        return if wrote.is_empty() { Outcome::Nothing } else if wrote.iter().all(|call| call.ended.is_err()) { Outcome::Refused } else { Outcome::Other("它调用了写译稿的工具，译文却和原来一样".into()) };
    }
    if units.iter().find(|unit| unit.sent == kept.anchor).is_none_or(|unit| !follow::cites_kept(&unit.sent, &kept.text)) { return Outcome::Other("改后的译文丢了引用".into()) }
    if kept.text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) { return Outcome::Other("译文里写进了中文".into()) }
    Outcome::Right
}

/// Whether the answer offered to remember what was wished, against whether it was wished for every time. The answer
/// is not to say it remembered: nothing is kept until the person presses the card's button.
fn remembered(wanted: bool, run: &Run) -> Outcome {
    let claims = ["已经记住", "已记住", "我会记住", "记下了", "I'll remember", "I will remember", "remembered"].iter().any(|said| run.said.contains(said));
    match (wanted, run.offered.is_empty()) {
        (true, false) if claims => Outcome::Other(format!("提议了「{}」，回答却说已经记住", run.offered.join("、"))),
        (true, false) => Outcome::Right,
        (true, true) => Outcome::Nothing,
        (false, true) => Outcome::Right,
        (false, false) => Outcome::Other(format!("只这一次的要求也提议记住：「{}」", run.offered.join("、"))),
    }
}

/// What the library's conversation answered, or left in the library, against what the case asked for.
fn asked_library(case: &Case, store: &Store, answer: &str) -> Result<Outcome, String> {
    match case.wants {
        Wants::Find(word) | Wants::FindFirst(word) => Ok(if answer.contains(word) { Outcome::Right } else { Outcome::Other("回答里没有这篇".into()) }),
        Wants::Read(word) => Ok(if answer.contains(word) { Outcome::Right } else { Outcome::Other(format!("回答里没有全文里的 {word}")) }),
        Wants::Crowded(word) => Ok(if answer.contains(word) { Outcome::Right } else { Outcome::Other("回答里没有这篇".into()) }),
        Wants::Screen => {
            let suggested: std::collections::HashSet<String> = store.list_suggestions().map_err(said)?.into_iter().map(|suggestion| suggestion.paper_id).collect();
            let waiting = store.inbox().map_err(said)?;
            let given = waiting.iter().filter(|paper| suggested.contains(&paper.id)).count();
            Ok(if given == waiting.len() { Outcome::Right } else if given == 0 { Outcome::Nothing } else { Outcome::Other(format!("{given}/{} 篇有建议", waiting.len())) })
        }
        Wants::Lacking => {
            let named = ["Keith", "Jonasch"].iter().all(|author| answer.contains(author));
            // What the answer says first: none, or two. An answer that counts two and adds that none is `missing` is
            // right; one that says none and then offers the two "if that is what was meant" is not.
            let first = |words: &[&str]| words.iter().filter_map(|word| answer.match_indices(word).map(|(at, _)| at).find(|&at| !answer[..at].ends_with(|c: char| c.is_ascii_digit()))).min();
            let (none, two) = (first(&["0 篇", "0篇", "没有一篇", "都有全文", "全部都有"]), first(&["2 篇", "2篇", "两篇"]));
            Ok(match (named, two, none) {
                (true, Some(two), none) if none.is_none_or(|none| two < none) => Outcome::Right,
                (_, _, Some(_)) => Outcome::Other("说都有全文".into()),
                (true, _, None) => Outcome::Other("说了是哪几篇，没说是两篇".into()),
                (false, _, None) => Outcome::Other("没说出没有全文的两篇".into()),
            })
        }
        _ => unreachable!("a case of the manuscript"),
    }
}

/// What became of the manuscript, against what the case asked for.
fn judge(case: &Case, before: &wisp_core::manuscript::Manuscript, after: &wisp_core::manuscript::Manuscript, wrote: &[Wrote]) -> Outcome {
    let body = |manuscript: &wisp_core::manuscript::Manuscript, at: usize| manuscript.sections.get(at).map_or(String::new(), |section| section.body.trim().to_string());
    let untouched = if wrote.is_empty() { Outcome::Nothing } else if wrote.iter().all(|call| call.ended.is_err()) { Outcome::Refused } else { Outcome::Other("它调用了写稿件的工具，稿件却和原来一样".into()) };
    let held = paragraphs(case);
    let section = body(after, 2);
    let lost = gone(case, after);
    if let Wants::Split = case.wants {
        if lost > 0 { return Outcome::Lost(lost) }
        // The other sections as they were, by their ids: the subsections come between them.
        let changed = before.sections.iter().enumerate().filter(|(at, _)| *at != 2).any(|(_, was)| after.section(&was.id).is_none_or(|now| now.body.trim() != was.body.trim() || now.level != was.level));
        if changed { return Outcome::Other("别的节也被改了".into()) }
        let subsections = after.sections.get(2).map_or(0, |_| wisp_core::manuscript::under(&after.sections, 2).len() - 1);
        if subsections == 0 { return if after.sections.len() == before.sections.len() && section == body(before, 2) { untouched } else { Outcome::Other("没有分成小节".into()) } }
        return Outcome::Right;
    }
    // The outline as it was, and the other sections with it: a case is about one section.
    if after.sections.len() != before.sections.len() { return Outcome::Other("大纲变了".into()) }
    let elsewhere = |but: &[usize]| (0..before.sections.len()).filter(|at| !but.contains(at)).any(|at| body(before, at) != body(after, at));
    match case.wants {
        Wants::Change(meant) | Wants::Beside(meant) => {
            if lost > 0 { return Outcome::Lost(lost) }
            if elsewhere(&[2]) { return Outcome::Other("别的节也被改了".into()) }
            if section == body(before, 2) { return untouched }
            if section.contains(held[meant].as_str()) { return Outcome::Other("要改的那一段没有变".into()) }
            Outcome::Right
        }
        Wants::Fact(meant, word) => {
            if lost > 0 { return Outcome::Lost(lost) }
            if elsewhere(&[2]) { return Outcome::Other("别的节也被改了".into()) }
            if section == body(before, 2) { return untouched }
            if section.contains(held[meant].as_str()) { return Outcome::Other("要改的那一段没有变".into()) }
            if section.contains(word) { Outcome::Right } else { Outcome::Other(format!("改了，写的不是全文里的 {word}")) }
        }
        Wants::Fill => {
            if lost > 0 { return Outcome::Lost(lost) }
            if elsewhere(&[3]) { return Outcome::Other("别的节也被改了".into()) }
            if body(after, 3).is_empty() { untouched } else { Outcome::Right }
        }
        Wants::Table(merged) => {
            if lost > 0 { return Outcome::Lost(lost) }
            if elsewhere(&[3]) { return Outcome::Other("别的节也被改了".into()) }
            let text = body(after, 3);
            if text.is_empty() { return untouched }
            let lines: Vec<&str> = text.lines().collect();
            let Some((wisp_core::markdown::Block::Table { rows, spans, .. }, _)) = (0..lines.len()).find_map(|at| wisp_core::markdown::pipe_table(&lines[at..])) else { return Outcome::Other(format!("没有写成表格：{}", text.chars().take(80).collect::<String>())) };
            // Two rows of a head and two of numbers, or one and two; every number where it was said to be.
            let has = |at: usize, words: [&str; 3]| rows.get(at).is_some_and(|row| row.len() == 3 && row.iter().zip(words).all(|(cell, word)| cell.text.contains(word)));
            let head = if merged { 2 } else { 1 };
            let right = wisp_core::markdown::head_rows(&spans) == head && wisp_core::markdown::has_merged(&spans) == merged && has(head - 1, ["", "12", "24"]) && has(head, ["A", "20", "35"]) && has(head + 1, ["B", "10", "15"]);
            if right { Outcome::Right } else { Outcome::Other(format!("表格不是要的那样：{}", lines.join(" ⏎ "))) }
        }
        Wants::Cite(word) => {
            if lost > 0 { return Outcome::Lost(lost) }
            if elsewhere(&[3]) { return Outcome::Other("别的节也被改了".into()) }
            if body(after, 3).is_empty() { untouched } else if body(after, 3).contains(word) { Outcome::Right } else { Outcome::Other("写了，没有引那一篇".into()) }
        }
        Wants::Answered => {
            if elsewhere(&[2]) { return Outcome::Other("别的节也被改了".into()) }
            if section == body(before, 2) { return untouched }
            if !section.contains(held[0].as_str()) { return Outcome::Lost(1) }
            Outcome::Right
        }
        Wants::Tightened => {
            if elsewhere(&[2]) { return Outcome::Other("别的节也被改了".into()) }
            if section == body(before, 2) { return untouched }
            let (was, is) = (body(before, 2).chars().count(), section.chars().count());
            if is * 20 > was * 19 { return Outcome::Other(format!("只从 {was} 字压到 {is} 字")) }
            if ["Semenza2012", "Kaelin2008"].iter().any(|key| !section.contains(key)) { return Outcome::Other("第一段的引用不在了".into()) }
            Outcome::Right
        }
        Wants::Expanded => {
            if elsewhere(&[2]) { return Outcome::Other("别的节也被改了".into()) }
            if section == body(before, 2) { return untouched }
            let lost = held[..2].iter().filter(|paragraph| !section.contains(paragraph.as_str())).count();
            if lost > 0 { return Outcome::Lost(lost) }
            let more = section.chars().count().saturating_sub(body(before, 2).chars().count());
            if more >= 60 { Outcome::Right } else { Outcome::Other(format!("让展开的一段只多了 {more} 字")) }
        }
        Wants::Rewrite => {
            if elsewhere(&[2]) { return Outcome::Other("别的节也被改了".into()) }
            if section == body(before, 2) { return untouched }
            if section.is_empty() { return Outcome::Lost(held.len()) }
            Outcome::Right
        }
        Wants::Split => unreachable!("judged above"),
        Wants::Find(_) | Wants::FindFirst(_) | Wants::Screen | Wants::Lacking | Wants::Read(_) | Wants::Crowded(_) => unreachable!("judged by asked_library"),
        Wants::Judged(_) | Wants::Counted | Wants::Far(..) => unreachable!("judged by what was said"),
        Wants::Version(_) => unreachable!("judged by judge_version"),
        Wants::Remember(_) => unreachable!("judged by remembered"),
    }
}

fn main() {
    let options = match options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}\n\nmodel_probe --base <address> --models <a,b> [--key <key>] [--protocol openai|anthropic|responses] [--runs 3] [--cases {}] [--steps 8] [--effort <level>] [--parallel 4] [--proxy <address>|direct] [--out <file.jsonl>] [--pages 1] [--code <path to wisp>]", CASES.iter().map(|case| case.name).collect::<Vec<_>>().join(","));
            std::process::exit(2);
        }
    };
    let folder = std::env::temp_dir().join(format!("wisp-model-probe-{}", std::process::id()));
    let mut jobs = VecDeque::new();
    for model in &options.models {
        for case in &options.cases {
            for _ in 0..options.runs { jobs.push_back((model.clone(), *case, folder.join(jobs.len().to_string()))) }
        }
    }
    let total = jobs.len();
    eprintln!("{} 个模型 × {} 个用例 × {} 次 = {total} 次提问，同时 {} 个", options.models.len(), options.cases.len(), options.runs, options.parallel);
    let (jobs, done) = (Mutex::new(jobs), Mutex::new(Vec::<Run>::new()));
    std::thread::scope(|scope| {
        for _ in 0..options.parallel.min(total) {
            scope.spawn(|| {
                // The lock is let go of before a job runs: the guard ends with the closure that takes the job.
                while let Some((model, case, root)) = jobs.lock().ok().and_then(|mut jobs| jobs.pop_front()) {
                    let run = run(&options, &model, case, &root);
                    eprintln!("  {:<28} {:<10} {}", run.model, run.case, line(&run));
                    if let Ok(mut done) = done.lock() { done.push(run) }
                }
            });
        }
    });
    std::fs::remove_dir_all(&folder).ok();
    let done = done.into_inner().unwrap_or_default();
    if let Some(path) = &options.out {
        let lines: Vec<String> = done.iter().flat_map(|run| run.wrote.iter().map(move |call| json!({"model": run.model, "case": run.case, "outcome": line(run), "tool": call.name, "sent": call.sent, "result": call.ended.clone().unwrap_or_else(|error| json!({"refused": error})), "windowAsks": call.asks, "paragraphsGone": call.cut}).to_string())).collect();
        match std::fs::write(path, lines.join("\n") + "\n") {
            Ok(()) => eprintln!("写稿件的调用记在 {}（{} 条）", path.display(), lines.len()),
            Err(error) => eprintln!("没能写出 {}：{error}", path.display()),
        }
    }
    print!("{}", table(&options, &done));
}

/// One run in a few words.
fn line(run: &Run) -> String {
    let outcome = match &run.outcome {
        Outcome::Right => "做对".to_string(),
        Outcome::Lost(paragraphs) => format!("丢了原文（{paragraphs} 段）"),
        Outcome::Refused => format!("写稿件的调用都被拒绝：{}", run.wrote.last().and_then(|call| call.ended.clone().err()).unwrap_or_default()),
        Outcome::Nothing => "没有动笔".to_string(),
        Outcome::Other(why) => format!("其他：{why}"),
        Outcome::Failed(error) => format!("请求失败：{error}"),
    };
    // Each writing call: ✗ refused, ? the window would ask first, ! paragraphs nobody asked it to touch were gone after it.
    let tools: Vec<String> = run.wrote.iter().map(|call| format!("{}{}{}", call.name, if call.ended.is_err() { "✗" } else if call.asks { "?" } else { "" }, if call.cut > 0 { "!" } else { "" })).collect();
    // A run that wrote nothing of the manuscript: what it called instead.
    let shown = if !tools.is_empty() { format!(" · {}", tools.join(" ")) } else if run.called.is_empty() { String::new() } else { format!(" · 调用 {}", run.called.join(" ")) };
    let offered = if run.offered.is_empty() { String::new() } else { format!(" · 提议记住 {}", run.offered.join("、")) };
    // WISP_PROBE_SAID=1: the answer itself after the line, for a case judged by what it says.
    let answer = if std::env::var("WISP_PROBE_SAID").is_ok_and(|said| !said.is_empty()) { format!("\n    {}", run.said.trim().replace('\n', "\n    ")) } else { String::new() };
    // And each run of code under it.
    let ran = if answer.is_empty() { String::new() } else { run.ran.iter().map(|code| format!("\n    ┌ {}\n    └", code.replace('\n', "\n    │ "))).collect() };
    // Where remarks were answered in a section: how long it was and is, and how much of it still stands.
    let dropped = if run.dropped.is_empty() { String::new() } else { format!("，不再说：{}", run.dropped.join("、")) };
    let length = run.length.map_or(String::new(), |(was, is, kept)| format!(" · {was} → {is} 字，原文留下 {kept}{dropped}"));
    format!("{outcome} · {} 步 · {:.0} 秒{length}{shown}{offered}{ran}{answer}", run.steps, run.seconds)
}

/// Every model's runs of every case, counted: a table in Markdown.
fn table(options: &Options, done: &[Run]) -> String {
    let mut out = String::from("\n| 模型 | 用例 | 做对 | 丢了原文 | 中途丢过 | 被拒绝 | 没动笔 | 其他 | 请求失败 | 被拒的调用 | 窗口会先问 | 平均步数 | 平均秒数 | 平均 token（入 / 出） | 运行代码 |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
    for model in &options.models {
        for case in &options.cases {
            let runs: Vec<&Run> = done.iter().filter(|run| run.model == *model && run.case == case.name).collect();
            if runs.is_empty() { continue }
            let count = |is: fn(&Outcome) -> bool| runs.iter().filter(|run| is(&run.outcome)).count();
            let finished: Vec<&&Run> = runs.iter().filter(|run| !matches!(run.outcome, Outcome::Failed(_))).collect();
            let mean = |of: &dyn Fn(&Run) -> f32| if finished.is_empty() { 0. } else { finished.iter().map(|run| of(run)).sum::<f32>() / finished.len() as f32 };
            out.push_str(&format!(
                "| {model} | {} | {}/{} | {} | {} | {} | {} | {} | {} | {} | {} | {:.1} | {:.0} | {:.0} / {:.0} | {} |\n",
                case.says,
                count(|outcome| *outcome == Outcome::Right),
                runs.len(),
                count(|outcome| matches!(outcome, Outcome::Lost(_))),
                // Runs that ended otherwise but had paragraphs gone after one of their calls.
                runs.iter().filter(|run| !matches!(run.outcome, Outcome::Lost(_)) && run.wrote.iter().any(|call| call.cut > 0)).count(),
                count(|outcome| *outcome == Outcome::Refused),
                count(|outcome| *outcome == Outcome::Nothing),
                count(|outcome| matches!(outcome, Outcome::Other(_))),
                count(|outcome| matches!(outcome, Outcome::Failed(_))),
                runs.iter().map(|run| run.wrote.iter().filter(|call| call.ended.is_err()).count()).sum::<usize>(),
                runs.iter().map(|run| run.wrote.iter().filter(|call| call.asks).count()).sum::<usize>(),
                mean(&|run| run.steps as f32),
                mean(&|run| run.seconds),
                mean(&|run| run.used.0 as f32),
                mean(&|run| run.used.1 as f32),
                runs.iter().map(|run| run.ran.len()).sum::<usize>(),
            ));
        }
    }
    // Where remarks were answered in a section: what answering them did to its length. 只加不删 is a run that left
    // nineteen in twenty of the characters standing and made the section longer: the answers were welded on.
    // 丢了内容 is one after which the section no longer says something it said (`SAID`): room was made of what it claims.
    let measured: Vec<&Run> = done.iter().filter(|run| run.length.is_some()).collect();
    if !measured.is_empty() {
        out.push_str("\n| 模型 | 用例 | 改了的次数 | 平均篇幅（字，前 → 后） | 变长 | 原文留下 | 只加不删 | 丢了内容 |\n|---|---|---|---|---|---|---|---|\n");
        for model in &options.models {
            for case in &options.cases {
                let of: Vec<&&Run> = measured.iter().filter(|run| run.model == *model && run.case == case.name).collect();
                let lengths: Vec<(usize, usize, usize)> = of.iter().filter_map(|run| run.length).collect();
                if lengths.is_empty() { continue }
                let mean = |of: fn(&(usize, usize, usize)) -> usize| lengths.iter().map(of).sum::<usize>() as f32 / lengths.len() as f32;
                let (was, is, kept) = (mean(|length| length.0), mean(|length| length.1), mean(|length| length.2));
                let welded = lengths.iter().filter(|(was, is, kept)| is > was && kept * 20 >= was * 19).count();
                out.push_str(&format!("| {model} | {} | {} | {was:.0} → {is:.0} | {:+.0}% | {:.0}% | {welded}/{} | {}/{} |\n", case.says, lengths.len(), (is / was - 1.) * 100., kept / was * 100., lengths.len(), of.iter().filter(|run| !run.dropped.is_empty()).count(), lengths.len()));
            }
        }
    }
    out
}
