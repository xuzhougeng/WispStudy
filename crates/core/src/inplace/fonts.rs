//! What a translated PDF is set in: fonts of this computer, only the letters used of them put into the file, so that it
//! reads the same on any other. A letter one font does not have is looked for in the next.

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use subsetter::GlyphRemapper;

/// How words are set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Style { pub serif: bool, pub bold: bool, pub italic: bool }

/// A letter of a font: which font, its number in the file's own, and how wide it is at size 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Letter { pub font: usize, pub glyph: u16, pub width: f32 }

struct Font {
    data: Vec<u8>,
    index: u32,
    known: HashMap<char, Option<(u16, f32)>>,
    remapper: GlyphRemapper,
    /// By its number in the subset: the character it stands for and its width in thousandths.
    used: BTreeMap<u16, (char, f32)>,
}

/// A font's file, and the font of it that is meant where it holds several.
pub(crate) type Choice = (&'static str, &'static str);

#[cfg(target_os = "macos")]
pub(crate) mod here {
    use super::Choice;
    pub const FOLDERS: [&str; 3] = ["/System/Library/Fonts/Supplemental", "/System/Library/Fonts", "/Library/Fonts"];
    pub const LATIN: [[&[Choice]; 4]; 2] = [
        [&[("Arial.ttf", "")], &[("Arial Bold.ttf", "")], &[("Arial Italic.ttf", "")], &[("Arial Bold Italic.ttf", "")]],
        [&[("Times New Roman.ttf", "")], &[("Times New Roman Bold.ttf", "")], &[("Times New Roman Italic.ttf", "")], &[("Times New Roman Bold Italic.ttf", "")]],
    ];
    pub const CHINESE: [[&[Choice]; 2]; 2] = [
        [&[("Hiragino Sans GB.ttc", "HiraginoSansGB-W3"), ("STHeiti Light.ttc", "STHeitiSC-Light")], &[("Hiragino Sans GB.ttc", "HiraginoSansGB-W6"), ("STHeiti Medium.ttc", "STHeitiSC-Medium")]],
        [&[("Songti.ttc", "STSongti-SC-Regular"), ("STHeiti Light.ttc", "STHeitiSC-Light")], &[("Songti.ttc", "STSongti-SC-Bold"), ("STHeiti Medium.ttc", "STHeitiSC-Medium")]],
    ];
    pub const JAPANESE: [[&[Choice]; 2]; 2] = [
        [&[("ヒラギノ角ゴシック W3.ttc", "HiraginoSans-W3")], &[("ヒラギノ角ゴシック W6.ttc", "HiraginoSans-W6")]],
        [&[("ヒラギノ明朝 ProN.ttc", "HiraMinProN-W3")], &[("ヒラギノ明朝 ProN.ttc", "HiraMinProN-W6")]],
    ];
    pub const REST: &[Choice] = &[("STIXTwoText.ttf", ""), ("STIXTwoMath.otf", ""), ("Apple Symbols.ttf", ""), ("Arial Unicode.ttf", "")];
}

