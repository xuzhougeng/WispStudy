//! What the table wrote, read and written out: the report as points with what each rests on (`points`: a speech
//! `[R2·名字]`, a focus `焦点 A`, a reference `[3]`), the citations of the record as one list with what looking them
//! up found (`Roundtable::evidence`), and the whole record as a page of its own (`html`, every speech, focus and
//! reference an anchor the report's marks lead to) or as Markdown (`markdown`).

use super::{Angle, Checked, Cite, Crux, Roundtable, YOU, cite_words};
use crate::markdown::{Block, Marks, Rich, parse};
use crate::model::title_key;

/// What a point of the report rests on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ref {
    /// A speech: its round and its guest.
    Speech { round: usize, guest: usize },
    /// A focus, by its id.
    Crux(String),
    /// A reference, by its number in `Roundtable::references`.
    Work(usize),
}

/// A point of the report: one judgement, its marks taken out of its words.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub text: String,
    pub refs: Vec<Ref>,
}

/// A section of the report and its points.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub heading: String,
    pub points: Vec<Point>,
}

/// The marks of one bracket (`[R2·名字、R3·名字]`, `[1, 3]`, `[焦点 A]`); none when any part of it is not one, so
/// a bracket that is words stays words.
fn bracket(inner: &str, run: &Roundtable, ledger: &[Crux]) -> Option<Vec<Ref>> {
    let parts: Vec<&str> = inner.split(['、', ',', '，', ';', '；']).map(str::trim).filter(|part| !part.is_empty()).collect();
    if parts.is_empty() { return None }
    parts.into_iter().map(|part| one_ref(part, run, ledger)).collect()
}

fn one_ref(part: &str, run: &Roundtable, ledger: &[Crux]) -> Option<Ref> {
    if let Ok(n) = part.parse::<usize>() { return (n >= 1).then_some(Ref::Work(n)) }
    if let Some(rest) = part.strip_prefix("焦点").or_else(|| part.strip_prefix("Focus ")).or_else(|| part.strip_prefix("focus ")) {
        let letter = rest.trim();
        return ledger.iter().find(|crux| crux.letter == letter).map(|crux| Ref::Crux(crux.id.clone()));
    }
    let rest = part.strip_prefix(['R', 'r'])?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let round: usize = digits.parse().ok()?;
    let name = rest[digits.len()..].trim_start_matches(['·', '・', '.', '-', ' ', '：', ':']).trim();
    let guest = run.guest_named(name)?;
    Some(Ref::Speech { round, guest })
}

/// A text with its marks found: the words without the brackets that were marks, and the marks; a focus named in the
/// words (「焦点 A」) is a mark too, its words kept.
fn marked(text: &str, run: &Roundtable, ledger: &[Crux]) -> (String, Vec<Ref>) {
    let (mut words, mut refs) = (String::new(), vec![]);
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']').map(|at| open + at) else { break };
        words.push_str(&rest[..open]);
        match bracket(&rest[open + 1..close], run, ledger) {
            Some(found) => refs.extend(found),
            None => words.push_str(&rest[open..=close]),
        }
        rest = &rest[close + 1..];
    }
    words.push_str(rest);
    for crux in ledger {
        let named = [format!("焦点 {}", crux.letter), format!("焦点{}", crux.letter)];
        if named.iter().any(|name| words.contains(name.as_str())) && !refs.contains(&Ref::Crux(crux.id.clone())) { refs.push(Ref::Crux(crux.id.clone())) }
    }
    (tidy(&words), refs)
}

/// Words the marks were taken out of: the spaces they stood between made one, and none before a stop or a comma.
fn tidy(words: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in words.chars() {
        if c == ' ' {
            space = true;
            continue;
        }
        if space && !out.is_empty() && !"。，、；：！？）」』”,.;:!?)".contains(c) { out.push(' ') }
        space = false;
        out.push(c);
    }
    out
}

/// The sentences of a paragraph, each with its stop.
fn sentences(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut now = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        now.push(c);
        let english_stop = matches!(c, '.' | '!' | '?') && chars.peek().is_none_or(|next| next.is_whitespace());
        if matches!(c, '。' | '！' | '？' | '\n') || english_stop {
            if !now.trim().is_empty() { out.push(now.trim().to_string()) }
            now.clear();
        }
    }
    if !now.trim().is_empty() { out.push(now.trim().to_string()) }
    out
}

