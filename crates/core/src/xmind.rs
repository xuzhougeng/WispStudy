//! An XMind file (`.xmind`) read as a mind map (`mindmap::MindMap`), to be shown and worked on as a paper's own
//! (`src/mindmap.rs`). The file is a zip archive, and there are two of them under the one name: XMind 2020 and
//! later (and XMind Zen) keep the map as `content.json`, XMind 8 and earlier as `content.xml`. A file of the
//! newer kind carries a `content.xml` too, which only tells an old XMind that it cannot read the file, so the
//! JSON is read where there is one.
//!
//! What comes over is what a map here has: every topic's words, what hangs on it, and whether that is folded
//! away. Floating topics, callouts and summaries are topics too and hang where they belong. What a map here has
//! no place for is counted (`Left`), so the person is told of it: notes, pictures, and the lines drawn between
//! topics. Markers, labels, links and the colours are left without a word.

use crate::docx::Zip;
use crate::mindmap::{MindMap, Node};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::path::Path;

pub const EXTENSION: &str = "xmind";

const NOT_XMIND: &str = "这不是 XMind 文件（.xmind），或者文件已经损坏。";
const LOCKED: &str = "这个 XMind 文件加了密码，读不了。请先在 XMind 里去掉密码。";
const UNREADABLE: &str = "读不出这个 XMind 文件的内容：它可能加了密码，或者已经损坏。";
const EMPTY: &str = "这个 XMind 文件里没有导图。";

/// How many nodes a map read here shows when it is first drawn: past it the deepest levels come folded, since a
/// map is drawn whole in every frame. Nothing is left out, a click unfolds them.
const OPEN: usize = 300;
/// How deep topics are followed: deeper than any map a person made, and not as deep as the stack.
const DEEP: usize = 100;

/// What a file had that a map here has no place for, each a number of them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Left {
    /// Topics with a note written under them.
    pub notes: usize,
    /// Topics with a picture.
    pub pictures: usize,
    /// Lines drawn between two topics (XMind's relationships).
    pub lines: usize,
}