#[cfg(target_os = "windows")]
pub(crate) mod here {
    use super::Choice;
    pub const FOLDERS: [&str; 1] = ["C:\\Windows\\Fonts"];
    pub const LATIN: [[&[Choice]; 4]; 2] = [
        [&[("arial.ttf", "")], &[("arialbd.ttf", "")], &[("ariali.ttf", "")], &[("arialbi.ttf", "")]],
        [&[("times.ttf", "")], &[("timesbd.ttf", "")], &[("timesi.ttf", "")], &[("timesbi.ttf", "")]],
    ];
    // SimSun has no bold of its own: a title is set in Hei, as Chinese journals do.
    pub const CHINESE: [[&[Choice]; 2]; 2] = [
        [&[("msyh.ttc", "MicrosoftYaHei"), ("simhei.ttf", ""), ("simsun.ttc", "SimSun")], &[("msyhbd.ttc", "MicrosoftYaHei-Bold"), ("simhei.ttf", "")]],
        [&[("simsun.ttc", "SimSun"), ("msyh.ttc", "MicrosoftYaHei")], &[("simhei.ttf", ""), ("msyhbd.ttc", "MicrosoftYaHei-Bold")]],
    ];
    pub const JAPANESE: [[&[Choice]; 2]; 2] = [
        [&[("YuGothR.ttc", "YuGothic-Regular"), ("msgothic.ttc", "MS-Gothic")], &[("YuGothB.ttc", "YuGothic-Bold"), ("msgothic.ttc", "MS-Gothic")]],
        [&[("yumin.ttf", ""), ("msmincho.ttc", "MS-Mincho"), ("YuGothR.ttc", "YuGothic-Regular")], &[("yumindb.ttf", ""), ("YuGothB.ttc", "YuGothic-Bold"), ("msmincho.ttc", "MS-Mincho")]],
    ];
    pub const REST: &[Choice] = &[("cambria.ttc", "CambriaMath"), ("seguisym.ttf", ""), ("segoeui.ttf", ""), ("msyh.ttc", "MicrosoftYaHei")];
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) mod here {
    use super::Choice;
    pub const FOLDERS: [&str; 6] = ["/usr/share/fonts/opentype/noto", "/usr/share/fonts/noto-cjk", "/usr/share/fonts/google-noto-cjk", "/usr/share/fonts/truetype/liberation", "/usr/share/fonts/truetype/dejavu", "/usr/share/fonts/liberation"];
    pub const LATIN: [[&[Choice]; 4]; 2] = [
        [&[("LiberationSans-Regular.ttf", ""), ("DejaVuSans.ttf", "")], &[("LiberationSans-Bold.ttf", ""), ("DejaVuSans-Bold.ttf", "")], &[("LiberationSans-Italic.ttf", "")], &[("LiberationSans-BoldItalic.ttf", "")]],
        [&[("LiberationSerif-Regular.ttf", ""), ("DejaVuSerif.ttf", "")], &[("LiberationSerif-Bold.ttf", ""), ("DejaVuSerif-Bold.ttf", "")], &[("LiberationSerif-Italic.ttf", "")], &[("LiberationSerif-BoldItalic.ttf", "")]],
    ];
    pub const CHINESE: [[&[Choice]; 2]; 2] = [
        [&[("NotoSansCJK-Regular.ttc", "NotoSansCJKsc-Regular")], &[("NotoSansCJK-Bold.ttc", "NotoSansCJKsc-Bold")]],
        [&[("NotoSerifCJK-Regular.ttc", "NotoSerifCJKsc-Regular"), ("NotoSansCJK-Regular.ttc", "NotoSansCJKsc-Regular")], &[("NotoSerifCJK-Bold.ttc", "NotoSerifCJKsc-Bold"), ("NotoSansCJK-Bold.ttc", "NotoSansCJKsc-Bold")]],
    ];
    pub const JAPANESE: [[&[Choice]; 2]; 2] = [
        [&[("NotoSansCJK-Regular.ttc", "NotoSansCJKjp-Regular")], &[("NotoSansCJK-Bold.ttc", "NotoSansCJKjp-Bold")]],
        [&[("NotoSerifCJK-Regular.ttc", "NotoSerifCJKjp-Regular"), ("NotoSansCJK-Regular.ttc", "NotoSansCJKjp-Regular")], &[("NotoSerifCJK-Bold.ttc", "NotoSerifCJKjp-Bold"), ("NotoSansCJK-Bold.ttc", "NotoSansCJKjp-Bold")]],
    ];
    pub const REST: &[Choice] = &[("DejaVuSans.ttf", "")];
}

/// The folders fonts are in: the system's, and on Windows the person's own.
pub(crate) fn folders() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = here::FOLDERS.iter().map(PathBuf::from).collect();
    if let Some(root) = std::env::var_os("SystemRoot").filter(|_| cfg!(windows)) { out.insert(0, PathBuf::from(root).join("Fonts")) }
    out
}

