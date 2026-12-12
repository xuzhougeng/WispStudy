//! 对图: a paper's figures held against the data handed in with them (a journal's "source data"). The charts are
//! what the figures' own comparing leaves out (`drawn`: two charts made by one program agree in all it draws), and
//! the tables' screening reads a table by itself: what a figure and its legend say of the data is in neither.
//!
//! The figures and the tables are paired by name first, by rules (`pair`): a journal names a sheet after the panel
//! it is for (`Fig.1c`, `Extended Data Fig. 3a`), and a file after its figure (`Source Data Fig. 1.xlsx`); what is
//! named neither way stays unpaired for the person to place. Then a model is given each figure with its sheets, its
//! legend (`legend`) and what the methods say of the statistics (`statistics`), and may run Python or R on the
//! person's computer (the plugin `execute_code`, with the check's folder as its work folder). For every panel it
//! sets down three kinds of check (`About`): what the legend says (n, the test, the error bars, the P values and the
//! letters) against what the data gives; the statistics a sheet carries (a program's test output) against the same
//! test run again on the sheet's values; and the figure as drawn against the same data drawn again (`replot_*.png`).
//! Every check says what the paper or the sheet says and what the data gives, in numbers, and whether they agree
//! (`Verdict`); a check that does not is a lead, to be held against the original records, never a finding of
//! misconduct (`DISCLAIMER`).
//!
//! The person agrees once, when the check is begun, that the model's code runs unasked; what it ran and what that
//! printed is kept beside the answer (`Ran`), so that every number can be traced to the code that gave it.
//!
//! This is the core half without a process: the pairing, the texts a model is given, how its answer is read. The loop
//! that asks and runs is `wisp_net::replot`.

use super::DISCLAIMER;
use crate::explore::{object, text};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

/// What the model is told of the work.
pub const SYSTEM: &str = "你在帮一位研究者把一篇论文的图和它附带的原始数据（source data）逐项对一遍。你可以用 execute_code 在用户的电脑上运行 Python 或 R：凡是数字都用代码从原始数据算出来，不凭眼估、不心算。你只依据给你的图、图注、方法和数据说话，论文没写的不猜。对不上的地方只是需要对照原始记录核对的线索，不是不端行为的结论：你不下这样的结论，不猜测动机。做完后按要求只输出一个 JSON 对象，不要任何其他文字。";

/// The most of a sheet a model is shown in its prompt; the file is there to be read whole.
const SHEET_CHARS: usize = 12_000;
/// The most of all sheets of one figure.
const SHEETS_CHARS: usize = 40_000;
/// The most of a legend, and of what the methods say of statistics.
const LEGEND_CHARS: usize = 4_000;
const STATISTICS_CHARS: usize = 2_500;

/// A figure as the pairing knows it: its id among the figures read and its label (`Fig. 2`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Figure {
    pub id: usize,
    pub label: String,
}

/// A sheet of a table file handed in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sheet {
    /// Where the file is, as the record keeps it.
    pub file: String,
    /// The file's name as shown.
    pub file_name: String,
    /// The sheet's name; for a file of one table without names, the file's stem.
    pub sheet: String,
    /// The panels it names (`c`, or `a–c`), empty when it names the whole figure.
    pub panels: String,
}

/// A figure with the sheets that are its data.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Pair {
    pub figure: usize,
    pub label: String,
    pub sheets: Vec<Sheet>,
}

/// A figure's label as names are compared: `Fig. 1`, `Figure 1`, `fig1` are one, and so are `Extended Data Fig. 1`
/// and `ED Fig 1`, or `Supplementary Fig. 2` and `Fig. S2`.
pub fn key(label: &str) -> String {
    match named(label) {
        Some((key, _)) => key,
        None => label.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect(),
    }
}

