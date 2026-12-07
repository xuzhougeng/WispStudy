//! Zotero's multilingual styles (CSL-M): a `<citation>` or a `<bibliography>`
//! with a default layout and others named by the languages they are for
//! (`<layout locale="en">`), the language of the cited work choosing.

use super::{citationberg, mend};
use anyhow::{Result, anyhow, bail};
use citationberg::{Layout, LocaleCode, Style};
use hayagriva::EntryLayouts;

/// A layout of a multilingual style other than its default one: the languages
/// it is for, and the locale of its terms.
struct LocalizedLayout {
    languages: Vec<String>,
    terms: LocaleCode,
    layout: Layout,
}

/// The layouts a multilingual style has beside its default ones, in its
/// citation and in its bibliography. Empty for every other style.
#[derive(Default)]
pub(super) struct Localized {
    citation: Vec<LocalizedLayout>,
    bibliography: Vec<LocalizedLayout>,
}

impl Localized {
    pub(super) fn is_empty(&self) -> bool {
        self.citation.is_empty() && self.bibliography.is_empty()
    }

    /// The layouts for a work in `language` (a tag, as `language_tag` gives it), where the style has them.
    pub(super) fn of(&self, language: &str) -> EntryLayouts<'_> {
        EntryLayouts { citation: select(&self.citation, language), bibliography: select(&self.bibliography, language) }
    }
}

/// A style's file as citationberg reads it, with the layouts for languages
/// taken out first: citationberg reads one layout to a citation and one to a
/// bibliography. A style that has none is read as it is.
///
/// A file citationberg does not read as it is written is read as it is said
/// in standard CSL (`standard::said`: Zotero's extensions, the slips its
/// processor passes over), and what is still not read is the error.
pub(super) fn read(xml: &str) -> Result<(Style, Localized)> {
    let strict = |xml: &str| Style::from_xml(xml).map_err(|err| anyhow!("这不是能读的 CSL 样式文件：{err} ({})", err.source));
    if let Ok(style) = strict(xml) { return Ok((style, Localized::default())) }
    let said = super::standard::said(xml);
    let xml = said.as_deref().unwrap_or(xml);
    let error = match strict(xml) {
        Ok(style) => return Ok((style, Localized::default())),
        Err(error) => error,
    };
    let Ok(doc) = roxmltree::Document::parse(xml) else { return Err(error) };
    let root = doc.root_element();
    let (citation, bibliography) = (layouts(root, "citation"), layouts(root, "bibliography"));
    // A part with several layouts has one for every language the others do not name.
    let several = |layouts: &[roxmltree::Node<'_, '_>]| layouts.len() > 1;
    if !several(&citation) && !several(&bibliography) { return Err(error) }
    if [&citation, &bibliography].into_iter().any(|layouts| several(layouts) && layouts.iter().filter(|node| !node.has_attribute("locale")).count() != 1) {
        return Err(error);
    }

    let mut localized = Localized::default();
    let mut taken = Vec::new();
    for (layouts, into, part) in [(&citation, &mut localized.citation, "引文"), (&bibliography, &mut localized.bibliography, "参考文献")] {
        if !several(layouts) { continue }
        for node in layouts {
            let Some(locale) = node.attribute("locale") else { continue };
            let languages: Vec<String> = locale.split_whitespace().map(str::to_owned).collect();
            let Some(first) = languages.first() else { bail!("CSL {part}布局的 locale 不能为空") };
            // In a layout covering several languages the first supplies its terms.
            let mut terms = LocaleCode(first.clone());
            if !first.contains('-') { terms = terms.fallback().unwrap_or(terms) }
            let range = node.range();
            let mut layout: Layout = quick_xml::de::from_str(&xml[range.clone()]).map_err(|err| anyhow!("CSL {part}布局（{locale}）读不了：{err}"))?;
            mend(&mut layout.elements);
            into.push(LocalizedLayout { languages, terms, layout });
            taken.push(range);
        }
    }

    // Only the copy citationberg reads goes without them: the file is kept as it was written.
    taken.sort_by_key(|range| range.start);
    let mut standard = String::with_capacity(xml.len());
    let mut start = 0;
    for range in taken {
        standard.push_str(&xml[start..range.start]);
        start = range.end;
    }
    standard.push_str(&xml[start..]);
    let style = strict(&standard)?;
    Ok((style, localized))
}

/// The `<layout>`s of the style's `<citation>` or `<bibliography>`.
fn layouts<'a, 'input>(root: roxmltree::Node<'a, 'input>, part: &str) -> Vec<roxmltree::Node<'a, 'input>> {
    let ns = root.tag_name().namespace();
    let named = |node: &roxmltree::Node<'_, '_>, name: &str| node.has_tag_name(name) && node.tag_name().namespace() == ns;
    root.children().find(|node| named(node, part)).map(|part| part.children().filter(|node| named(node, "layout")).collect()).unwrap_or_default()
}

/// The layout for a work in `language`: the one that names it, else one that
/// names a form of the same language (`en` for `en-GB`, `en-US` for `en`).
fn select<'a>(layouts: &'a [LocalizedLayout], language: &str) -> Option<(&'a Layout, &'a LocaleCode)> {
    if language.is_empty() { return None }
    let base = |tag: &str| tag.split('-').next().unwrap_or_default().to_ascii_lowercase();
    let naming = |same: &dyn Fn(&str) -> bool| layouts.iter().find(|layout| layout.languages.iter().any(|lang| same(lang)));
    let layout = naming(&|lang| lang.eq_ignore_ascii_case(language)).or_else(|| naming(&|lang| base(lang) == base(language)))?;
    Some((&layout.layout, &layout.terms))
}

