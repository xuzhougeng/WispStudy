//! A style's file said in standard CSL, where citationberg will not read it as
//! it is written: Zotero's extensions (CSL-M: an author that is an institution,
//! terms a style names itself) and the slips Zotero's processor passes over
//! (`year-month-date`, `text-case="Title"`, an empty `<text/>`, a type that is
//! no type). Many of the Chinese styles people take from Zotero have one or the
//! other (the GB/T 7714 bilingual ones of `Chinese-STD-GB-T-7714-related-csl`).
//!
//! Each change keeps what the style means for the works cited here: what
//! cannot be read is what Zotero's processor writes nothing for (a variable no
//! record has, a type no work is), and what is said another way says the same.
//! A piece is judged by citationberg itself (`reads`), never by a list kept
//! here. Only the copy citationberg reads is changed; the file stays as it was
//! written.

use super::citationberg;
use citationberg::taxonomy::Kind;
use serde::de::DeserializeOwned;
use std::str::FromStr as _;

/// The style said in standard CSL, or None where the file is no XML.
pub(super) fn said(xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    let ns = root.tag_name().namespace();
    let mut style = element(root, ns)?;
    let terms = EtAlTerms::of(&style);
    mended(&mut style, "", &terms);
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    write(&style, ns, true, &mut out);
    Some(out)
}

// ---- the file as a tree that can be changed

struct El {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Kid>,
}

enum Kid {
    El(El),
    Text(String),
}

impl El {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    fn set(&mut self, name: &str, value: String) {
        match self.attrs.iter_mut().find(|(key, _)| key == name) {
            Some((_, old)) => *old = value,
            None => self.attrs.push((name.to_string(), value)),
        }
    }

    fn unset(&mut self, name: &str) {
        self.attrs.retain(|(key, _)| key != name);
    }

    fn elements(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|kid| match kid {
            Kid::El(el) => Some(el),
            Kid::Text(_) => None,
        })
    }

    /// This element and every one under it, in the order of the file.
    fn each<'a>(&'a self, out: &mut Vec<&'a El>) {
        out.push(self);
        for el in self.elements() { el.each(out) }
    }
}

/// An element of the style's namespace with what it holds; comments and elements of other namespaces left out.
fn element(node: roxmltree::Node<'_, '_>, ns: Option<&str>) -> Option<El> {
    if !node.is_element() || node.tag_name().namespace() != ns { return None }
    let attrs = node
        .attributes()
        .filter_map(|attr| match attr.namespace() {
            None => Some((attr.name().to_string(), attr.value().to_string())),
            Some("http://www.w3.org/XML/1998/namespace") => Some((format!("xml:{}", attr.name()), attr.value().to_string())),
            Some(_) => None,
        })
        .collect();
    let kids = node
        .children()
        .filter_map(|child| if child.is_text() { child.text().map(|text| Kid::Text(text.to_string())) } else { element(child, ns).map(Kid::El) })
        .collect();
    Some(El { name: node.tag_name().name().to_string(), attrs, kids })
}

fn write(el: &El, ns: Option<&str>, root: bool, out: &mut String) {
    out.push('<');
    out.push_str(&el.name);
    if root && let Some(ns) = ns { out.push_str(&format!(" xmlns=\"{}\"", escaped(ns, true))) }
    for (key, value) in &el.attrs { out.push_str(&format!(" {key}=\"{}\"", escaped(value, true))) }
    if el.kids.is_empty() {
        out.push_str("/>");
        return;
    }
    out.push('>');
    for kid in &el.kids {
        match kid {
            Kid::El(child) => write(child, ns, false, out),
            Kid::Text(text) => out.push_str(&escaped(text, false)),
        }
    }
    out.push_str(&format!("</{}>", el.name));
}

fn escaped(text: &str, quoted: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if quoted => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// Whether citationberg reads this piece of a style as it is.
fn reads<T: DeserializeOwned>(el: &El) -> bool {
    let mut xml = String::new();
    write(el, None, false, &mut xml);
    quick_xml::de::from_str::<T>(&xml).is_ok()
}

fn tag(name: &str, attrs: &[(&str, &str)]) -> El {
    El { name: name.to_string(), attrs: attrs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), kids: Vec::new() }
}

// ---- terms a style names itself for "et al."