/// The figure a name is of, as `key` writes it, and the panels it names after the number (`c`, `a-c`, `ab`), from a
/// sheet's or a file's name: `Fig.1c`, `Source Data Extended Data Fig. 3`, `Figure 2 B`, `Supplementary Fig. S4a`, `图1c`.
pub fn named(name: &str) -> Option<(String, String)> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(extended\s*data|ext\.?\s*data|\bed|supplementary|supplemental|\bsupp?l?\.?|\bsi)?[\s._-]*(?:fig(?:ure)?s?\.?|图)[\s._-]*(s)?\s*(\d{1,3})(?:[\s._-]*([a-z](?:\s*(?:[-–,&+]|and|to)?\s*[a-z])*)\b)?").expect("a valid pattern"));
    let found = NAME.captures(name)?;
    let kind = found.get(1).map(|kind| kind.as_str().to_lowercase()).unwrap_or_default();
    let kind = if kind.starts_with('e') { "ed" } else if !kind.is_empty() || found.get(2).is_some() { "s" } else { "" };
    let number: usize = found.get(3)?.as_str().parse().ok()?;
    let panels: String = found.get(4).map(|panels| panels.as_str().to_lowercase().replace("and", "-").replace("to", "-").replace(['–', '+', '&', ','], "-").chars().filter(|c| !c.is_whitespace()).collect()).unwrap_or_default();
    // A word after the number is no panel: `Fig 1 data`, `Figure 2 source`. Panels run together are two at most (`ab`).
    let letters = panels.chars().filter(char::is_ascii_alphabetic).count();
    let panels = if letters > 6 || (letters > 2 && !panels.contains('-')) { String::new() } else { panels };
    Some((format!("{kind}fig{number}"), panels))
}

/// The figures paired with the sheets that name them, by the sheet's name and else the file's; the sheets that name no
/// figure read, in the order handed in. A sheet that names a figure not read is unpaired too.
pub fn pair(figures: &[Figure], sheets: Vec<Sheet>) -> (Vec<Pair>, Vec<Sheet>) {
    let mut pairs: Vec<Pair> = vec![];
    let mut unpaired = vec![];
    for mut sheet in sheets {
        let stem = sheet.file_name.rsplit_once('.').map_or(sheet.file_name.as_str(), |(stem, _)| stem).to_string();
        let found = named(&sheet.sheet).or_else(|| named(&stem));
        let figure = found.as_ref().and_then(|(key_of, _)| figures.iter().find(|figure| key(&figure.label) == *key_of));
        let (Some(figure), Some((_, panels))) = (figure, found) else {
            unpaired.push(sheet);
            continue;
        };
        sheet.panels = panels;
        match pairs.iter_mut().find(|pair| pair.figure == figure.id) {
            Some(pair) => pair.sheets.push(sheet),
            None => pairs.push(Pair { figure: figure.id, label: figure.label.clone(), sheets: vec![sheet] }),
        }
    }
    // In the order the figures were read.
    pairs.sort_by_key(|pair| figures.iter().position(|figure| figure.id == pair.figure));
    (pairs, unpaired)
}

/// Where legends begin in a paper's text: a figure's label at the start of a line, then `|`, `.`, `:` or a dash and a
/// title, as journals print them (`Fig. 1 | Release of…`, `Figure 2. The…`, `Extended Data Fig. 3 | …`).
fn legend_starts(text: &str) -> Vec<(usize, usize, String)> {
    static START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?im)^[ \t]*((?:extended\s+data\s+|supplementary\s+)?(?:fig\.|figure|fig)\s*s?\d{1,3})\s*(?:[|:.]|—|–|-\s)\s*\S").expect("a valid pattern"));
    START.captures_iter(text).filter_map(|found| {
        let whole = found.get(0)?;
        let label = found.get(1)?;
        Some((whole.start(), label.end(), key(label.as_str())))
    }).collect()
}

/// A figure's legend in a paper's text: from where it begins to where the next one does, at most `LEGEND_CHARS`; none
/// when the text has no legend of that label. Of several (a legend in the text and again in a list of figures) the
/// longest is taken.
pub fn legend(text: &str, label: &str) -> Option<String> {
    let wanted = key(label);
    let starts = legend_starts(text);
    let mut best: Option<String> = None;
    for (at, (start, _, of)) in starts.iter().enumerate() {
        if *of != wanted { continue }
        let end = starts.get(at + 1).map_or(text.len(), |next| next.0);
        let mut taken: String = text[*start..end].chars().take(LEGEND_CHARS).collect();
        // A legend ends with its paragraph: what follows two line breaks is the text again.
        if let Some(cut) = taken.char_indices().filter(|(at, _)| *at > 40).find(|(at, _)| taken[*at..].starts_with("\n\n")).map(|(at, _)| at) { taken.truncate(cut) }
        let taken = taken.trim().to_string();
        if best.as_ref().is_none_or(|known| taken.len() > known.len()) { best = Some(taken) }
    }
    best
}

