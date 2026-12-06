//! Local paths in assistant answers. Rendering only finds their byte ranges. The filesystem is consulted on a click.

use gpui::{App, Window};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Default)]
pub(crate) struct AnswerFiles {
    missing: Rc<RefCell<HashMap<String, HashSet<PathBuf>>>>,
}

fn absolute(text: &str) -> bool {
    let drive = matches!(text.as_bytes(), [letter, b':', b'\\' | b'/', _, ..] if letter.is_ascii_alphabetic());
    let unix = text.starts_with('/') && !text.starts_with("//") && text.len() > 1;
    (drive || unix) && !text.contains(['\r', '\n', '\0'])
}

impl AnswerFiles {
    pub(crate) fn missing(&self, answer: &str, text: &str) -> bool {
        self.missing.borrow().get(answer).is_some_and(|paths| paths.contains(Path::new(text)))
    }

    /// Backticks delimit an entire path, including spaces and punctuation. In prose, also recognize paths
    /// on their own line or bounded by words and punctuation, without changing the selectable text.
    pub(crate) fn ranges(&self, answer: &str, text: &str, code: bool) -> Vec<Range<usize>> {
        if !text.contains(['/', '\\']) { return vec![] }
        let missing = self.missing.borrow();
        let mut ranges = Vec::new();
        let mut add = |part: &str| {
            if absolute(part) && !missing.get(answer).is_some_and(|paths| paths.contains(Path::new(part))) {
                let start = part.as_ptr() as usize - text.as_ptr() as usize;
                ranges.push(start..start + part.len());
            }
        };
        if code {
            add(text.trim());
        } else {
            for line in text.lines() {
                let line = line.trim().trim_end_matches(['。', '，', '；', '.', ',', ';']);
                if absolute(line) && !line.contains(['，', '；', '。']) && !line.split_whitespace().skip(1).any(absolute) {
                    add(line);
                } else {
                    let boundary = |c: char| c.is_whitespace() || "，。；：、（）「」“”<>\"'()[],;".contains(c);
                    let mut through = 0;
                    for (at, ch) in line.char_indices() {
                        if at < through || !(ch == '/' || ch.is_ascii_alphabetic()) { continue }
                        let before = line[..at].chars().next_back();
                        let rest = &line[at..];
                        if before.is_some_and(|c| !boundary(c)) || !absolute(rest) { continue }
                        let closing = match before { Some('"') => Some('"'), Some('“') => Some('”'), Some('「') => Some('」'), Some('<') => Some('>'), Some('\'') => Some('\''), _ => None };
                        let end = closing.and_then(|quote| rest.find(quote)).or_else(|| rest.find(boundary)).unwrap_or(rest.len());
                        add(rest[..end].trim_end_matches('.'));
                        through = at + end;
                    }
                }
            }
        }
        ranges
    }

    pub(crate) fn open(&self, answer: &str, path: PathBuf, window: &mut Window, cx: &mut App) {
        let files = self.clone();
        let answer = answer.to_owned();
        let check = cx.background_executor().spawn(async move {
            let action = action(&path);
            (path, action)
        });
        window.spawn(cx, async move |cx| {
            let (path, action) = check.await;
            cx.update(|window, cx| match action {
                Open::Document => cx.open_with_system(&path),
                Open::Reveal => cx.reveal_path(&path),
                #[cfg(windows)]
                Open::Source => {
                    // The default "open" verb for a .py or .cmd may execute it. Open the source as text.
                    let editor = std::env::var_os("SystemRoot").map(PathBuf::from).filter(|root| root.is_absolute()).map(|root| root.join("System32/notepad.exe"));
                    if !editor.is_some_and(|editor| std::process::Command::new(editor).arg(&path).spawn().is_ok()) { cx.reveal_path(&path) }
                }
                Open::Missing => {
                    files.missing.borrow_mut().entry(answer).or_default().insert(path);
                    window.refresh();
                }
            }).ok();
        }).detach();
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Open {
    Document,
    Reveal,
    Missing,
    #[cfg(windows)]
    Source,
}

fn action(path: &Path) -> Open {
    if !path.is_absolute() { return Open::Missing }
    let Ok(meta) = path.metadata() else { return Open::Missing };
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if meta.is_dir() { return if ext == "app" { Open::Reveal } else { Open::Document } }
    if !meta.is_file() { return Open::Reveal }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 != 0 { return Open::Reveal }
    }
    match ext.as_str() {
        #[cfg(windows)]
        "py" | "pyw" | "r" | "ps1" | "sh" | "bat" | "cmd" | "js" | "jse" | "vbs" | "vbe" | "wsf" | "reg" | "hta" => Open::Source,
        "exe" | "com" | "scr" | "cpl" | "msi" | "msp" | "msc" | "lnk" | "url" | "desktop" | "appref-ms" | "application" => Open::Reveal,
        _ => Open::Document,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_paths_keep_their_spelling_and_missing_paths_become_text() {
        let files = AnswerFiles::default();
        let name = r"C:\Users\测试\My Analysis\zotero_word_frequency.csv";
        assert_eq!(files.ranges("answer", name, true), vec![0..name.len()]);
        let text = format!("结果在「{name}」，图在 D:/plots/图.png。");
        let spans = files.ranges("answer", &text, false);
        assert_eq!(spans.iter().map(|range| &text[range.clone()]).collect::<Vec<_>>(), [name, "D:/plots/图.png"]);
        assert!(files.ranges("answer", "https://example.org/a.csv", false).is_empty());
        assert!(files.ranges("answer", "cell/cells", true).is_empty());
        files.missing.borrow_mut().entry("answer".into()).or_default().insert(name.into());
        assert_eq!(files.ranges("later", name, true), vec![0..name.len()]);
        assert!(files.ranges("answer", name, true).is_empty() && files.missing("answer", name));
        assert_eq!(files.ranges("answer", &text, false), spans[1..]);
    }

    #[test]
    fn answer_paths_check_the_file_when_clicked() {
        let dir = std::env::temp_dir().join(wisp_core::model::new_id("answer-files"));
        std::fs::create_dir(&dir).unwrap();
        let csv = dir.join("标题 词频.csv");
        assert_eq!(action(&csv), Open::Missing);
        std::fs::write(&csv, "word,count").unwrap();
        assert_eq!(action(&csv), Open::Document);
        #[cfg(windows)]
        {
            let script = dir.join("分析.py");
            std::fs::write(&script, "").unwrap();
            assert_eq!(action(&script), Open::Source);
        }
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(action(&csv), Open::Missing);
    }
}