/// The report as points: each item of a list is one, and each sentence of a paragraph that says what it rests on; a
/// section with neither has its first sentence. Tables are left to the report itself.
pub fn points(body: &str, run: &Roundtable, ledger: &[Crux]) -> Vec<Section> {
    let mut sections: Vec<Section> = vec![];
    let mut loose: Vec<String> = vec![];
    fn items(blocks: &[Block], out: &mut Vec<String>) {
        for block in blocks {
            if let Block::Item { text, children, .. } = block {
                out.push(text.text.clone());
                items(children, out);
            }
        }
    }
    let close = |sections: &mut Vec<Section>, loose: &mut Vec<String>| {
        if let Some(last) = sections.last_mut().filter(|section| section.points.is_empty()) && let Some(first) = loose.first() {
            last.points.push(Point { text: first.clone(), refs: vec![] });
        }
        loose.clear();
    };
    for block in parse(body) {
        match &block {
            Block::Heading(_, text) => {
                close(&mut sections, &mut loose);
                sections.push(Section { heading: text.text.trim().to_string(), points: vec![] });
            }
            Block::Paragraph(text) => {
                if sections.is_empty() { sections.push(Section { heading: String::new(), points: vec![] }) }
                for sentence in sentences(&text.text) {
                    let (words, refs) = marked(&sentence, run, ledger);
                    if words.is_empty() { continue }
                    if refs.is_empty() { loose.push(words) } else if let Some(section) = sections.last_mut() { section.points.push(Point { text: words, refs }) }
                }
            }
            Block::Item { .. } => {
                if sections.is_empty() { sections.push(Section { heading: String::new(), points: vec![] }) }
                let mut lines = vec![];
                items(std::slice::from_ref(&block), &mut lines);
                for line in lines {
                    let (words, refs) = marked(&line, run, ledger);
                    if !words.is_empty() && let Some(section) = sections.last_mut() { section.points.push(Point { text: words, refs }) }
                }
            }
            _ => {}
        }
    }
    close(&mut sections, &mut loose);
    sections.retain(|section| !section.points.is_empty());
    sections
}

/// A citation of the record with the speeches that made it and what looking it up found, round by round.
#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    pub cite: Cite,
    /// The round and the guest of each speech that cited it.
    pub said: Vec<(usize, usize)>,
}

fn same_cite(one: &Cite, other: &Cite) -> bool {
    (one.source.is_some() && one.source == other.source)
        || (!one.doi.is_empty() && one.doi.eq_ignore_ascii_case(&other.doi))
        || (!one.url.is_empty() && one.url == other.url)
        || (!one.title.is_empty() && title_key(&one.title) == title_key(&other.title))
}

impl Roundtable {
    /// Every citation of the speeches, once each, as it was last looked up: those not found first, then those found,
    /// each by the last round that cited it.
    pub fn evidence(&self) -> Vec<Evidence> {
        let mut out: Vec<Evidence> = vec![];
        for round in &self.rounds {
            for speech in &round.speeches {
                for cite in &speech.cites {
                    match out.iter_mut().find(|evidence| same_cite(&evidence.cite, cite)) {
                        Some(evidence) => {
                            if cite.checked != Checked::Unchecked { evidence.cite = cite.clone() }
                            if !evidence.said.contains(&(round.n, speech.guest)) { evidence.said.push((round.n, speech.guest)) }
                        }
                        None => out.push(Evidence { cite: cite.clone(), said: vec![(round.n, speech.guest)] }),
                    }
                }
            }
        }
        let last = |evidence: &Evidence| evidence.said.iter().map(|(round, _)| *round).max().unwrap_or(0);
        out.sort_by_key(|evidence| (evidence.cite.checked == Checked::Verified, std::cmp::Reverse(last(evidence))));
        out
    }

    /// Where a citation leads on the web: its DOI, else its address, else its source's.
    pub fn link_of(&self, cite: &Cite) -> Option<String> {
        let source = cite.source.and_then(|n| self.sources.get(n.saturating_sub(1)));
        let doi = [cite.doi.as_str(), cite.record_doi.as_str(), source.map_or("", |source| source.doi.as_str())].into_iter().find(|doi| !doi.is_empty());
        if let Some(doi) = doi { return Some(format!("https://doi.org/{doi}")) }
        [cite.url.as_str(), source.map_or("", |source| source.url.as_str())].into_iter().find(|url| url.starts_with("http")).map(String::from)
    }
}