/// What the methods say of the statistics: the paragraph under a heading that names them, at most `STATISTICS_CHARS`.
pub fn statistics(text: &str) -> String {
    static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?im)^[ \t]*(statistical analys[ie]s|statistics and reproducibility|statistics|quantification and statistical analysis|统计分析|统计学分析)[ \t]*\.?[ \t]*$|(?im)^[ \t]*(statistical analys[ie]s|statistics and reproducibility)[.:]").expect("a valid pattern"));
    // The last such heading is the methods', after any mention in the text.
    let Some(found) = HEADING.find_iter(text).last() else { return String::new() };
    let rest = &text[found.start()..];
    let mut taken: String = rest.chars().take(STATISTICS_CHARS).collect();
    if let Some(cut) = taken.char_indices().filter(|(at, _)| *at > 80).find(|(at, _)| taken[*at..].starts_with("\n\n")).map(|(at, _)| at) { taken.truncate(cut) }
    taken.trim().to_string()
}

/// A sheet's rows as the model is shown them: tab between cells, empty rows left out, each row with its number in the
/// file, at most `limit` characters.
pub fn sheet_text(rows: &[Vec<String>], limit: usize) -> String {
    let mut out = String::new();
    for (at, row) in rows.iter().enumerate() {
        if row.iter().all(|cell| cell.trim().is_empty()) { continue }
        let line = format!("{}\t{}\n", at + 1, row.iter().map(|cell| cell.replace(['\t', '\n', '\r'], " ")).collect::<Vec<_>>().join("\t").trim_end());
        if out.len() + line.len() > limit {
            out.push_str("……（后面还有，读文件看完整内容）\n");
            break;
        }
        out.push_str(&line);
    }
    out
}

/// What a model is asked about one figure. `sheets` are each sheet with its rows; `files` the names the table files
/// have in the work folder; `language` the language it writes in (`ai::language_name`).
pub fn prompt(title: &str, pair: &Pair, legend: Option<&str>, statistics: &str, sheets: &[(&Sheet, &[Vec<String>])], language: &str) -> String {
    let mut files: Vec<&str> = vec![];
    let mut listed = String::new();
    for sheet in &pair.sheets {
        if !files.contains(&sheet.file_name.as_str()) { files.push(&sheet.file_name) }
        let panels = if sheet.panels.is_empty() { "整张图".to_string() } else { format!("panel {}", sheet.panels) };
        listed.push_str(&format!("- {}：工作表「{}」（{panels}）\n", sheet.file_name, sheet.sheet));
    }
    let mut shown = String::new();
    for (sheet, rows) in sheets {
        let room = SHEETS_CHARS.saturating_sub(shown.len()).min(SHEET_CHARS);
        if room < 500 {
            shown.push_str(&format!("=== {} / {} ===\n（这里放不下了，读文件）\n", sheet.file_name, sheet.sheet));
            continue;
        }
        shown.push_str(&format!("=== {} / {} ===\n{}\n", sheet.file_name, sheet.sheet, sheet_text(rows, room)));
    }
    let legend = legend.map_or("（正文里没有找到这张图的图注。）".to_string(), str::to_string);
    let statistics = if statistics.is_empty() { "（方法里没有找到关于统计的段落。）".to_string() } else { statistics.to_string() };
    format!("这是论文《{title}》的 {label}，图片在上面。它的原始数据是下面这些文件，已经放在工作文件夹里（当前目录）：\n{listed}\n\
图注：\n{legend}\n\n论文方法里关于统计的交代：\n{statistics}\n\n\
各工作表的内容（每行开头是它在文件里的行号，单元格之间是制表符，空行省略；完整数据以文件为准）：\n{shown}\n\
请对有原始数据的每个 panel 做三件事：\n\
1. 图注核对（about = legend）：把图注里关于这个 panel 的统计说法逐条找出来：每组的 n 或重复次数、误差线是 SD 还是 SEM、用的检验、P 值、显著性字母或星号。每一条都用代码从原始数据算一遍，看是否一致。图注没说的不要编。\n\
2. 数据表自带的统计（about = sheet）：工作表里如果附有统计软件的结果（检验名称、P 值、均值差、置信区间、显著性），用表里的原始数值按同样的检验重算，看是否一致。\n\
3. 重画对比（about = figure）：按原图这个 panel 的图形类型（柱状图加散点、箱线图、折线……）和组的顺序，用原始数据重画，存成 PNG，文件名 replot_<panel>.png（如 replot_c.png）。运行后你会看到画出来的图。再把它和原图逐项比：每组的柱高、均值或中位数、误差线的长短、数据点的个数和分布、坐标轴的范围、组的名字和顺序。原图上读数有精度限制，差别在读图误差之内的算一致；读不清的写 unclear。\n\n\
做法：先用一次 execute_code 打印每个工作表的结构（Python：pandas.read_excel(文件, sheet_name=None, header=None)；R：readxl::read_excel），看清数据怎么摆（一列一组还是一行一组、有没有标题行和空单元格），再算、再画。代码要短，一次做一件事，所有数字都打印出来。缺包时用 install_packages。\n\n\
最后只输出一个 JSON 对象，用{language}写：\n\
{{\"panels\": [{{\"panel\": \"c\", \"sheet\": \"工作表名\", \"replot\": \"replot_c.png\", \"checks\": [{{\"about\": \"legend\", \"item\": \"核对的是什么\", \"paper\": \"图注、数据表或原图上是怎样的，带数字\", \"data\": \"从原始数据算出来是怎样的，带数字\", \"verdict\": \"agrees\", \"note\": \"补充说明，可以为空\"}}]}}], \"summary\": \"一两句话说这张图查下来怎样\"}}\n\
about 是 legend、sheet、figure 之一；verdict 是 agrees（一致）、differs（不一致）、unclear（看不清，或数据不足以判断）之一。\n\
判断时：差别能用四舍五入、报告的位数或计算精度解释的（例如统计软件用的是保留了两位小数的数值，P 值、均值差只在末位不同），算 agrees，在 note 里说一句；只有会改变结论或超出这些解释的差别才是 differs，例如 n 对不上、检验或误差线类型对不上、显著性字母或星号变了、P 值跨过了 0.05 这类阈值、柱高或均值明显不同、数据点的个数或分布不同、组的顺序对不上、组对应错了。同一组在表头和图里写法略有不同（少个连字符、大小写、缩写），能认出是同一组的，算 agrees。\
只列能用这份数据核对的：图注里“实验独立重复了几次”这类数据表本来就不会有的说法不用列；原图上点重叠数不清的，不用为此单列一条。\
一致的也要列出来，这样别人知道查过什么，但同类的一致合成一条（例如“5 组的均值都与柱高一致”）。只列有原始数据的 panel（上面列出的工作表对应的那些），没有数据的 panel（照片、示意图、印迹）不要列；有数据却没法对的，也列出来，在 checks 里说明为什么。{DISCLAIMER}", label = pair.label)
}

