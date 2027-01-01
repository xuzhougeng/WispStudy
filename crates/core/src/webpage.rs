//! A web address pasted for a paper: the page of an article at its
//! publisher, or the address of its PDF. What the page's scholarly meta
//! tags say (`citation_pdf_url`, `citation_doi`, …, the tags Google Scholar
//! reads and nearly every publisher writes), a DOI written into the address
//! itself, and the address of a file named relative to the page's. Nothing
//! here fetches; the tool that takes an address in (`import_url`) is handed
//! the network by its caller.

use crate::lookup::Identifier;
use crate::model::{Paper, normalize_doi, normalize_pmid, valid_doi};

/// What a page says of the article it shows, read off its meta tags. Empty where it says nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageMeta {
    /// The address of the article's PDF, made absolute against the page's.
    pub pdf_url: String,
    pub doi: String,
    pub pmid: String,
    /// An arXiv number (`citation_arxiv_id`), for a preprint without a DOI of its own on the page.
    pub arxiv: String,
    pub title: String,
    pub authors: Vec<String>,
    pub journal: String,
    pub year: Option<i32>,
}

impl PageMeta {
    /// The number to look the article up by: its DOI, its PMID, or the DOI arXiv gives each preprint.
    pub fn identifier(&self) -> Option<Identifier> {
        if !self.doi.is_empty() { return Some(Identifier::Doi(self.doi.clone())) }
        if !self.pmid.is_empty() { return Some(Identifier::Pmid(self.pmid.clone())) }
        (!self.arxiv.is_empty()).then(|| Identifier::Doi(format!("10.48550/arxiv.{}", self.arxiv.to_lowercase())))
    }

    /// The record the page alone makes, for when no database knows the number (an arXiv DOI is not at Crossref).
    pub fn paper(&self) -> Paper {
        let doi = match self.identifier() {
            Some(Identifier::Doi(doi)) => doi,
            _ => String::new(),
        };
        Paper { title: self.title.clone(), doi, pmid: self.pmid.clone(), authors: self.authors.join("; "), journal: self.journal.clone(), year: self.year, ..Default::default() }
    }
}

/// Whether a pasted word is a web address.
pub fn is_address(word: &str) -> bool {
    let lower = word.trim().to_ascii_lowercase();
    ["http://", "https://"].iter().any(|scheme| lower.strip_prefix(scheme).is_some_and(|rest| rest.split('/').next().is_some_and(|host| host.contains('.'))))
}

/// The host of an address: `www.nature.com`.
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// What a page's meta tags say. `base` is the page's own address, against which a relative PDF address is read.
pub fn meta(html: &str, base: &str) -> PageMeta {
    let mut found = PageMeta::default();
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("<meta") {
        let start = from + at + "<meta".len();
        let (attributes, end) = attributes(html, start);
        from = end.max(start);
        let key = attributes.iter().find(|(name, _)| name == "name" || name == "property").map(|(_, value)| value.trim().to_ascii_lowercase()).unwrap_or_default();
        let Some(content) = attributes.iter().find(|(name, _)| name == "content").map(|(_, value)| value.trim().to_string()) else { continue };
        if content.is_empty() { continue }
        match key.as_str() {
            "citation_pdf_url" | "bepress_citation_pdf_url" if found.pdf_url.is_empty() => found.pdf_url = resolve(base, &content),
            // `dc.identifier` holds an ISSN or an address as often as a DOI: only a DOI is taken.
            "citation_doi" | "bepress_citation_doi" | "dc.identifier" | "dc.identifier.doi" | "prism.doi" | "dc.relation.doi" if found.doi.is_empty() => {
                let doi = normalize_doi(&content);
                if doi.starts_with("10.") && valid_doi(&doi) { found.doi = doi }
            }
            "citation_pmid" if found.pmid.is_empty() => {
                let pmid = normalize_pmid(&content);
                if !pmid.is_empty() && pmid.len() <= 9 && pmid.bytes().all(|b| b.is_ascii_digit()) { found.pmid = pmid }
            }
            "citation_arxiv_id" if found.arxiv.is_empty() => found.arxiv = content,
            "citation_title" | "dc.title" if found.title.is_empty() => found.title = crate::model::strip_markup(&content),
            "citation_author" => found.authors.push(content),
            "citation_journal_title" | "citation_conference_title" if found.journal.is_empty() => found.journal = content,
            "citation_publication_date" | "citation_date" | "citation_online_date" | "dc.date" if found.year.is_none() => {
                found.year = content.split(|c: char| !c.is_ascii_digit()).find(|part| part.len() == 4).and_then(|year| year.parse().ok()).filter(|year| (1800..=2200).contains(year));
            }
            _ => {}
        }
    }
    found
}

