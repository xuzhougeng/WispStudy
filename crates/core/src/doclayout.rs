//! 版面模型: what PP-DocLayoutV4 (PaddlePaddle, Apache-2.0) says of a page's picture, made into something to read
//! a page by. One look gives the pieces of the page (what each is, its four corners), the order they are read in,
//! and how the page lies in its picture: turned, sheared, seen at an angle. Here is what is worked out of the
//! model's numbers, and where its file is kept; `wisp_net::doclayout` runs it, draws the page upright and fetches
//! the file. The model is no part of the app: it is fetched when the person asks (设置 › AI › 任务 › 文字识别), and
//! without it pages are read as they were before there was one (`sight::reading_order`).
//!
//! The order and the geometry follow PaddleX's own reading of the model (`layout_analysis/utils.py`,
//! `page_rectify.py`), which is what its numbers mean.

use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The model as it is fetched: one file, known by its size and its hash wherever it comes from.
pub const NAME: &str = "PP-DocLayoutV4";
pub const BYTES: u64 = 136_832_715;
pub const SHA256: &str = "47e158c877ba082674a00463e01a52aa84917f3ba5a2c77731688c85eb4b6e75";
/// Where it is fetched from, in the order tried: PaddlePaddle's own pages on both.
pub const SOURCES: [&str; 2] = [
    "https://huggingface.co/PaddlePaddle/PP-DocLayoutV4_onnx/resolve/main/inference.onnx",
    "https://modelscope.cn/models/PaddlePaddle/PP-DocLayoutV4_onnx/resolve/master/inference.onnx",
];
/// The page about it, for a person who would rather fetch it by hand.
pub const SITE: &str = "https://huggingface.co/PaddlePaddle/PP-DocLayoutV4_onnx";

/// Where a fetched model is kept.
pub fn place() -> PathBuf {
    crate::settings::models_folder().join(NAME).join("inference.onnx")
}

/// ONNX Runtime (Microsoft, MIT) as it is fetched: what runs the model several times faster than what the app brings,
/// and on the graphics card where that is quicker still. Optional, as the model is, and used only in a process apart
/// (`wisp layout-worker`), which loads nothing but these very files.
pub struct Runtime {
    pub version: &'static str,
    /// The package it comes in: Microsoft's own, as PyPI has it (a zip).
    pub bytes: u64,
    pub sha256: &'static str,
    pub sources: [&'static str; 2],
    /// What is taken out of the package: its name there, its name here, its hash. The library is the first; those that
    /// it needs loaded before it come next, its licence last.
    pub files: &'static [(&'static str, &'static str, &'static str)],
}

#[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), allow(dead_code))]
const RUNTIME_MACOS: Runtime = Runtime {
    version: "1.32.0",
    bytes: 22_519_308,
    sha256: "d52510bbbcc880c13b826f7d75cdf33ac5cf0bb864d960000fc29ce73f0cb83e",
    sources: [
        "https://files.pythonhosted.org/packages/6f/a4/480cd367bc135dd9951c89d461cc6af6be9302cd2ce91e231f6cb0e7ee1b/onnxruntime-1.32.0-cp312-cp312-macosx_14_0_arm64.whl",
        "https://mirrors.aliyun.com/pypi/packages/6f/a4/480cd367bc135dd9951c89d461cc6af6be9302cd2ce91e231f6cb0e7ee1b/onnxruntime-1.32.0-cp312-cp312-macosx_14_0_arm64.whl",
    ],
    files: &[
        ("onnxruntime/capi/libonnxruntime.1.32.0.dylib", "libonnxruntime.dylib", "fa585fabbea65b823b9a8f7e27d46aee3989d1be7e36b528203d3a1fd613aae7"),
        ("onnxruntime/LICENSE", "LICENSE", "2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c"),
        ("onnxruntime/ThirdPartyNotices.txt", "ThirdPartyNotices.txt", "d8696258afcf9df7827a5e01d6b6d55ee9b461b4e82020f5f48242deb9cc2270"),
    ],
};

/// The build with DirectML: any graphics card Windows draws with, of any maker, and nothing more to install.
#[cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]
const RUNTIME_WINDOWS: Runtime = Runtime {
    version: "1.24.4",
    bytes: 25_111_930,
    sha256: "f2ecb68b7b7b259d2ef3112ae760149f9b5a1e7c0fbb73d539da6250a648a614",
    sources: [
        "https://files.pythonhosted.org/packages/88/ea/33814eb0ec96775eda4c1d30b0d86e91d7d2cd0d84c66d3915aef0e06fa3/onnxruntime_directml-1.24.4-cp312-cp312-win_amd64.whl",
        "https://mirrors.aliyun.com/pypi/packages/88/ea/33814eb0ec96775eda4c1d30b0d86e91d7d2cd0d84c66d3915aef0e06fa3/onnxruntime_directml-1.24.4-cp312-cp312-win_amd64.whl",
    ],
    files: &[
        ("onnxruntime/capi/onnxruntime.dll", "onnxruntime.dll", "302c69f9779d63ef4ab90316e59444c4acbaca7fe3455020d79d10bcfcb00715"),
        ("onnxruntime/capi/DirectML.dll", "DirectML.dll", "b73972115320e906a49602f2027a3266622881b0d325ba685e0f165a9482a8d7"),
        ("onnxruntime/LICENSE", "LICENSE", "c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674"),
        ("onnxruntime/ThirdPartyNotices.txt", "ThirdPartyNotices.txt", "fb0af774b4d7cffc5b9d046f2aaeade2f37df2f80abf8033c95dfffcc77a8866"),
    ],
};

