//! A paper's notes and the chosen questions with their answers as a page (`webshare`). What an answer cites
//! (`[P3 p.5 "…"]`) is a link that opens the PDF at the sentence; the labels, which mean nothing outside the
//! conversation, are written as `Zhang et al., 2024 · p.5`, and at the end every paper stands with the sentences
//! quoted from it, said to be found on the page or not.

use super::html::Html;
use super::{Found, PANEL_SCRIPT, PANEL_STYLE, Spots, Which, escape, link, panel};
use crate::libraries::LibraryInfo;
use crate::notes::{Attachment, Selection, asked};
use crate::store::Store;
use crate::{ai, mention};
use anyhow::{Result, bail};
use serde_json::Value;
use std::path::Path;

const STYLE: &str = ":root{--paper:#fbfaf7;--ink:#24221f;--soft:#706a62;--line:#ddd8ce;--accent:#2f5d8a;--mark:#fff0b8;--card:#fff;--sans:-apple-system,BlinkMacSystemFont,'Segoe UI','PingFang SC','Microsoft YaHei',sans-serif;color-scheme:light}\
*{box-sizing:border-box}body{margin:0;background:var(--paper);color:var(--ink);font:16px/1.75 var(--sans)}body.beside{padding-right:var(--pdf,54vw)}main{max-width:780px;margin:0 auto;padding:48px 28px 96px;overflow-wrap:break-word}\
h1{font-size:28px;line-height:1.35;margin:0 0 12px}h2{font-size:21px;line-height:1.45;margin:48px 0 14px;padding-top:18px;border-top:1px solid var(--line)}h3{font-size:17px;margin:28px 0 8px}h4,h5,h6{font-size:16px;margin:22px 0 6px}\
.soft{color:var(--soft);font-size:14px}nav{margin:24px 0;font-size:14px}nav ol{margin:0;padding-left:22px}a{color:var(--accent);text-decoration:none}a:hover{text-decoration:underline}\
a.cite{font-size:.85em;white-space:nowrap;padding:1px 5px;margin:0 1px;border-radius:4px;background:color-mix(in srgb,var(--accent) 9%,transparent)}span.cite{font-size:.85em;color:var(--soft)}\
.asked{white-space:pre-wrap;color:var(--soft);border-left:3px solid var(--line);padding-left:14px}blockquote{margin:14px 0;padding-left:14px;border-left:3px solid var(--line);color:var(--soft)}\
pre{overflow-x:auto;background:var(--card);border:1px solid var(--line);border-radius:6px;padding:12px;font-size:14px;line-height:1.55}code{font-family:ui-monospace,Menlo,Consolas,monospace;font-size:.92em}\
.table{overflow-x:auto;margin:16px 0}table{border-collapse:collapse;font-size:15px}td,th{border:1px solid var(--line);padding:6px 10px;text-align:left;vertical-align:top}th{background:var(--card)}\
img{max-width:100%;height:auto}math[display=block]{margin:14px 0;overflow-x:auto;overflow-y:hidden}ol.refs{padding-left:26px}ol.refs>li{margin:0 0 22px}ol.refs ul{list-style:none;margin:8px 0 0;padding:0}ol.refs ul li{margin:8px 0;padding-left:12px;border-left:3px solid var(--mark)}\
ol.refs ul li.missing{border-color:var(--line)}footer{margin-top:56px;padding-top:14px;border-top:1px solid var(--line);color:var(--soft);font-size:13px}@media print{body{padding:0!important}}";

struct Writer<'s, 'a> {
    spots: &'s mut Spots<'a>,
    html: Html,
    en: bool,
}

