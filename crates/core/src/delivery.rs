//! PDFs waiting for one pairing. Only staged copies are served, never paths supplied by a phone.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

fn directory(root: &Path, room: &str) -> Result<PathBuf> {
    ensure!(room.len() == 32 && room.bytes().all(|c| c.is_ascii_hexdigit()), "配对无效。");
    Ok(root.join(".phone").join(room))
}

pub fn stage(root: &Path, room: &str, source: &Path, title: &str) -> Result<()> {
    let folder = directory(root, room)?;
    let mut header = [0; 1024];
    let mut pdf = fs::File::open(source)?;
    let n = std::io::Read::read(&mut pdf, &mut header)?;
    ensure!(header[..n].windows(5).any(|s| s == b"%PDF-"), "请选择 PDF 文件。");
    fs::create_dir_all(&folder)?;
    ensure!(waiting(root, room)?.len() < 100, "这台手机已有 100 份 PDF 等待接收，请先在手机上收取。");
    let id = crate::serve::new_token()?;
    let path = folder.join(&id);
    fs::create_dir(&path)?;
    let mut write = || -> Result<()> {
        std::io::Seek::rewind(&mut pdf)?;
        let mut copy = fs::File::create(path.join("document.pdf"))?;
        std::io::copy(&mut pdf, &mut copy)?;
        copy.sync_all()?;
        fs::write(path.join("title"), title.chars().take(240).collect::<String>())?;
        // The manifest is visible only when both files are complete.
        fs::rename(path.join("title"), path.join("ready"))?;
        Ok(())
    };
    if let Err(e) = write() {
        let _ = fs::remove_dir_all(path);
        return Err(e);
    }
    Ok(())
}

pub(crate) fn waiting(root: &Path, room: &str) -> Result<Vec<Value>> {
    let folder = directory(root, room)?;
    if !folder.try_exists()? { return Ok(vec![]) }
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let id = entry.file_name().to_string_lossy().into_owned();
        if !valid(&id) || !entry.file_type()?.is_dir() { continue }
        let path = entry.path().join("ready");
        if let Ok(title) = fs::read_to_string(&path) {
            entries.push((path.metadata().and_then(|m| m.modified()).ok(), json!({"id":id, "title":title})));
        }
    }
    entries.sort_by_key(|(time, _)| *time);
    Ok(entries.into_iter().map(|(_, item)| item).collect())
}

fn valid(id: &str) -> bool {
    id.strip_prefix("wisp_").is_some_and(|s| s.len() == 48 && s.bytes().all(|c| c.is_ascii_hexdigit()))
}

pub(crate) fn path(root: &Path, room: &str, id: &str) -> Result<PathBuf> {
    ensure!(valid(id), "没有这份待读文件。");
    Ok(directory(root, room)?.join(id).join("document.pdf"))
}

pub(crate) fn received(root: &Path, room: &str, id: &str) -> Result<()> {
    let file = path(root, room, id)?;
    let folder = file.parent().unwrap();
    if folder.try_exists()? { fs::remove_dir_all(folder)? }
    Ok(())
}

/// How many wait for the phone of `room`.
pub fn count(root: &Path, room: &str) -> usize { waiting(root, room).map_or(0, |items| items.len()) }

/// Take back what still waits: the pairing ended, or the person changed their mind. What the phone has stays there.
pub fn forget(root: &Path, room: &str) -> Result<()> {
    let folder = directory(root, room)?;
    if folder.try_exists()? { fs::remove_dir_all(folder)? }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_chosen_pairing_gets_a_snapshot_until_acknowledged() {
        let root = std::env::temp_dir().join(crate::serve::new_token().unwrap());
        let a = &"a".repeat(32);
        let b = &"b".repeat(32);
        fs::create_dir_all(&root).unwrap();
        let source = root.join("one.pdf");
        fs::write(&source, b"other").unwrap();
        assert!(stage(&root, a, &source, "").is_err());
        fs::write(&source, b"%PDF-1.7").unwrap();
        stage(&root, a, &source, "a/b").unwrap();
        fs::write(&source, b"changed").unwrap();
        let list = waiting(&root, a).unwrap();
        assert_eq!(list[0]["title"], "a/b");
        let id = list[0]["id"].as_str().unwrap();
        assert!(waiting(&root, b).unwrap().is_empty());
        assert!(received(&root, a, "../").is_err());
        assert!(!path(&root, b, id).unwrap().exists());
        assert_eq!(fs::read(path(&root, a, id).unwrap()).unwrap(), b"%PDF-1.7");
        received(&root, a, id).unwrap();
        received(&root, a, id).unwrap();
        assert!(waiting(&root, a).unwrap().is_empty());
        assert_eq!(fs::read(&source).unwrap(), b"changed");
        fs::write(&source, b"%PDF-1.7").unwrap();
        for room in [a, a, b] { stage(&root, room, &source, "").unwrap() }
        assert_eq!((count(&root, a), count(&root, b)), (2, 1));
        forget(&root, a).unwrap();
        forget(&root, a).unwrap();
        assert_eq!((count(&root, a), count(&root, b)), (0, 1));
        fs::remove_dir_all(root).unwrap();
    }
}