/// The attributes of one tag, from just after its name to its `>`: names in lowercase, values with their entities
/// read. Either quote, or none; in any order. Also where the tag ends.
pub(crate) fn attributes(html: &str, start: usize) -> (Vec<(String, String)>, usize) {
    let bytes = html.as_bytes();
    let mut out = vec![];
    let mut at = start;
    loop {
        while at < bytes.len() && (bytes[at].is_ascii_whitespace() || bytes[at] == b'/') { at += 1 }
        if at >= bytes.len() { return (out, at) }
        if bytes[at] == b'>' { return (out, at + 1) }
        let name_start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() && !matches!(bytes[at], b'=' | b'>' | b'/') { at += 1 }
        let name = html[name_start..at].to_ascii_lowercase();
        while at < bytes.len() && bytes[at].is_ascii_whitespace() { at += 1 }
        if at >= bytes.len() || bytes[at] != b'=' {
            out.push((name, String::new()));
            continue;
        }
        at += 1;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() { at += 1 }
        let value = match bytes.get(at) {
            Some(&quote) if quote == b'"' || quote == b'\'' => {
                let value_start = at + 1;
                let end = html[value_start..].find(quote as char).map_or(bytes.len(), |n| value_start + n);
                at = (end + 1).min(bytes.len());
                &html[value_start..end]
            }
            _ => {
                let value_start = at;
                while at < bytes.len() && !bytes[at].is_ascii_whitespace() && bytes[at] != b'>' { at += 1 }
                &html[value_start..at]
            }
        };
        out.push((name, entities(value)));
    }
}

/// Text with its HTML entities read: `&amp;`, `&quot;`, `&#47;`, `&#x2F;` and the few others a meta tag carries.
fn entities(text: &str) -> String {
    if !text.contains('&') { return text.to_string() }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let read = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")).map(|hex| u32::from_str_radix(hex, 16)).or_else(|| name.strip_prefix('#').map(str::parse::<u32>)).and_then(Result::ok).and_then(char::from_u32),
        };
        match read {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// An address as a page names it, made absolute against the page's own: whole, from the host's root (`/content/…`),
/// without its scheme (`//host/…`) or beside the page (`file.pdf`, `../pdf/file.pdf`).
pub fn resolve(base: &str, href: &str) -> String {
    let href = href.trim();
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") { return href.to_string() }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    if let Some(other) = href.strip_prefix("//") { return format!("{scheme}://{other}") }
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if href.starts_with('/') { return format!("{scheme}://{host}{href}") }
    let path = rest[host.len()..].split(['?', '#']).next().unwrap_or("");
    let mut segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    // The page's own name goes; a path that ends in a slash names a folder.
    if !path.ends_with('/') { segments.pop(); }
    let (href_path, tail) = href.find(['?', '#']).map_or((href, ""), |at| href.split_at(at));
    for segment in href_path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            segment => segments.push(segment),
        }
    }
    let trailing = if href_path.ends_with('/') { "/" } else { "" };
    format!("{scheme}://{host}/{}{trailing}{tail}", segments.join("/"))
}

/// `%2F` and the like read back, for a DOI written into an address (and a file's name in a Markdown file's).
pub(crate) fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && let Some(byte) = text.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            out.push(byte);
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What a publisher puts after a DOI in an address to say which view of the article it is.
const VIEWS: [&str; 16] = ["/full", "/abstract", "/pdf", "/epdf", "/pdfdirect", "/fulltext", "/full-text", "/figures", "/references", "/metrics", "/html", "/meta", "/summary", "/citation", "/reader", "/supplementary"];