impl Runtime {
    /// The one for this computer; none where Microsoft has none that would run.
    pub fn here() -> Option<&'static Runtime> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            // Built for macOS 14 and later.
            static RUNS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let runs = *RUNS.get_or_init(|| std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").is_ok_and(|text| macos_major(&text).is_some_and(|major| major >= 14)));
            runs.then_some(&RUNTIME_MACOS)
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        { Some(&RUNTIME_WINDOWS) }
        #[cfg(not(any(all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64"))))]
        { None }
    }

    /// The folder it is kept in, one to a version.
    pub fn place(&self) -> PathBuf {
        crate::settings::models_folder().join(format!("onnxruntime-{}", self.version))
    }

    /// The library in `folder`, when all of it is there.
    pub fn library(&self, folder: &Path) -> Option<PathBuf> {
        self.files.iter().all(|(_, name, _)| folder.join(name).is_file()).then(|| folder.join(self.files[0].1))
    }
}

/// The library that was fetched for this computer, when it was.
pub fn runtime() -> Option<PathBuf> {
    let runtime = Runtime::here()?;
    runtime.library(&runtime.place())
}

/// The first number of the system's version, out of `SystemVersion.plist`.
#[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), allow(dead_code))]
fn macos_major(plist: &str) -> Option<u32> {
    let (_, rest) = plist.split_once("<key>ProductVersion</key>")?;
    rest.split_once("<string>")?.1.split(['.', '<']).next()?.trim().parse().ok()
}

/// The model pages are read with: the file the person named, else the one fetched; none when neither is there, or
/// it is switched off.
pub fn file(settings: &Settings) -> Option<PathBuf> {
    file_from(settings, &place())
}

fn file_from(settings: &Settings, fetched: &Path) -> Option<PathBuf> {
    if settings.ocr.layout_off { return None }
    let own = settings.ocr.layout_file.trim();
    Some(if own.is_empty() { fetched.to_path_buf() } else { PathBuf::from(own) }).filter(|file| file.is_file())
}

/// What a piece of a page is. The names are the model's, kept with a page as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Abstract,
    Algorithm,
    /// Set in the margin: a journal's band, arXiv's stamp.
    AsideText,
    Chart,
    /// A table of contents.
    Content,
    DisplayFormula,
    DocTitle,
    /// The legend of a figure or a table.
    FigureTitle,
    Footer,
    FooterImage,
    Footnote,
    FormulaNumber,
    Header,
    HeaderImage,
    Image,
    InlineFormula,
    /// The page's number.
    Number,
    ParagraphTitle,
    /// A list of references, and one entry of it.
    Reference,
    ReferenceContent,
    Seal,
    Table,
    Text,
    VerticalText,
    /// The note under a figure or a table.
    VisionFootnote,
}

impl Kind {
    /// In the order of the model's classes.
    const ALL: [Kind; 25] = [Kind::Abstract, Kind::Algorithm, Kind::AsideText, Kind::Chart, Kind::Content, Kind::DisplayFormula, Kind::DocTitle, Kind::FigureTitle, Kind::Footer, Kind::FooterImage, Kind::Footnote, Kind::FormulaNumber, Kind::Header, Kind::HeaderImage, Kind::Image, Kind::InlineFormula, Kind::Number, Kind::ParagraphTitle, Kind::Reference, Kind::ReferenceContent, Kind::Seal, Kind::Table, Kind::Text, Kind::VerticalText, Kind::VisionFootnote];

    /// What stands around a page's text and is no part of it: the running head, the foot, the number, the margin.
    pub fn furniture(self) -> bool {
        matches!(self, Kind::AsideText | Kind::Footer | Kind::FooterImage | Kind::Header | Kind::HeaderImage | Kind::Number)
    }

    /// One paragraph, or one heading: its lines belong together whatever the gaps between them.
    pub fn one_piece(self) -> bool {
        matches!(self, Kind::Abstract | Kind::DocTitle | Kind::FigureTitle | Kind::Footnote | Kind::ParagraphTitle | Kind::ReferenceContent | Kind::Text | Kind::VisionFootnote)
    }

    /// How sure the model has to be of one.
    fn least(self) -> f32 {
        match self {
            Kind::DisplayFormula | Kind::DocTitle | Kind::ParagraphTitle | Kind::Text | Kind::VerticalText => 0.4,
            Kind::Abstract | Kind::InlineFormula => 0.5,
            _ => 0.45,
        }
    }
}

/// A piece of a page: what it is and the box around it (left, top, right, bottom, in points from the top left of
/// the page set upright). A page's are kept in the order they are read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    #[serde(rename = "k")]
    pub kind: Kind,
    #[serde(rename = "b")]
    pub rect: [f32; 4],
}

/// What the model said of one picture, whoever ran it: the numbers of an `Answer` and how the page lies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Numbers {
    pub rows: Vec<f32>,
    pub queries: Vec<i32>,
    pub before: Vec<f32>,
    pub next: Vec<f32>,
    pub warp: Vec<f32>,
}

/// More than any of the model's outputs has: a length above it was never written by `Numbers::write`.
const MANY: usize = 1 << 22;

