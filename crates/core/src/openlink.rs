//! 回到窗口的链接: `wisp-study://open?library=…&paper=…&page=…` (or `&figure=…`), an address an agent outside the
//! window writes beside what it cites from a library. The system hands it to the app (macOS: the bundle's
//! `CFBundleURLTypes` in `scripts/package-macos.sh`; Windows: the `wisp-study` class `scripts/wisp-study.iss` registers),
//! which opens the library at the paper, at its page, or at a figure of the 图片库 (`src/open_file.rs`).
//!
//! Nothing is in the address but ids and a page: what it opens is read from the library when it is opened, so an old
//! link to a paper since moved or trashed says so in the window and does nothing else.

use crate::lookup::encode;

pub const SCHEME: &str = "wisp-study";

/// What a link opens: a library, and in it a paper (at a page, from 1; 0 for none) or a figure.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    /// The library's id or name, as `tools` takes it.
    pub library: String,
    pub paper: String,
    pub page: usize,
    pub figure: String,
}

/// A paper of a library, at a page if one is given.
pub fn paper(library: &str, paper: &str, page: Option<usize>) -> String {
    let page = page.filter(|page| *page > 0).map(|page| format!("&page={page}")).unwrap_or_default();
    format!("{SCHEME}://open?library={}&paper={}{page}", encode(library), encode(paper))
}

/// A figure of a library's 图片库.
pub fn figure(library: &str, figure: &str) -> String {
    format!("{SCHEME}://open?library={}&figure={}", encode(library), encode(figure))
}

/// Whether an address is one of these, whatever it asks. A file's path is asked too, so its first letters are taken
/// with `get`: a Chinese letter across the scheme's length (`D:\abcd\张.pdf`) is no place to cut it.
pub fn is_link(address: &str) -> bool {
    address.get(..SCHEME.len()).is_some_and(|head| head.eq_ignore_ascii_case(SCHEME)) && address[SCHEME.len()..].starts_with(':')
}

/// What an address opens; `None` for one that is not of this scheme or names no library, or neither a paper nor a figure.
pub fn parse(address: &str) -> Option<Target> {
    if !is_link(address) { return None }
    let rest = &address[SCHEME.len() + 1..];
    let query = rest.split_once('?').map(|(_, query)| query).unwrap_or_default();
    let query = query.split('#').next().unwrap_or_default();
    let mut target = Target::default();
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = decode(value)?;
        match key {
            "library" => target.library = value,
            "paper" => target.paper = value,
            "page" => target.page = value.trim().parse().unwrap_or(0),
            "figure" => target.figure = value,
            _ => {}
        }
    }
    let named = |text: &str| !text.trim().is_empty();
    (named(&target.library) && (named(&target.paper) || named(&target.figure))).then_some(target)
}

/// `%XX` and `+` undone; `None` when what comes out is not UTF-8.
pub(crate) fn decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|pair| std::str::from_utf8(pair).ok()).and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
                continue;
            }
            (b'+', _) => out.push(b' '),
            (byte, _) => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_names_a_page_or_a_figure_and_reads_back() {
        let link = paper("L-1a2b", "P-3c4d", Some(5));
        assert_eq!(link, "wisp-study://open?library=L-1a2b&paper=P-3c4d&page=5");
        assert_eq!(parse(&link), Some(Target { library: "L-1a2b".into(), paper: "P-3c4d".into(), page: 5, figure: String::new() }));
        assert_eq!(paper("L-1", "P-2", Some(0)), "wisp-study://open?library=L-1&paper=P-2");
        assert_eq!(parse(&figure("L-1", "F-9")).unwrap().figure, "F-9");
        // A library named rather than given by id, as a model may write it, and in Chinese.
        let named = paper("拟南芥 根", "P-2", None);
        assert_eq!(parse(&named).unwrap().library, "拟南芥 根");
        assert_eq!(parse("wisp-study://open?library=%E6%A0%B9+%E5%B0%96&paper=P-2").unwrap().library, "根 尖");
        // The scheme is case-blind, `//` and a host may be left out, a fragment is no part of the query.
        assert_eq!(parse("WISP-STUDY:open?library=L&paper=P&page=x#top").unwrap(), Target { library: "L".into(), paper: "P".into(), page: 0, figure: String::new() });
        assert_eq!(parse("wisp-study:?library=L&paper=P").unwrap().paper, "P");
    }

    #[test]
    fn what_a_link_does_not_open() {
        assert!(parse("https://example.org/?library=L&paper=P").is_none());
        assert!(parse("wisp-studyx://open?library=L&paper=P").is_none());
        assert!(parse("wisp-study://open?paper=P").is_none());
        assert!(parse("wisp-study://open?library=L").is_none());
        assert!(parse("wisp-study://open?library=L&paper=%FF").is_none());
        // A stray `%` is kept as it is.
        assert_eq!(parse("wisp-study://open?library=L&paper=50%").unwrap().paper, "50%");
        assert_eq!(parse("wisp-study://open?library=L&paper=a%zz").unwrap().paper, "a%zz");
        assert!(is_link("wisp-study://x") && !is_link("wisp-study") && !is_link("/Users/a/wisp-study.pdf"));
        // Paths whose first Chinese letter meets the scheme's tenth byte, as Explorer hands them over (#670).
        for path in [r"D:\abcd\张.pdf", r"D:\paper\张.pdf", r"D:\ab\张三.pdf", "abcdefgh张", "wisp-stud张"] {
            assert!(!is_link(path) && parse(path).is_none(), "{path}");
        }
    }
}