/// What is asked when an answer could not be read.
pub const AGAIN: &str = "上面的回答不是要求的 JSON。请不要再运行代码，直接按要求的格式只输出那个 JSON 对象。";

/// Which of the three a check is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum About {
    /// The legend's statistics against the data.
    #[default]
    Legend,
    /// A sheet's own statistics against the same test run again.
    Sheet,
    /// The figure as drawn against the data drawn again.
    Figure,
}

impl About {
    fn read(text: &str) -> About {
        match text.trim().to_lowercase().as_str() {
            "sheet" | "table" | "data" => About::Sheet,
            "figure" | "plot" | "replot" | "graph" => About::Figure,
            _ => About::Legend,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            About::Legend => "图注",
            About::Sheet => "数据表",
            About::Figure => "重画",
        }
    }
}

/// Whether what the paper says and what the data gives agree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    /// They do not: a lead.
    Differs,
    /// It could not be told.
    #[default]
    Unclear,
    Agrees,
}

impl Verdict {
    fn read(text: &str) -> Verdict {
        match text.trim().to_lowercase().as_str() {
            "differs" | "differ" | "mismatch" | "inconsistent" | "disagrees" | "不一致" => Verdict::Differs,
            "agrees" | "agree" | "match" | "matches" | "consistent" | "一致" => Verdict::Agrees,
            _ => Verdict::Unclear,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Verdict::Differs => "不一致",
            Verdict::Unclear => "看不清",
            Verdict::Agrees => "一致",
        }
    }
}

/// One thing checked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Check {
    pub about: About,
    pub item: String,
    /// What the paper, the sheet or the drawn figure says.
    pub paper: String,
    /// What the data gives.
    pub data: String,
    pub verdict: Verdict,
    pub note: String,
    /// Struck out by the person.
    pub cut: bool,
}

/// What was found of one panel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Panel {
    pub panel: String,
    pub sheet: String,
    /// The picture drawn again, its file name in the work folder; empty when none was drawn.
    pub replot: String,
    pub checks: Vec<Check>,
}

/// What the model answered of one figure.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Answer {
    pub panels: Vec<Panel>,
    pub summary: String,
}