/// A work's language as a record says it, as a tag (`en`, `zh-CN`). Zotero's
/// Language field is written by hand as often as not: `English`, `eng`,
/// `en_US`, `中文`. None where it names no language known here, and the
/// title is asked instead (`title_language`).
pub(super) fn language_tag(said: &str) -> Option<String> {
    let said = said.split([';', ',', '/']).next().unwrap_or_default().trim().replace('_', "-").to_lowercase();
    let (base, rest) = said.split_once('-').map_or((said.as_str(), None), |(base, rest)| (base, Some(rest)));
    let base = match base {
        "en" | "eng" | "english" | "英语" | "英文" => "en",
        "zh" | "chi" | "zho" | "chinese" | "中文" | "汉语" | "漢語" | "简体中文" | "繁体中文" | "繁體中文" => "zh",
        "ja" | "jpn" | "japanese" | "日本語" | "日语" | "日文" => "ja",
        "ko" | "kor" | "korean" | "한국어" | "韩语" | "韩文" => "ko",
        "de" | "ger" | "deu" | "german" | "deutsch" | "德语" => "de",
        "fr" | "fre" | "fra" | "french" | "français" | "francais" | "法语" => "fr",
        "es" | "spa" | "spanish" | "español" | "espanol" | "西班牙语" => "es",
        "ru" | "rus" | "russian" | "русский" | "俄语" => "ru",
        "it" | "ita" | "italian" | "italiano" | "意大利语" => "it",
        "pt" | "por" | "portuguese" | "português" | "portugues" | "葡萄牙语" => "pt",
        // Undetermined, several, none.
        "und" | "mul" | "zxx" | "mis" => return None,
        // Any other code as it is written.
        other if (2..=3).contains(&other.len()) && other.bytes().all(|b| b.is_ascii_alphabetic()) => other,
        _ => return None,
    };
    Some(match rest {
        Some(rest) if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') => format!("{base}-{rest}"),
        _ => base.to_string(),
    })
}

/// The language of a work without one, as its title's letters say. Chinese,
/// Japanese or Korean where their letters are at least as many as the words
/// in Latin letters (a word of those languages is a letter or two), so a
/// Chinese title with a gene's name in it is Chinese and an English one
/// quoting a Chinese term (`Effects of Huangqi (黄芪) on …`) is English.
/// Japanese where it has kana, Korean where it has hangul.
pub(super) fn title_language(title: &str) -> &'static str {
    let (mut cjk, mut words, mut kana, mut hangul, mut in_word) = (0usize, 0usize, false, false, false);
    for c in title.chars() {
        let cjk_letter = crate::structure::is_cjk(c);
        if cjk_letter {
            cjk += 1;
            // Not the katakana middle dot or the long sound mark, which Chinese writes too.
            kana |= matches!(c, '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}');
            hangul |= matches!(c, '\u{ac00}'..='\u{d7af}' | '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}');
        }
        let latin = c.is_alphabetic() && !cjk_letter;
        if latin && !in_word { words += 1 }
        in_word = latin;
    }
    if cjk > 0 && cjk >= words { return if kana { "ja" } else if hangul { "ko" } else { "zh" } }
    if title.chars().any(|c| c.is_ascii_alphabetic()) { "en" } else { "" }
}

#[cfg(test)]
mod tests {
    use super::{language_tag, title_language};

    #[test]
    fn a_language_as_a_record_writes_it_is_a_tag() {
        for (said, tag) in [("en", "en"), ("English", "en"), ("eng", "en"), ("en_US", "en-us"), ("EN-gb", "en-gb"), ("中文", "zh"), ("Chinese", "zh"), ("zh-CN", "zh-cn"), ("chi", "zh"), ("日本語", "ja"), ("Deutsch", "de"), ("nl", "nl"), ("English; Chinese", "en")] {
            assert_eq!(language_tag(said).as_deref(), Some(tag), "{said}");
        }
        for said in ["", "und", "N/A", "Englisch und Deutsch", "?"] {
            assert_eq!(language_tag(said), None, "{said}");
        }
    }

    #[test]
    fn a_title_says_its_language_by_most_of_its_letters() {
        for (title, language) in [
            ("A plant atlas", "en"),
            ("植物图谱", "zh"),
            ("基于CRISPR/Cas9的水稻基因编辑", "zh"),
            ("RNA-seq分析", "zh"),
            ("黄芪甲苷 (Astragaloside IV) 对大鼠肾纤维化的影响", "zh"),
            ("Effects of Huangqi (黄芪) on renal fibrosis in rats", "en"),
            ("The concept of 天人合一 in Chinese philosophy", "en"),
            ("卡尔・马克思的植物学笔记", "zh"),
            ("植物のゲノム解析", "ja"),
            ("식물 유전체 분석", "ko"),
            ("Étude des racines", "en"),
            ("Исследование корней", ""),
            ("", ""),
        ] {
            assert_eq!(title_language(title), language, "{title}");
        }
    }
}