/// Which font of a file is the one called `name` (its PostScript name): the first where it holds one only, none is
/// named, or none is called so.
pub(crate) fn face(data: &[u8], name: &str) -> u32 {
    let count = ttf_parser::fonts_in_collection(data).unwrap_or(1);
    let called = |index: u32| ttf_parser::Face::parse(data, index).is_ok_and(|face| face.names().into_iter().any(|said| said.name_id == ttf_parser::name_id::POST_SCRIPT_NAME && said.to_string().as_deref() == Some(name)));
    if name.is_empty() { 0 } else { (0..count).find(|index| called(*index)).unwrap_or(0) }
}

fn load((file, name): Choice) -> Option<Font> {
    let data = folders().iter().find_map(|folder| std::fs::read(folder.join(file)).ok())?;
    let index = face(&data, name);
    let face = ttf_parser::Face::parse(&data, index).ok()?;
    // One its maker lets nobody put into a file.
    if face.permissions() == Some(ttf_parser::Permissions::Restricted) { return None }
    Some(Font { data, index, known: HashMap::new(), remapper: GlyphRemapper::new(), used: BTreeMap::new() })
}

/// The fonts of a file being written, each loaded when it is first needed.
pub(super) struct Fonts {
    japanese: bool,
    loaded: Vec<(Choice, Option<Font>)>,
    found: HashMap<(char, bool, Style), Option<Letter>>,
}

impl Fonts {
    pub fn new(to: &str) -> Fonts {
        Fonts { japanese: to == "ja", loaded: vec![], found: HashMap::new() }
    }

    /// Whether there is a font here for the language at all.
    pub fn ready(&mut self, to: &str) -> bool {
        let (sample, wide) = match to { "zh" => ('译', true), "ja" => ('訳', true), _ => ('a', false) };
        self.letter(sample, wide, Style { serif: true, ..Style::default() }).is_some()
    }

    /// The letter a character is set in; `wide`: a mark both scripts have is the Chinese one.
    pub fn letter(&mut self, c: char, wide: bool, style: Style) -> Option<Letter> {
        if let Some(known) = self.found.get(&(c, wide, style)) { return *known }
        let (serif, face) = (usize::from(style.serif), usize::from(style.bold) + 2 * usize::from(style.italic));
        let latin = here::LATIN[serif][face].iter().chain(here::LATIN[serif][0]);
        let (own, other) = if self.japanese { (&here::JAPANESE, &here::CHINESE) } else { (&here::CHINESE, &here::JAPANESE) };
        let far = own[serif][usize::from(style.bold)].iter().chain(other[serif][usize::from(style.bold)]);
        let order: Vec<Choice> = if wide { far.chain(latin).copied().collect() } else { latin.chain(far).copied().collect() };
        let letter = order.into_iter().chain(here::REST.iter().copied()).find_map(|choice| {
            let font = match self.loaded.iter().position(|(known, _)| *known == choice) {
                Some(at) => at,
                None => { self.loaded.push((choice, load(choice))); self.loaded.len() - 1 }
            };
            let (glyph, width) = self.loaded[font].1.as_mut()?.find(c)?;
            Some(Letter { font, glyph, width })
        });
        self.found.insert((c, wide, style), letter);
        letter
    }

    /// The number a letter has in the file; it is part of it from now on.
    pub fn used(&mut self, letter: Letter, c: char) -> u16 {
        let Some(font) = self.loaded[letter.font].1.as_mut() else { return 0 };
        let glyph = font.remapper.remap(letter.glyph);
        font.used.entry(glyph).or_insert((c, letter.width * 1000.));
        glyph
    }

    /// The name a font goes by in a page's resources.
    pub fn name(font: usize) -> String { format!("WispFont{font}") }

    /// Put the letters used into the file: each font's name and its object.
    pub fn embed(&self, doc: &mut Document) -> Vec<(String, ObjectId)> {
        self.loaded.iter().enumerate().filter_map(|(at, (_, font))| Some((Fonts::name(at), font.as_ref().filter(|font| !font.used.is_empty())?.embed(doc)?))).collect()
    }
}

impl Font {
    fn find(&mut self, c: char) -> Option<(u16, f32)> {
        if let Some(known) = self.known.get(&c) { return *known }
        let found = ttf_parser::Face::parse(&self.data, self.index).ok().and_then(|face| {
            let glyph = face.glyph_index(c).filter(|glyph| glyph.0 != 0)?;
            Some((glyph.0, f32::from(face.glyph_hor_advance(glyph)?) / f32::from(face.units_per_em())))
        });
        self.known.insert(c, found);
        found
    }