impl Writer<'_, '_> {
    /// `text` with what it cites taken out, each citation a link.
    fn cited(&mut self, text: &str, sources: &[ai::Source]) -> String {
        let (mut out, mut at) = (String::with_capacity(text.len()), 0);
        for (range, cited) in ai::citation_spans(text) {
            let known: Option<Vec<(&ai::Citation, &ai::Source)>> = cited.iter().map(|citation| Some((citation, sources.iter().find(|source| source.label == citation.label)?))).collect();
            let Some(known) = known else { continue };
            out.push_str(&text[at..range.start]);
            at = range.end;
            let mut links = vec![];
            for (citation, source) in known {
                let paper = self.spots.paper(&source.library, &source.paper_id, &source.title);
                let which = citation.file.map_or(Which::Main, Which::Attachment);
                let spot = (citation.page.is_some() || !citation.quote.is_empty()).then(|| self.spots.spot(paper, which, citation.page.unwrap_or(0), &citation.quote));
                let words = place(&self.spots.cited[paper].short(), citation.file, spot.map_or(0, |spot| self.spots.cited[paper].spots[spot].page));
                let href = match spot { Some(spot) => self.spots.href(paper, spot), None => self.spots.main(paper) };
                links.push(match href {
                    Some(href) => link(&href, &escape(&words), "cite", &words, &citation.quote),
                    None => format!("<a class=\"cite\" href=\"#paper-{}\" title=\"{}\">{}</a>", paper + 1, escape(&citation.quote), escape(&words)),
                });
            }
            let held = self.html.hold(links.join(" "));
            out.push_str(&held);
        }
        out.push_str(&text[at..]);
        out
    }

    /// Markdown as HTML, what it cites as links.
    fn markdown(&mut self, text: &str, sources: &[ai::Source]) -> String {
        let text = self.cited(&mention::readable(text), sources);
        self.html.markdown(&text)
    }

    fn pictures(&self, names: &[String], attachments: &[Attachment]) -> String {
        names.iter().filter_map(|name| attachments.iter().find(|a| a.name == *name)).map(|a| format!("<p><img alt=\"\" src=\"data:{};base64,{}\"></p>", a.media_type, ai::base64(&a.bytes))).collect()
    }

    /// The papers and what was quoted from each.
    fn references(&self) -> String {
        let en = self.en;
        let mut out = String::from("<ol class=\"refs\">");
        for (n, cited) in self.spots.cited.iter().enumerate() {
            let about = cited.paper.as_ref().map_or(cited.title.clone(), crate::cite::reference);
            let mut line = escape(&about);
            // The address at the end of an entry is one.
            if let Some(at) = about.rfind("http").filter(|at| !about[*at..].contains(' ')) { line = format!("{}<a href=\"{1}\" target=\"_blank\" rel=\"noopener\">{1}</a>", escape(&about[..at]), escape(&about[at..])) }
            out.push_str(&format!("<li id=\"paper-{}\">{line}", n + 1));
            match self.spots.main(n) {
                Some(href) => out.push_str(&format!(" {}", link(&href, "PDF", "cite", &cited.short(), ""))),
                None => out.push_str(&format!(" <span class=\"soft\">{}</span>", if en { "(no PDF with this page)" } else { "（没有附 PDF）" })),
            }
            let quoted: Vec<_> = cited.spots.iter().enumerate().filter(|(_, spot)| !spot.quote.is_empty()).collect();
            if !quoted.is_empty() {
                out.push_str("<ul>");
                for (s, spot) in quoted {
                    let words = if spot.page > 0 { format!("p.{}", spot.page) } else { "PDF".into() };
                    let to = self.spots.href(n, s).map(|href| link(&href, &words, "cite", &place(&cited.short(), None, spot.page), "")).unwrap_or_default();
                    let missing = spot.found == Found::Missing;
                    let said = match (missing, en) {
                        (false, _) => "",
                        (_, true) => " <span class=\"soft\">Not found word for word in the PDF, so it is not highlighted: please check.</span>",
                        _ => " <span class=\"soft\">在 PDF 里没有逐字找到这句，所以没有标出，请自行核对。</span>",
                    };
                    out.push_str(&format!("<li{}>{} {to}{said}</li>", if missing { " class=\"missing\"" } else { "" }, escape(&spot.quote)));
                }
                out.push_str("</ul>");
            }
            out.push_str("</li>");
        }
        out.push_str("</ol>");
        out
    }
}

/// `Zhang et al., 2024 S2 · p.5`.
fn place(short: &str, file: Option<usize>, page: usize) -> String {
    format!("{short}{}{}", file.map(|n| format!(" S{n}")).unwrap_or_default(), if page > 0 { format!(" · p.{page}") } else { String::new() })
}

/// A question as a heading: the person's words on one line, without the passages it begins with and what it cites.
fn heading(text: &str, en: bool) -> String {
    let text = mention::readable(crate::quoting::words(text));
    let (mut words, mut at) = (String::new(), 0);
    for (range, _) in ai::citation_spans(&text) {
        words.push_str(&text[at..range.start]);
        at = range.end;
    }
    words.push_str(&text[at..]);
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.chars().count() {
        0 => if en { "A question on a passage or a picture".into() } else { "针对原文或图片的提问".into() },
        1..=80 => words,
        _ => format!("{}…", words.chars().take(80).collect::<String>()),
    }
}

