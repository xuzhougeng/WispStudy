//! The fonts of this computer that stand in for those a PDF names and does not carry (#920). A paper as CNKI hands
//! it out, set by Founder's system (`FZSSK--GBK1-0` for its Song, `FZHTK--GBK1-0` for its Hei), has none of its
//! Chinese fonts in the file. Drawn with the fourteen standard fonts alone, which is all the renderer has by
//! itself, its Chinese was blank, 「、」 a `d` and 「。」 a `†`: the letters Helvetica has at those numbers.
//!
//! What is decided here is which fonts to try, from what the file says of the one it wants: the character
//! collection it counts its letters by, its name, and whether it is bold. The renderer finds each letter in the
//! stand-in by its Unicode (the collection's own table, or the file's `ToUnicode`), so any font that has the
//! letters will do, and the widths stay the file's. Reading the fonts is `wisp_net::pages::interpreter`.
//!
//! Only a font of East Asia is stood in for: a Latin one goes to the standard fonts as before. A font whose
//! letters are counted by its own glyph numbers (`Identity`) with no `ToUnicode` beside it comes out right only
//! where the stand-in is that very font (SimSun on Windows); nothing in the file says what its numbers mean.

use crate::inplace::fonts::{Choice, face as face_of, folders, here};
use hayro_interpret::font::FallbackFontQuery;
use hayro_interpret::hayro_cmap::CidFamily;
use std::path::PathBuf;

/// What a font's letters are, as far as choosing a stand-in goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Script { Simplified, Traditional, Japanese, Korean }

// By sans and serif, as the tables of `inplace::fonts` are; `KAI` and `FANG` where a computer has those faces.
#[cfg(target_os = "macos")]
mod more {
    use super::Choice;
    pub const TRADITIONAL: [&[Choice]; 2] = [&[("STHeiti Light.ttc", "STHeitiTC-Light")], &[("Songti.ttc", "STSongti-TC-Regular")]];
    pub const KOREAN: [&[Choice]; 2] = [&[("AppleSDGothicNeo.ttc", "AppleSDGothicNeo-Regular")], &[("AppleMyungjo.ttf", ""), ("AppleSDGothicNeo.ttc", "AppleSDGothicNeo-Regular")]];
    // Kai and FangSong are fonts a Mac fetches when asked, not ones it comes with.
    pub const KAI: &[Choice] = &[];
    pub const FANG: &[Choice] = &[];
}

#[cfg(target_os = "windows")]
mod more {
    use super::Choice;
    pub const TRADITIONAL: [&[Choice]; 2] = [&[("msjh.ttc", "MicrosoftJhengHei")], &[("mingliu.ttc", "MingLiU"), ("msjh.ttc", "MicrosoftJhengHei")]];
    pub const KOREAN: [&[Choice]; 2] = [&[("malgun.ttf", "")], &[("batang.ttc", "Batang"), ("malgun.ttf", "")]];
    pub const KAI: &[Choice] = &[("simkai.ttf", "")];
    pub const FANG: &[Choice] = &[("simfang.ttf", "")];
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod more {
    use super::Choice;
    pub const TRADITIONAL: [&[Choice]; 2] = [&[("NotoSansCJK-Regular.ttc", "NotoSansCJKtc-Regular")], &[("NotoSerifCJK-Regular.ttc", "NotoSerifCJKtc-Regular"), ("NotoSansCJK-Regular.ttc", "NotoSansCJKtc-Regular")]];
    pub const KOREAN: [&[Choice]; 2] = [&[("NotoSansCJK-Regular.ttc", "NotoSansCJKkr-Regular")], &[("NotoSerifCJK-Regular.ttc", "NotoSerifCJKkr-Regular"), ("NotoSansCJK-Regular.ttc", "NotoSansCJKkr-Regular")]];
    pub const KAI: &[Choice] = &[];
    pub const FANG: &[Choice] = &[];
}

/// Words in a font's name (lower case) that say what its letters are, where the file names no collection.
const KOREAN: [&str; 10] = ["batang", "gulim", "dotum", "malgun", "myungjo", "myeongjo", "gungsuh", "hygo", "applesdgothic", "nanum"];
const JAPANESE: [&str; 14] = ["mincho", "ms-gothic", "msgothic", "ms-pgothic", "mspgothic", "meiryo", "kozmin", "kozgo", "hiramin", "hirakaku", "yugoth", "ryumin", "gothicbbb", "heisei"];
const TRADITIONAL: [&str; 9] = ["mingliu", "jhenghei", "dfkai", "songti-tc", "heititc", "pingfangtc", "pingfanghk", "cjktc", "msung"];
const SIMPLIFIED: [&str; 24] = ["simsun", "simhei", "simkai", "simfang", "fangsong", "kaiti", "yahei", "stsong", "stheiti", "stkaiti", "stxihei", "stzhongsong", "songti", "heiti", "pingfang", "hiraginosansgb", "sourcehan", "cjksc", "adobesong", "dengxian", "youyuan", "lisu", "yuanti", "gbk"];
/// Words that say a font has no serifs: Hei, Gothic and the round ones.
const SANS: [&str; 12] = ["hei", "gothic", "goth", "kozgo", "kakugo", "sans", "yuan", "gulim", "dotum", "malgun", "pingfang", "dengxian"];
/// Founder's faces without serifs, by the letters its names have for them after `FZ`: 黑体, 大黑, 细黑, 粗黑, 超粗黑,
/// 美黑, the two 等线 and the three 圆.
const FOUNDER_SANS: [&str; 12] = ["ht", "dht", "xh", "xh1", "ch", "cch", "mh", "zdx", "xdx", "y1", "y3", "y4"];

/// The face of Founder's a name is of, as the letters after `FZ`: `ss` of `FZSSK--GBK1-0` and of `FZSSJW--GB1-0`.
fn founder(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("fz")?;
    let stem = &rest[..rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len())];
    // What comes after the face: K of the GBK fonts, JW of the GB ones, F and S of the traditional ones.
    Some(["jw", "k", "f"].iter().find_map(|end| stem.strip_suffix(end)).filter(|face| !face.is_empty()).unwrap_or(stem))
}