    fn embed(&self, doc: &mut Document) -> Option<ObjectId> {
        let face = ttf_parser::Face::parse(&self.data, self.index).ok()?;
        let subset = subsetter::subset(&self.data, self.index, &self.remapper).ok()?;
        let cff = face.raw_face().table(ttf_parser::Tag::from_bytes(b"CFF ")).is_some();
        let own = face.names().into_iter().find(|name| name.name_id == ttf_parser::name_id::POST_SCRIPT_NAME).and_then(|name| name.to_string()).unwrap_or_else(|| "Font".into());
        let own: String = own.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        // Six letters before a subset's name, made from what is in it.
        let mut sum = self.used.values().fold(7u32, |sum, (c, _)| sum.wrapping_mul(31).wrapping_add(*c as u32));
        let tag: String = (0..6).map(|_| { let letter = (b'A' + (sum % 26) as u8) as char; sum /= 26; letter }).collect();
        let name = format!("{tag}+{own}");
        let em = 1000. / f32::from(face.units_per_em());
        let at = |value: i16| Object::Real(f32::from(value) * em);
        let bbox = face.global_bounding_box();
        let program = if cff {
            let table = ttf_parser::RawFace::parse(&subset, 0).ok()?.table(ttf_parser::Tag::from_bytes(b"CFF "))?.to_vec();
            ("FontFile3", doc.add_object(Stream::new(dictionary! {"Subtype" => "CIDFontType0C"}, table)))
        } else {
            let length = subset.len() as i64;
            ("FontFile2", doc.add_object(Stream::new(dictionary! {"Length1" => length}, subset)))
        };
        let mut descriptor = dictionary! {
            "Type" => "FontDescriptor", "FontName" => name.as_str(), "Flags" => 4 + if face.is_italic() { 64 } else { 0 },
            "FontBBox" => vec![at(bbox.x_min), at(bbox.y_min), at(bbox.x_max), at(bbox.y_max)],
            "ItalicAngle" => face.italic_angle(), "Ascent" => at(face.ascender()), "Descent" => at(face.descender()),
            "CapHeight" => at(face.capital_height().unwrap_or(face.ascender())), "StemV" => if face.is_bold() { 140 } else { 80 },
        };
        descriptor.set(program.0, program.1);
        let descriptor = doc.add_object(descriptor);
        let widths: Vec<Object> = self.used.iter().flat_map(|(glyph, (_, width))| [Object::Integer(i64::from(*glyph)), Object::Array(vec![Object::Real(*width)])]).collect();
        let mut cid = dictionary! {
            "Type" => "Font", "Subtype" => if cff { "CIDFontType0" } else { "CIDFontType2" }, "BaseFont" => name.as_str(),
            "CIDSystemInfo" => dictionary! {"Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0},
            "FontDescriptor" => descriptor, "DW" => 1000, "W" => widths,
        };
        if !cff { cid.set("CIDToGIDMap", "Identity") }
        let cid = doc.add_object(cid);
        let unicode = doc.add_object(Stream::new(Dictionary::new(), self.unicode().into_bytes()));
        Some(doc.add_object(dictionary! {"Type" => "Font", "Subtype" => "Type0", "BaseFont" => name.as_str(), "Encoding" => "Identity-H", "DescendantFonts" => vec![cid.into()], "ToUnicode" => unicode}))
    }

    /// What each letter reads as, so that the words can be searched and copied.
    fn unicode(&self) -> String {
        let mut out = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
        let all: Vec<_> = self.used.iter().collect();
        for part in all.chunks(100) {
            out.push_str(&format!("{} beginbfchar\n", part.len()));
            for (glyph, (c, _)) in part {
                let units: String = c.encode_utf16(&mut [0; 2]).iter().map(|unit| format!("{unit:04X}")).collect();
                out.push_str(&format!("<{glyph:04X}> <{units}>\n"));
            }
            out.push_str("endbfchar\n");
        }
        out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        out
    }
}