impl Numbers {
    /// The pieces they tell of, in the order they are read, and how the page lies in its picture.
    pub fn read(&self) -> Result<(Vec<Found>, Lie), String> {
        let warp = <[f32; 5]>::try_from(&self.warp[..]).map_err(|_| "输出不对".to_string())?;
        let found = pieces(&Answer { rows: &self.rows, queries: &self.queries, before: &self.before, next: &self.next, side: self.before.len().isqrt() })?;
        Ok((found, Lie::of(warp)))
    }

    /// Whether another run of the same picture says the same: the same pieces it is sure of, about as sure, their
    /// corners within `near` pixels, and the page lying alike. A graphics card is held to this before it is believed.
    pub fn agrees(&self, other: &Numbers, near: f32) -> bool {
        let sure = |numbers: &Numbers| numbers.rows.as_chunks::<10>().0.iter().filter(|row| row[1] >= 0.5).copied().collect::<Vec<_>>();
        let has = |row: &[f32; 10], rows: &[[f32; 10]]| rows.iter().any(|to| to[0] == row[0] && (to[1] - row[1]).abs() <= 0.1 && row[2..].iter().zip(&to[2..]).all(|(a, b)| (a - b).abs() <= near));
        let (mine, theirs) = (self.rows.as_chunks::<10>().0, other.rows.as_chunks::<10>().0);
        // NaN is near nothing.
        let alike = self.warp.len() == other.warp.len() && self.warp.iter().zip(&other.warp).enumerate().all(|(n, (a, b))| (a - b).abs() <= if n == 0 { 1. } else { 0.05 });
        alike && sure(self).iter().all(|row| has(row, theirs)) && sure(other).iter().all(|row| has(row, mine))
    }

    /// Written for another process to read: each list as its length and its numbers, least byte first.
    pub fn write(&self, to: &mut impl Write) -> std::io::Result<()> {
        let mut out = vec![];
        let mut list = |len: usize, bytes: &mut dyn Iterator<Item = [u8; 4]>| {
            out.extend((len as u32).to_le_bytes());
            bytes.for_each(|four| out.extend(four));
        };
        for floats in [&self.rows, &self.before, &self.next, &self.warp] { list(floats.len(), &mut floats.iter().map(|n| n.to_le_bytes())) }
        list(self.queries.len(), &mut self.queries.iter().map(|n| n.to_le_bytes()));
        to.write_all(&out)
    }

    pub fn from(from: &mut impl Read) -> std::io::Result<Numbers> {
        let mut list = || -> std::io::Result<Vec<[u8; 4]>> {
            let mut len = [0u8; 4];
            from.read_exact(&mut len)?;
            let len = u32::from_le_bytes(len) as usize;
            if len > MANY { return Err(std::io::ErrorKind::InvalidData.into()) }
            let mut bytes = vec![0u8; len * 4];
            from.read_exact(&mut bytes)?;
            Ok(bytes.as_chunks::<4>().0.to_vec())
        };
        let mut floats = || Ok::<Vec<f32>, std::io::Error>(list()?.into_iter().map(f32::from_le_bytes).collect());
        let (rows, before, next, warp) = (floats()?, floats()?, floats()?, floats()?);
        Ok(Numbers { rows, before, next, warp, queries: list()?.into_iter().map(i32::from_le_bytes).collect() })
    }
}

/// The model's answer about one picture, as it gives it.
pub struct Answer<'a> {
    /// Ten numbers a row: the class, how sure, and four corners (x, y) in the picture's pixels.
    pub rows: &'a [f32],
    /// Which of the model's queries each row is of: one may come under several classes.
    pub queries: &'a [i32],
    /// For each two queries, `queries × queries`: whether the first comes before the second, and whether the second
    /// follows it at once. Above nothing is yes.
    pub before: &'a [f32],
    pub next: &'a [f32],
    /// How many queries there are.
    pub side: usize,
}

/// A piece as it was found in a picture, its corners in the picture's pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub kind: Kind,
    pub sure: f32,
    pub corners: [[f64; 2]; 4],
}

impl Found {
    fn rect(&self) -> [f64; 4] {
        around(&self.corners)
    }
}

fn around(corners: &[[f64; 2]; 4]) -> [f64; 4] {
    corners.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r, [x, y]| [r[0].min(*x), r[1].min(*y), r[2].max(*x), r[3].max(*y)])
}

fn area(r: [f64; 4]) -> f64 {
    (r[2] - r[0]).max(0.) * (r[3] - r[1]).max(0.)
}

fn shared(a: [f64; 4], b: [f64; 4]) -> f64 {
    area([a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])])
}

/// Two boxes that share this much of all either covers are one piece found twice.
const TWICE: f64 = 0.7;