/// The fonts to try for one a PDF names and does not carry, the likeliest first: files of this computer's font
/// folders (`file`) and the font meant of each. None for a font that is not one of East Asia.
pub fn choices(query: &FallbackFontQuery) -> Vec<(&'static str, &'static str)> {
    let names: Vec<String> = [&query.post_script_name, &query.font_name, &query.font_family].into_iter().flatten().map(|name| name.to_lowercase()).collect();
    let said = |words: &[&str]| names.iter().any(|name| words.iter().any(|word| name.contains(word)));
    let founder: Vec<&str> = names.iter().filter_map(|name| founder(name)).collect();
    let script = match query.character_collection.as_ref().map(|collection| &collection.family) {
        Some(CidFamily::AdobeGB1) => Script::Simplified,
        Some(CidFamily::AdobeCNS1) => Script::Traditional,
        Some(CidFamily::AdobeJapan1) => Script::Japanese,
        Some(CidFamily::AdobeKorea1) => Script::Korean,
        // No collection that says: the name, which a Chinese program may have written in Chinese.
        _ if said(&KOREAN) => Script::Korean,
        _ if said(&JAPANESE) => Script::Japanese,
        _ if said(&TRADITIONAL) => Script::Traditional,
        _ if !founder.is_empty() || said(&SIMPLIFIED) || names.iter().any(|name| !name.is_ascii()) => Script::Simplified,
        _ => return vec![],
    };
    // Body text is Song unless the name says otherwise: the descriptor's flags of such files say little. `Heisei`
    // is a maker's name with `hei` in it, over a Mincho as over a Gothic.
    let hei = names.iter().any(|name| SANS.iter().any(|word| name.replace("heisei", "").contains(word)));
    let serif = usize::from(!(hei || founder.iter().any(|face| FOUNDER_SANS.contains(face))));
    let bold = usize::from(query.is_bold || query.font_weight >= 600);
    let mut out: Vec<Choice> = vec![];
    match script {
        Script::Simplified => {
            if said(&["kai"]) || founder.contains(&"kt") { out.extend(more::KAI) }
            if said(&["fangsong", "simfang"]) || founder.contains(&"fs") { out.extend(more::FANG) }
        }
        Script::Traditional => out.extend(more::TRADITIONAL[serif]),
        Script::Japanese => out.extend(here::JAPANESE[serif][bold].iter().chain(here::JAPANESE[serif][0])),
        Script::Korean => out.extend(more::KOREAN[serif]),
    }
    // Chinese fonts last for every script: they hold the Chinese letters of the others, which is most of a page.
    out.extend(here::CHINESE[serif][bold].iter().chain(here::CHINESE[serif][0]).chain(here::CHINESE[1 - serif][0]));
    let mut seen = vec![];
    out.retain(|choice| !seen.contains(choice) && { seen.push(*choice); true });
    out
}

/// Where a font file of `choices` is on this computer, if it is.
pub fn file(name: &str) -> Option<PathBuf> {
    folders().into_iter().map(|folder| folder.join(name)).find(|path| path.is_file())
}