// ---- written out

/// Words in the record's language.
fn w(en: bool, zh: &str, english: &'static str) -> String {
    if en { english.to_string() } else { zh.to_string() }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Where a mark leads in the page.
fn anchor(reference: &Ref, ledger: &[Crux]) -> String {
    match reference {
        Ref::Speech { round, guest } => format!("#r{round}-g{guest}"),
        Ref::Crux(id) => format!("#crux-{}", ledger.iter().find(|crux| &crux.id == id).map_or_else(|| id.clone(), |crux| crux.letter.to_lowercase())),
        Ref::Work(n) => format!("#ref-{n}"),
    }
}

/// A text of the report as HTML, its marks leading to what they name.
fn linked(text: &str, run: &Roundtable, ledger: &[Crux]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']').map(|at| open + at) else { break };
        out.push_str(&escape(&rest[..open]));
        let inner = &rest[open..=close];
        match bracket(&rest[open + 1..close], run, ledger) {
            Some(refs) => out.push_str(&format!("<a class=\"mark\" href=\"{}\">{}</a>", anchor(&refs[0], ledger), escape(inner))),
            None => out.push_str(&escape(inner)),
        }
        rest = &rest[close + 1..];
    }
    out.push_str(&escape(rest));
    out
}

fn rich(text: &Rich, run: &Roundtable, ledger: &[Crux]) -> String {
    let mut out = String::new();
    for (range, marks) in text.spans() {
        let piece = &text.text[range];
        let Marks { bold, italic, strike, code, link, .. } = marks;
        let mut html = if *code { format!("<code>{}</code>", escape(piece)) } else { linked(piece, run, ledger) };
        if *strike { html = format!("<s>{html}</s>") }
        if *italic { html = format!("<em>{html}</em>") }
        if *bold { html = format!("<strong>{html}</strong>") }
        if let Some(link) = link.as_ref().filter(|link| link.starts_with("http")) { html = format!("<a href=\"{}\">{html}</a>", escape(link)) }
        out.push_str(&html);
    }
    out.replace('\n', "<br>")
}

fn blocks(blocks: &[Block], run: &Roundtable, ledger: &[Crux], out: &mut String) {
    let mut list: Option<bool> = None;
    let end_list = |list: &mut Option<bool>, out: &mut String| if let Some(numbered) = list.take() { out.push_str(if numbered { "</ol>" } else { "</ul>" }) };
    for block in blocks {
        if let Block::Item { marker, text, children } = block {
            let numbered = matches!(marker, crate::markdown::Marker::Number(_));
            if list != Some(numbered) {
                end_list(&mut list, out);
                out.push_str(if numbered { "<ol>" } else { "<ul>" });
                list = Some(numbered);
            }
            out.push_str(&format!("<li>{}", rich(text, run, ledger)));
            if !children.is_empty() { self::blocks(children, run, ledger, out) }
            out.push_str("</li>");
            continue;
        }
        end_list(&mut list, out);
        match block {
            Block::Paragraph(text) => out.push_str(&format!("<p>{}</p>", rich(text, run, ledger))),
            Block::Heading(level, text) => {
                let level = (level + 1).clamp(3, 6);
                out.push_str(&format!("<h{level}>{}</h{level}>", rich(text, run, ledger)));
            }
            Block::Code { text, .. } => out.push_str(&format!("<pre><code>{}</code></pre>", escape(text))),
            Block::Math { tex, .. } => out.push_str(&format!("<pre class=\"math\">{}</pre>", escape(tex))),
            Block::Quote(inner) => {
                out.push_str("<blockquote>");
                self::blocks(inner, run, ledger, out);
                out.push_str("</blockquote>");
            }
            Block::Rule => out.push_str("<hr>"),
            Block::Table { rows, .. } => {
                out.push_str("<div class=\"table\"><table>");
                for (n, row) in rows.iter().enumerate() {
                    let cell = if n == 0 { "th" } else { "td" };
                    out.push_str("<tr>");
                    for text in row { out.push_str(&format!("<{cell}>{}</{cell}>", rich(text, run, ledger))) }
                    out.push_str("</tr>");
                }
                out.push_str("</table></div>");
            }
            Block::Item { .. } => {}
        }
    }
    end_list(&mut list, out);
}

