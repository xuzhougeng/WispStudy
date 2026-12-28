//! An issue written out: as Markdown for a program or a bot to pass on, and as a web page of its own.

use super::{Bulletin, Entry, Level, Point};

/// A piece of an issue's words.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece<'a> {
    Words(&'a str),
    /// `[3]`: a paper of `Bulletin::papers`, counted from 1.
    Mark(usize),
}

/// The words of an issue and the papers named in them.
pub fn pieces(text: &str) -> Vec<Piece<'_>> {
    let (mut out, mut from, mut at) = (vec![], 0, 0);
    while let Some(open) = text[at..].find('[').map(|n| at + n) {
        let digits = text[open + 1..].bytes().take_while(u8::is_ascii_digit).count();
        let close = open + 1 + digits;
        at = open + 1;
        if digits == 0 || digits > 4 || !text[close..].starts_with(']') { continue }
        let Ok(number) = text[open + 1..close].parse() else { continue };
        if from < open { out.push(Piece::Words(&text[from..open])) }
        out.push(Piece::Mark(number));
        from = close + 1;
        at = from;
    }
    if from < text.len() { out.push(Piece::Words(&text[from..])) }
    out
}

pub(super) fn numbers(text: &str) -> Vec<usize> {
    pieces(text).into_iter().filter_map(|piece| match piece { Piece::Mark(n) => Some(n), Piece::Words(_) => None }).collect()
}