/// The pieces of a page in the order they are read. A formula within a line is no piece of its own.
pub fn pieces(answer: &Answer) -> Result<Vec<Found>, String> {
    let (rows, _) = answer.rows.as_chunks::<10>();
    let side = answer.side;
    if rows.len() > answer.queries.len() || answer.before.len() != side * side || answer.next.len() != side * side { return Err("版面模型的输出和 PP-DocLayoutV4 对不上。".into()) }
    // Each query under the class it is surest of.
    let mut best: Vec<(usize, Found)> = vec![];
    for (row, query) in rows.iter().zip(answer.queries) {
        let (Some(kind), Ok(query)) = (Kind::ALL.get(row[0] as usize).copied(), usize::try_from(*query)) else { continue };
        if query >= side || row.iter().any(|n| !n.is_finite()) || row[1] < kind.least() || kind == Kind::InlineFormula { continue }
        let found = Found { kind, sure: row[1], corners: std::array::from_fn(|n| [row[2 + n * 2] as f64, row[3 + n * 2] as f64]) };
        match best.iter_mut().find(|(had, _)| *had == query) {
            Some((_, had)) if had.sure >= found.sure => {}
            Some((_, had)) => *had = found,
            None => best.push((query, found)),
        }
    }
    // Of a piece two queries found, the surer.
    best.sort_by(|a, b| b.1.sure.total_cmp(&a.1.sure));
    let mut kept: Vec<(usize, Found)> = vec![];
    for (query, found) in best {
        let rect = found.rect();
        let again = kept.iter().any(|(_, had)| {
            let both = shared(had.rect(), rect);
            both > TWICE * (area(had.rect()) + area(rect) - both)
        });
        if !again && area(rect) > 0. { kept.push((query, found)) }
    }
    kept.sort_by_key(|(query, _)| *query);
    let n = kept.len();
    let at = |all: &[f32], a: usize, b: usize| all[kept[a].0 * side + kept[b].0];
    let before: Vec<Vec<f32>> = (0..n).map(|a| (0..n).map(|b| if a == b { 0. } else { 1. / (1. + (-at(answer.before, a, b)).exp()) }).collect()).collect();
    let next: Vec<(usize, usize, f32)> = (0..n).flat_map(|a| (0..n).map(move |b| (a, b))).filter(|(a, b)| a != b).map(|(a, b)| (a, b, at(answer.next, a, b))).filter(|(.., score)| *score > 0.).collect();
    let mut slots: Vec<Option<Found>> = kept.into_iter().map(|(_, found)| Some(found)).collect();
    Ok(reading(&before, next).into_iter().filter_map(|index| slots[index].take()).collect())
}

/// The order `before.len()` pieces are read in: runs of pieces that follow one another at once (`next`, with how
/// sure each step is), each run in its own order, and the runs by what comes before what over any distance.
fn reading(before: &[Vec<f32>], mut next: Vec<(usize, usize, f32)>) -> Vec<usize> {
    let n = before.len();
    // Steps that go round in a circle: the least sure of the circle is dropped until none is left.
    while let Some(circle) = circle(n, &next) {
        let Some(weakest) = circle.into_iter().min_by(|a, b| next[*a].2.total_cmp(&next[*b].2)) else { break };
        next.remove(weakest);
    }
    // The runs: what the steps left hold together.
    let mut run: Vec<usize> = (0..n).collect();
    for (a, b, _) in &next {
        let (from, to) = (run[*a], run[*b]);
        run.iter_mut().filter(|at| **at == from).for_each(|at| *at = to);
    }
    // How many pieces, all told, come before each; a run stands where its pieces do in the mean.
    let earlier: Vec<f32> = (0..n).map(|b| (0..n).map(|a| before[a][b]).sum()).collect();
    let mut runs: Vec<(f32, Vec<usize>)> = (0..n).map(|id| (0..n).filter(|at| run[*at] == id).collect::<Vec<_>>()).filter(|of| !of.is_empty()).map(|of| (of.iter().map(|at| earlier[*at]).sum::<f32>() / of.len() as f32, of)).collect();
    runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::with_capacity(n);
    for (_, of) in runs {
        let mut left = of;
        while !left.is_empty() {
            // Those nothing left has to come before; of several, the one that is before the others.
            let free: Vec<usize> = left.iter().copied().filter(|at| !next.iter().any(|(a, b, _)| b == at && left.contains(a))).collect();
            let ahead = |at: usize| free.iter().map(|other| before[at][*other]).sum::<f32>();
            let Some(first) = free.iter().copied().reduce(|a, b| if ahead(b) > ahead(a) { b } else { a }) else { break };
            left.retain(|at| *at != first);
            out.push(first);
        }
    }
    out
}