const STYLE: &str = "body{margin:0;background:#f7f5f0;color:#24221f;font:15px/1.7 -apple-system,BlinkMacSystemFont,'PingFang SC','Microsoft YaHei',sans-serif}main{max-width:760px;margin:0 auto;padding:48px 24px 80px}h1{font:600 28px/1.35 Georgia,'Songti SC',serif;margin:6px 0 12px}h2{font:600 20px/1.4 Georgia,'Songti SC',serif;margin:44px 0 12px;padding-top:12px;border-top:1px solid #d9d4ca}h3{font-size:16px;margin:26px 0 8px}h4{font-size:15px;margin:18px 0 4px}.kicker,.quiet{color:#77716a;font-size:13px}.by{font-size:14px}nav{display:flex;flex-wrap:wrap;gap:6px 14px;font-size:13px;margin:18px 0;padding:10px 0;border-top:1px solid #d9d4ca;border-bottom:1px solid #d9d4ca}a{color:#2f5d8a;text-decoration:none}a:hover{text-decoration:underline}a.mark{font-size:12px;color:#77716a}.card{border:1px solid #d9d4ca;border-radius:8px;padding:12px 14px;margin:12px 0;background:#fffdf8}.you{background:#eef3f8;border-color:#c9d8e6}.chip{display:inline-block;font-size:12px;padding:0 6px;border-radius:4px;background:#ece8df;color:#5b5650;margin-right:4px}.ok{background:#e3efe3;color:#2f6b35}.warn{background:#f5ead3;color:#8a5a12}table{border-collapse:collapse;font-size:13px}th,td{border:1px solid #d9d4ca;padding:4px 8px;vertical-align:top}.table{overflow-x:auto}blockquote{margin:8px 0;padding-left:12px;border-left:3px solid #d9d4ca;color:#5b5650}:target{outline:2px solid #2f5d8a;outline-offset:4px;border-radius:6px}footer{margin-top:56px;color:#77716a;font-size:12px}@media(prefers-color-scheme:dark){body{background:#1d1c1a;color:#e9e5de}.card{background:#26241f;border-color:#3a3732}.you{background:#22303c;border-color:#34495c}h2,nav{border-color:#3a3732}a{color:#8fb7dc}.chip{background:#34312c;color:#c9c3b8}}";

impl Roundtable {
    fn name_of(&self, id: usize, en: bool) -> String {
        if id == YOU { return w(en, "你", "You") }
        self.guest(id).map_or_else(|| "?".to_string(), |guest| guest.name.clone())
    }