/// Write the chosen notes and questions as a folder at `folder`. What came of it, as `Spots::write` says it.
pub fn export(store: &Store, info: &LibraryInfo, selection: &Selection, title: &str, folder: &Path, en: bool) -> Result<Value> {
    let title = title.trim();
    if title.is_empty() { bail!("请输入笔记标题。") }
    let w = |zh: &'static str, english: &'static str| if en { english } else { zh };
    let paper = if selection.paper_id.is_empty() { None } else { Some(store.get_paper(&selection.paper_id)?) };
    let mut spots = Spots::new(store, info);
    // The paper it is about goes along though nothing cites it.
    let about = paper.as_ref().map(|paper| spots.paper("", &paper.id, &paper.title));
    let mut writer = Writer { spots: &mut spots, html: Html::default(), en };
    let (mut body, mut contents) = (String::new(), vec![]);
    if let Some(paper) = paper.as_ref().filter(|paper| selection.include_notes.unwrap_or(true) && !paper.notes.trim().is_empty()) {
        body.push_str(&format!("<section id=\"notes\"><h2>{}</h2>{}</section>", w("笔记", "Notes"), writer.markdown(paper.notes.trim(), &[])));
        contents.push(("notes".to_string(), w("笔记", "Notes").to_string()));
    }
    let mut pictures = vec![];
    let mut questions = vec![];
    asked(store, selection, &mut pictures, |conversation, asked| { questions.push((conversation.transcript.sources.clone(), asked)); Ok(()) })?;
    for (n, (sources, asked)) in questions.iter().enumerate() {
        let (id, words) = (format!("q{}", n + 1), heading(&asked.text, en));
        body.push_str(&format!("<section id=\"{id}\"><h2>{}</h2>", escape(&words)));
        if asked.text.split_whitespace().collect::<Vec<_>>().join(" ") != words && !asked.text.trim().is_empty() {
            // As it was typed: a question is no Markdown.
            let said = writer.cited(&mention::readable(asked.text.trim()), sources);
            body.push_str(&format!("<div class=\"asked\">{}</div>", writer.html.words(&said).replace("<br>", "\n")));
        }
        body.push_str(&writer.pictures(&asked.images, &pictures));
        for answer in &asked.answers { body.push_str(&writer.markdown(answer, sources)) }
        body.push_str("</section>");
        contents.push((id, words));
    }
    if contents.is_empty() { bail!("没有要保存的笔记或问答，请先填写笔记或选择对话。") }
    let mut out = format!("<!DOCTYPE html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{1}</title><style>{STYLE}{PANEL_STYLE}</style></head><body><main><header><h1>{1}</h1>", if en { "en" } else { "zh" }, escape(title));
    if let Some(about) = about {
        let cited = &writer.spots.cited[about];
        let to = writer.spots.main(about).map(|href| link(&href, w("打开 PDF", "Open the PDF"), "cite", &cited.short(), "")).unwrap_or_default();
        out.push_str(&format!("<p class=\"soft\">{} {to}</p>", escape(&paper.as_ref().map(crate::cite::reference).unwrap_or_default())));
    }
    out.push_str("</header>");
    if contents.len() > 1 {
        out.push_str("<nav><ol>");
        for (id, words) in &contents { out.push_str(&format!("<li><a href=\"#{id}\">{}</a></li>", escape(words))) }
        out.push_str("</ol></nav>");
    }
    out.push_str(&body);
    if !writer.spots.cited.is_empty() { out.push_str(&format!("<section id=\"papers\"><h2>{}</h2>{}</section>", w("文献和引用的原文", "Papers and the passages quoted"), writer.references())) }
    let day: String = crate::time::now_iso().chars().take(10).collect();
    let foot = match (questions.is_empty(), en) {
        (true, true) => format!("Exported from Wisp Study, {day}."),
        (true, _) => format!("由 Wisp Study 导出，{day}。"),
        (_, true) => format!("Exported from Wisp Study, {day}. The answers were written by a model: check them against the papers."),
        _ => format!("由 Wisp Study 导出，{day}。回答由模型写成，请点出处对照原文核对。"),
    };
    out.push_str(&format!("<footer>{foot}</footer></main>{}<script>{PANEL_SCRIPT}</script></body></html>", panel(en)));
    spots.write(folder, &out)
}