/// What each `<et-al term="…">` naming a term of the style's own becomes. CSL lets an `<et-al>` name one of two
/// terms, `et-al` and `and others`; CSL-M styles name their own (`space-et-al`, " 等" in Chinese and "et al." in
/// English) and give it in each of their locales. The first such term takes the place of `and others` where the
/// style does not use that, its words in each locale with it, so each language keeps its own; any other is the
/// plain `et-al`.
struct EtAlTerms {
    renamed: Vec<(String, &'static str)>,
}

impl EtAlTerms {
    fn of(style: &El) -> EtAlTerms {
        let mut all = Vec::new();
        style.each(&mut all);
        let own: Vec<String> = all.iter().filter(|el| el.name == "et-al" && !reads::<citationberg::EtAl>(el)).filter_map(|el| el.attr("term")).fold(Vec::new(), |mut names, name| {
            if !names.iter().any(|known| known == name) { names.push(name.to_string()) }
            names
        });
        let and_others = |name: &str| matches!(name, "and others" | "and-others");
        let free = !all.iter().any(|el| matches!(el.name.as_str(), "et-al" | "text" | "label") && el.attr("term").is_some_and(and_others) || el.name == "term" && el.attr("name").is_some_and(and_others));
        let renamed = own.into_iter().enumerate().map(|(n, name)| (name, if n == 0 && free { "and others" } else { "et-al" })).collect();
        EtAlTerms { renamed }
    }

    fn of_name(&self, name: &str) -> Option<&'static str> {
        self.renamed.iter().find(|(own, _)| own == name).map(|(_, term)| *term)
    }
}

// ---- the changes

/// The elements of a branch of `<choose>`, and the attributes that test a work.
const BRANCHES: [&str; 3] = ["if", "else-if", "else"];
const TESTS: [&str; 7] = ["type", "variable", "is-numeric", "is-uncertain-date", "locator", "position", "disambiguate"];

fn mended(el: &mut El, parent: &str, terms: &EtAlTerms) {
    attributes(el, parent, terms);
    let name = el.name.clone();
    let kids = std::mem::take(&mut el.kids);
    let mut kept = Vec::new();
    for kid in kids {
        match kid {
            Kid::El(mut child) => {
                mended(&mut child, &name, terms);
                kept.extend(kept_as(child, &name));
            }
            text => kept.push(text),
        }
    }
    el.kids = if name == "choose" { chosen(second_ifs(hoisted(kept))) } else { unwrapped(lone_branches(kept)) };
}

/// The attributes of an element as citationberg reads them.
fn attributes(el: &mut El, parent: &str, terms: &EtAlTerms) {
    // Its processor reads a value in any case: `text-case="Title"`.
    if let Some(case) = el.attr("text-case").map(str::to_ascii_lowercase) { el.set("text-case", case) }
    match el.attr("date-parts") {
        // A slip some styles carry; every date has its year, month and day where it has them.
        Some("year-month-date") => el.set("date-parts", "year-month-day".into()),
        Some("year" | "year-month" | "year-month-day") | None => {}
        Some(_) => el.unset("date-parts"),
    }
    // Spacing in lines is a whole number (`1.5` is no CSL); the list's spacing is Word's here, not the style's.
    for spacing in ["line-spacing", "entry-spacing"] {
        if el.attr(spacing).is_some_and(|value| value.parse::<u16>().is_err()) { el.unset(spacing) }
    }
    // `<layout locale="">` is the default layout.
    if el.name == "layout" && el.attr("locale").is_some_and(|locale| locale.trim().is_empty()) { el.unset("locale") }
    if el.name == "et-al" && let Some(term) = el.attr("term").and_then(|name| terms.of_name(name)) { el.set("term", term.into()) }
    // A term renamed `et-al` is the locale's own: the style's words for it go.
    if el.name == "term" && parent == "terms" && let Some("and others") = el.attr("name").and_then(|name| terms.of_name(name)) { el.set("name", "and others".into()) }
    // Names of a variable no CSL has are what Zotero writes for one no record has: nothing (`kept_as`).
    if el.name == "names" && let Some(variables) = el.attr("variable") {
        let known: Vec<&str> = variables.split_whitespace().filter(|name| reads::<citationberg::Names>(&tag("names", &[("variable", name)]))).collect();
        if known.len() < variables.split_whitespace().count() { el.set("variable", known.join(" ")) }
    }
}

/// An element as it is kept among its parent's: none where citationberg cannot read it and Zotero's processor
/// writes nothing for it.
fn kept_as(el: El, parent: &str) -> Option<Kid> {
    let held = el.elements().next().is_some();
    let gone = match el.name.as_str() {
        // An author that is an institution (CSL-M) is written here as any other name.
        "institution" => parent == "names",
        // A term the style names itself and uses nowhere (`<et-al>`'s are renamed first).
        "term" => parent == "terms" && !reads::<citationberg::LocalizedTerm>(&el),
        "terms" => !el.elements().any(|term| term.name == "term"),
        // A category no CSL has (`<category field="numeric"/>`): it only files the style.
        "category" => parent == "info" && !reads::<citationberg::StyleCategory>(&el),
        // A text of nothing, or a piece of a variable no CSL has: what Zotero writes for a variable no record has.
        // Only the variable is judged, so a piece wrong in another way (`font-weight="heavy"`) is still refused.
        "text" => !["variable", "macro", "term", "value"].iter().any(|source| el.attr(source).is_some()) || unknown::<citationberg::Text>(&el),
        "number" => unknown::<citationberg::Number>(&el),
        "label" if parent != "names" => unknown::<citationberg::Label>(&el),
        "date" if parent != "locale" => unknown::<citationberg::Date>(&el),
        "names" => el.attr("variable").is_some_and(|variables| variables.trim().is_empty()),
        "group" | "else" => !held,
        _ => false,
    };
    (!gone).then_some(Kid::El(el))
}