    /// The whole table as a page of its own: the report (its marks leading down the page), the focuses, the guests,
    /// every round with every speech, the references and every citation with what looking it up found. `byline` is
    /// the report's, as the window writes it.
    pub fn html(&self, byline: &[String]) -> String {
        let en = self.plan.language == "en";
        let ledger = self.ledger();
        let mut out = format!("<!DOCTYPE html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>{STYLE}</style></head><body><main>", if en { "en" } else { "zh" }, escape(&self.title));
        let kind = if self.ranking() { w(en, "文献排名", "Paper ranking") } else { self.report.as_ref().map_or(w(en, "圆桌讨论记录", "Round table record"), |report| {
            let state = if report.confirmed { w(en, "已定稿", "final") } else { w(en, "草稿", "draft") };
            format!("{} · {} · {state}", w(en, "圆桌讨论", "Round table"), if en { if report.aim == super::Aim::Insight { "Insight report".to_string() } else { "Action report".to_string() } } else { report.aim.label().to_string() })
        }) };
        out.push_str(&format!("<header><p class=\"kicker\">{}</p><h1>{}</h1><p>{}{}</p>", escape(&kind), escape(&self.title), w(en, "问题：", "Question: "), escape(&self.plan.question)));
        if self.ranking() && self.report.is_none() {
            for (i, paper) in self.papers.iter().enumerate() { out.push_str(&format!("<p>M{} · {}</p>", i + 1, escape(&paper.name))) }
        }
        if !byline.is_empty() { out.push_str(&format!("<p class=\"by\">{}{}</p>", w(en, "联合署名：", "By: "), escape(&byline.join(if en { "; " } else { "、" })))) }
        out.push_str("</header><nav>");
        let mut nav = vec![];
        if self.report.is_some() { nav.push(("#report".to_string(), w(en, "报告", "Report"))) }
        if !ledger.is_empty() { nav.push(("#focuses".to_string(), w(en, "讨论焦点", "Focuses"))) }
        nav.push(("#guests".to_string(), w(en, "嘉宾", "Guests")));
        for round in &self.rounds { nav.push((format!("#round-{}", round.n), if en { format!("Round {}", round.n) } else { format!("第 {} 轮", round.n) })) }
        if !self.ranking() {
            nav.push(("#references".to_string(), w(en, "参考文献", "References")));
            nav.push(("#evidence".to_string(), w(en, "出处核实", "Sources checked")));
        }
        for (href, words) in nav { out.push_str(&format!("<a href=\"{href}\">{}</a>", escape(&words))) }
        out.push_str("</nav>");
        if let Some(report) = &self.report {
            out.push_str(&format!("<section id=\"report\"><h2>{}</h2>", escape(&w(en, "报告", "Report"))));
            blocks(&parse(&report.body), self, &ledger, &mut out);
            out.push_str("</section>");
        }
        if !ledger.is_empty() {
            out.push_str(&format!("<section id=\"focuses\"><h2>{}</h2>", w(en, "讨论焦点", "Focuses")));
            for crux in &ledger {
                let status = if en { format!("{:?}", crux.status) } else { crux.status.label().to_string() };
                out.push_str(&format!("<div class=\"card\" id=\"crux-{}\"><p><span class=\"chip\">{} {}</span><span class=\"chip\">{}</span></p><h4>{}</h4>", crux.letter.to_lowercase(), w(en, "焦点", "Focus"), crux.letter, escape(&status), escape(&crux.question)));
                if !crux.resolution.is_empty() { out.push_str(&format!("<p>{}{}</p>", w(en, "结论：", "Settled on: "), escape(&crux.resolution))) }
                if !crux.settle_by.is_empty() { out.push_str(&format!("<p class=\"quiet\">{}{}</p>", w(en, "关键验证方法：", "What would settle it: "), escape(&crux.settle_by))) }
                if let Some(axis) = &crux.axis { out.push_str(&format!("<p class=\"quiet\">← {} · {} →</p>", escape(&axis.left), escape(&axis.right))) }
                out.push_str("<ul>");
                for position in &crux.positions {
                    let at = position.at.map_or(String::new(), |at| format!(" ({at}/100)"));
                    let to = if position.guest == YOU { String::new() } else { format!(" <a class=\"mark\" href=\"#r{}-g{}\">→</a>", position.round, position.guest) };
                    out.push_str(&format!("<li>{} · {} · {}{at}{to}</li>", escape(&self.name_of(position.guest, en)), if en { format!("R{}", position.round) } else { format!("第 {} 轮", position.round) }, escape(&position.text)));
                }
                out.push_str("</ul></div>");
            }
            out.push_str("</section>");
        }
        out.push_str(&format!("<section id=\"guests\"><h2>{}</h2>", w(en, "嘉宾", "Guests")));
        for guest in self.seated().filter(|guest| !guest.name.is_empty()) {
            out.push_str(&format!("<div class=\"card\" id=\"guest-{}\"><h4>{}</h4><p class=\"quiet\">{}</p><p>{}</p>", guest.id, escape(&guest.name), escape(&guest.role), escape(&guest.stance)));
            for work in &guest.works { out.push_str(&format!("<p class=\"quiet\">{} {}</p>", checked_chip(work.checked, en), escape(&cite_words(work, &self.sources)))) }
            out.push_str("</div>");
        }
        out.push_str("</section>");
        for round in &self.rounds {
            out.push_str(&format!("<section id=\"round-{}\"><h2>{}</h2>", round.n, escape(&if en { format!("Round {}: {}", round.n, round.topic) } else { format!("第 {} 轮：{}", round.n, round.topic) })));
            if round.angle != Angle::Free { out.push_str(&format!("<p class=\"quiet\">{}{}</p>", w(en, "方式：", "Way of asking: "), escape(round.angle.label()))) }
            for words in &round.words { out.push_str(&format!("<div class=\"card you\"><strong>{}</strong>{}</div>", w(en, "你：", "You: "), escape(words))) }
            for guest in self.order(round.n) {
                let Some(speech) = round.speeches.iter().find(|speech| speech.guest == guest) else { continue };
                out.push_str(&format!("<article class=\"card\" id=\"r{}-g{}\"><h4>{}</h4><p class=\"quiet\">{}</p>", round.n, guest, escape(&self.name_of(guest, en)), escape(&speech.by)));
                blocks(&parse(&speech.text), self, &ledger, &mut out);
                for reply in &speech.replies { out.push_str(&format!("<p class=\"quiet\">{} 「{}」：{}</p>", escape(reply.kind.label()), escape(&reply.to), escape(&reply.point))) }
                if !speech.to_you.is_empty() { out.push_str(&format!("<p class=\"quiet\">{}{}</p>", w(en, "回应你：", "To you: "), escape(&speech.to_you))) }
                if !speech.shift.is_empty() && speech.stance == super::Stance::Shifts { out.push_str(&format!("<p class=\"quiet\">{}{}</p>", w(en, "改了什么：", "What moved: "), escape(&speech.shift))) }
                for cite in &speech.cites { out.push_str(&format!("<p class=\"quiet\">{} {}</p>", checked_chip(cite.checked, en), escape(&cite_words(cite, &self.sources)))) }
                out.push_str("</article>");
            }
            if let Some(digest) = &round.digest { out.push_str(&format!("<div class=\"card\"><strong>{}</strong>{}</div>", w(en, "主持人小结：", "The host: "), escape(&digest.summary))) }
            out.push_str("</section>");
        }
        if self.ranking() {
            out.push_str("</main></body></html>");
            return out;
        }
        out.push_str(&format!("<section id=\"references\"><h2>{}</h2><ol>", w(en, "参考文献", "References")));
        for (n, cite) in self.references().iter().enumerate() {
            let words = escape(&cite_words(cite, &self.sources));
            let words = match self.link_of(cite) { Some(link) => format!("<a href=\"{}\">{words}</a>", escape(&link)), None => words };
            out.push_str(&format!("<li id=\"ref-{}\">{words}</li>", n + 1));
        }
        out.push_str(&format!("</ol></section><section id=\"evidence\"><h2>{}</h2>", w(en, "出处核实", "Sources checked")));
        for evidence in self.evidence() {
            let by = evidence.said.iter().map(|(round, guest)| format!("<a href=\"#r{round}-g{guest}\">{}</a>", escape(&if en { format!("R{round} {}", self.name_of(*guest, en)) } else { format!("第 {round} 轮 · {}", self.name_of(*guest, en)) }))).collect::<Vec<_>>().join("，");
            out.push_str(&format!("<p>{} {} <span class=\"quiet\">{by}</span></p>", checked_chip(evidence.cite.checked, en), escape(&cite_words(&evidence.cite, &self.sources))));
        }
        out.push_str(&format!("</section><footer>{}</footer></main></body></html>", w(en, "由 Wisp Study 的圆桌讨论写出。嘉宾是模型扮演的观点，不是真实人物；结论请对照出处再用。", "Written by a round table of Wisp Study. The guests are views played by models, not real people; check the sources before relying on a conclusion.")));
        out
    }