impl Answer {
    /// How many checks there are of each verdict: differs, unclear, agrees.
    pub fn counts(&self) -> (usize, usize, usize) {
        let checks = self.panels.iter().flat_map(|panel| &panel.checks);
        checks.fold((0, 0, 0), |(d, u, a), check| match check.verdict {
            Verdict::Differs => (d + 1, u, a),
            Verdict::Unclear => (d, u + 1, a),
            Verdict::Agrees => (d, u, a + 1),
        })
    }
}

/// The letters a pair's sheets name (`c`, `a-c` as a, b, c); none when a sheet is for the whole figure.
fn letters(pair: &Pair) -> Option<Vec<char>> {
    let mut letters = vec![];
    for sheet in &pair.sheets {
        if sheet.panels.is_empty() { return None }
        let named: Vec<char> = sheet.panels.chars().collect();
        for (at, &letter) in named.iter().enumerate() {
            if !letter.is_ascii_alphabetic() { continue }
            letters.push(letter);
            // A range: every letter from the one before the dash to this one.
            if at >= 2 && named[at - 1] == '-' && named[at - 2].is_ascii_alphabetic() { letters.extend(named[at - 2]..letter) }
        }
    }
    Some(letters)
}

impl Answer {
    /// Only the panels the pair has data for, where its sheets name panels: a model may set down the others too, with
    /// nothing to say of them but that.
    pub fn of(mut self, pair: &Pair) -> Answer {
        let Some(letters) = letters(pair) else { return self };
        // The letters after the figure's number, if the model wrote it (`Fig. 1f`).
        self.panels.retain(|panel| panel.panel.to_lowercase().rsplit(|c: char| c.is_ascii_digit()).next().unwrap_or("").chars().filter(char::is_ascii_alphabetic).any(|letter| letters.contains(&letter)));
        self
    }
}

/// A model's answer read: every panel with its checks, a check without an item or without both sides left out. A
/// replot named that the work folder does not have (`exists`) is none.
pub fn read_answer(reply: &str, exists: &dyn Fn(&str) -> bool) -> Result<Answer, String> {
    let found = object(reply)?;
    let Some(panels) = found["panels"].as_array() else { return Err("模型的回答里没有 panels。".into()) };
    let panels: Vec<Panel> = panels.iter().map(|item| {
        let replot = text(item, "replot");
        let checks = item["checks"].as_array().map(|checks| checks.iter().filter_map(|check| {
            let read = Check { about: About::read(&text(check, "about")), item: text(check, "item"), paper: text(check, "paper"), data: text(check, "data"), verdict: Verdict::read(&text(check, "verdict")), note: text(check, "note"), cut: false };
            (!read.item.is_empty() && !(read.paper.is_empty() && read.data.is_empty() && read.note.is_empty())).then_some(read)
        }).collect()).unwrap_or_default();
        Panel { panel: scalar(&item["panel"]), sheet: text(item, "sheet"), replot: if !replot.is_empty() && exists(&replot) { replot } else { String::new() }, checks }
    }).filter(|panel| !panel.checks.is_empty() || !panel.replot.is_empty()).collect();
    if panels.is_empty() { return Err("模型没有交出任何核对。".into()) }
    Ok(Answer { panels, summary: text(&found, "summary") })
}

/// A field a model may write as a string or a number.
fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// One run of code on the way to an answer, kept so that every number can be traced to what gave it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Ran {
    /// `execute_code` or `install_packages`.
    pub tool: String,
    /// The language and the code, or the packages.
    pub language: String,
    pub code: String,
    /// What it printed, or why it failed.
    pub output: String,
    pub failed: bool,
    /// The pictures it wrote, their names in the work folder.
    pub pictures: Vec<String>,
}

/// Where a figure's checking is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    Waiting,
    Working,
    Done,
    Failed,
}

/// What came of one figure: in the order of `Record::pairs`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Figured {
    pub state: State,
    /// Why it failed, or was stopped.
    pub error: String,
    pub answer: Answer,
    pub ran: Vec<Ran>,
    /// Tokens in and out, and how long it took, in seconds.
    pub used: (usize, usize),
    pub seconds: u64,
    /// Its work folder in the record's, named anew for every try: a picture drawn again is not the one shown before.
    pub folder: String,
}