/// The DOI an address carries in its path or query (`/doi/10.1021/…`, `/articles/10.1186/…`, `?id=10.1371/…`),
/// without the view the publisher appends (`/full`, `.pdf`, a bioRxiv version `v2`). Only a part of the address
/// that begins with `10.`, a registrant number and a slash is taken: a version number or a date in a path is not one.
pub fn doi_in_address(url: &str) -> Option<String> {
    let decoded = percent_decoded(url.trim());
    let lower = decoded.to_lowercase();
    let after_scheme = lower.find("://").map_or(0, |at| at + 3);
    let path_start = lower[after_scheme..].find('/').map_or(lower.len(), |at| after_scheme + at);
    let mut from = path_start;
    while let Some(at) = lower[from..].find("10.") {
        let start = from + at;
        from = start + 3;
        if !matches!(lower.as_bytes()[start - 1], b'/' | b'=') { continue }
        let run = lower[start..].split(['?', '#', '&', ' ', '"', '\'', '<', '>']).next().unwrap_or("");
        let mut doi = run.trim_end_matches('/').to_string();
        loop {
            let before = doi.len();
            for view in VIEWS {
                if let Some(rest) = doi.strip_suffix(view) { doi = rest.trim_end_matches('/').to_string() }
            }
            for ending in [".pdf", ".full", ".html", ".abstract"] {
                if let Some(rest) = doi.strip_suffix(ending) { doi = rest.to_string() }
            }
            if doi.len() == before { break }
        }
        // bioRxiv and medRxiv write the version after the DOI: 10.1101/2020.01.01.123456v2.
        if doi.starts_with("10.1101/") && let Some(at) = doi.rfind('v').filter(|at| doi[at + 1..].bytes().all(|b| b.is_ascii_digit()) && *at + 1 < doi.len()) { doi.truncate(at) }
        if valid_doi(&doi) && doi.split_once('/').is_some_and(|(_, suffix)| suffix.len() >= 3) { return Some(doi) }
    }
    None
}

/// The name an address gives its file, for a paper nothing else names: `s41586-020-2649-2.pdf` → `s41586-020-2649-2`.
pub fn file_stem(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let last = percent_decoded(last);
    let stem = last.strip_suffix(".pdf").or_else(|| last.strip_suffix(".PDF")).unwrap_or(&last);
    if stem.is_empty() || stem.contains(':') { host(url).to_string() } else { stem.to_string() }
}

/// What a page that is not a paper's says, read as an article: a 公众号 article of 微信 by what 微信 writes in it,
/// any other page by its `og:` tags and its `<article>` (else `<main>`, else `<body>`). For a page a phone shares
/// that names no paper by its tags (`remote::add`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Article {
    pub title: String,
    /// The 公众号's name, or the site's.
    pub site: String,
    pub year: Option<i32>,
    /// The date it was published, `YYYY-MM-DD`, when the page says.
    pub date: String,
    /// The words of the article, a paragraph a line.
    pub text: String,
    /// The addresses its links go to, made absolute.
    pub links: Vec<String>,
    /// The page is a check or a sign-in, not the article (微信's 「环境异常」): worth trying again later.
    pub blocked: bool,
}

