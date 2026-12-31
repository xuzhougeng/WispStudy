//! The data folder moved to another place: 设置 › 通用's 更改… takes the libraries along. What goes is what is the
//! app's in the folder (`own`): every library's folder and the few things kept beside them (`BESIDE`). Anything
//! else stays, since the folder may be one the person chose with their own things in it.
//!
//! On one disk each entry is renamed, which takes no time. Onto another disk it is copied whole first and the
//! original goes only once everything is there and the caller says so (`Moved::originals`, `clear`): until then
//! the old folder is as it was, so a copy that fails, or an app that ends meanwhile, loses nothing. What a move that
//! ended halfway left in the new place is under a name of its own (`PARTIAL`) and is cleared away by the next.
//!
//! A stored file that two libraries have (复制到文献库) is on the disk once (`store::copy_shared`: a clone, or a
//! second name of the same file). Renaming keeps that. Copying file by file would write each of them out, and the
//! libraries would take more room in the new place than in the old; so stored files that say the same are written
//! once there too and given to the others the way `copy_shared` gives them (`Sharing`).
//!
//! Nothing here closes a library: the caller sees to it that none is open, in this process or another.

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What lies beside the libraries in the data folder and is the app's: removed libraries, the person's citation
/// styles, what waits for a phone. A new thing kept in the data folder is named here, or a move leaves it behind.
pub const BESIDE: [&str; 3] = ["removed", crate::csl::FOLDER, ".phone"];

/// The end of an entry's name while it is being copied.
const PARTIAL: &str = ".wisp-moving";

/// What a move that ended halfway (the app quit while it copied) left in `to` goes. Before a folder is asked what
/// it holds: half a library has its `library.json` and would be taken for one.
pub fn sweep(to: &Path) {
    for stale in std::fs::read_dir(to).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.to_string_lossy().ends_with(PARTIAL)) { remove(&stale).ok(); }
}

/// What of `root` is the app's, and so moves with it: the folders of its libraries and what is kept beside them.
pub fn own(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else { return vec![] };
    let mut found: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).filter(|path| path.join(crate::libraries::INFO_FILE).is_file() || path.file_name().and_then(|name| name.to_str()).is_some_and(|name| BESIDE.contains(&name))).collect();
    found.sort();
    found
}

/// What a move did.
#[derive(Debug, Default, PartialEq)]
pub struct Moved {
    /// How many libraries are in the new place.
    pub libraries: usize,
    /// The entries that were copied (another disk): still in the old place, to be cleared once the new one is in use.
    pub originals: Vec<PathBuf>,
    /// Stored files that were not written again while copying: another in the new place says the same.
    pub shared: usize,
}

/// Which stored files of a copy say the same, so that the new place holds each once. Only files a library keeps
/// under `papers/` and `figures/` are looked at: those are never written where they stand, which is what makes a
/// second name of one safe (`store::copy_shared`). A file is read to be told apart only when another has its length.
#[derive(Default)]
struct Sharing {
    /// The lengths more than one stored file has.
    twice: HashSet<u64>,
    /// The first file copied of each content, where it stands in the new place.
    first: HashMap<(u64, [u8; 32]), PathBuf>,
    shared: usize,
}

impl Sharing {
    fn of(entries: &[PathBuf]) -> Sharing {
        let mut lengths: HashMap<u64, usize> = HashMap::new();
        for entry in entries { stored_lengths(entry, false, &mut lengths); }
        Sharing { twice: lengths.into_iter().filter(|(_, count)| *count > 1).map(|(length, _)| length).collect(), ..Default::default() }
    }

    /// An entry copied as `partial` now stands as `dest`: so do the files of it kept as the first of their content.
    fn named(&mut self, partial: &Path, dest: &Path) {
        for path in self.first.values_mut() {
            if let Ok(rest) = path.strip_prefix(partial) { *path = dest.join(rest) }
        }
    }
}

/// A folder of stored files, by its name.
fn stores(name: &std::ffi::OsStr) -> bool {
    name == "papers" || name == crate::figure::FOLDER
}

fn stored_lengths(path: &Path, stored: bool, lengths: &mut HashMap<u64, usize>) {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return };
    if meta.is_dir() {
        let stored = stored || path.file_name().is_some_and(stores);
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() { stored_lengths(&entry.path(), stored, lengths); }
    } else if stored && meta.is_file() && meta.len() > 0 {
        *lengths.entry(meta.len()).or_default() += 1;
    }
}