/// Which font of a file's bytes is the one `choices` means (the number a renderer is given with the bytes); none
/// when the bytes are no font.
pub fn face(data: &[u8], name: &str) -> Option<u32> {
    let index = face_of(data, name);
    ttf_parser::Face::parse(data, index).is_ok().then_some(index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hayro_interpret::hayro_cmap::CharacterCollection;

    fn asked(name: &str, family: Option<CidFamily>) -> FallbackFontQuery {
        FallbackFontQuery { post_script_name: Some(name.to_string()), character_collection: family.map(|family| CharacterCollection { family, supplement: 2 }), ..FallbackFontQuery::default() }
    }

    #[test]
    fn founder_names_say_their_face() {
        assert_eq!(founder("fzssk--gbk1-0"), Some("ss"));
        assert_eq!(founder("fzssjw--gb1-0"), Some("ss"));
        assert_eq!(founder("fzhtk--gbk1-0"), Some("ht"));
        assert_eq!(founder("fzdhtjw--gb1-0"), Some("dht"));
        assert_eq!(founder("fzy1jw--gb1-0"), Some("y1"));
        assert_eq!(founder("fzktk--gbk1-0"), Some("kt"));
        assert_eq!(founder("simsun"), None);
    }

    #[test]
    fn a_chinese_font_gets_song_and_a_hei_gets_hei() {
        let song = choices(&asked("FZSSK--GBK1-0", Some(CidFamily::AdobeGB1)));
        let hei = choices(&asked("FZHTK--GBK1-0", Some(CidFamily::AdobeGB1)));
        assert_eq!(song.first(), here::CHINESE[1][0].first());
        assert_eq!(hei.first(), here::CHINESE[0][0].first());
        // Each ends in the other kind, so that a computer with one of them still draws the letters.
        assert!(song.contains(here::CHINESE[0][0].first().unwrap()) && hei.contains(here::CHINESE[1][0].first().unwrap()));
        assert_eq!(choices(&asked("SimHei", Some(CidFamily::AdobeGB1))).first(), here::CHINESE[0][0].first());
        // A collection alone is enough, and so is a name where no collection says.
        assert_eq!(choices(&asked("ABCDEF", Some(CidFamily::AdobeGB1))).first(), here::CHINESE[1][0].first());
        assert_eq!(choices(&asked("SimSun", Some(CidFamily::AdobeIdentity))).first(), here::CHINESE[1][0].first());
        assert_eq!(choices(&asked("宋体", None)).first(), here::CHINESE[1][0].first());
        let bold = FallbackFontQuery { is_bold: true, ..asked("STSong-Light", Some(CidFamily::AdobeGB1)) };
        assert_eq!(choices(&bold).first(), here::CHINESE[1][1].first());
    }

    #[test]
    fn the_other_scripts_get_their_own_first() {
        assert_eq!(choices(&asked("MingLiU", Some(CidFamily::AdobeCNS1))).first(), more::TRADITIONAL[1].first());
        assert_eq!(choices(&asked("MS-Mincho", None)).first(), here::JAPANESE[1][0].first());
        assert_eq!(choices(&asked("KozGoPro-Medium", Some(CidFamily::AdobeJapan1))).first(), here::JAPANESE[0][0].first());
        assert_eq!(choices(&asked("HeiseiMin-W3", None)).first(), here::JAPANESE[1][0].first());
        assert_eq!(choices(&asked("HeiseiKakuGo-W5", None)).first(), here::JAPANESE[0][0].first());
        assert_eq!(choices(&asked("Batang", Some(CidFamily::AdobeKorea1))).first(), more::KOREAN[1].first());
        // Each still ends in a Chinese font, for the letters they share.
        assert!(choices(&asked("Batang", None)).contains(here::CHINESE[1][0].first().unwrap()));
    }

    #[test]
    fn a_latin_font_is_left_to_the_standard_fonts() {
        assert!(choices(&asked("TimesNewRomanPSMT", Some(CidFamily::AdobeIdentity))).is_empty());
        assert!(choices(&asked("ArialMT", None)).is_empty());
        assert!(choices(&FallbackFontQuery::default()).is_empty());
    }

    #[test]
    fn no_choice_is_listed_twice() {
        for query in [asked("FZSSK--GBK1-0", Some(CidFamily::AdobeGB1)), asked("MS-Gothic", None), asked("Gulim", None), asked("MingLiU", None)] {
            let found = choices(&query);
            assert!(found.iter().enumerate().all(|(at, choice)| !found[..at].contains(choice)), "{found:?}");
        }
    }
}