/// A check of the figures against their data, as a library keeps it: made of a check of the tables and one of the
/// figures (their ids), with the pairs it was begun with. Its files are in its folder, a folder a figure (`folder`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub created_at: String,
    pub title: String,
    /// The checks it was made of.
    pub tables: String,
    pub figures: String,
    pub pairs: Vec<Pair>,
    pub unpaired: Vec<Sheet>,
    pub results: Vec<Figured>,
    /// The language the model writes in.
    pub language: String,
}

/// The name of a figure's work folder, inside the record's.
pub fn folder(label: &str) -> String {
    let key = key(label);
    if key.is_empty() { "figure".into() } else { key }
}

/// The picture of the figure in its work folder: what the model was shown, kept with what it said.
pub const FIGURE: &str = "figure.png";

impl Record {
    pub fn new(id: &str, title: &str, tables: &str, figures: &str, pairs: Vec<Pair>, unpaired: Vec<Sheet>, language: &str) -> Record {
        let results = vec![Figured::default(); pairs.len()];
        Record { id: id.into(), created_at: crate::time::now_iso(), title: title.into(), tables: tables.into(), figures: figures.into(), pairs, unpaired, results, language: language.into() }
    }

    /// The next figure to check.
    pub fn next(&self) -> Option<usize> {
        self.results.iter().position(|result| result.state == State::Waiting)
    }

    /// Whether every figure has come to an end.
    pub fn ended(&self) -> bool {
        !self.results.is_empty() && self.results.iter().all(|result| matches!(result.state, State::Done | State::Failed))
    }

    /// One that was being worked on when the program was closed waits again.
    pub fn resumed(mut self) -> Record {
        for result in &mut self.results { if result.state == State::Working { result.state = State::Waiting } }
        self
    }

    /// The figures that failed wait again.
    pub fn again(&mut self) {
        for result in &mut self.results { if result.state == State::Failed { *result = Figured::default() } }
    }

    /// How many checks there are of each verdict, those struck out left out: differs, unclear, agrees.
    pub fn counts(&self) -> (usize, usize, usize) {
        self.results.iter().flat_map(|result| result.answer.panels.iter().flat_map(|panel| &panel.checks)).filter(|check| !check.cut).fold((0, 0, 0), |(d, u, a), check| match check.verdict {
            Verdict::Differs => (d + 1, u, a),
            Verdict::Unclear => (d, u + 1, a),
            Verdict::Agrees => (d, u, a + 1),
        })
    }

    /// The check at a place: figure, panel, check.
    pub fn check_mut(&mut self, (figure, panel, check): (usize, usize, usize)) -> Option<&mut Check> {
        self.results.get_mut(figure)?.answer.panels.get_mut(panel)?.checks.get_mut(check)
    }

    /// One check in words, for the conversation.
    pub fn check_in_words(&self, (figure, panel, check): (usize, usize, usize)) -> Option<String> {
        let pair = self.pairs.get(figure)?;
        let shown = self.results.get(figure)?.answer.panels.get(panel)?;
        let one = shown.checks.get(check)?;
        let mut words = format!("{} panel {}（{}）· {} · {}：{}\n论文或数据表：{}\n原始数据算出：{}", pair.label, shown.panel, shown.sheet, one.about.label(), one.verdict.label(), one.item, one.paper, one.data);
        if !one.note.is_empty() { words.push_str(&format!("\n说明：{}", one.note)) }
        Some(words)
    }