fn digest(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut hasher)?;
    Ok(hasher.finalize().into())
}

/// Move what is the app's from `from` into `to`. `progress` hears the bytes in place and the bytes in all, now and
/// then. On an error everything is back in `from` and `to` holds nothing of it.
pub fn move_all(from: &Path, to: &Path, progress: &dyn Fn(u64, u64)) -> Result<Moved> {
    move_with(from, to, &|a, b| std::fs::rename(a, b), progress)
}

/// `move_all` with the renaming given, so that a test can have it fail as it does between two disks.
fn move_with(from: &Path, to: &Path, rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>, progress: &dyn Fn(u64, u64)) -> Result<Moved> {
    if from == to { bail!("新的数据目录就是现在的数据目录。") }
    let entries = own(from);
    // A folder inside a library, or inside what else goes, would be moved into itself.
    if let Some(inside) = entries.iter().find(|entry| to.starts_with(entry)) { bail!("新的数据目录在「{}」里面，它自己也要搬走。请选别的文件夹。", name_of(inside)) }
    std::fs::create_dir_all(to).with_context(|| format!("无法建立文件夹 {}", to.display()))?;
    sweep(to);
    if let Some(taken) = entries.iter().find(|entry| to.join(name_of(entry)).exists()) { bail!("新的数据目录里已经有「{}」，没有移动。", name_of(taken)) }
    let sizes: Vec<u64> = entries.iter().map(|entry| crate::storage::size_of(entry)).collect();
    let total: u64 = sizes.iter().sum();
    let (mut done, mut placed): (u64, Vec<(PathBuf, PathBuf, bool)>) = (0, vec![]);
    // Made when the first entry has to be copied: renaming needs none of it.
    let mut sharing: Option<Sharing> = None;
    progress(0, total);
    for (entry, size) in entries.iter().zip(&sizes) {
        let dest = to.join(name_of(entry));
        let copied = match rename(entry, &dest) {
            Ok(()) => Ok(false),
            // Another disk (or a system that will not rename it): copied under a name of its own, then named.
            Err(_) => {
                let partial = to.join(format!("{}{PARTIAL}", name_of(entry)));
                let sharing = sharing.get_or_insert_with(|| Sharing::of(&entries));
                copy_tree(entry, &partial, sharing, &mut |bytes| progress(done + bytes, total)).and_then(|()| Ok(std::fs::rename(&partial, &dest)?)).map(|()| sharing.named(&partial, &dest)).map(|()| true).inspect_err(|_| { remove(&partial).ok(); })
            }
        };
        match copied {
            Ok(copied) => placed.push((entry.clone(), dest, copied)),
            Err(err) => {
                // Back to how it was: what was copied goes, what was renamed is named back.
                for (source, dest, copied) in placed.iter().rev() {
                    if *copied { remove(dest).ok(); } else { rename(dest, source).ok(); }
                }
                // The one reason a person can do something about is said as itself, not as the system's words for it.
                let full = err.chain().any(|cause| cause.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::StorageFull));
                if full { bail!("没有移动，文献库都还在原处：新位置所在的磁盘空间不够，需要约 {}。", crate::storage::human(total)) }
                return Err(err).context("没有移动，文献库都还在原处");
            }
        }
        done += size;
        progress(done, total);
    }
    let libraries = placed.iter().filter(|(_, dest, _)| dest.join(crate::libraries::INFO_FILE).is_file()).count();
    Ok(Moved { libraries, originals: placed.into_iter().filter(|(_, _, copied)| *copied).map(|(source, ..)| source).collect(), shared: sharing.map_or(0, |sharing| sharing.shared) })
}

/// The originals of what was copied go, now that the new place is the one in use. Those that would not go are
/// given back: the person may clear them away by hand.
pub fn clear(originals: &[PathBuf]) -> Vec<PathBuf> {
    originals.iter().filter(|path| remove(path).is_err()).cloned().collect()
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default()
}

/// A file or a folder with all in it; a link goes as itself.
fn remove(path: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(path)?.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }
}

/// Copy a file, or a folder with all in it, to `dest`, which is not there yet. `copied` hears the bytes of this
/// entry copied so far.
fn copy_tree(source: &Path, dest: &Path, sharing: &mut Sharing, copied: &mut dyn FnMut(u64)) -> Result<()> {
    let mut bytes = 0;
    copy_into(source, dest, false, sharing, &mut bytes, copied)
}