/// `html` read as an article (`Article`), `url` being where it came from.
pub fn article(html: &str, url: &str) -> Article {
    let lower = html.to_ascii_lowercase();
    let wechat = host(url).ends_with("mp.weixin.qq.com");
    let metas = meta_contents(html);
    let tagged = |keys: &[&str]| keys.iter().find_map(|key| metas.iter().find(|(name, _)| name == key).map(|(_, value)| value.clone())).unwrap_or_default();
    let mut found = Article { title: crate::model::strip_markup(&tagged(&["og:title", "twitter:title"])), ..Default::default() };
    if found.title.is_empty() { found.title = between(html, &lower, "<title", "</title>").map(|t| crate::model::strip_markup(t.split_once('>').map_or(t, |(_, t)| t))).unwrap_or_default() }
    let body = if wechat {
        found.site = script_string(html, "var nickname").or_else(|| element_text(html, &lower, "id=\"js_name\"")).unwrap_or_default();
        if let Some(seconds) = script_string(html, "var ct").and_then(|ct| ct.parse::<i64>().ok()) && let Some(at) = chrono::DateTime::from_timestamp(seconds, 0) {
            found.date = at.format("%Y-%m-%d").to_string();
        }
        lower.find("id=\"js_content\"").map(|at| {
            let start = html[at..].find('>').map_or(at, |end| at + end + 1);
            let end = ["<script", "id=\"js_tags\"", "class=\"rich_media_tool", "id=\"js_pc_qr_code\"", "class=\"rich_media_area_extra"].iter().filter_map(|mark| lower[start..].find(mark)).min().map_or(html.len(), |end| start + end);
            &html[start..end]
        })
    } else {
        found.site = tagged(&["og:site_name", "application-name"]);
        found.date = tagged(&["article:published_time", "og:published_time", "date", "pubdate"]).chars().take(10).collect();
        ["<article", "<main", "<body"].iter().find_map(|open| lower.find(open).map(|at| {
            let start = html[at..].find('>').map_or(at, |end| at + end + 1);
            let close = format!("</{}", &open[1..]);
            &html[start..lower[start..].find(&close).map_or(html.len(), |end| start + end)]
        }))
    };
    if found.site.is_empty() { found.site = host(url).trim_start_matches("www.").to_string() }
    found.year = found.date.get(..4).and_then(|year| year.parse().ok());
    if let Some(body) = body {
        found.text = text_of(body);
        found.links = links(body, url);
    }
    found.blocked = ["环境异常", "完成验证后即可继续访问", "该内容已被发布者删除", "此内容因违规无法查看"].iter().any(|said| html.contains(said)) || (wechat && found.text.trim().is_empty());
    found
}

/// The addresses the links of a page go to, made absolute.
pub fn links(html: &str, url: &str) -> Vec<String> {
    hrefs(html).into_iter().map(|href| resolve(url, &href)).filter(|link| is_address(link)).collect()
}

/// Every `<meta>` of a page as (its `name` or `property` in lowercase, its `content`).
fn meta_contents(html: &str) -> Vec<(String, String)> {
    let lower = html.to_ascii_lowercase();
    let mut out = vec![];
    let mut from = 0;
    while let Some(at) = lower[from..].find("<meta") {
        let start = from + at + "<meta".len();
        let (attributes, end) = attributes(html, start);
        from = end.max(start);
        let key = attributes.iter().find(|(name, _)| name == "name" || name == "property").map(|(_, value)| value.trim().to_ascii_lowercase()).unwrap_or_default();
        if let Some((_, content)) = attributes.iter().find(|(name, _)| name == "content") && !key.is_empty() { out.push((key, content.trim().to_string())) }
    }
    out
}

/// What lies between `open` and `close` (their first meeting, case aside).
fn between<'a>(html: &'a str, lower: &str, open: &str, close: &str) -> Option<&'a str> {
    let start = lower.find(open)? + open.len();
    let end = start + lower[start..].find(close)?;
    Some(&html[start..end])
}

/// The words of the element whose opening tag holds `mark` (`id="js_name"`), up to its first closing tag.
fn element_text(html: &str, lower: &str, mark: &str) -> Option<String> {
    let at = lower.find(mark)?;
    let start = at + html[at..].find('>')? + 1;
    let end = start + lower[start..].find("</")?;
    let text = entities(html[start..end].trim());
    (!text.is_empty()).then_some(text)
}

/// The string a page's script gives a name: `var nickname = htmlDecode("…")`, `var ct = "1700000000"`, `var ct = '…'`.
fn script_string(html: &str, name: &str) -> Option<String> {
    let at = html.find(name)? + name.len();
    let rest = html[at..].trim_start().strip_prefix('=')?;
    let line = rest.split(['\n', ';']).next()?;
    let quote = line.find(['"', '\''])?;
    let mark = line.as_bytes()[quote] as char;
    let inner = &line[quote + 1..];
    let value = &inner[..inner.find(mark)?];
    let value = entities(value.trim());
    (!value.is_empty()).then_some(value)
}

