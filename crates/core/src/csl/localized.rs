//! Zotero's multilingual bibliography extension has one default layout and
//! additional layouts selected by the language of the cited work.

use super::{citationberg, mend};
use anyhow::{Result, anyhow, bail};
use citationberg::{Layout, LocaleCode, Style};

pub(super) struct LocalizedLayout {
    languages: Vec<String>,
    terms: LocaleCode,
    layout: Layout,
}

pub(super) fn read(xml: &str) -> Result<(Style, Vec<LocalizedLayout>)> {
    let error = match Style::from_xml(xml) {
        Ok(style) => return Ok((style, vec![])),
        Err(err) => anyhow!("这不是能读的 CSL 样式文件：{err} ({})", err.source),
    };
    let Ok(doc) = roxmltree::Document::parse(xml) else { return Err(error) };
    let root = doc.root_element();
    let ns = root.tag_name().namespace();
    let named = |node: roxmltree::Node<'_, '_>, name: &str| node.has_tag_name(name) && node.tag_name().namespace() == ns;
    let Some(bib) = root.children().find(|node| named(*node, "bibliography")) else { return Err(error) };
    let layouts: Vec<_> = bib.children().filter(|node| named(*node, "layout")).collect();
    if layouts.len() < 2 || layouts.iter().filter(|node| !node.has_attribute("locale")).count() != 1 {
        return Err(error);
    }

    // Only the in-memory copy sent to citationberg needs a single layout.
    let mut standard = String::with_capacity(xml.len());
    let mut start = 0;
    let mut localized = Vec::new();
    for node in layouts {
        let Some(locale) = node.attribute("locale") else { continue };
        let languages: Vec<String> = locale.split_whitespace().map(str::to_owned).collect();
        let Some(first) = languages.first() else { bail!("CSL 参考文献布局的 locale 不能为空") };
        // In a layout covering several languages the first supplies its terms.
        let mut terms = LocaleCode(first.clone());
        if !first.contains('-') { terms = terms.fallback().unwrap_or(terms) }
        let range = node.range();
        let mut layout: Layout = quick_xml::de::from_str(&xml[range.clone()])
            .map_err(|err| anyhow!("CSL 参考文献布局（{locale}）读不了：{err}"))?;
        mend(&mut layout.elements);
        localized.push(LocalizedLayout { languages, terms, layout });
        standard.push_str(&xml[start..range.start]);
        start = range.end;
    }
    standard.push_str(&xml[start..]);
    let style = Style::from_xml(&standard).map_err(|err| anyhow!("这不是能读的 CSL 样式文件：{err} ({})", err.source))?;
    Ok((style, localized))
}

pub(super) fn select<'a>(layouts: &'a [LocalizedLayout], language: &str) -> Option<(&'a Layout, &'a LocaleCode)> {
    let base = language.split('-').next()?;
    let matching = |code: &str| layouts.iter().find(|layout| layout.languages.iter().any(|lang| lang.eq_ignore_ascii_case(code)));
    let layout = matching(language).or_else(|| matching(base))?;
    Some((&layout.layout, &layout.terms))
}

/// Library papers have no CSL language field. Use the title's script for the
/// common Chinese/English styles; a supplied record language takes precedence.
pub(super) fn title_language(title: &str) -> &'static str {
    if title.chars().any(|c| ('\u{3041}'..='\u{30ff}').contains(&c)) { return "ja" }
    if title.chars().any(|c| ('\u{ac00}'..='\u{d7af}').contains(&c)) { return "ko" }
    if title.chars().any(crate::structure::is_cjk) { return "zh" }
    if title.chars().any(|c| c.is_ascii_alphabetic()) { return "en" }
    ""
}