fn copy_into(source: &Path, dest: &Path, stored: bool, sharing: &mut Sharing, bytes: &mut u64, copied: &mut dyn FnMut(u64)) -> Result<()> {
    let meta = std::fs::symlink_metadata(source).with_context(|| format!("无法读取 {}", source.display()))?;
    if meta.is_dir() {
        std::fs::create_dir(dest).with_context(|| format!("无法建立文件夹 {}", dest.display()))?;
        let stored = stored || source.file_name().is_some_and(stores);
        for entry in std::fs::read_dir(source).with_context(|| format!("无法读取 {}", source.display()))? {
            let entry = entry?;
            copy_into(&entry.path(), &dest.join(entry.file_name()), stored, sharing, bytes, copied)?;
        }
        return Ok(());
    }
    // A stored file whose length another has: the same content is in the new place once.
    let key = if stored && meta.is_file() && sharing.twice.contains(&meta.len()) { Some((meta.len(), digest(source).with_context(|| format!("无法读取 {}", source.display()))?)) } else { None };
    match key.as_ref().and_then(|key| sharing.first.get(key)) {
        Some(first) => {
            let how = crate::store::copy_shared(first, dest).with_context(|| format!("无法复制 {}", source.display()))?;
            if how != crate::store::Copied::Written { sharing.shared += 1 }
            *bytes += meta.len();
        }
        None => {
            *bytes += std::fs::copy(source, dest).with_context(|| format!("无法复制 {}", source.display()))?;
            if let Some(key) = key { sharing.first.insert(key, dest.to_path_buf()); }
        }
    }
    copied(*bytes);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A data folder with two libraries, a removed one, a style, and a file of the person's own.
    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("wisp-relocate-{name}-{}", crate::model::new_id("T")));
        for library in ["L1", "L2"] {
            std::fs::create_dir_all(root.join(library).join("papers")).unwrap();
            std::fs::write(root.join(library).join(crate::libraries::INFO_FILE), format!(r#"{{"id":"{library}","name":"库 {library}"}}"#)).unwrap();
            std::fs::write(root.join(library).join("papers").join("a.pdf"), "0123456789").unwrap();
        }
        std::fs::create_dir_all(root.join("removed").join("L0-1")).unwrap();
        std::fs::create_dir_all(root.join(crate::csl::FOLDER)).unwrap();
        std::fs::write(root.join(crate::csl::FOLDER).join("mine.csl"), "<style/>").unwrap();
        std::fs::create_dir_all(root.join("Thesis")).unwrap();
        std::fs::write(root.join("notes.txt"), "mine").unwrap();
        root
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        names
    }

    fn across(_: &Path, _: &Path) -> std::io::Result<()> {
        Err(std::io::Error::other("another disk"))
    }

    #[test]
    fn what_is_the_apps_moves_and_the_persons_own_stays() {
        let from = folder("same");
        let to = from.with_extension("to");
        let heard = RefCell::new(vec![]);
        let moved = move_all(&from, &to, &|done, total| heard.borrow_mut().push((done, total))).unwrap();
        assert_eq!(moved, Moved { libraries: 2, originals: vec![], shared: 0 });
        assert_eq!((names(&to), names(&from)), (vec!["L1".to_string(), "L2".into(), "removed".into(), "styles".into()], vec!["Thesis".to_string(), "notes.txt".into()]));
        assert_eq!(std::fs::read_to_string(to.join("L2").join("papers").join("a.pdf")).unwrap(), "0123456789");
        // It ends on all of it.
        let heard = heard.into_inner();
        assert!(heard.first() == Some(&(0, heard[0].1)) && heard.last().is_some_and(|(done, total)| done == total && *total > 0));
        // The same place, and a place inside what goes, are refused before anything moves.
        assert!(move_all(&to, &to, &|_, _| ()).is_err());
        assert!(move_all(&to, &to.join("L1").join("new"), &|_, _| ()).is_err() && to.join("L1").join("papers").is_dir());
        // A folder inside the data folder that is no library's is a place like any other.
        let inner = to.join("WispStudy");
        assert_eq!(move_all(&to, &inner, &|_, _| ()).unwrap().libraries, 2);
        assert_eq!(names(&to), ["WispStudy"]);
        std::fs::remove_dir_all(&from).ok();
        std::fs::remove_dir_all(&to).ok();
    }

    #[test]
    fn onto_another_disk_it_is_copied_and_the_originals_go_when_told() {
        let from = folder("copy");
        let to = from.with_extension("to");
        // Left by a move that ended halfway: cleared away.
        std::fs::create_dir_all(to.join(format!("L1{PARTIAL}")).join("papers")).unwrap();
        let moved = move_with(&from, &to, &across, &|_, _| ()).unwrap();
        // Both libraries hold `a.pdf` with the same words: written once, and the second given the first's.
        assert_eq!((moved.libraries, moved.originals.len(), moved.shared), (2, 4, 1));
        assert_eq!(std::fs::read_to_string(to.join("L2").join("papers").join("a.pdf")).unwrap(), "0123456789");
        assert_eq!(names(&to), ["L1", "L2", "removed", "styles"]);
        // Until told, the old place is whole.
        assert_eq!(names(&from), ["L1", "L2", "Thesis", "notes.txt", "removed", "styles"]);
        assert!(clear(&moved.originals).is_empty());
        assert_eq!(names(&from), ["Thesis", "notes.txt"]);
        std::fs::remove_dir_all(&from).ok();
        std::fs::remove_dir_all(&to).ok();
    }

    #[test]
    fn a_move_that_fails_leaves_everything_where_it_was() {
        // The new place has one of the names already: refused before anything moves.
        let from = folder("taken");
        let to = from.with_extension("to");
        std::fs::create_dir_all(to.join("L2")).unwrap();
        assert!(move_all(&from, &to, &|_, _| ()).unwrap_err().to_string().contains("L2"));
        assert_eq!((names(&from).len(), names(&to)), (6, vec!["L2".to_string()]));
        std::fs::remove_dir_all(&to).ok();
        // Renamed entries are named back when a later one cannot go: the first is renamed, the second can be neither
        // renamed nor copied (its copy's name is taken by a file).
        let calls = RefCell::new(0);
        let once = |a: &Path, b: &Path| {
            *calls.borrow_mut() += 1;
            if *calls.borrow() == 2 { return across(a, b) }
            std::fs::rename(a, b)
        };
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("blocker"), "").unwrap();
        // The stale-copy sweep must not be what makes room: the blocker is put there by the failing rename itself.
        let blocked = |a: &Path, b: &Path| {
            let result = once(a, b);
            if result.is_err() { std::fs::write(to.join(format!("L2{PARTIAL}")), "").unwrap(); }
            result
        };
        assert!(move_with(&from, &to, &blocked, &|_, _| ()).is_err());
        assert_eq!(names(&from), ["L1", "L2", "Thesis", "notes.txt", "removed", "styles"]);
        assert_eq!(names(&to), ["blocker"]);
        assert_eq!(std::fs::read_to_string(from.join("L1").join("papers").join("a.pdf")).unwrap(), "0123456789");
        std::fs::remove_dir_all(&from).ok();
        std::fs::remove_dir_all(&to).ok();
    }

    #[test]
    fn only_stored_files_that_say_the_same_share_their_bytes() {
        let from = folder("share");
        let to = from.with_extension("to");
        // As long as `a.pdf` and saying something else; and two files outside `papers/` that say the same.
        std::fs::write(from.join("L1").join("papers").join("b.pdf"), "abcdefghij").unwrap();
        std::fs::create_dir_all(from.join("L1").join(crate::figure::FOLDER)).unwrap();
        std::fs::write(from.join("L1").join(crate::figure::FOLDER).join("f.png"), "0123456789").unwrap();
        std::fs::write(from.join("L1").join("notes.md"), "same words").unwrap();
        std::fs::write(from.join("L2").join("notes.md"), "same words").unwrap();
        let moved = move_with(&from, &to, &across, &|_, _| ()).unwrap();
        // L1's figure and L2's paper are given L1's paper; `b.pdf` and the notes are written.
        assert_eq!(moved.shared, 2);
        for (file, says) in [("L1/papers/a.pdf", "0123456789"), ("L1/papers/b.pdf", "abcdefghij"), ("L1/figures/f.png", "0123456789"), ("L2/papers/a.pdf", "0123456789"), ("L2/notes.md", "same words")] {
            assert_eq!(std::fs::read_to_string(to.join(file)).unwrap(), says, "{file}");
        }
        // A second name of a file is told apart from a file of its own by what the system counts.
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(std::fs::metadata(to.join("L1").join("notes.md")).unwrap().nlink(), 1);
        }
        std::fs::remove_dir_all(&from).ok();
        std::fs::remove_dir_all(&to).ok();
    }
}