/// Whether an element names a variable citationberg does not know, judged on that alone.
fn unknown<T: DeserializeOwned>(el: &El) -> bool {
    el.attr("variable").is_some_and(|variable| !reads::<T>(&tag(&el.name, &[("variable", variable)])))
}

/// A branch's tests with what no work can be taken out (`type="monograph"`, a typo of a type, a variable no CSL
/// has), and whether it can still be met.
fn tested(branch: &mut El) -> bool {
    let all = branch.attr("match").is_none_or(|how| how == "all");
    let none = branch.attr("match") == Some("none");
    let mut dropped = false;
    for test in TESTS {
        let Some(values) = branch.attr(test).map(str::to_string) else { continue };
        let known: Vec<&str> = values
            .split_whitespace()
            .filter(|value| match test {
                "type" => Kind::from_str(value).is_ok(),
                _ => reads::<citationberg::ChooseBranch>(&tag("if", &[(test, value)])),
            })
            .collect();
        if known.len() == values.split_whitespace().count() { continue }
        dropped = true;
        if known.is_empty() { branch.unset(test) } else { branch.set(test, known.join(" ")) }
    }
    if !dropped || none { return true }
    // Under `all` a test nothing meets fails the branch; under `any` it does when no other test is left.
    !all && TESTS.iter().any(|test| branch.attr(test).is_some())
}

/// A `<choose>`'s branches without those that can never be met, as citationberg reads them: an `<if>` first.
/// A choose left with only its `<else>` is unwrapped by its parent.
fn chosen(kids: Vec<Kid>) -> Vec<Kid> {
    let mut kept = Vec::new();
    for kid in kids {
        match kid {
            Kid::El(mut branch) if matches!(branch.name.as_str(), "if" | "else-if") => {
                if tested(&mut branch) { kept.push(Kid::El(branch)) }
            }
            other => kept.push(other),
        }
    }
    // The first branch left opens the choose.
    if let Some(Kid::El(first)) = kept.iter_mut().find(|kid| matches!(kid, Kid::El(_))) && first.name == "else-if" { first.name = "if".into() }
    kept
}

/// An `<else>` or `<else-if>` written inside the branch before it (`<if variable="archive_location">…<else>…</else></if>`)
/// is that branch's next, as it was meant.
fn hoisted(kids: Vec<Kid>) -> Vec<Kid> {
    let mut out = Vec::new();
    for kid in kids {
        match kid {
            Kid::El(mut branch) if matches!(branch.name.as_str(), "if" | "else-if") => {
                let (inner, own): (Vec<Kid>, Vec<Kid>) = std::mem::take(&mut branch.kids).into_iter().partition(|kid| matches!(kid, Kid::El(el) if matches!(el.name.as_str(), "else-if" | "else")));
                branch.kids = own;
                out.push(Kid::El(branch));
                out.extend(inner);
            }
            other => out.push(other),
        }
    }
    out
}

/// A second `<if>` in one `<choose>` is read as an `<else-if>`, as it was meant.
fn second_ifs(kids: Vec<Kid>) -> Vec<Kid> {
    let mut seen = false;
    kids.into_iter()
        .map(|kid| match kid {
            Kid::El(mut branch) if branch.name == "if" => {
                if seen { branch.name = "else-if".into() }
                seen = true;
                Kid::El(branch)
            }
            other => other,
        })
        .collect()
}

/// Branches standing outside any `<choose>` (a lone `<if variable="DOI">` in a macro) are put in one.
fn lone_branches(kids: Vec<Kid>) -> Vec<Kid> {
    if !kids.iter().any(|kid| matches!(kid, Kid::El(el) if el.name == "if")) { return kids }
    let mut out = Vec::new();
    let mut open: Option<El> = None;
    for kid in kids {
        match kid {
            Kid::El(el) if BRANCHES.contains(&el.name.as_str()) && (el.name == "if" || open.is_some()) => {
                if el.name == "if" && let Some(done) = open.take() { out.push(Kid::El(done)) }
                open.get_or_insert_with(|| tag("choose", &[])).kids.push(Kid::El(el));
            }
            Kid::Text(text) if text.trim().is_empty() && open.is_some() => {}
            other => {
                if let Some(done) = open.take() { out.push(Kid::El(done)) }
                out.push(other);
            }
        }
    }
    if let Some(done) = open { out.push(Kid::El(done)) }
    out
}