/// The elements whose content is none of a page's words: a program, a style sheet, what stands in where scripts do not run.
const UNREAD: [&str; 4] = ["script", "style", "noscript", "template"];

/// The text of a piece of HTML, a paragraph a line: tags dropped, the blocks they close made line ends, entities read.
/// What a script or a style sheet holds is left out, and a comment, as a browser leaves them out: to the tag that
/// closes each, or to the end where none does.
fn text_of(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut from = 0;
    while let Some(at) = html[from..].find('<').map(|at| from + at) {
        out.push_str(&html[from..at]);
        // A comment ends at its own mark, whatever stands in it.
        if html[at..].starts_with("<!--") { from = html[at..].find("-->").map_or(html.len(), |end| at + end + 3); continue }
        let Some(end) = html[at..].find('>').map(|end| at + end) else { from = html.len(); break };
        let closing = html[at + 1..].starts_with('/');
        let tag = lower[at + 1..end].trim_start_matches('/').split([' ', '\n', '\r', '\t', '/']).next().unwrap_or_default();
        if ["p", "br", "div", "section", "li", "h1", "h2", "h3", "h4", "h5", "h6", "tr", "blockquote"].contains(&tag) { out.push('\n') }
        from = end + 1;
        if !closing && UNREAD.contains(&tag) { from = lower[from..].find(&format!("</{tag}")).map_or(html.len(), |close| from + close) }
    }
    out.push_str(&html[from..]);
    let read = entities(&out);
    let mut lines: Vec<String> = vec![];
    for line in read.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")) {
        if !line.is_empty() { lines.push(line) }
    }
    lines.join("\n")
}