impl Left {
    pub fn any(&self) -> bool {
        *self != Left::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    /// One sheet: its central topic is the root. Several: a root named after the file, a sheet's central topic each branch.
    pub map: MindMap,
    pub sheets: usize,
    pub left: Left,
}

/// Whether a path names an XMind file, by its name.
pub fn is_xmind(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// The file at `path` as a map.
pub fn open(path: &Path) -> Result<Loaded> {
    let bytes = std::fs::read(path).map_err(|err| anyhow!("无法读取 {}：{err}", path.display()))?;
    read(&bytes, &path.file_stem().unwrap_or_default().to_string_lossy())
}

/// An XMind file's bytes as a map. `name` is the file's name without `.xmind`: what a map of several sheets, or one
/// whose central topic has no words, is called.
pub fn read(bytes: &[u8], name: &str) -> Result<Loaded> {
    let zip = Zip::read(bytes).map_err(|_| anyhow!(NOT_XMIND))?;
    let part = |name: &str| zip.text(name).map_err(|_| anyhow!(UNREADABLE));
    // A password locks the content and says so in the list of what the archive holds.
    for manifest in ["manifest.json", "META-INF/manifest.xml"] {
        if part(manifest)?.contains("encryption-data") { bail!(LOCKED) }
    }
    let mut left = Left::default();
    let sheets: Vec<(String, Node)> = if zip.has("content.json") {
        let content: Value = serde_json::from_str(&part("content.json")?).map_err(|_| anyhow!(UNREADABLE))?;
        // A list of sheets; a single one not in a list is read too.
        let sheets = match &content { Value::Array(sheets) => sheets.iter().collect(), sheet @ Value::Object(_) => vec![sheet], _ => vec![] };
        sheets.into_iter().filter_map(|sheet| {
            let root = topic_of_json(sheet.get("rootTopic")?, 0, &mut left);
            left.lines += sheet["relationships"].as_array().map_or(0, Vec::len);
            Some((words(sheet["title"].as_str().unwrap_or_default()), root))
        }).collect()
    } else if zip.has("content.xml") {
        let content = part("content.xml")?;
        let document = roxmltree::Document::parse_with_options(&content, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).map_err(|_| anyhow!(UNREADABLE))?;
        let named = |node: roxmltree::Node, name: &str| node.is_element() && node.tag_name().name() == name;
        document.root_element().children().filter(|node| named(*node, "sheet")).filter_map(|sheet| {
            let root = topic_of_xml(sheet.children().find(|node| named(*node, "topic"))?, 0, &mut left);
            left.lines += sheet.children().filter(|node| named(*node, "relationships")).flat_map(|lines| lines.children()).filter(|node| named(*node, "relationship")).count();
            let title = sheet.children().find(|node| named(*node, "title")).map(|title| words(&text_of(title))).unwrap_or_default();
            Some((title, root))
        }).collect()
    } else {
        bail!(NOT_XMIND)
    };
    let count = sheets.len();
    // A central topic with no words (a picture alone) goes by its sheet's name.
    let mut roots = sheets.into_iter().map(|(title, mut root)| {
        if root.text.is_empty() { root.text = title }
        root
    });
    let mut root = match count {
        0 => bail!(EMPTY),
        1 => roots.next().unwrap_or_default(),
        _ => Node { children: roots.collect(), ..Node::default() },
    };
    if root.text.is_empty() { root.text = words(name) }
    fold_to(&mut root, OPEN);
    Ok(Loaded { map: MindMap::of(root), sheets: count, left })
}

/// A topic's words on one line: a title may be broken into lines, a node's words are not.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A topic of `content.json` with all that hangs on it: `attached` are its children as XMind draws them, and the
/// other kinds (`detached`: floating, `callout`, `summary`) are topics of its own too, after them.
fn topic_of_json(topic: &Value, depth: usize, left: &mut Left) -> Node {
    let mut node = Node { text: words(topic["title"].as_str().unwrap_or_default()), folded: topic["branch"].as_str() == Some("folded"), ..Node::default() };
    // Words set in more than one style are also kept in runs: read where the plain title is not there.
    if node.text.is_empty() && let Some(runs) = topic["attributedTitle"].as_array() { node.text = words(&runs.iter().filter_map(|run| run["text"].as_str()).collect::<String>()) }
    if topic.get("notes").is_some_and(|notes| !notes.is_null()) { left.notes += 1 }
    if topic.get("image").is_some_and(|image| !image.is_null()) { left.pictures += 1 }
    if depth >= DEEP { return node }
    if let Some(kinds) = topic["children"].as_object() {
        let attached = kinds.iter().filter(|(kind, _)| *kind == "attached");
        let others = kinds.iter().filter(|(kind, _)| *kind != "attached");
        for (_, topics) in attached.chain(others) {
            for child in topics.as_array().into_iter().flatten().filter(|child| child.is_object()) { node.children.push(topic_of_json(child, depth + 1, left)) }
        }
    }
    if node.children.is_empty() { node.folded = false }
    node
}

/// The same of `content.xml`: `<topic>` with its `<title>` and, in `<children>`, a `<topics type="…">` for each kind.
fn topic_of_xml(topic: roxmltree::Node, depth: usize, left: &mut Left) -> Node {
    let child = |name: &'static str| topic.children().filter(move |node| node.is_element() && node.tag_name().name() == name);
    let mut node = Node { text: child("title").next().map(|title| words(&text_of(title))).unwrap_or_default(), folded: topic.attribute("branch") == Some("folded"), ..Node::default() };
    if child("notes").next().is_some() { left.notes += 1 }
    if child("img").next().is_some() { left.pictures += 1 }
    if depth >= DEEP { return node }
    let kinds: Vec<roxmltree::Node> = child("children").flat_map(|children| children.children()).filter(|node| node.is_element() && node.tag_name().name() == "topics").collect();
    let attached = kinds.iter().filter(|kind| kind.attribute("type") == Some("attached"));
    let others = kinds.iter().filter(|kind| kind.attribute("type") != Some("attached"));
    for kind in attached.chain(others) {
        for child in kind.children().filter(|node| node.is_element() && node.tag_name().name() == "topic") { node.children.push(topic_of_xml(child, depth + 1, left)) }
    }
    if node.children.is_empty() { node.folded = false }
    node
}

fn text_of(node: roxmltree::Node) -> String {
    node.descendants().filter(|node| node.is_text()).filter_map(|node| node.text()).collect()
}

/// Fold the deepest level that is open, and the next, until no more than `most` nodes are shown. The root stays
/// open, so a map with more branches than that on its root alone shows them all.
fn fold_to(root: &mut Node, most: usize) {
    fn shown(node: &Node) -> usize {
        1 + if node.folded { 0 } else { node.children.iter().map(shown).sum() }
    }
    // The deepest node shown that has something shown under it.
    fn deepest(node: &Node, depth: usize) -> usize {
        if node.folded || node.children.is_empty() { return 0 }
        node.children.iter().map(|child| deepest(child, depth + 1)).max().unwrap_or(0).max(depth)
    }
    fn fold(node: &mut Node, depth: usize, at: usize) {
        if node.folded || node.children.is_empty() { return }
        if depth == at { node.folded = true } else { for child in &mut node.children { fold(child, depth + 1, at) } }
    }
    root.folded = false;
    while shown(root) > most {
        let at = deepest(root, 0);
        if at == 0 { return }
        fold(root, 0, at);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// An archive of these parts, as XMind packs one.
    pub(crate) fn packed(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = Zip::default();
        for (name, content) in parts { zip.set(name, content.as_bytes()) }
        zip.write()
    }

    /// A file of XMind 2020 and later: two branches, one folded with a note and a picture in it, a floating topic,
    /// a summary, and a line between two topics.
    pub(crate) fn zen() -> Vec<u8> {
        let content = json!([{
            "id": "s1", "class": "sheet", "title": "画布 1",
            "rootTopic": {
                "id": "r", "class": "topic", "title": "Root growth\nunder drought", "structureClass": "org.xmind.ui.map.unbalanced",
                "children": {
                    "detached": [{"id": "f", "title": "待查", "position": {"x": 200, "y": -120}}],
                    "attached": [
                        {"id": "a", "title": "方法", "branch": "folded", "notes": {"plain": {"content": "见补充材料"}}, "children": {
                            "attached": [{"id": "a1", "title": "RNA-seq", "image": {"src": "xap:resources/a.png"}}, {"id": "a2", "title": "表型  测量"}],
                            "summary": [{"id": "a3", "title": "三个重复"}],
                        }, "summaries": [{"id": "x", "range": "(0,1)", "topicId": "a3"}]},
                        {"id": "b", "attributedTitle": [{"text": "结", "fo:font-weight": "bold"}, {"text": "果"}], "labels": ["重要"], "markers": [{"markerId": "priority-1"}], "href": "https://example.org"},
                    ],
                },
            },
            "relationships": [{"id": "l", "end1Id": "a", "end2Id": "b", "title": "支持"}],
        }]);
        // The words an old XMind is shown in place of the map: never read while there is a `content.json`.
        let stub = r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?><xmap-content xmlns="urn:xmind:xmap:xmlns:content:2.0" version="2.0"><sheet id="w"><topic id="w1"><title>Warning 警告</title><children><topics type="attached"><topic id="w2"><title>This file can not be opened normally</title></topic></topics></children></topic><title>Sheet 1</title></sheet></xmap-content>"#;
        packed(&[("content.json", &content.to_string()), ("content.xml", stub), ("manifest.json", r#"{"file-entries":{"content.json":{},"metadata.json":{}}}"#), ("metadata.json", "{}")])
    }

    /// The same map as XMind 8 writes it.
    pub(crate) fn legacy() -> Vec<u8> {
        let content = r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<xmap-content xmlns="urn:xmind:xmap:xmlns:content:2.0" xmlns:fo="http://www.w3.org/1999/XSL/Format" xmlns:svg="http://www.w3.org/2000/svg" xmlns:xhtml="http://www.w3.org/1999/xhtml" xmlns:xlink="http://www.w3.org/1999/xlink" version="2.0">
  <sheet id="s1" timestamp="1">
    <topic id="r" structure-class="org.xmind.ui.map.unbalanced" timestamp="1">
      <title>Root growth
under drought</title>
      <children>
        <topics type="detached"><topic id="f"><title>待查</title><position svg:x="200" svg:y="-120"/></topic></topics>
        <topics type="attached">
          <topic id="a" branch="folded">
            <title>方法</title>
            <notes><html><xhtml:p>见补充材料</xhtml:p></html><plain>见补充材料</plain></notes>
            <children>
              <topics type="attached"><topic id="a1"><title>RNA-seq</title><xhtml:img xhtml:src="xap:attachments/a.png"/></topic><topic id="a2"><title>表型  测量</title></topic></topics>
              <topics type="summary"><topic id="a3"><title>三个重复</title></topic></topics>
            </children>
          </topic>
          <topic id="b" xlink:href="https://example.org"><title>结果 &amp; 讨论</title><labels><label>重要</label></labels><marker-refs><marker-ref marker-id="priority-1"/></marker-refs></topic>
        </topics>
      </children>
    </topic>
    <title>画布 1</title>
    <relationships><relationship end1="a" end2="b" id="l"><title>支持</title></relationship></relationships>
  </sheet>
</xmap-content>"#;
        packed(&[("content.xml", content), ("META-INF/manifest.xml", r#"<manifest xmlns="urn:xmind:xmap:xmlns:manifest:1.0"><file-entry full-path="content.xml" media-type="text/xml"/></manifest>"#), ("meta.xml", "<meta/>")])
    }

    #[test]
    fn a_file_of_either_kind_is_the_same_map() {
        let zen = read(&zen(), "notes").unwrap();
        assert_eq!(zen.map.outline(), "# Root growth under drought\n\n- 方法\n  - RNA-seq\n  - 表型 测量\n  - 三个重复\n- 结果\n- 待查\n");
        assert_eq!((zen.sheets, zen.left), (1, Left { notes: 1, pictures: 1, lines: 1 }));
        assert!(zen.left.any());
        // Folded as it was left in XMind, and every node has an id of its own, the root's first.
        let folded: Vec<&str> = zen.map.root.children.iter().filter(|node| node.folded).map(|node| node.text.as_str()).collect();
        assert_eq!((folded, zen.map.root.id, zen.map.count()), (vec!["方法"], 1, 7));
        let mut more = zen.map.clone();
        assert_eq!(more.add_child(1, "next", None), Some(8));

        let legacy = read(&legacy(), "notes").unwrap();
        assert_eq!(legacy.map.outline(), zen.map.outline().replace("- 结果\n", "- 结果 & 讨论\n"));
        assert_eq!((legacy.sheets, legacy.left), (1, zen.left));
        assert!(legacy.map.root.children[0].folded && !legacy.map.root.children[1].folded);
    }

    #[test]
    fn several_sheets_hang_on_a_root_named_after_the_file() {
        let sheet = |title: &str, root: &str| json!({"title": title, "rootTopic": {"title": root, "children": {"attached": [{"title": "a"}]}}});
        let bytes = packed(&[("content.json", &json!([sheet("画布 1", "引言"), sheet("方法页", ""), {"title": "没有主题"}]).to_string())]);
        let loaded = read(&bytes, " 读书 笔记 ").unwrap();
        assert_eq!(loaded.map.outline(), "# 读书 笔记\n\n- 引言\n  - a\n- 方法页\n  - a\n");
        assert_eq!((loaded.sheets, loaded.left.any()), (2, false));
        // One sheet whose central topic has no words goes by its sheet's name, and with none by the file's.
        let one = |title: &str| read(&packed(&[("content.json", &json!([sheet(title, "")]).to_string())]), "file").unwrap().map.root.text;
        assert_eq!((one("画布 1"), one("")), ("画布 1".to_string(), "file".to_string()));
    }

    #[test]
    fn what_is_no_map_says_why() {
        let said = |bytes: &[u8]| read(bytes, "x").unwrap_err().to_string();
        assert_eq!(said(b"%PDF-1.7 not an archive at all, only some bytes long enough to look for a directory in"), NOT_XMIND);
        assert_eq!(said(&packed(&[("word/document.xml", "<w:document/>")])), NOT_XMIND);
        assert_eq!(said(&packed(&[("content.json", "[]")])), EMPTY);
        assert_eq!(said(&packed(&[("content.json", "\u{1}\u{2}scrambled")])), UNREADABLE);
        assert_eq!(said(&packed(&[("content.xml", "<xmap-content><sheet>")])), UNREADABLE);
        assert_eq!(said(&packed(&[("content.json", "\u{1}scrambled"), ("manifest.json", r#"{"file-entries":{"content.json":{"encryption-data":{}}}}"#)])), LOCKED);
        assert_eq!(said(&packed(&[("content.xml", "scrambled"), ("META-INF/manifest.xml", r#"<manifest><file-entry full-path="content.xml"><encryption-data/></file-entry></manifest>"#)])), LOCKED);
        assert!(is_xmind(Path::new("/a/Notes.XMind")) && !is_xmind(Path::new("/a/xmind.pdf")) && !is_xmind(Path::new("/a/xmind")));
    }

    #[test]
    fn a_large_map_comes_with_its_deep_levels_folded() {
        // 5 branches of 20 topics of 4: 506 nodes. The deepest level is folded away and nothing else.
        let leaves: Vec<Value> = (0..4).map(|n| json!({"title": format!("leaf {n}")})).collect();
        let topics: Vec<Value> = (0..20).map(|n| json!({"title": format!("topic {n}"), "children": {"attached": leaves}})).collect();
        let branches: Vec<Value> = (0..5).map(|n| json!({"title": format!("branch {n}"), "children": {"attached": topics}})).collect();
        let bytes = packed(&[("content.json", &json!([{"rootTopic": {"title": "big", "children": {"attached": branches}}}]).to_string())]);
        let map = read(&bytes, "big").unwrap().map;
        assert_eq!((map.count(), map.shown().len()), (506, 106));
        assert!(map.root.children.iter().all(|branch| !branch.folded && branch.children.iter().all(|topic| topic.folded)));
        // A map that is all first-level branches cannot be folded smaller: it is shown whole.
        let flat: Vec<Value> = (0..400).map(|n| json!({"title": format!("{n}")})).collect();
        let map = read(&packed(&[("content.json", &json!([{"rootTopic": {"title": "flat", "children": {"attached": flat}}}]).to_string())]), "flat").unwrap().map;
        assert_eq!(map.shown().len(), 401);
    }
}