/// A `<choose>` that has lost every branch but its `<else>` is that else's elements, in the choose's place; one
/// that has lost all of them is nothing.
fn unwrapped(kids: Vec<Kid>) -> Vec<Kid> {
    let mut out = Vec::new();
    for kid in kids {
        match kid {
            Kid::El(choose) if choose.name == "choose" && !choose.elements().any(|branch| branch.name == "if") => {
                if let Some(otherwise) = choose.kids.into_iter().find_map(|kid| match kid {
                    Kid::El(el) if el.name == "else" => Some(el),
                    _ => None,
                }) {
                    out.extend(otherwise.kids);
                }
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::said;

    fn style(macro_body: &str) -> String {
        format!(r#"<style xmlns="http://purl.org/net/xbiblio/csl" version="1.0" class="in-text"><info><title>T</title><id>t</id><updated>2024-01-01T00:00:00Z</updated></info><macro name="m">{macro_body}</macro><citation><layout><text macro="m"/></layout></citation></style>"#)
    }

    fn macro_of(xml: &str) -> String {
        let said = said(xml).unwrap();
        let start = said.find(r#"<macro name="m">"#).unwrap() + r#"<macro name="m">"#.len();
        said[start..start + said[start..].find("</macro>").unwrap()].to_string()
    }

    #[test]
    fn a_branch_nothing_can_meet_goes_and_its_choose_with_it() {
        // `monograph` is no type: under `all` the branch is never met, under `any` the other types still are.
        let only_else = r#"<choose><if type="monograph"><text value="a"/></if><else><text value="b"/></else></choose>"#;
        assert_eq!(macro_of(&style(only_else)), r#"<text value="b"/>"#);
        let any = r#"<choose><if type="monograph book" match="any"><text value="a"/></if></choose>"#;
        assert_eq!(macro_of(&style(any)), r#"<choose><if type="book" match="any"><text value="a"/></if></choose>"#);
        let next = r#"<choose><if type="monograph"><text value="a"/></if><else-if type="book"><text value="b"/></else-if></choose>"#;
        assert_eq!(macro_of(&style(next)), r#"<choose><if type="book"><text value="b"/></if></choose>"#);
        // Under `none` a type no work is never matches, so the branch stands on what is left.
        let none = r#"<choose><if type="monograph book" match="none"><text value="a"/></if></choose>"#;
        assert_eq!(macro_of(&style(none)), r#"<choose><if type="book" match="none"><text value="a"/></if></choose>"#);
        let nothing = r#"<choose><if type="monograph"><text value="a"/></if></choose><text value="c"/>"#;
        assert_eq!(macro_of(&style(nothing)), r#"<text value="c"/>"#);
    }

    #[test]
    fn branches_out_of_place_are_put_where_they_were_meant() {
        let lone = r#"<text value="a"/><if variable="DOI"><text variable="DOI"/></if><else><text value="b"/></else><text value="c"/>"#;
        assert_eq!(macro_of(&style(lone)), r#"<text value="a"/><choose><if variable="DOI"><text variable="DOI"/></if><else><text value="b"/></else></choose><text value="c"/>"#);
        let inside = r#"<choose><if variable="DOI"><text variable="DOI"/><else><text value="b"/></else></if></choose>"#;
        assert_eq!(macro_of(&style(inside)), r#"<choose><if variable="DOI"><text variable="DOI"/></if><else><text value="b"/></else></choose>"#);
        let twice = r#"<choose><if type="book"><text value="a"/></if><if type="thesis"><text value="b"/></if></choose>"#;
        assert_eq!(macro_of(&style(twice)), r#"<choose><if type="book"><text value="a"/></if><else-if type="thesis"><text value="b"/></else-if></choose>"#);
    }

    #[test]
    fn what_is_written_stays_as_it_was() {
        // Text, entities, the language of a locale and the order of attributes come out as they went in.
        let xml = r#"<style xmlns="http://purl.org/net/xbiblio/csl" version="1.0"><!-- a note --><locale xml:lang="zh"><terms><term name="edition">版</term></terms></locale><macro name="m"><text value="&lt;&amp;&quot;" prefix="[" suffix="]&#x9;"/></macro></style>"#;
        let said = said(xml).unwrap();
        assert!(said.contains(r#"<locale xml:lang="zh"><terms><term name="edition">版</term></terms></locale>"#), "{said}");
        assert!(said.contains("<text value=\"&lt;&amp;&quot;\" prefix=\"[\" suffix=\"]\t\"/>"), "{said}");
        assert!(!said.contains("a note"), "{said}");
    }
}