/// The `href`s of a piece of HTML, as written.
fn hrefs(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = vec![];
    let mut from = 0;
    while let Some(at) = lower[from..].find("<a") {
        let start = from + at + 2;
        let (attributes, end) = attributes(html, start);
        from = end.max(start);
        if let Some((_, href)) = attributes.iter().find(|(name, _)| name == "href") && !href.trim().is_empty() && !out.contains(&href.trim().to_string()) { out.push(href.trim().to_string()) }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_tags_either_way_round() {
        let page = r#"<html><head>
            <META NAME="citation_title" CONTENT="Root hairs &amp; soil">
            <meta content='10.1186/S12870-021-03000-1' name='citation_doi' />
            <meta name="citation_author" content="Zhu, Mo"><meta name="citation_author" content="Lee, An">
            <meta name="dc.identifier" content="ISSN 1471-2229">
            <meta name="citation_publication_date" content="2021/05/03">
            <meta name="citation_journal_title" content="BMC Plant Biology">
            <meta property="citation_pdf_url" content="https://bmcplantbiol.biomedcentral.com/counter/pdf/10.1186/s12870-021-03000-1?a=1&amp;b=2">
        </head><body><meta name="citation_pdf_url" content="/second.pdf"></body></html>"#;
        let found = meta(page, "https://bmcplantbiol.biomedcentral.com/articles/10.1186/s12870-021-03000-1");
        assert_eq!(found.title, "Root hairs & soil");
        assert_eq!(found.doi, "10.1186/s12870-021-03000-1");
        assert_eq!(found.authors, ["Zhu, Mo", "Lee, An"]);
        assert_eq!((found.year, found.journal.as_str()), (Some(2021), "BMC Plant Biology"));
        // The first PDF address counts, its entity read.
        assert_eq!(found.pdf_url, "https://bmcplantbiol.biomedcentral.com/counter/pdf/10.1186/s12870-021-03000-1?a=1&b=2");
        assert_eq!(found.identifier(), Some(Identifier::Doi("10.1186/s12870-021-03000-1".into())));
    }

    #[test]
    fn doi_from_dublin_core_and_prism() {
        assert_eq!(meta(r#"<meta name="DC.Identifier" content="doi:10.1093/nar/gkab123">"#, "https://a.org/x").doi, "10.1093/nar/gkab123");
        assert_eq!(meta(r#"<meta name="prism.doi" content="https://doi.org/10.1038/s41586-020-2649-2">"#, "https://a.org/x").doi, "10.1038/s41586-020-2649-2");
        assert_eq!(meta(r#"<meta name="citation_pmid" content="32939066">"#, "https://a.org/x").identifier(), Some(Identifier::Pmid("32939066".into())));
        // An arXiv abstract page names the preprint by its number.
        let arxiv = meta(r#"<meta name="citation_title" content="Attention Is All You Need" /><meta name="citation_arxiv_id" content="1706.03762" /><meta name="citation_pdf_url" content="https://arxiv.org/pdf/1706.03762" />"#, "https://arxiv.org/abs/1706.03762");
        assert_eq!(arxiv.identifier(), Some(Identifier::Doi("10.48550/arxiv.1706.03762".into())));
        assert_eq!(arxiv.paper().title, "Attention Is All You Need");
        assert_eq!(meta("<html><title>Sign in</title></html>", "https://a.org/x"), PageMeta::default());
    }

    #[test]
    fn relative_addresses() {
        let page = "https://www.example.org/journal/article/view/12?lang=en";
        assert_eq!(resolve(page, "/download/12.pdf"), "https://www.example.org/download/12.pdf");
        assert_eq!(resolve(page, "12/file.pdf"), "https://www.example.org/journal/article/view/12/file.pdf");
        assert_eq!(resolve(page, "../../pdf/12.pdf?x=1"), "https://www.example.org/journal/pdf/12.pdf?x=1");
        assert_eq!(resolve(page, "//cdn.example.org/12.pdf"), "https://cdn.example.org/12.pdf");
        assert_eq!(resolve(page, "http://other.org/a.pdf"), "http://other.org/a.pdf");
        assert_eq!(meta(r#"<meta name="citation_pdf_url" content="/content/pdf/a.pdf">"#, "https://link.springer.com/article/10.1007/a").pdf_url, "https://link.springer.com/content/pdf/a.pdf");
    }

    #[test]
    fn doi_written_in_the_address() {
        for (url, doi) in [
            ("https://pubs.acs.org/doi/10.1021/acs.jmedchem.0c00001", "10.1021/acs.jmedchem.0c00001"),
            ("https://onlinelibrary.wiley.com/doi/full/10.1002/pld3.123", "10.1002/pld3.123"),
            ("https://onlinelibrary.wiley.com/doi/epdf/10.1111/tpj.15000?af=R", "10.1111/tpj.15000"),
            ("https://bmcbioinformatics.biomedcentral.com/articles/10.1186/s12859-019-3000-0", "10.1186/s12859-019-3000-0"),
            ("https://www.frontiersin.org/articles/10.3389/fpls.2020.00001/full", "10.3389/fpls.2020.00001"),
            ("https://link.springer.com/content/pdf/10.1007/s00425-020-03400-1.pdf", "10.1007/s00425-020-03400-1"),
            ("https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0230000", "10.1371/journal.pone.0230000"),
            ("https://www.biorxiv.org/content/10.1101/2020.01.01.123456v2.full.pdf", "10.1101/2020.01.01.123456"),
            ("https://academic.oup.com/nar/article/49/D1/D1/6000000?doi=10.1093%2Fnar%2Fgkaa1000", "10.1093/nar/gkaa1000"),
        ] {
            assert_eq!(doi_in_address(url).as_deref(), Some(doi), "{url}");
        }
        // Numbers that only look like the start of one.
        for url in ["https://www.nature.com/articles/s41586-020-2649-2", "https://10.1.2.3/doi/abc", "https://example.org/v/10.5/abc", "https://www.sciencedirect.com/science/article/pii/S0092867420300001", "https://example.org/files/10.12345/"] {
            assert_eq!(doi_in_address(url), None, "{url}");
        }
    }

    #[test]
    fn addresses_and_names() {
        assert!(is_address("https://www.nature.com/articles/s41586-020-2649-2"));
        assert!(is_address("HTTP://arxiv.org/abs/1706.03762"));
        assert!(!is_address("10.1038/s41586-020-2649-2"));
        assert!(!is_address("https://localhost"));
        assert_eq!(host("https://www.nature.com/articles/x.pdf"), "www.nature.com");
        assert_eq!(file_stem("https://www.nature.com/articles/s41586-020-2649-2.pdf?download=1"), "s41586-020-2649-2");
        assert_eq!(file_stem("https://arxiv.org/pdf/1706.03762"), "1706.03762");
        assert_eq!(file_stem("https://example.org/"), "example.org");
    }

    #[test]
    fn a_wechat_article_is_read_by_what_wechat_writes() {
        let page = r#"<html><head><meta property="og:title" content="Nature：根毛怎样感知水 &amp; 土壤" /><meta property="og:site_name" content="微信公众平台" />
            <script>var nickname = htmlDecode("植物科学前沿"); var ct = "1733788800";</script></head><body>
            <a id="js_name"> 植物科学前沿 </a>
            <div class="rich_media_content" id="js_content" style="visibility: hidden;"><section><p>今天介绍一篇论文。</p><p>原文链接：https://doi.org/10.1038/s41586-020-2649-2</p>
            <p>另见 <a href="https://pubmed.ncbi.nlm.nih.gov/32939066/">PubMed</a></p></section></div>
            <script>var x = 1;</script><div class="rich_media_tool">阅读 1000</div></body></html>"#;
        let read = article(page, "https://mp.weixin.qq.com/s/AbCdEf");
        assert_eq!(read.title, "Nature：根毛怎样感知水 & 土壤");
        assert_eq!(read.site, "植物科学前沿");
        assert_eq!((read.date.as_str(), read.year), ("2024-12-10", Some(2024)));
        assert_eq!(read.text, "今天介绍一篇论文。\n原文链接：https://doi.org/10.1038/s41586-020-2649-2\n另见 PubMed");
        assert_eq!(read.links, vec!["https://pubmed.ncbi.nlm.nih.gov/32939066/".to_string()]);
        assert!(!read.blocked);
        // A check in place of the article: worth trying later, not an article.
        let check = article("<html><body><p>环境异常</p><p>完成验证后即可继续访问</p></body></html>", "https://mp.weixin.qq.com/s/AbCdEf");
        assert!(check.blocked);
    }

    #[test]
    fn another_page_is_read_by_its_tags_and_its_article() {
        let page = r#"<html><head><title>Ignored</title><meta property="og:title" content="A blog post"><meta property="og:site_name" content="Lab Notes"><meta property="article:published_time" content="2023-05-06T10:00:00Z"></head>
            <body><nav>menu</nav><article><h1>A blog post</h1><p>See <a href="/papers/x.pdf">the paper</a>.</p></article></body></html>"#;
        let read = article(page, "https://lab.example.org/post/1");
        assert_eq!((read.title.as_str(), read.site.as_str(), read.date.as_str()), ("A blog post", "Lab Notes", "2023-05-06"));
        assert_eq!(read.text, "A blog post\nSee the paper.");
        assert_eq!(read.links, vec!["https://lab.example.org/papers/x.pdf".to_string()]);
        // No tags: the title, the host and the body.
        let bare = article("<html><head><title>Plain</title></head><body><p>Words.</p></body></html>", "https://www.example.com/a");
        assert_eq!((bare.title.as_str(), bare.site.as_str(), bare.text.as_str()), ("Plain", "example.com", "Words."));
    }

    #[test]
    fn what_a_page_runs_and_is_styled_by_is_none_of_its_text() {
        let page = r#"<html><body><article><h1>Roots</h1>
            <script type="text/javascript">if (a < b) { track("<p>not a paragraph</p>") }</script>
            <STYLE>p > a { color: red }</STYLE><p>They grow <!-- a note > with a mark --> toward water.</p>
            <noscript><p>Please turn JavaScript on.</p></noscript><template><p>a row to be</p></template>
            <p>A &lt;script&gt; is named here.</p><script>window.data = {"text": "never closed"}</article></body></html>"#;
        assert_eq!(article(page, "https://lab.example.org/post/2").text, "Roots\nThey grow toward water.\nA <script> is named here.");
        // A tag that only begins like one of those is read as any other.
        assert_eq!(text_of("<scripted>kept</scripted><p>and <styles>this</styles></p>"), "kept\nand this");
    }
}