pub(super) fn replace(text: &str, with: impl Fn(usize) -> String) -> String {
    pieces(text).into_iter().map(|piece| match piece { Piece::Words(words) => words.to_string(), Piece::Mark(n) => with(n) }).collect()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

const STYLE: &str = "body{margin:0;background:#f5f4f1;color:#1f2329;font:15px/1.8 -apple-system,BlinkMacSystemFont,'PingFang SC','Microsoft YaHei',sans-serif}main{max-width:720px;margin:0 auto;padding:56px 24px 80px}h1,h2,.lead{font-family:'Iowan Old Style',Palatino,Georgia,'Songti SC','Noto Serif CJK SC',SimSun,serif}h1{font-size:32px;line-height:1.4;margin:12px 0 26px}h2{font-size:20px;margin:34px 0 8px}.lead{font-weight:700;margin-right:1em}.quiet{color:#5c636e;font-size:13px}.kicker b{color:var(--a)}.abstract{border-top:2px solid #1f2329;border-bottom:1px solid #d5d6d2;padding:14px 0}.abstract p{margin:0}.mark{font:11px ui-monospace,Menlo,Consolas,monospace;background:var(--s);color:var(--a);padding:1px 5px;border-radius:4px;text-decoration:none}mark{background:linear-gradient(rgba(232,178,30,.38),rgba(232,178,30,.38)) 0 75%/100% 55% no-repeat;color:inherit}.row{display:grid;grid-template-columns:minmax(0,1fr) 170px;gap:28px;padding:16px 0;border-top:1px solid #d5d6d2}.row p{margin:0 0 6px}.side{border-left:2px solid var(--a);padding-left:12px;font-size:12px;line-height:1.7;color:#5c636e}.first{border-top:2px solid #1f2329;margin-top:28px}.refs p{margin:6px 0;font-size:14px}footer{border-top:1px solid #d5d6d2;margin-top:34px;padding-top:12px}a{color:var(--a)}svg{display:block;width:100%;margin-top:26px}@media(max-width:600px){.row{grid-template-columns:1fr;gap:8px}}@media(prefers-color-scheme:dark){body{background:#1a1b1d;color:#e6e7ea}.quiet,.side{color:#abafb7}.abstract{border-top-color:#e6e7ea}.first{border-top-color:#e6e7ea}.abstract,.row,footer{border-color:#47494f}}";

impl Entry {
    /// `Zhang 等, 2026. 题目. 期刊`: a line of 本期文献.
    pub fn line(&self, english: bool) -> String {
        let mut names = self.authors.split(';').map(str::trim).filter(|name| !name.is_empty());
        let first = names.next().unwrap_or_default().to_string();
        let who = match (first.is_empty(), names.next().is_some(), english) { (true, ..) => String::new(), (_, false, _) => first, (_, true, true) => format!("{first} et al."), (_, true, false) => format!("{first} 等") };
        [who, self.title.trim().trim_end_matches('.').to_string(), self.journal.clone(), self.year.map(|y| y.to_string()).unwrap_or_default()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(". ").replace("..", ".")
    }
}

impl Bulletin {
    pub fn english(&self) -> bool {
        self.language == "en"
    }

    fn w(&self, zh: &'static str, en: &'static str) -> &'static str {
        if self.english() { en } else { zh }
    }

    /// The name of a level or a part in the issue's own language.
    pub fn word(&self, key: &'static str) -> &'static str {
        if !self.english() { return key }
        match key {
            "日报" => "Daily report",
            "周报" => "Weekly report",
            "月报" => "Monthly report",
            "季报" => "Quarterly report",
            "年报" => "Yearly report",
            "印证" => "Borne out",
            "松动" => "In question",
            "新路" => "New ground",
            other => other,
        }
    }

    /// `周报 第 12 期 2026.12.21 – 12.27`.
    pub fn heading(&self) -> String {
        if self.english() { format!("{} no. {} · {}", self.word(self.level.label()), self.number, self.span()) } else { format!("{} 第 {} 期 · {}", self.level.label(), self.number, self.span()) }
    }

    /// How it was made: the last line of an issue.
    pub fn method(&self) -> String {
        let en = self.english();
        let mut said = vec![];
        if !self.searches.is_empty() {
            let mut names: Vec<&str> = vec![];
            for name in &self.searches { if !names.contains(&name.as_str()) { names.push(name) } }
            said.push(if en { format!("{} searches ({})", self.searches.len(), names.join(", ")) } else { format!("检索式 {} 条（{}）", self.searches.len(), names.join("、")) });
        }
        if !self.made_from.is_empty() {
            let from: Vec<String> = self.made_from.iter().map(|(level, n)| if en { format!("{n} {}", level.key()) } else { format!("{n} 期{}", level.label()) }).collect();
            said.push(if en { format!("made out of {} reports", from.join(", ")) } else { format!("在 {}的基础上写成", from.join("、")) });
        }
        if self.read > 0 { said.push(if en { format!("read the abstracts of {}", self.read) } else { format!("这次读了 {} 篇的摘要", self.read) }) }
        if self.older > 0 { said.push(if en { format!("{} more from earlier years are not counted as new", self.older) } else { format!("另有 {} 篇是往年发表的，没有算作新到", self.older) }) }
        if self.posts > 0 { said.push(if en { format!("read {} posts on X", self.posts) } else { format!("在 X 上读了 {} 条帖子", self.posts) }) }
        if !self.x_error.is_empty() { said.push(if en { format!("X could not be asked: {}", self.x_error) } else { format!("X 没有问成：{}", self.x_error) }) }
        if !self.model.is_empty() { said.push(if en { format!("written by {}", self.model) } else { format!("由 {} 写成", self.model) }) }
        format!("{}{}", said.join(if en { "; " } else { "；" }), if en { ". What to include is yours to decide." } else { "。收不收，由你判断。" })
    }

    /// What the library held, beside a point: `Zhang 等，2024 · 已精读 · 稿件引用过`.
    pub fn beside(&self, point: &Point) -> Vec<String> {
        point.held.iter().filter_map(|place| self.held.get(place.wrapping_sub(1))).map(|entry| entry.line(self.english())).collect()
    }

    /// As Markdown, every mark a number that leads down to the list.
    pub fn markdown(&self) -> String {
        let mut out = format!("# {}\n\n{}\n", if self.title.is_empty() { self.heading() } else { self.title.clone() }, if self.title.is_empty() { String::new() } else { self.heading() });
        if !self.summary.is_empty() { out.push_str(&format!("\n{}\n", self.summary)) }
        if !self.trends.is_empty() {
            out.push_str(&format!("\n## {}\n", self.w("走向", "Where it is going")));
            for trend in &self.trends { out.push_str(&format!("\n**{}** {}\n", trend.head, trend.text)) }
        }
        if self.level.shows_points() {
            out.push_str(&format!("\n## {}\n", self.w("和你的文献库放在一起看", "Beside your library")));
            for (part, point) in self.points() {
                out.push_str(&format!("\n**{}** {}\n", self.word(part), point.text));
                if !point.quote.is_empty() { out.push_str(&format!("\n> {}\n", point.quote)) }
                for held in self.beside(point) { out.push_str(&format!("\n- {}{held}\n", self.w("对照：", "Beside: "))) }
                if !point.held_quote.is_empty() { out.push_str(&format!("\n> {}\n", point.held_quote)) }
            }
            if self.points().next().is_none() { out.push_str(&format!("\n{}\n", self.w("这一期没有。", "Nothing this time."))) }
        }
        if let Some((first, entry)) = self.first.as_ref().and_then(|first| Some((first, self.papers.get(first.paper.wrapping_sub(1))?))) {
            out.push_str(&format!("\n## {}\n\n[{}] {}\n\n{}\n", self.w("先读这一篇", "Read this one first"), first.paper, entry.line(self.english()), first.why));
        }
        if !self.papers.is_empty() {
            out.push_str(&format!("\n## {}\n\n", self.w("本期文献", "Papers")));
            for (n, entry) in self.papers.iter().enumerate() {
                let link = if entry.doi.is_empty() { String::new() } else { format!(" https://doi.org/{}", entry.doi) };
                out.push_str(&format!("{}. {}{link}\n", n + 1, entry.line(self.english())));
            }
        }
        if !self.talk.is_empty() {
            out.push_str(&format!("\n## {}\n\n", self.w("X 上在聊什么", "Talk on X")));
            for post in &self.talk { out.push_str(&format!("- @{}：{} {}\n", post.handle, post.said, post.url)) }
        }
        out.push_str(&format!("\n---\n\n{}\n", self.method()));
        out
    }

    /// As a web page of its own, in the library's colour (`accent`, `#RRGGBB`).
    pub fn html(&self, library: &str, accent: &str) -> String {
        let en = self.english();
        let marked = |text: &str| pieces(text).into_iter().map(|piece| match piece { Piece::Words(words) => escape(words), Piece::Mark(n) => format!("<a class=\"mark\" href=\"#p{n}\">{n}</a>") }).collect::<String>();
        let mut out = format!(
            "<!DOCTYPE html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>:root{{--a:{accent};--s:{accent}22}}{STYLE}</style></head><body><main><p class=\"quiet kicker\"><b>{}</b> · {}</p><h1>{}</h1>",
            if en { "en" } else { "zh-CN" },
            escape(if self.title.is_empty() { library } else { &self.title }),
            escape(library),
            escape(&self.heading()),
            escape(&self.title),
        );
        out.push_str(&format!("<div class=\"abstract\"><p><span class=\"lead\">{}</span>{} {}</p></div>", self.w("摘要", "Abstract"), escape(&self.came_words()), marked(&self.summary)));
        if !self.counts.is_empty() {
            out.push_str(&curve_svg(&self.counts));
            out.push_str(&format!("<p class=\"quiet\"><span class=\"lead\">{}</span>{}</p>", self.w("图 1", "Figure 1"), escape(&self.curve_words())));
        }
        if !self.trends.is_empty() {
            out.push_str(&format!("<h2>{}</h2>", self.w("走向", "Where it is going")));
            for trend in &self.trends { out.push_str(&format!("<p><strong>{}</strong> {}</p>", escape(&trend.head), marked(&trend.text))) }
        }
        if self.level.shows_points() {
            out.push_str(&format!("<h2>{}</h2>", self.w("和你的文献库放在一起看", "Beside your library")));
            for (part, point) in self.points() {
                let quote = |text: &str| if text.is_empty() { String::new() } else { format!("<p><mark>“{}”</mark></p>", escape(text)) };
                let beside = self.beside(point);
                let side = if beside.is_empty() { self.w("库里还没有相近的文献", "Nothing like it in the library yet").to_string() } else { beside.iter().map(|b| escape(b)).collect::<Vec<_>>().join("<br>") + &quote(&point.held_quote) };
                out.push_str(&format!("<div class=\"row\"><div><p><span class=\"lead\">{}</span>{}</p>{}</div><div class=\"side\">{side}</div></div>", self.word(part), marked(&point.text), quote(&point.quote)));
            }
            if self.points().next().is_none() { out.push_str(&format!("<p class=\"quiet\">{}</p>", self.w("这一期没有。", "Nothing this time."))) }
        }
        let title = |entry: &Entry| if entry.doi.is_empty() { escape(&entry.line(en)) } else { format!("<a href=\"https://doi.org/{}\">{}</a>", escape(&entry.doi), escape(&entry.line(en))) };
        if let Some((first, entry)) = self.first.as_ref().and_then(|first| Some((first, self.papers.get(first.paper.wrapping_sub(1))?))) {
            out.push_str(&format!("<div class=\"first\"><h2 style=\"margin-top:16px\">{}</h2><p>{}</p><p>{}</p></div>", self.w("先读这一篇", "Read this one first"), title(entry), marked(&first.why)));
        }
        if !self.papers.is_empty() {
            out.push_str(&format!("<h2>{}</h2><div class=\"refs\">", self.w("本期文献", "Papers")));
            for (n, entry) in self.papers.iter().enumerate() { out.push_str(&format!("<p id=\"p{0}\"><span class=\"mark\">{0}</span> {1}</p>", n + 1, title(entry))) }
            out.push_str("</div>");
        }
        if !self.talk.is_empty() {
            out.push_str(&format!("<h2>{}</h2>", self.w("X 上在聊什么", "Talk on X")));
            for post in &self.talk { out.push_str(&format!("<p>{} <a href=\"{}\">@{}</a></p>", escape(&post.said), escape(&post.url), escape(&post.handle))) }
        }
        out.push_str(&format!("<footer class=\"quiet\"><span class=\"lead\">{}</span>{}<br>Wisp Study</footer></main></body></html>", self.w("方法", "Methods"), escape(&self.method())));
        out
    }

    /// `新到 23 篇。`, said by the program ahead of the summary.
    pub fn came_words(&self) -> String {
        if self.level.long() && !self.english() { return format!("这段时间新到 {} 篇。", self.came) }
        if self.english() { return format!("{} new {}.", self.came, if self.came == 1 { "paper" } else { "papers" }) }
        format!("新到 {} 篇。", self.came)
    }

    /// What the curve shows.
    pub fn curve_words(&self) -> String {
        match (self.level, self.english()) {
            (Level::Daily, false) => "每天新到的篇数。",
            (Level::Weekly, false) => "每周新到的篇数。",
            (Level::Monthly, false) => "每月新到的篇数。",
            (Level::Quarterly, false) => "每季度新到的篇数。",
            (Level::Yearly, false) => "每年新到的篇数。",
            (Level::Daily, true) => "New papers a day.",
            (Level::Weekly, true) => "New papers a week.",
            (Level::Monthly, true) => "New papers a month.",
            (Level::Quarterly, true) => "New papers a quarter.",
            (Level::Yearly, true) => "New papers a year.",
        }
        .into()
    }
}

/// The places of a curve's points in a box, the most at the top: (x, y) from 0 to 1.
pub fn curve(counts: &[usize]) -> Vec<(f32, f32)> {
    let most = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
    counts.iter().enumerate().map(|(n, count)| (n as f32 / (counts.len().max(2) - 1) as f32, 1. - *count as f32 / most)).collect()
}

fn curve_svg(counts: &[usize]) -> String {
    let at: Vec<(f32, f32)> = curve(counts).into_iter().map(|(x, y)| (10. + x * 600., 14. + y * 70.)).collect();
    let mut path = format!("M{:.0} {:.0}", at[0].0, at[0].1);
    for pair in at.windows(2) {
        let half = (pair[0].0 + pair[1].0) / 2.;
        path.push_str(&format!("C{half:.0} {:.0} {half:.0} {:.0} {:.0} {:.0}", pair[0].1, pair[1].1, pair[1].0, pair[1].1));
    }
    let (x, y) = at[at.len() - 1];
    format!("<svg viewBox=\"0 0 680 98\"><path d=\"{path}\" fill=\"none\" stroke=\"var(--a)\" stroke-width=\"7\" stroke-linecap=\"round\"/><text x=\"{:.0}\" y=\"{:.0}\" font-size=\"18\" font-weight=\"700\" fill=\"currentColor\">{}</text></svg>", x + 14., y + 6., counts[counts.len() - 1])
}