    /// The report and the record as Markdown: the byline, the report, the focuses, the references, then every round.
    pub fn markdown(&self, byline: &[String]) -> String {
        if self.ranking() { return self.ranking_record() }
        let en = self.plan.language == "en";
        let mut out = format!("# {}\n\n{}{}\n", self.title, w(en, "问题：", "Question: "), self.plan.question);
        if !byline.is_empty() { out.push_str(&format!("\n{}{}\n", w(en, "联合署名：", "By: "), byline.join(if en { "; " } else { "、" }))) }
        if let Some(report) = &self.report {
            out.push_str(&format!("\n## {}\n\n{}\n", if en { if report.aim == super::Aim::Insight { "Insight report" } else { "Action report" } } else { report.aim.label() }, report.body.trim()));
        }
        let refs = self.references();
        if !refs.is_empty() {
            out.push_str(&format!("\n## {}\n\n", w(en, "参考文献", "References")));
            for (n, cite) in refs.iter().enumerate() { out.push_str(&format!("{}. {}\n", n + 1, cite_words(cite, &self.sources))) }
        }
        out.push_str(&format!("\n---\n\n{}", self.record().trim_start_matches(|c: char| c != '\n').trim_start()));
        out
    }
}

fn checked_chip(checked: Checked, en: bool) -> String {
    let class = match checked {
        Checked::Verified => "chip ok",
        Checked::Unverified => "chip warn",
        Checked::Unchecked => "chip",
    };
    let words = if en { match checked { Checked::Verified => "verified", Checked::Unverified => "unverified", Checked::Unchecked => "not checked" }.to_string() } else { checked.label().to_string() };
    format!("<span class=\"{class}\">{words}</span>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roundtable::{CruxPatch, Digest, Guest, Report, Round, Speech, Status};

    fn table() -> Roundtable {
        let guests = vec![Guest { id: 1, name: "数据较真派".into(), ..Default::default() }, Guest { id: 2, name: "临床一线派".into(), ..Default::default() }];
        let digest = Digest { cruxes: vec![CruxPatch { id: "cost".into(), question: "成本值不值？".into(), status: Status::Open, ..Default::default() }], ..Default::default() };
        let cited = |title: &str, checked: Checked| Cite { title: title.into(), checked, ..Default::default() };
        let rounds = vec![
            Round { n: 1, speeches: vec![Speech { guest: 1, text: "先看数据。".into(), cites: vec![cited("A study", Checked::Verified), cited("Ghost", Checked::Unverified)], ..Default::default() }, Speech { guest: 2, text: "病人等不起。".into(), cites: vec![cited("A Study", Checked::Verified)], ..Default::default() }], digest: Some(digest), ..Default::default() },
        ];
        Roundtable { title: "禁食之争".into(), guests, rounds, ..Default::default() }
    }

    #[test]
    fn the_report_is_read_as_points_with_what_each_rests_on() {
        let run = table();
        let ledger = run.ledger();
        let body = "## 总体判断\n\n收益被高估了 [R1·数据较真派] [1]  [R1·临床一线派]。但不是全无道理。\n\n## 核心分歧\n\n- 成本是焦点 A 的关键 [R1·临床一线派、R1·数据较真派] [1]\n- 方括号里是话 [见附录]\n\n| 维度 | 数据较真派 |\n|---|---|\n| 证据 | 强 |\n\n## 尚未展开的问题\n\n长期依从性还没人谈。";
        let sections = points(body, &run, &ledger);
        assert_eq!(sections.iter().map(|section| section.heading.as_str()).collect::<Vec<_>>(), vec!["总体判断", "核心分歧", "尚未展开的问题"]);
        assert_eq!(sections[0].points, vec![Point { text: "收益被高估了。".into(), refs: vec![Ref::Speech { round: 1, guest: 1 }, Ref::Work(1), Ref::Speech { round: 1, guest: 2 }] }], "the marks leave no spaces behind them");
        let cost = &sections[1].points[0];
        assert_eq!(cost.text, "成本是焦点 A 的关键");
        assert_eq!(cost.refs, vec![Ref::Speech { round: 1, guest: 2 }, Ref::Speech { round: 1, guest: 1 }, Ref::Work(1), Ref::Crux("cost".into())]);
        // A bracket of words stays words; a section with nothing marked has its first sentence.
        assert_eq!(sections[1].points[1], Point { text: "方括号里是话 [见附录]".into(), refs: vec![] });
        assert_eq!(sections[2].points[0].text, "长期依从性还没人谈。");
    }

    #[test]
    fn a_citation_is_listed_once_with_who_made_it_and_those_not_found_first() {
        let run = table();
        let evidence = run.evidence();
        assert_eq!(evidence.len(), 2);
        assert_eq!((evidence[0].cite.title.as_str(), evidence[0].cite.checked), ("Ghost", Checked::Unverified));
        assert_eq!(evidence[1].said, vec![(1, 1), (1, 2)]);
    }

    #[test]
    fn the_page_has_every_speech_focus_and_reference_its_marks_lead_to() {
        let mut run = table();
        run.report = Some(Report { body: "## 总体判断\n\n收益被高估了 [R1·数据较真派] [1]，见焦点 A。".into(), ..Default::default() });
        let page = run.html(&["数据较真派（m1）".into()]);
        for anchor in ["href=\"#r1-g1\"", "id=\"r1-g1\"", "id=\"r1-g2\"", "href=\"#ref-1\"", "id=\"crux-a\"", "id=\"ref-1\"", "已核实"] {
            assert!(page.contains(anchor), "{anchor}");
        }
        assert!(!page.contains("<script"));
        let text = run.markdown(&[]);
        assert!(text.starts_with("# 禁食之争") && text.contains("## 洞察报告") && text.contains("## 第 1 轮"));
    }
}