/// The steps (their places in `next`) of a circle among them, when there is one.
fn circle(n: usize, next: &[(usize, usize, f32)]) -> Option<Vec<usize>> {
    // 0 not come to, 1 on the way being walked, 2 done with. The walk keeps the step each piece was come to by.
    let mut state = vec![0u8; n];
    for start in 0..n {
        if state[start] != 0 { continue }
        let mut way: Vec<(usize, usize, Option<usize>)> = vec![(start, 0, None)];
        state[start] = 1;
        while let Some((piece, from, _)) = way.last_mut() {
            let here = *piece;
            match next.iter().enumerate().skip(*from).find(|(_, (a, ..))| *a == here) {
                None => {
                    state[here] = 2;
                    way.pop();
                }
                Some((step, (_, to, _))) => {
                    *from = step + 1;
                    match state[*to] {
                        0 => {
                            state[*to] = 1;
                            way.push((*to, 0, Some(step)));
                        }
                        1 => {
                            let at = way.iter().position(|(piece, ..)| piece == to)?;
                            return Some(way[at + 1..].iter().filter_map(|(.., by)| *by).chain([step]).collect());
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    None
}

/// A 3 × 3 matrix by rows, taking a point of one picture of a page to its place in another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix(pub [f64; 9]);

impl Matrix {
    pub fn scale(x: f64, y: f64) -> Matrix {
        Matrix([x, 0., 0., 0., y, 0., 0., 0., 1.])
    }

    fn shift(x: f64, y: f64) -> Matrix {
        Matrix([1., 0., x, 0., 1., y, 0., 0., 1.])
    }

    /// This one after `first`.
    pub fn after(self, first: Matrix) -> Matrix {
        Matrix(std::array::from_fn(|n| (0..3).map(|k| self.0[n / 3 * 3 + k] * first.0[k * 3 + n % 3]).sum()))
    }

    pub fn undone(self) -> Option<Matrix> {
        let [a, b, c, d, e, f, g, h, i] = self.0;
        let whole = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        if !whole.is_finite() || whole.abs() < 1e-12 { return None }
        Some(Matrix([e * i - f * h, c * h - b * i, b * f - c * e, f * g - d * i, a * i - c * g, c * d - a * f, d * h - e * g, b * g - a * h, a * e - b * d].map(|n| n / whole)))
    }

    /// Where a point goes; none for one behind the line where the page vanishes.
    pub fn take(&self, [x, y]: [f64; 2]) -> Option<[f64; 2]> {
        let m = &self.0;
        let depth = m[6] * x + m[7] * y + m[8];
        let to = [(m[0] * x + m[1] * y + m[2]) / depth, (m[3] * x + m[4] * y + m[5]) / depth];
        (depth > 1e-6 && to.iter().all(|n| n.is_finite())).then_some(to)
    }
}

/// How a page lies in its picture, as the model says it (its `warp_params`): what would set it upright.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lie {
    /// Degrees, clockwise.
    pub roll: f64,
    /// How sure it is which side is up.
    pub sure: f64,
    pub shear: f64,
    pub keystone: [f64; 2],
}

/// A page set upright: where a pixel of its picture goes, and the size of the new picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Upright {
    pub matrix: Matrix,
    pub size: (u32, u32),
}

/// Below this the model is not sure enough which side is up: a page turned the wrong way is worse than one left.
const SURE: f64 = 0.9;
/// A lean under this many degrees is within what the model itself is off by, and text is read as well with it.
const LEAN: f64 = 2.;
/// The least depth a point of the page may come to: the line where it vanishes stays off the picture.
const DEPTH: f64 = 0.15;

impl Lie {
    pub fn of(warp: [f32; 5]) -> Lie {
        let [roll, sure, shear, kx, ky] = warp.map(f64::from);
        Lie { roll, sure, shear, keystone: [kx, ky] }
    }

    fn quarters(&self) -> i64 {
        (self.roll / 90.).round() as i64
    }

    /// The matrix that sets a picture `size` large upright about its middle. The model saw the page pressed into a
    /// square, so that is where its numbers hold: into the square, the keystone, the roll, the shear, and out again.
    fn matrix(&self, (w, h): (f64, f64)) -> Matrix {
        let side = w.max(h);
        let [mut kx, mut ky] = self.keystone;
        let half = (kx.abs() + ky.abs()) / 2.;
        if 1. - half < DEPTH {
            let less = (1. - DEPTH) / half;
            (kx, ky) = (kx * less, ky * less);
        }
        let (sin, cos) = self.roll.to_radians().sin_cos();
        let keystone = Matrix([1., 0., 0., 0., 1., 0., kx / side, ky / side, 1.]);
        let roll = Matrix([cos, -sin, 0., sin, cos, 0., 0., 0., 1.]);
        let shear = Matrix([1., self.shear.to_radians().tan(), 0., 0., 1., 0., 0., 0., 1.]);
        let (out_w, out_h) = if self.quarters() % 2 == 0 { (w, h) } else { (h, w) };
        Matrix::scale(out_w / side, out_h / side).after(Matrix::shift(side / 2., side / 2.)).after(shear).after(roll).after(keystone).after(Matrix::shift(-side / 2., -side / 2.)).after(Matrix::scale(side / w, side / h))
    }

    /// How to set a picture upright, its longer side no longer than `most`; none for one that stands well enough. A
    /// page on its side is only turned, which changes no pixel; one that leans is drawn anew, unless that would
    /// leave the pieces found on it (`found`) leaning more than they do.
    pub fn upright(&self, size: (u32, u32), found: &[Found], most: u32) -> Option<Upright> {
        let numbers = [self.roll, self.sure, self.shear, self.keystone[0], self.keystone[1]];
        if numbers.iter().any(|n| !n.is_finite()) || self.sure < SURE || size.0 < 2 || size.1 < 2 { return None }
        let (w, h) = (size.0 as f64, size.1 as f64);
        let rest = self.roll - 90. * self.quarters() as f64;
        let [kx, ky] = self.keystone;
        let keystone = (kx.abs() * h / (2. * w)).atan().max((ky.abs() * w / (2. * h)).atan()).to_degrees();
        if (rest.abs() >= LEAN || self.shear.abs() >= LEAN || keystone >= LEAN) && let Some(whole) = framed(self.matrix((w, h)), (w, h), most) && leaning(found, &whole.matrix) < leaning(found, &Matrix::scale(1., 1.)) { return Some(whole) }
        let matrix = match self.quarters().rem_euclid(4) {
            0 => return None,
            1 => Matrix([0., -1., h, 1., 0., 0., 0., 0., 1.]),
            2 => Matrix([-1., 0., w, 0., -1., h, 0., 0., 1.]),
            _ => Matrix([0., 1., 0., -1., 0., w, 0., 0., 1.]),
        };
        Some(Upright { matrix, size: if self.quarters() % 2 == 0 { size } else { (size.1, size.0) } })
    }
}

/// The picture a matrix makes of one `w` by `h`: moved so that all of the page is on it, and smaller when it would
/// be longer than `most`. None when the page would come out folded or many times its size.
fn framed(matrix: Matrix, (w, h): (f64, f64), most: u32) -> Option<Upright> {
    let mut corners = [[0.; 2]; 4];
    for (to, from) in corners.iter_mut().zip([[0., 0.], [w, 0.], [w, h], [0., h]]) { *to = matrix.take(from)? }
    let [x0, y0, x1, y1] = around(&corners);
    let (wide, high) = (x1 - x0, y1 - y0);
    if wide.min(high) < 2. || wide.max(high) > 2.5 * w.max(h) { return None }
    let scale = (most as f64 / wide.max(high)).min(1.);
    Some(Upright { matrix: Matrix([scale, 0., -x0 * scale, 0., scale, -y0 * scale, 0., 0., 1.]).after(matrix), size: ((wide * scale).round().max(2.) as u32, (high * scale).round().max(2.) as u32) })
}

/// How far the sides of the pieces lean from level and upright once `matrix` took them, in degrees, the long sides
/// counting for more. A picture's own frame says nothing about the page, and a quarter turn is no lean.
fn leaning(found: &[Found], matrix: &Matrix) -> f64 {
    let (mut sum, mut weight) = (0., 0.);
    for piece in found.iter().filter(|piece| !matches!(piece.kind, Kind::Image | Kind::Chart | Kind::Seal | Kind::HeaderImage | Kind::FooterImage)) {
        for n in 0..4 {
            let (from, to) = (piece.corners[n], piece.corners[(n + 1) % 4]);
            let long = (to[0] - from[0]).hypot(to[1] - from[1]);
            let (Some(a), Some(b)) = (matrix.take(from), matrix.take(to)) else { continue };
            let (x, y) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs());
            sum += x.min(y).atan2(x.max(y)).to_degrees() * long;
            weight += long;
        }
    }
    // Nothing to go by: as if it leaned as much either way, and the page is left.
    if weight > 0. { sum / weight } else { 0. }
}

/// The pieces as regions of the page set upright: their corners through `matrix` (from the pixels of the picture they
/// were found in to points), the box around them within the page's `size`.
pub fn regions(found: &[Found], matrix: &Matrix, size: [f32; 2]) -> Vec<Region> {
    let tenth = |n: f64, most: f32| ((n * 10.).round() / 10.).clamp(0., most as f64) as f32;
    found.iter().filter_map(|piece| {
        let mut corners = [[0.; 2]; 4];
        for (to, from) in corners.iter_mut().zip(piece.corners) { *to = matrix.take(from)? }
        let [x0, y0, x1, y1] = around(&corners);
        Some(Region { kind: piece.kind, rect: [tenth(x0, size[0]), tenth(y0, size[1]), tenth(x1, size[0]), tenth(y1, size[1])] })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: Kind, sure: f32, [x0, y0, x1, y1]: [f32; 4]) -> [f32; 10] {
        [Kind::ALL.iter().position(|k| *k == kind).unwrap() as f32, sure, x0, y0, x1, y0, x1, y1, x0, y1]
    }

    /// An answer whose queries are read in the order `order` gives, its steps as sure as each other.
    fn order_of(side: usize, order: &[usize]) -> (Vec<f32>, Vec<f32>) {
        let place = |query: usize| order.iter().position(|at| *at == query);
        let mut before = vec![-9.; side * side];
        let mut next = vec![-9.; side * side];
        for a in 0..side {
            for b in 0..side {
                if let (Some(x), Some(y)) = (place(a), place(b)) {
                    if x < y { before[a * side + b] = 5. }
                    if x + 1 == y { next[a * side + b] = 2. }
                }
            }
        }
        (before, next)
    }

    #[test]
    fn pieces_come_in_the_order_they_are_read() {
        // A title over two columns, given out of order; the right column found twice, once as an abstract; a formula
        // in a line; a faint picture.
        let rows = [row(Kind::Text, 0.9, [320., 100., 580., 700.]), row(Kind::DocTitle, 0.8, [50., 40., 580., 70.]), row(Kind::Text, 0.95, [50., 100., 300., 700.]), row(Kind::Abstract, 0.6, [320., 100., 580., 702.]), row(Kind::InlineFormula, 0.9, [60., 120., 90., 130.]), row(Kind::Image, 0.3, [50., 710., 90., 730.])];
        let (before, next) = order_of(6, &[1, 2, 0]);
        let flat = rows.concat();
        let answer = Answer { rows: &flat, queries: &[0, 1, 2, 3, 4, 5], before: &before, next: &next, side: 6 };
        let read = pieces(&answer).unwrap();
        assert_eq!(read.iter().map(|piece| (piece.kind, piece.corners[0])).collect::<Vec<_>>(), [(Kind::DocTitle, [50., 40.]), (Kind::Text, [50., 100.]), (Kind::Text, [320., 100.])]);
        // One query under two classes is one piece, of the class it is surest of.
        let twice = [row(Kind::Abstract, 0.55, [50., 100., 300., 700.]), row(Kind::Text, 0.7, [50., 100., 300., 700.])].concat();
        let read = pieces(&Answer { rows: &twice, queries: &[2, 2], before: &before, next: &next, side: 6 }).unwrap();
        assert_eq!(read.iter().map(|piece| piece.kind).collect::<Vec<_>>(), [Kind::Text]);
        // Another model's numbers are not read as this one's; a page with nothing on it has no pieces.
        assert!(pieces(&Answer { rows: &flat, queries: &[0], before: &before, next: &next, side: 6 }).is_err());
        assert!(pieces(&Answer { rows: &flat, queries: &[0, 1, 2, 3, 4, 5], before: &before[1..], next: &next, side: 6 }).is_err());
        assert!(pieces(&Answer { rows: &[], queries: &[], before: &before, next: &next, side: 6 }).unwrap().is_empty());
    }

    #[test]
    fn steps_in_a_circle_are_cut_where_they_are_least_sure() {
        let before = |order: &[usize]| -> Vec<Vec<f32>> {
            let place = |at: usize| order.iter().position(|o| *o == at).unwrap();
            (0..order.len()).map(|a| (0..order.len()).map(|b| if a != b && place(a) < place(b) { 0.9 } else if a == b { 0. } else { 0.1 }).collect()).collect()
        };
        assert_eq!(reading(&before(&[2, 0, 1]), vec![(2, 0, 3.), (0, 1, 2.), (1, 2, 0.5)]), [2, 0, 1]);
        // Two circles that share a step.
        assert_eq!(reading(&before(&[0, 1, 2, 3]), vec![(0, 1, 3.), (1, 2, 3.), (2, 0, 1.), (2, 3, 3.), (3, 1, 1.)]), [0, 1, 2, 3]);
        // No step at all: by what comes before what. Two runs: each in one piece, though a piece of one is thought to come between the other's.
        assert_eq!(reading(&before(&[1, 3, 0, 2]), vec![]), [1, 3, 0, 2]);
        assert_eq!(reading(&before(&[0, 2, 1, 3]), vec![(0, 1, 1.), (2, 3, 1.)]), [0, 1, 2, 3]);
        assert!(reading(&[], vec![]).is_empty());
    }

    fn lie(roll: f32, shear: f32, kx: f32, ky: f32) -> Lie {
        Lie::of([roll, 0.99, shear, kx, ky])
    }

    fn near(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
    }

    /// A paragraph as it stands in the picture of a page that `roll` degrees clockwise would set upright.
    fn leaning_piece(roll: f64) -> Found {
        let (sin, cos) = (-roll).to_radians().sin_cos();
        Found { kind: Kind::Text, sure: 0.9, corners: [[100., 100.], [500., 100.], [500., 300.], [100., 300.]].map(|[x, y]| [300. + (x - 300.) * cos - (y - 400.) * sin, 400. + (x - 300.) * sin + (y - 400.) * cos]) }
    }

    #[test]
    fn a_page_on_its_side_is_only_turned() {
        // The model is a little off, as it is; the pixels still go to pixels.
        let up = lie(-89.7, 0.4, 0.002, -0.004).upright((800, 600), &[], 2600).unwrap();
        assert_eq!(up.size, (600, 800));
        // Turned back a quarter to the left: the top right corner becomes the top left.
        assert!(near(up.matrix.take([800., 0.]).unwrap(), [0., 0.]) && near(up.matrix.take([0., 0.]).unwrap(), [0., 800.]));
        let up = lie(90.2, 0., 0., 0.).upright((800, 600), &[], 2600).unwrap();
        assert!(up.size == (600, 800) && near(up.matrix.take([0., 600.]).unwrap(), [0., 0.]));
        for roll in [179.9, -179.9] {
            let up = lie(roll, 0., 0., 0.).upright((800, 600), &[], 2600).unwrap();
            assert!(up.size == (800, 600) && near(up.matrix.take([800., 600.]).unwrap(), [0., 0.]));
        }
        // One that stands, or leans less than the model is off by, is left; so is one it is not sure of.
        assert_eq!(lie(0.4, -0.7, 0.002, 0.001).upright((800, 600), &[leaning_piece(0.4)], 2600), None);
        assert_eq!(Lie { sure: 0.7, ..lie(90., 0., 0., 0.) }.upright((800, 600), &[], 2600), None);
        assert_eq!(lie(f32::NAN, 0., 0., 0.).upright((800, 600), &[], 2600), None);
    }

    #[test]
    fn a_page_that_leans_is_set_straight_unless_that_makes_it_worse() {
        // A square picture, where the model's numbers hold as they are.
        let up = lie(4., 0., 0., 0.).upright((800, 800), &[leaning_piece(4.)], 2600).unwrap();
        assert!(leaning(&[leaning_piece(4.)], &up.matrix) < 0.1, "{up:?}");
        // All of the page is on the new picture, which is larger for it, or as large as may be.
        assert!(up.size.0 > 800 && up.size.0 < 870);
        for corner in [[0., 0.], [800., 0.], [800., 800.], [0., 800.]] {
            let [x, y] = up.matrix.take(corner).unwrap();
            assert!(x > -0.1 && y > -0.1 && x < up.size.0 as f64 + 0.6 && y < up.size.1 as f64 + 0.6);
        }
        assert_eq!(lie(4., 0., 0., 0.).upright((800, 800), &[leaning_piece(4.)], 400).unwrap().size, (400, 400));
        // A page that stands and is taken for a leaning one; one on its side is still turned.
        assert_eq!(lie(4., 0., 0., 0.).upright((800, 800), &[leaning_piece(0.)], 2600), None);
        assert_eq!(lie(94., 0., 0., 0.).upright((800, 800), &[leaning_piece(0.)], 2600).unwrap().matrix, lie(90., 0., 0., 0.).upright((800, 800), &[], 2600).unwrap().matrix);
        // A keystone that would fold the page is weakened until it does not.
        assert!(lie(0., 0., 2., 2.).matrix((800., 800.)).take([0., 0.]).is_some());
    }

    #[test]
    fn a_matrix_and_its_undoing() {
        let there = lie(12., 3., 0.1, -0.05).matrix((600., 800.));
        let back = there.undone().unwrap();
        let at = [123., 456.];
        assert!(near(back.take(there.take(at).unwrap()).unwrap(), at));
        assert_eq!(Matrix([0.; 9]).undone(), None);
        // A piece found in a picture of two pixels to the point, as a region of the page.
        let found = [Found { kind: Kind::Table, sure: 0.9, corners: [[-4., 20.], [200., 20.], [200., 100.], [-4., 100.]] }];
        assert_eq!(regions(&found, &Matrix::scale(0.5, 0.5), [90., 90.]), [Region { kind: Kind::Table, rect: [0., 10., 90., 50.] }]);
        assert_eq!(serde_json::to_string(&Region { kind: Kind::FigureTitle, rect: [0., 1., 2., 3.5] }).unwrap(), r#"{"k":"figure_title","b":[0.0,1.0,2.0,3.5]}"#);
    }

    #[test]
    fn the_model_is_there_or_not() {
        let folder = std::env::temp_dir().join(format!("wisp-doclayout-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (fetched, own) = (folder.join("inference.onnx"), folder.join("own.onnx"));
        let mut settings = Settings::default();
        assert_eq!(file_from(&settings, &fetched), None);
        std::fs::write(&fetched, "x").unwrap();
        assert_eq!(file_from(&settings, &fetched), Some(fetched.clone()));
        // A file the person named goes before the fetched one, and is not stood in for when it is gone.
        settings.ocr.layout_file = own.display().to_string();
        assert_eq!(file_from(&settings, &fetched), None);
        std::fs::write(&own, "x").unwrap();
        assert_eq!(file_from(&settings, &fetched), Some(own));
        settings.ocr.layout_off = true;
        assert_eq!(file_from(&settings, &fetched), None);
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn numbers_come_across_and_are_held_against_each_other() {
        let numbers = Numbers { rows: [row(Kind::Text, 0.9, [10., 10., 90., 40.]), row(Kind::Table, 0.2, [0.; 4])].concat(), queries: vec![1, -2], before: vec![0.5; 4], next: vec![-1.; 4], warp: vec![0., 1., 0., 0., 0.] };
        let mut wire = vec![];
        numbers.write(&mut wire).unwrap();
        assert_eq!(Numbers::from(&mut &wire[..]).unwrap(), numbers);
        assert!(Numbers::from(&mut &wire[..wire.len() - 1]).is_err());
        // A length no answer has is not made room for.
        assert!(Numbers::from(&mut &[255u8; 8][..]).is_err());
        let with = |change: &dyn Fn(&mut Numbers)| { let mut other = numbers.clone(); change(&mut other); numbers.agrees(&other, 2.) };
        assert!(with(&|_| {}) && with(&|n| { n.rows[1] = 0.85; n.rows[2] = 11.5 }));
        // What neither is sure of may differ; a piece moved, of another kind, less sure or gone, or a number that is none, may not.
        assert!(with(&|n| n.rows[12] = 50.));
        for (at, to) in [(2, 14.), (0, 21.), (1, 0.7), (1, 0.), (1, f32::NAN)] { assert!(!with(&|n| n.rows[at] = to), "{at} {to}") }
        assert!(!with(&|n| n.warp[0] = 90.) && !with(&|n| n.warp[1] = f32::NAN) && !with(&|n| n.warp.clear()));
        // One that found a piece more is not believed either.
        assert!(!with(&|n| n.rows[11] = 0.8));
    }

    #[test]
    fn a_runtime_is_there_when_all_of_it_is() {
        for runtime in [&RUNTIME_MACOS, &RUNTIME_WINDOWS] {
            assert!(runtime.sources.iter().all(|source| source.starts_with("https://") && source.contains(runtime.version)));
            assert!(runtime.sha256.len() == 64 && runtime.files.iter().all(|(_, _, hash)| hash.len() == 64));
            assert!([".dylib", ".dll"].iter().any(|end| runtime.files[0].1.ends_with(end)));
            let folder = std::env::temp_dir().join(format!("wisp-runtime-{}-{}", runtime.version, std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            for (_, name, _) in runtime.files {
                assert!(runtime.library(&folder).is_none());
                std::fs::write(folder.join(name), "").unwrap();
            }
            assert_eq!(runtime.library(&folder), Some(folder.join(runtime.files[0].1)));
            std::fs::remove_dir_all(&folder).unwrap();
        }
        let plist = |version: &str| format!("<key>ProductName</key><string>macOS</string><key>ProductVersion</key>\n\t<string>{version}</string>");
        assert_eq!((macos_major(&plist("14.6.1")), macos_major(&plist("27")), macos_major("")), (Some(14), Some(27), None));
    }
}