    /// The whole record in words: every figure, its summary, and what did not agree or could not be told; how many agreed.
    pub fn in_words(&self) -> String {
        let (d, u, a) = self.counts();
        let mut words = format!("《{}》对图核查：用原始数据重算、重画，和图注、数据表、原图逐项对照。不一致 {d} 项，看不清 {u} 项，一致 {a} 项。{DISCLAIMER}\n", self.title);
        for (at, (pair, result)) in self.pairs.iter().zip(&self.results).enumerate() {
            words.push_str(&format!("\n## {}（{}）\n", pair.label, pair.sheets.iter().map(|sheet| sheet.sheet.as_str()).collect::<Vec<_>>().join("、")));
            match result.state {
                State::Done => {
                    if !result.answer.summary.is_empty() { words.push_str(&format!("{}\n", result.answer.summary)) }
                    for (p, panel) in result.answer.panels.iter().enumerate() {
                        let agreed = panel.checks.iter().filter(|check| !check.cut && check.verdict == Verdict::Agrees).count();
                        for (c, _) in panel.checks.iter().enumerate().filter(|(_, check)| !check.cut && check.verdict != Verdict::Agrees) {
                            if let Some(one) = self.check_in_words((at, p, c)) { words.push_str(&format!("- {}\n", one.replace('\n', "；"))) }
                        }
                        if agreed > 0 { words.push_str(&format!("- panel {}：另有 {agreed} 项一致\n", panel.panel)) }
                    }
                }
                State::Failed => words.push_str(&format!("没有查完：{}\n", result.error)),
                _ => words.push_str("还没有查。\n"),
            }
        }
        if !self.unpaired.is_empty() { words.push_str(&format!("\n没有配上图的工作表：{}\n", self.unpaired.iter().map(|sheet| format!("{} / {}", sheet.file_name, sheet.sheet)).collect::<Vec<_>>().join("、"))) }
        words
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_as_figures_and_panels() {
        let read = |name: &str| named(name).map(|(key, panels)| format!("{key}:{panels}"));
        assert_eq!(read("Fig.1c").as_deref(), Some("fig1:c"));
        assert_eq!(read("Fig. 1c").as_deref(), Some("fig1:c"));
        assert_eq!(read("Figure 2 B").as_deref(), Some("fig2:b"));
        assert_eq!(read("Extended Data Fig. 1a").as_deref(), Some("edfig1:a"));
        assert_eq!(read("Source Data Extended Data Fig. 10").as_deref(), Some("edfig10:"));
        assert_eq!(read("ED Fig 3e-g").as_deref(), Some("edfig3:e-g"));
        assert_eq!(read("Supplementary Fig. 4").as_deref(), Some("sfig4:"));
        assert_eq!(read("Fig. S4a").as_deref(), Some("sfig4:a"));
        assert_eq!(read("Fig 1 data").as_deref(), Some("fig1:"));
        assert_eq!(read("图1c").as_deref(), Some("fig1:c"));
        assert_eq!(read("Sheet1"), None);
        assert_eq!(key("Extended Data Fig. 3"), "edfig3");
        assert_eq!(key("Fig. 3"), "fig3");
    }

    #[test]
    fn sheets_pair_with_their_figures() {
        let figures = vec![Figure { id: 1, label: "Fig. 1".into() }, Figure { id: 2, label: "Fig. 2".into() }, Figure { id: 5, label: "Extended Data Fig. 1".into() }];
        let sheet = |file: &str, name: &str| Sheet { file: file.into(), file_name: file.into(), sheet: name.into(), panels: String::new() };
        let (pairs, unpaired) = pair(&figures, vec![sheet("a.xlsx", "Extended Data Fig. 1a"), sheet("a.xlsx", "Fig.1c"), sheet("a.xlsx", "Fig.1d"), sheet("Source Data Fig. 2.xlsx", "Sheet1"), sheet("b.xlsx", "notes"), sheet("c.xlsx", "Fig. 9a")]);
        assert_eq!(pairs.iter().map(|pair| (pair.figure, pair.sheets.iter().map(|sheet| sheet.panels.as_str()).collect::<Vec<_>>())).collect::<Vec<_>>(), [(1, vec!["c", "d"]), (2, vec![""]), (5, vec!["a"])]);
        assert_eq!(unpaired.iter().map(|sheet| sheet.sheet.as_str()).collect::<Vec<_>>(), ["notes", "Fig. 9a"]);
    }

    #[test]
    fn a_legend_is_found_and_not_a_mention() {
        let text = "Results show this (Fig. 1c). See Fig. 1 for more.\n\nFig. 1 | OsCIE1 interacts with OsCERK1. a, Yeast two-hybrid. c, Lesion area, n = 20 leaves. Data are mean ± s.d.; one-way ANOVA with Tukey's test.\n\nMain text continues here and is long enough to not be part of the legend at all, really.\nFig. 2 | Another figure. a, Blots.\nExtended Data Fig. 1 | Something else. a, Bars.";
        let one = legend(text, "Fig. 1").unwrap();
        assert!(one.starts_with("Fig. 1 | OsCIE1") && one.contains("Tukey") && !one.contains("Main text"), "{one}");
        assert!(legend(text, "Extended Data Fig. 1").unwrap().starts_with("Extended Data Fig. 1 | Something"));
        assert!(legend(text, "Fig. 2").unwrap().ends_with("Blots."));
        assert_eq!(legend(text, "Fig. 3"), None);
    }

    #[test]
    fn statistics_are_the_methods_paragraph() {
        let text = "Methods\nPlant growth\nRice was grown.\n\nStatistical analysis\nData were analysed with GraphPad Prism 9. One-way ANOVA with Tukey's test.\n\nData availability\nAll data.";
        assert_eq!(statistics(text), "Statistical analysis\nData were analysed with GraphPad Prism 9. One-way ANOVA with Tukey's test.");
        assert_eq!(statistics("nothing here"), "");
    }

    #[test]
    fn an_answer_is_read_with_what_it_lacks_left_out() {
        let reply = r#"好的。{"panels": [{"panel": "c", "sheet": "Fig.1c", "replot": "replot_c.png", "checks": [
            {"about": "legend", "item": "NIPB 的 n", "paper": "n = 20", "data": "18 个值", "verdict": "differs", "note": ""},
            {"about": "figure", "item": "柱高", "paper": "约 12", "data": "11.8", "verdict": "agrees"},
            {"about": "sheet", "item": "", "paper": "x", "data": "y", "verdict": "agrees"}]},
            {"panel": 4, "replot": "missing.png", "checks": []}], "summary": "一处不一致"}"#;
        let answer = read_answer(reply, &|name| name == "replot_c.png").unwrap();
        assert_eq!(answer.panels.len(), 1);
        assert_eq!(answer.panels[0].checks.len(), 2);
        assert_eq!(answer.panels[0].checks[0].verdict, Verdict::Differs);
        assert_eq!(answer.panels[0].checks[1].about, About::Figure);
        assert_eq!(answer.counts(), (1, 0, 1));
        assert!(read_answer("{}", &|_| true).is_err());
    }

    #[test]
    fn a_record_goes_figure_by_figure_and_counts_what_is_not_struck_out() {
        let pairs = vec![Pair { figure: 1, label: "Fig. 1".into(), sheets: vec![] }, Pair { figure: 2, label: "Fig. 2".into(), sheets: vec![] }];
        let mut record = Record::new("r", "T", "a", "b", pairs, vec![], "中文");
        assert_eq!(record.next(), Some(0));
        record.results[0].state = State::Working;
        let mut record = record.resumed();
        assert_eq!(record.results[0].state, State::Waiting);
        record.results[0] = Figured { state: State::Done, answer: read_answer(r#"{"panels":[{"panel":"c","checks":[{"about":"legend","item":"n","paper":"20","data":"18","verdict":"differs"},{"about":"figure","item":"柱高","paper":"12","data":"12","verdict":"agrees"}]}]}"#, &|_| true).unwrap(), ..Default::default() };
        record.results[1].state = State::Failed;
        assert!(record.ended());
        assert_eq!(record.counts(), (1, 0, 1));
        record.check_mut((0, 0, 0)).unwrap().cut = true;
        assert_eq!(record.counts(), (0, 0, 1));
        assert!(record.in_words().contains("另有 1 项一致") && record.in_words().contains("没有查完"));
        record.again();
        assert_eq!(record.next(), Some(1));
    }

    #[test]
    fn only_the_panels_with_data_are_kept() {
        let sheet = |panels: &str| Sheet { panels: panels.into(), ..Default::default() };
        let answer = read_answer(r#"{"panels":[{"panel":"a","checks":[{"item":"x","note":"没有数据"}]},{"panel":"c","checks":[{"item":"n","paper":"1","data":"1"}]},{"panel":"Fig. 1f","checks":[{"item":"n","paper":"1","data":"1"}]},{"panel":"Fig. 1a","checks":[{"item":"n","paper":"1","data":"1"}]}]}"#, &|_| true).unwrap();
        let kept = |pair: &Pair| answer.clone().of(pair).panels.iter().map(|panel| panel.panel.clone()).collect::<Vec<_>>();
        assert_eq!(kept(&Pair { sheets: vec![sheet("c"), sheet("d-f")], ..Default::default() }), ["c", "Fig. 1f"]);
        assert_eq!(kept(&Pair { sheets: vec![sheet("c"), sheet("")], ..Default::default() }).len(), 4);
    }

    #[test]
    fn a_sheet_is_shown_with_its_row_numbers() {
        let rows = vec![vec!["Fig. 1c".to_string()], vec![], vec!["NIPB".into(), "Oscie1-1".into()], vec!["12.5".into(), "3.1".into()]];
        assert_eq!(sheet_text(&rows, 1000), "1\tFig. 1c\n3\tNIPB\tOscie1-1\n4\t12.5\t3.1\n");
        assert!(sheet_text(&rows, 20).ends_with("读文件看完整内容）\n"));
    }
}
