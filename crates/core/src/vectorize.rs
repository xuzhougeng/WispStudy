//! 转成 SVG: a picture drawn anew as an SVG by a model that sees. One answer does not do it, a strong model that looks
//! at what it drew does: it writes the SVG, the SVG is drawn (`Draw`), what was drawn is held against the picture
//! (`compare`), and the model is shown both, with the places furthest apart side by side, and corrects its own work,
//! until it says it is done, nothing gets better any more, or the rounds are used up (`run`). A model reads what a
//! figure says far better than where it stands, so every picture it is shown has a ruler over it (`ruled`) in the units
//! it draws in.
//!
//! What comes back is a drawing: `<image>` is refused, so a picture is never handed back wrapped in an SVG, and so is
//! whatever runs or reaches outside the file (`check`). Asking the model and drawing are handed in
//! (`wisp_net::vectorize`), so the whole loop is tested here without either.

use crate::ai::{self, ImageData, Protocol};
use anyhow::{Context, Result, anyhow, bail};
use image::{Rgb, RgbImage, imageops};
use serde_json::{Value, json};

/// How many rounds a picture is given when the call does not say, and the most it may ask for.
pub const ROUNDS: usize = 6;
pub const MOST_ROUNDS: usize = 12;

/// The longest edge the picture is sent and drawn at: beyond it a model sees no more.
const SHOWN_EDGE: u32 = 1568;
/// The longest edge the two are compared at.
const COMPARED_EDGE: u32 = 800;
/// The most an SVG may be, in bytes: beyond it nobody edits it, and no round is answered with it.
const MOST_BYTES: usize = 2_000_000;
/// How many points of likeness a change may cost and still be kept: the measure is not the eye, and the model has
/// reasons (a word in another typeface) that it does not see.
const GIVE: f32 = 1.;
/// A gain smaller than this is none; after `STILL` rounds without one the picture is taken as done.
const GAIN: f32 = 0.3;
const STILL: usize = 3;
/// The places shown side by side, of the `CELLS` × `CELLS` the picture is divided into.
const PLACES: usize = 3;
const CELLS: u32 = 8;

/// What is to be drawn anew.
pub struct Job<'a> {
    /// The picture's file: PNG, JPEG or WebP.
    pub picture: &'a [u8],
    pub rounds: usize,
    /// What the person wants of it besides, in their words; may be empty.
    pub wish: &'a str,
}

/// Drawing a picture anew, as a front end lends it to the tool (`tools::Reach`).
pub type Trace<'a> = &'a dyn Fn(&Job) -> Result<Traced, String>;
/// Asking the model: the messages so far, and what it said to them.
pub type Ask<'a> = dyn FnMut(&[Value]) -> Result<String, String> + 'a;
/// An SVG as pixels on white, of the width and height given.
pub type Draw<'a> = dyn FnMut(&str, u32, u32) -> Result<RgbImage, String> + 'a;

/// What came of one round.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Round {
    pub number: usize,
    /// How alike what it drew is, of 100; none when nothing could be drawn.
    pub likeness: Option<f32>,
    /// Whether the drawing goes on from it.
    pub kept: bool,
    /// What it drew, for the person to look at while the next round is on its way; empty when nothing could be drawn.
    pub svg: String,
}

/// What is said of the rounds of a run, as JSON: in the tool's result, and while it runs. `saved` is the number of the one
/// whose drawing the file is, once there is one.
pub fn rounds_said(rounds: &[Round], saved: Option<usize>) -> Value {
    rounds.iter().map(|round| {
        let mut said = json!({"round": round.number, "likeness": round.likeness.map(|likeness| (likeness as f64 * 10.).round() / 10.), "kept": round.kept});
        if saved == Some(round.number) { said["saved"] = json!(true) }
        said
    }).collect()
}

/// The rounds of a run still going, as its call's output for the time being: what `rounds_shown` reads.
pub fn so_far(rounds: &[Round]) -> String {
    json!({"rounds": rounds_said(rounds, None)}).to_string()
}

/// A round there is a picture of, read back from what was said of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub number: usize,
    pub likeness: f64,
    pub kept: bool,
    pub saved: bool,
}

/// The rounds that drew something, in their order, from a call's output as it was kept (`rounds_said`): what the
/// pictures under the call are, one each. Empty for any other output.
pub fn rounds_shown(output: &str) -> Vec<Shown> {
    let Ok(value) = serde_json::from_str::<Value>(output) else { return vec![] };
    value["rounds"].as_array().into_iter().flatten().filter_map(|round| Some(Shown { number: round["round"].as_u64()? as usize, likeness: round["likeness"].as_f64()?, kept: round["kept"] == true, saved: round["saved"] == true })).collect()
}

/// Why the rounds ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    /// The model looked and had nothing more to change.
    Done,
    /// Round after round nothing got better.
    Settled,
    /// The rounds were used up.
    Rounds,
    /// The person stopped it.
    Stopped,
    /// A later round was not answered: what there was by then is kept.
    Failed(String),
}

impl Ended {
    pub fn key(&self) -> &'static str {
        match self {
            Ended::Done => "done",
            Ended::Settled => "settled",
            Ended::Rounds => "rounds",
            Ended::Stopped => "stopped",
            Ended::Failed(_) => "failed",
        }
    }
}

/// A picture drawn anew.
#[derive(Clone, Debug)]
pub struct Traced {
    pub svg: String,
    pub width: u32,
    pub height: u32,
    pub likeness: f32,
    pub rounds: Vec<Round>,
    /// The number of the round whose drawing `svg` is.
    pub saved: usize,
    pub ended: Ended,
    /// The model that drew it.
    pub model: String,
}

/// The rules a model draws by.
pub const SYSTEM: &str = "你把一张位图照原样重画成 SVG。你会反复看到自己画出来的样子和原图的对比，每一轮都要自己看出差别并改掉，直到看不出差别。\n\n\
规则：\n\
1. 只画原图里有的东西：不添、不减、不美化、不纠正。文字、数字、坐标刻度逐字照抄；看不清的字照看到的样子写，不要猜成别的词。\n\
2. 数据的位置就是数据：点、柱高、曲线、误差线按原图的像素坐标画，先定坐标轴和刻度，再按刻度放数据。\n\
3. 能编辑：文字用 <text>（写明 font-family、font-size、text-anchor），直线、矩形、圆用对应的元素，同类的东西放进有 id 的 <g>，重复的形状用 <defs> 和 <use>。不要用成千上万个小色块去拼像素。\n\
4. 根元素的 viewBox 用给出的尺寸，一个单位就是原图的一个像素。只用 SVG 自己的图形：不能有 <image>、<foreignObject>、<script>、动画，也不能引用外部的文件、字体和网址。";

/// The first thing a model is told, with the picture.
fn first_words(width: u32, height: u32, ruled: bool, clear: bool, wish: &str) -> String {
    let mut said = format!("把这张图重画成 SVG。原图 {width} × {height} 像素，根元素写 <svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\">。\n");
    if ruled { said.push_str("第一张是原图；第二张是同一张图叠上了标尺，红色的线和数字是 viewBox 坐标，不属于原图，不要画出来。每样东西的位置都照标尺读数，不要凭感觉估：先读出坐标轴两端和每个刻度的坐标，再读数据和文字的。\n") }
    if clear { said.push_str("原图的背景是透明的（这里垫了白色给你看），不要画背景。\n") }
    if !wish.trim().is_empty() { said.push_str(&format!("用户的要求：{}\n", wish.trim())) }
    said.push_str("只输出完整的 SVG，不加说明。\n如果这张图主要是照片（显微照片、凝胶、实物照片），画不成有意义的矢量图，只输出一行：UNSUITABLE: 原因");
    said
}

/// How a later answer is to be written.
const HOW: &str = "先对照标尺，把同一样东西在原图里和你画的图里的坐标各读一遍，差几个单位就挪几个单位；从大到小：坐标轴和刻度、数据、文字的位置和大小、线宽和颜色。一次把看到的差别都改掉。然后二选一：\n\
- 还有要改的，只写改动。每处一块，格式如下；「原来的」必须和你上一版 SVG 里的文字逐字相同，而且只出现一次：\n<<<<\n原来的\n====\n改成的\n>>>>\n改动很大时，也可以输出完整的新 SVG。\n\
- 和原图已经看不出差别，只输出一行：DONE";

// ---- what a model answered

/// A model's answer, read.
#[derive(Clone, Debug, PartialEq)]
enum Reply {
    Whole(String),
    /// What stands in the SVG, and what is to stand there.
    Edits(Vec<(String, String)>),
    Done,
    Unsuitable(String),
    Nothing,
}

fn read_reply(text: &str) -> Reply {
    if let Some(edits) = read_edits(text) { return Reply::Edits(edits) }
    if let Some(from) = text.find("<svg") {
        // One cut off has no end, and says so when it is read.
        let to = text.rfind("</svg>").filter(|to| *to > from).map_or(text.len(), |to| to + "</svg>".len());
        return Reply::Whole(text[from..to].to_string());
    }
    for line in text.lines().map(|line| line.trim().trim_matches(['`', '*'])) {
        if let Some(why) = line.strip_prefix("UNSUITABLE") { return Reply::Unsuitable(why.trim_start_matches([':', '：', ' ']).trim().to_string()) }
        if line.trim_end_matches(['.', '。']) == "DONE" { return Reply::Done }
    }
    Reply::Nothing
}

/// The blocks of changes in an answer; none when it has none.
fn read_edits(text: &str) -> Option<Vec<(String, String)>> {
    let (mut edits, mut old, mut new) = (vec![], None::<Vec<&str>>, None::<Vec<&str>>);
    for line in text.lines() {
        match line.trim() {
            "<<<<" => (old, new) = (Some(vec![]), None),
            "====" if old.is_some() && new.is_none() => new = Some(vec![]),
            ">>>>" => {
                if let (Some(old), Some(new)) = (old.take(), new.take()) { edits.push((old.join("\n"), new.join("\n"))) }
            }
            _ => {
                if let Some(lines) = new.as_mut().or(old.as_mut()) { lines.push(line) }
            }
        }
    }
    (!edits.is_empty()).then_some(edits)
}

/// The SVG with the changes made. All of them or none: half of them would be a drawing the model has not seen.
fn edited(svg: &str, edits: &[(String, String)]) -> Result<String> {
    let mut svg = svg.to_string();
    for (n, (old, new)) in edits.iter().enumerate() {
        let old = old.trim();
        let found = if old.is_empty() { 0 } else { svg.matches(old).count() };
        if found != 1 { bail!("第 {} 处改动的原文在 SVG 里出现了 {found} 次，应当正好一次。", n + 1) }
        svg = svg.replacen(old, new.trim(), 1);
    }
    Ok(svg)
}

/// Elements a drawing has no use for: a picture put in whole, what runs or moves, and what leads out of the file.
const REFUSED: [&str; 14] = ["image", "feimage", "script", "foreignobject", "iframe", "embed", "object", "audio", "video", "a", "animate", "animatemotion", "animatetransform", "set"];

/// An SVG as it may be kept: well formed, of the picture's own size, and nothing in it that runs, reaches outside the
/// file or is a picture itself. The error is for the model that wrote it.
pub fn check(svg: &str, width: u32, height: u32) -> Result<String> {
    if svg.len() > MOST_BYTES { bail!("SVG 太大了（{} 字节）：用图形和 <use> 画，不要拼像素。", svg.len()) }
    let mut svg = svg.trim().to_string();
    let opening = svg.find('>').ok_or_else(|| anyhow!("SVG 不完整。"))?;
    if !svg[..opening].contains("xmlns=") { svg.insert_str("<svg".len(), " xmlns=\"http://www.w3.org/2000/svg\""); }
    let doc = roxmltree::Document::parse(&svg).map_err(|why| anyhow!("SVG 不是合法的 XML：{why}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" { bail!("根元素应当是 <svg>。") }
    let sizes: Vec<f32> = root.attribute("viewBox").unwrap_or("").split([' ', ',']).filter(|part| !part.is_empty()).filter_map(|part| part.parse().ok()).collect();
    let wanted = [0., 0., width as f32, height as f32];
    if sizes.len() != 4 || sizes.iter().zip(wanted).any(|(is, wanted)| (is - wanted).abs() > 1.) { bail!("根元素的 viewBox 应当是 \"0 0 {width} {height}\"。") }
    let mut drawn = 0;
    for node in doc.descendants() {
        if node.is_pi() { bail!("SVG 里不能有处理指令（<?…?>）。") }
        if !node.is_element() { continue }
        let name = node.tag_name().name();
        if REFUSED.contains(&name.to_lowercase().as_str()) { bail!("不能用 <{name}>：只用 SVG 自己的图形来画。") }
        if ["path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "text"].contains(&name) { drawn += 1 }
        if name == "style" && node.descendants().filter_map(|part| part.text()).any(leads_out) { bail!("<style> 里不能引用外部的文件或网址。") }
        for attribute in node.attributes() {
            let (name, value) = (attribute.name(), attribute.value().trim());
            if name.to_lowercase().starts_with("on") { bail!("不能有事件属性 {name}。") }
            if (name == "href" && !value.starts_with('#')) || leads_out(value) { bail!("{name}=\"{}\" 引用了文件外的东西，只能引用这个 SVG 里的 #id。", value.chars().take(60).collect::<String>()) }
        }
    }
    if drawn == 0 { bail!("SVG 里没有画任何东西。") }
    drop(doc);
    Ok(svg)
}

/// An SVG that opens at this size, whatever units it is drawn in: what it says of its own size gives way.
fn sized(svg: &str, width: u32, height: u32) -> String {
    let Ok(doc) = roxmltree::Document::parse(svg) else { return svg.into() };
    let mut said: Vec<_> = doc.root_element().attributes().filter(|attribute| attribute.namespace().is_none() && matches!(attribute.name(), "width" | "height")).map(|attribute| attribute.range()).collect();
    said.sort_by_key(|range| std::cmp::Reverse(range.start));
    let mut sized = svg.to_string();
    for range in said { sized.replace_range(range, "") }
    let at = doc.root_element().range().start + "<svg".len();
    sized.insert_str(at, &format!(" width=\"{width}\" height=\"{height}\""));
    sized
}

/// Whether a value or a style sheet names something outside the file. An escaped letter counts: a drawing needs none,
/// and `u\72l(…)` is one way to write an address past a reader.
fn leads_out(text: &str) -> bool {
    let lower = text.to_lowercase();
    let mut addresses = lower.split("url(").skip(1);
    lower.contains("@import") || lower.contains("javascript:") || lower.contains('\\') || addresses.any(|rest| !rest.trim_start_matches([' ', '"', '\'']).starts_with('#'))
}

// ---- held against the picture

/// A part of the picture, in its pixels: left, top, width, height.
type Place = (u32, u32, u32, u32);

/// How far from the ground a colour is something drawn: less is the grain of a JPEG.
const DRAWN: f32 = 0.04;

/// How alike two pictures of one size are.
#[derive(Clone, Debug)]
pub struct Compared {
    /// Of 100, counted over what is drawn in either of them and not over the empty ground, of which every figure is
    /// mostly made and which is alike before a line is drawn.
    pub likeness: f32,
    /// The places furthest apart, the worst first.
    pub apart: Vec<Place>,
}

/// What a figure stands on: one colour, or a wash from one into another (a banner, a slide), which is no more
/// something drawn than white is. Counted as drawn it would be nearly all there is, and a likeness that of two washes.
struct Ground {
    flat: Rgb<u8>,
    /// Of each part of the colour, what `terms` are multiplied by.
    wash: Option<[[f32; 6]; 3]>,
}

/// A place in a picture, both ways from -1 to 1, as the terms of a surface of the second degree.
fn terms(x: u32, y: u32, (width, height): (u32, u32)) -> [f32; 6] {
    let along = |at: u32, of: u32| if of > 1 { 2. * at as f32 / (of - 1) as f32 - 1. } else { 0. };
    let (x, y) = (along(x, width), along(y, height));
    [1., x, y, x * x, x * y, y * y]
}

impl Ground {
    /// Read off the edge of the picture, where there is seldom anything drawn: a surface laid through its colours,
    /// and once more without those far from it. Where it does not hold for most of the edge, the ground is the colour most of the picture is.
    fn of(picture: &RgbImage) -> Ground {
        let mut counts = std::collections::HashMap::<[u8; 3], (usize, Rgb<u8>)>::new();
        for pixel in picture.pixels() { counts.entry(pixel.0.map(|part| part >> 3)).or_insert((0, *pixel)).0 += 1 }
        // Of two counted alike the brighter, so that the answer is one answer.
        let flat = counts.into_values().max_by_key(|(count, pixel)| (*count, pixel.0)).map_or(Rgb([255, 255, 255]), |(_, pixel)| pixel);
        let (width, height) = picture.dimensions();
        let edge: Vec<([f32; 6], Rgb<u8>)> = picture.enumerate_pixels().filter(|&(x, y, _)| x < 2 || y < 2 || x + 2 >= width || y + 2 >= height).map(|(x, y, pixel)| (terms(x, y, (width, height)), *pixel)).collect();
        let near = |wash: &[[f32; 6]; 3], (at, pixel): &([f32; 6], Rgb<u8>)| apart(&washed(wash, at), pixel) < DRAWN;
        let wash = laid(&edge).and_then(|wash| laid(&edge.iter().filter(|one| near(&wash, one)).copied().collect::<Vec<_>>())).filter(|wash| edge.iter().filter(|one| near(wash, one)).count() * 5 >= edge.len() * 4);
        Ground { flat, wash }
    }

    fn at(&self, x: u32, y: u32, size: (u32, u32)) -> Rgb<u8> {
        self.wash.as_ref().map_or(self.flat, |wash| washed(wash, &terms(x, y, size)))
    }
}

fn washed(wash: &[[f32; 6]; 3], at: &[f32; 6]) -> Rgb<u8> {
    Rgb(wash.map(|by| by.iter().zip(at).map(|(by, at)| by * at).sum::<f32>().round().clamp(0., 255.) as u8))
}

/// The surface through these colours, by least squares. None where they do not settle one.
fn laid(points: &[([f32; 6], Rgb<u8>)]) -> Option<[[f32; 6]; 3]> {
    // Six equations in six unknowns, with a column for each part of the colour.
    let mut rows = [[0f64; 9]; 6];
    for (at, pixel) in points {
        for (row, by) in rows.iter_mut().zip(at) {
            for (cell, with) in row.iter_mut().zip(at.iter().copied().chain(pixel.0.map(f32::from))) { *cell += (by * with) as f64 }
        }
    }
    for n in 0..6 {
        let pivot = (n..6).max_by(|a, b| rows[*a][n].abs().total_cmp(&rows[*b][n].abs()))?;
        rows.swap(n, pivot);
        if rows[n][n].abs() < 1e-3 { return None }
        let by = rows[n];
        for (_, row) in rows.iter_mut().enumerate().filter(|(m, _)| *m != n) {
            let times = row[n] / by[n];
            for (cell, with) in row.iter_mut().zip(by) { *cell -= times * with }
        }
    }
    Some([0, 1, 2].map(|part| [0, 1, 2, 3, 4, 5].map(|n| (rows[n][6 + part] / rows[n][n]) as f32)))
}

fn apart(a: &Rgb<u8>, b: &Rgb<u8>) -> f32 {
    (0..3).map(|part| a.0[part].abs_diff(b.0[part])).max().unwrap_or(0) as f32 / 255.
}

/// Hold what was drawn against the picture. Both are blurred a little first: a line half a pixel off and an edge
/// smoothed another way are not differences anyone sees.
pub fn compare(picture: &RgbImage, drawn: &RgbImage) -> Compared {
    let (width, height) = picture.dimensions();
    let (small_w, small_h) = within(width, height, COMPARED_EDGE);
    let small = |of: &RgbImage| imageops::resize(of, small_w, small_h, imageops::FilterType::Triangle);
    let (a, b) = (small(picture), small(drawn));
    let base = Ground::of(&a);
    let fine = gap(&imageops::blur(&a, 1.2), &imageops::blur(&b, 1.2), &base);
    // Seen from afar as well: a thing a dozen pixels off its place overlaps with it no more than one at the other end,
    // and moving it nearer is to count before it is there. Blurred at a quarter of the size, where that is cheap.
    let (far_w, far_h) = (small_w.div_ceil(4), small_h.div_ceil(4));
    let far = |of: &RgbImage| imageops::blur(&imageops::resize(of, far_w, far_h, imageops::FilterType::Triangle), 3.);
    let coarse = gap(&far(&a), &far(&b), &base);
    let mut worst: Vec<usize> = (0..fine.cells.len()).filter(|cell| fine.cells[*cell] > 0. && fine.cells[*cell] >= fine.off * 0.02).collect();
    worst.sort_by(|a, b| fine.cells[*b].total_cmp(&fine.cells[*a]));
    let apart = worst.into_iter().take(PLACES).map(|cell| place(cell as u32 % CELLS, cell as u32 / CELLS, width, height)).collect();
    Compared { likeness: 50. * (fine.share() + coarse.share()), apart }
}

/// The gap between two pictures of one size: how much of what is drawn in either is not alike, and in which cells.
struct Gap {
    off: f32,
    all: f32,
    cells: Vec<f32>,
}

impl Gap {
    fn share(&self) -> f32 {
        if self.all > 0. { 1. - self.off / self.all } else { 1. }
    }
}

fn gap(a: &RgbImage, b: &RgbImage, ground: &Ground) -> Gap {
    let (width, height) = a.dimensions();
    let (mut off, mut all) = (0f32, 0f32);
    let mut cells = vec![0f32; (CELLS * CELLS) as usize];
    for (x, y, pixel) in a.enumerate_pixels() {
        let other = b.get_pixel(x, y);
        let base = ground.at(x, y, (width, height));
        let there = apart(pixel, &base).max(apart(other, &base));
        if there < DRAWN { continue }
        let gap = apart(pixel, other);
        off += gap;
        all += there.max(gap);
        cells[(y * CELLS / height * CELLS + x * CELLS / width) as usize] += gap;
    }
    Gap { off, all, cells }
}

/// A picture with a ruler over it: lines at round numbers, named at the top and at the left. `window` is the part of the
/// drawing the picture shows, in its units. The picture as it is where the ruler cannot be drawn.
fn ruled(picture: &RgbImage, window: (f32, f32, f32, f32), draw: &mut Draw) -> RgbImage {
    let (x, y, w, h) = window;
    let long = w.max(h);
    // Ten lines or so along the longer side, at 1, 2 or 5 of some power of ten.
    let power = 10f32.powf((long / 10.).log10().floor());
    let step = [1., 2., 5., 10.].map(|times| times * power).into_iter().find(|step| long / step <= 14.).unwrap_or(power * 10.).max(1.);
    let size = long / 55.;
    let mut lines = String::new();
    let along = |from: f32, span: f32| ((from / step).ceil() as i32..=((from + span) / step).floor() as i32).map(move |n| n as f32 * step);
    for at in along(x, w) { lines.push_str(&format!("<path d=\"M{at} {y}v{h}\"/><text x=\"{}\" y=\"{}\">{at}</text>", at + size * 0.2, y + size)); }
    for at in along(y, h) { lines.push_str(&format!("<path d=\"M{x} {at}h{w}\"/><text x=\"{}\" y=\"{}\">{at}</text>", x + size * 0.2, at - size * 0.2)); }
    let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{x} {y} {w} {h}\"><g stroke=\"#f00\" stroke-opacity=\"0.35\" stroke-width=\"{}\" font-family=\"Arial, Helvetica, sans-serif\" font-size=\"{size}\"><g fill=\"#d00\" style=\"paint-order:stroke\">{lines}</g></g></svg>", long / 1400.);
    let mut out = picture.clone();
    if let Ok(ruler) = draw(&svg, picture.width(), picture.height()) {
        for (pixel, over) in out.pixels_mut().zip(ruler.pixels()) {
            for part in 0..3 { pixel.0[part] = (pixel.0[part] as u16 * over.0[part] as u16 / 255) as u8 }
        }
    }
    out
}

/// A cell of the picture with a quarter of one around it, so that what stands on its edge is seen whole.
fn place(column: u32, row: u32, width: u32, height: u32) -> Place {
    let span = |at: u32, whole: u32| {
        let cell = whole as f32 / CELLS as f32;
        let from = ((at as f32 - 0.25) * cell).max(0.) as u32;
        let to = (((at as f32 + 1.25) * cell).ceil() as u32).min(whole);
        (from, (to - from).max(1))
    };
    let ((x, w), (y, h)) = (span(column, width), span(row, height));
    (x, y, w, h)
}

/// A width and height made to fit an edge, never larger and never nothing.
fn within(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let scale = (edge as f32 / width.max(height).max(1) as f32).min(1.);
    let fit = |side: u32| ((side as f32 * scale).round() as u32).max(1);
    (fit(width), fit(height))
}

/// The places one under the other, the picture's at the left and what was drawn at the right, enlarged alike, each with
/// the same ruler: what stands at 212 in one and at 224 in the other is 12 off.
fn side_by_side(picture: &RgbImage, drawn: &RgbImage, places: &[Place], draw: &mut Draw) -> Option<RgbImage> {
    const WIDTH: u32 = 560;
    const HEIGHT: u32 = 420;
    const GAP: u32 = 12;
    let rows: Vec<(RgbImage, RgbImage)> = places.iter().map(|&(x, y, w, h)| {
        let larger = (WIDTH as f32 / w as f32).min(HEIGHT as f32 / h as f32);
        let (to_w, to_h) = (((w as f32 * larger) as u32).max(1), ((h as f32 * larger) as u32).max(1));
        let window = (x as f32, y as f32, w as f32, h as f32);
        let mut cut = |of: &RgbImage| ruled(&imageops::resize(&imageops::crop_imm(of, x, y, w, h).to_image(), to_w, to_h, imageops::FilterType::CatmullRom), window, draw);
        (cut(picture), cut(drawn))
    }).collect();
    if rows.is_empty() { return None }
    let height = rows.iter().map(|(left, _)| left.height()).sum::<u32>() + GAP * (rows.len() as u32 - 1);
    let mut sheet = RgbImage::from_pixel(2 * WIDTH + GAP, height, Rgb([128, 128, 128]));
    let mut top = 0i64;
    for (left, right) in &rows {
        imageops::replace(&mut sheet, left, 0, top);
        imageops::replace(&mut sheet, right, (WIDTH + GAP) as i64, top);
        top += (left.height() + GAP) as i64;
    }
    Some(sheet)
}

/// Pixels as a model is given them.
fn given(picture: &RgbImage) -> Result<ImageData, String> {
    let mut bytes = std::io::Cursor::new(vec![]);
    picture.write_to(&mut bytes, image::ImageFormat::Png).map_err(|why| format!("图片写不出来：{why}"))?;
    let mut kind = "image/png";
    // The services stop at a few megabytes for one picture.
    if bytes.get_ref().len() > 3_500_000 {
        bytes = std::io::Cursor::new(vec![]);
        picture.write_to(&mut bytes, image::ImageFormat::Jpeg).map_err(|why| format!("图片写不出来：{why}"))?;
        kind = "image/jpeg";
    }
    Ok(ImageData { media_type: kind.into(), data: ai::base64(bytes.get_ref()) })
}

/// The picture on white, and whether its ground shows through.
fn on_white(picture: &image::DynamicImage) -> (RgbImage, bool) {
    if !picture.color().has_alpha() { return (picture.to_rgb8(), false) }
    let rgba = picture.to_rgba8();
    let clear = rgba.pixels().filter(|pixel| pixel.0[3] < 128).count();
    let laid = RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        Rgb([r, g, b].map(|part| ((part as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8))
    });
    (laid, clear * 20 > rgba.pixels().len())
}

// ---- the rounds

/// The drawing as it stands.
struct Standing {
    number: usize,
    svg: String,
    drawn: RgbImage,
    compared: Compared,
}

/// Draw `job`'s picture anew, round after round. `ask` puts the messages to the model under `SYSTEM`, `draw` makes
/// pixels of an SVG, `stop` is asked before every round, and `heard` is told of each as it ends.
///
/// Every round is one question of the same length, not a conversation that grows: the picture, the SVG as it stands,
/// and how it came out. What earlier rounds tried and lost is not sent again.
pub fn run(job: &Job, protocol: Protocol, ask: &mut Ask, draw: &mut Draw, stop: &dyn Fn() -> bool, heard: &mut dyn FnMut(&Round)) -> Result<Traced, String> {
    let picture = image::load_from_memory(job.picture).map_err(|why| format!("这张图片读不出来：{why}"))?;
    let (width, height) = (picture.width(), picture.height());
    if width < 8 || height < 8 { return Err(format!("这张图片只有 {width} × {height} 像素，太小了。")) }
    let (whole, clear) = on_white(&picture);
    drop(picture);
    let (shown_w, shown_h) = within(width, height, SHOWN_EDGE);
    let shown = if (shown_w, shown_h) == (width, height) { whole } else { imageops::resize(&whole, shown_w, shown_h, imageops::FilterType::CatmullRom) };
    // The SVG is drawn in the pixels of the picture as the model is shown it, whatever size it was given at: told of a
    // larger one, a model reads places off the picture it sees and puts them down small, in a corner.
    let measured = ruled(&shown, (0., 0., shown_w as f32, shown_h as f32), draw);
    let mut pictures = vec![given(&shown)?];
    if measured != shown { pictures.push(given(&measured)?) }
    let first = ai::user_message_with(protocol, &first_words(shown_w, shown_h, pictures.len() > 1, clear, job.wish), &pictures);

    let limit = job.rounds.clamp(1, MOST_ROUNDS);
    let (mut rounds, mut standing, mut best, mut still) = (Vec::<Round>::new(), None::<Standing>, 0f32, 0);
    // The drawing `best` is the likeness of.
    let mut top = (String::new(), 0);
    // What the last answer came to when it was not used, for the next question.
    let mut note = String::new();
    // An answer before there is any drawing that could not be used.
    let mut refused = String::new();
    // Whether the last question got no answer: a model that thought to its length and said nothing is asked once more.
    let mut failed = false;
    let mut ended = Ended::Rounds;
    for number in 1..=limit {
        if stop() {
            ended = Ended::Stopped;
            break;
        }
        let mut wire = vec![first.clone()];
        match &standing {
            Some(now) => {
                wire.push(ai::assistant_message(&now.svg));
                wire.push(shown_again(protocol, &shown, now, &note, limit - number, draw)?);
            }
            None if !refused.is_empty() => {
                wire.push(ai::assistant_message(&refused));
                wire.push(ai::user_message(&format!("这个 SVG 用不了：{note}\n改好后重新输出完整的 SVG，不加说明。")));
            }
            None => {}
        }
        let said = match ask(&wire) {
            Ok(said) => { failed = false; said }
            Err(_) if standing.is_some() && !failed && number < limit && !stop() => {
                failed = true;
                let round = Round { number, ..Default::default() };
                heard(&round);
                rounds.push(round);
                continue;
            }
            // Stopped while it was answering, or not answered: a drawing already there is not thrown away for it.
            Err(why) if standing.is_some() => {
                ended = if stop() { Ended::Stopped } else { Ended::Failed(why) };
                break;
            }
            Err(why) => return Err(why),
        };
        let svg = match (read_reply(&said), &standing) {
            (Reply::Done, Some(_)) => {
                ended = Ended::Done;
                break;
            }
            (Reply::Unsuitable(why), None) => return Err(format!("模型认为这张图不适合转成 SVG：{}", if why.is_empty() { "它主要是照片" } else { &why })),
            (Reply::Whole(svg), _) => check(&svg, shown_w, shown_h),
            (Reply::Edits(edits), Some(now)) => edited(&now.svg, &edits).and_then(|svg| check(&svg, shown_w, shown_h)),
            _ => Err(anyhow!("回答里没有 SVG。")),
        };
        let drawn = svg.and_then(|svg| {
            let drawn = draw(&svg, shown_w, shown_h).map_err(anyhow::Error::msg).context("SVG 画不出来")?;
            let compared = compare(&shown, &drawn);
            Ok(Standing { number, svg, drawn, compared })
        });
        let round = match drawn {
            Ok(new) => {
                let (likeness, svg) = (new.compared.likeness, new.svg.clone());
                let kept = standing.is_none() || likeness >= best - GIVE;
                still = if standing.is_none() || likeness >= best + GAIN { 0 } else { still + 1 };
                note = if kept { String::new() } else { format!("你上一轮的改动让相似度从 {best:.1} 降到了 {likeness:.1}，已经退回到改动之前的样子（就是上面这一版）。换一个改法。") };
                if kept {
                    if top.0.is_empty() || likeness > best { (top, best) = ((new.svg.clone(), number), likeness) }
                    standing = Some(new);
                }
                Round { number, likeness: Some(likeness), kept, svg }
            }
            Err(why) => {
                still += 1;
                note = match &standing {
                    Some(_) => format!("你上一轮的回答没有用上：{why:#} 上面还是改动之前的那一版。"),
                    None => format!("{why:#}"),
                };
                if standing.is_none() { refused = if said.trim().is_empty() { "（空）".into() } else { said } }
                Round { number, ..Default::default() }
            }
        };
        heard(&round);
        rounds.push(round);
        if standing.is_some() && still >= STILL {
            ended = Ended::Settled;
            break;
        }
    }
    let Some(now) = standing else { return Err(if ended == Ended::Stopped { "用户按了停止，还没有画出 SVG。".into() } else { format!("模型 {} 轮都没有写出能用的 SVG：{note}", rounds.len()) }) };
    // The one the model said is done, a point less alike or not; where it said no such thing, the most alike.
    let ((svg, saved), likeness) = if ended == Ended::Done { ((now.svg, now.number), now.compared.likeness) } else { (top, best) };
    let svg = if (shown_w, shown_h) == (width, height) { svg } else { sized(&svg, width, height) };
    Ok(Traced { svg, width, height, likeness, rounds, saved, ended, model: String::new() })
}

/// The question of a later round: what the SVG looks like, and the places where it is furthest from the picture.
fn shown_again(protocol: Protocol, picture: &RgbImage, now: &Standing, note: &str, left: usize, draw: &mut Draw) -> Result<Value, String> {
    let mut images = vec![given(&ruled(&now.drawn, (0., 0., picture.width() as f32, picture.height() as f32), draw))?];
    let mut said = String::new();
    if !note.is_empty() { said.push_str(note); said.push('\n') }
    said.push_str(&format!("上面这版 SVG 画出来是第一张图（同样叠了标尺，红色的线和数字不是你画的）；和原图的相似度是 {:.1}（满分 100，只看有内容的地方；字体不同会扣一点，以你看到的为准）。\n", now.compared.likeness));
    if let Some(sheet) = side_by_side(picture, &now.drawn, &now.compared.apart, draw) {
        images.push(given(&sheet)?);
        let places: Vec<String> = now.compared.apart.iter().map(|&(x, y, w, h)| format!("x {x}–{}、y {y}–{}", x + w, y + h)).collect();
        said.push_str(&format!("第二张图是差得最多的 {} 处放大后的对比，左边是原图，右边是你画的，从上到下依次是（viewBox 坐标）：{}。\n", places.len(), places.join("；")));
    }
    if left == 0 { said.push_str("这是最后一轮。\n") }
    said.push_str(HOW);
    Ok(ai::user_message_with(protocol, &said, &images))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const HEAD: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 200 100\">";

    /// A black bar of this width on white: the picture is one, and so is what each SVG of these tests draws.
    fn bar(width: u32) -> RgbImage {
        RgbImage::from_fn(200, 100, |x, y| if (20..20 + width).contains(&x) && (30..60).contains(&y) { Rgb([0, 0, 0]) } else { Rgb([255, 255, 255]) })
    }

    fn png(picture: &RgbImage) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(vec![]);
        picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    fn svg(width: u32) -> String {
        format!("{HEAD}\n<rect id=\"bar\" x=\"20\" y=\"30\" width=\"{width}\" height=\"30\"/>\n</svg>")
    }

    /// Draws the one `rect` of an SVG by its width.
    fn draw(svg: &str, _: u32, _: u32) -> Result<RgbImage, String> {
        let width = svg.split(" width=\"").nth(1).and_then(|rest| rest.split('"').next()).and_then(|n| n.parse().ok()).ok_or("no rect")?;
        Ok(bar(width))
    }

    /// A run on a bar of 100 with a model that says these things one after another (nothing, at an empty one); what it was sent comes with it.
    fn told(replies: &[&str], rounds: usize) -> (Result<Traced, String>, Vec<Vec<Value>>) {
        let (picture, asked) = (png(&bar(100)), RefCell::new(vec![]));
        let mut left = replies.iter();
        let mut ask = |wire: &[Value]| -> Result<String, String> {
            asked.borrow_mut().push(wire.to_vec());
            left.next().filter(|said| !said.is_empty()).map(|said| said.to_string()).ok_or("服务断开了".to_string())
        };
        let done = run(&Job { picture: &picture, rounds, wish: "" }, Protocol::Anthropic, &mut ask, &mut draw, &|| false, &mut |_| {});
        (done, asked.into_inner())
    }

    #[test]
    fn a_drawing_is_corrected_until_the_model_sees_no_difference() {
        let (done, asked) = told(&[&format!("```svg\n{}\n```", svg(50)), "<<<<\nwidth=\"50\"\n====\nwidth=\"100\"\n>>>>", "DONE"], 6);
        let done = done.unwrap();
        assert_eq!((done.ended.clone(), done.width, done.height, done.svg), (Ended::Done, 200, 100, svg(100)));
        assert!(done.likeness > 99.9 && done.rounds.len() == 2 && done.rounds[0].likeness.unwrap() < 70., "{:?}", done.rounds);
        // Every round is the picture, the SVG as it stands and how it came out: no longer at the third than at the second.
        assert_eq!(asked.iter().map(Vec::len).collect::<Vec<_>>(), [1, 3, 3]);
        assert_eq!(asked[2][1]["content"], svg(100));
        // What it drew, and the places apart beside the picture's; drawn right, there is no such place.
        let pictures = |message: &Value| message["content"].as_array().unwrap().iter().filter(|block| block["type"] == "image").count();
        assert_eq!((pictures(&asked[0][0]), pictures(&asked[1][2]), pictures(&asked[2][2])), (1, 2, 1));
    }

    #[test]
    fn a_change_for_the_worse_is_taken_back_and_rounds_without_a_gain_end_it() {
        let (done, asked) = told(&[&svg(90), &svg(40), &svg(30), &svg(20), "DONE"], 6);
        let done = done.unwrap();
        assert_eq!((done.ended, done.svg), (Ended::Settled, svg(90)));
        assert_eq!(done.rounds.iter().map(|round| round.kept).collect::<Vec<_>>(), [true, false, false, false]);
        // A change that costs a little is gone on from, and handed over only where the model says that it is done.
        let (one, other) = (told(&[&svg(98), &svg(97), "DONE"], 6).0.unwrap(), told(&[&svg(98), &svg(97)], 2).0.unwrap());
        assert_eq!((one.svg, one.rounds[1].kept, other.svg, other.ended), (svg(97), true, svg(98), Ended::Rounds));
        assert!(asked[2][2].to_string().contains("已经退回") && asked[2][1]["content"] == svg(90));
    }

    #[test]
    fn an_answer_that_cannot_be_used_is_said_and_asked_again() {
        // Before there is a drawing: the answer goes back with what is wrong.
        let wrapped = format!("{HEAD}<image href=\"data:image/png;base64,AAAA\"/></svg>");
        let (done, asked) = told(&[&wrapped, &svg(100), "<<<<\nwidth=\"7\"\n====\nwidth=\"8\"\n>>>>", "DONE"], 6);
        let done = done.unwrap();
        assert_eq!((done.ended, done.svg, done.rounds[0].likeness), (Ended::Done, svg(100), None));
        assert!(asked[1][2]["content"].as_str().unwrap().contains("<image>"));
        // After: a change that names nothing in it leaves the drawing as it was.
        assert!(asked[3][2].to_string().contains("出现了 0 次"));
        // Never one that can be used; and a picture that is a photograph.
        assert!(told(&["Sure!", "Here"], 2).0.unwrap_err().contains("2 轮都没有写出"));
        assert!(told(&["UNSUITABLE: 电镜照片"], 6).0.unwrap_err().contains("电镜照片"));
    }

    #[test]
    fn a_large_picture_is_drawn_in_the_pixels_it_is_shown_in() {
        let picture = png(&RgbImage::from_fn(3136, 400, |x, y| if (200..1200).contains(&x) && (100..300).contains(&y) { Rgb([0, 0, 0]) } else { Rgb([255, 255, 255]) }));
        let asked = RefCell::new(vec![]);
        let mut ask = |wire: &[Value]| -> Result<String, String> {
            asked.borrow_mut().push(wire[0].to_string());
            Ok("<svg xmlns=\"http://www.w3.org/2000/svg\" height='9' viewBox=\"0 0 1568 200\" width=\"5\"><rect x=\"100\" y=\"50\" width=\"500\" height=\"100\"/></svg>".into())
        };
        let done = run(&Job { picture: &picture, rounds: 1, wish: "" }, Protocol::OpenAI, &mut ask, &mut |_, w, h| Ok(RgbImage::new(w, h)), &|| false, &mut |_| {}).unwrap();
        assert!(asked.borrow()[0].contains("0 0 1568 200") && !asked.borrow()[0].contains("3136"));
        assert_eq!((done.width, done.height), (3136, 400));
        let doc = roxmltree::Document::parse(&done.svg).unwrap();
        assert_eq!(["width", "height", "viewBox"].map(|name| doc.root_element().attribute(name).unwrap()), ["3136", "400", "0 0 1568 200"]);
        assert!(done.svg.contains("<rect x=\"100\" y=\"50\" width=\"500\" height=\"100\"/>"));
    }

    #[test]
    fn what_was_drawn_is_kept_when_a_later_round_fails_or_the_person_stops() {
        let (done, _) = told(&[&svg(90)], 6);
        assert_eq!(done.unwrap().ended, Ended::Failed("服务断开了".into()));
        // Once is asked again, twice in a row is the end.
        let (one, asked) = told(&[&svg(90), "", &svg(100), "", "DONE"], 6);
        let one = one.unwrap();
        assert_eq!((one.ended, one.svg, one.rounds.len(), asked.len()), (Ended::Done, svg(100), 4, 5));
        assert_eq!(told(&[&svg(90), "", "", "DONE"], 6).1.len(), 3);
        assert_eq!(told(&[], 6).0.unwrap_err(), "服务断开了");
        assert_eq!(told(&[&svg(60)], 1).0.unwrap().ended, Ended::Rounds);
        let (picture, asked) = (png(&bar(100)), Cell::new(0));
        let mut ask = |_: &[Value]| { asked.set(asked.get() + 1); Ok(svg(80)) };
        let done = run(&Job { picture: &picture, rounds: 6, wish: "" }, Protocol::OpenAI, &mut ask, &mut draw, &|| asked.get() == 1, &mut |_| {}).unwrap();
        assert_eq!((done.ended, asked.get()), (Ended::Stopped, 1));
    }

    #[test]
    fn an_svg_is_a_drawing_and_keeps_to_itself() {
        let with = |inside: &str| check(&format!("{HEAD}{inside}</svg>"), 200, 100).map_err(|why| why.to_string());
        for fine in ["<path d=\"M0 0h9\"/>", "<defs><circle id=\"dot\" r=\"2\"/></defs><use href=\"#dot\"/>", "<style>.a{fill:url(#g)}</style><rect class=\"a\"/>", "<rect fill=\"url('#g')\"/>"] { assert!(with(fine).is_ok(), "{fine}") }
        for bad in ["", "<g/>", "<rect/><script>1</script>", "<rect onclick=\"x()\"/>", "<rect/><use href=\"https://example.org/a.svg#b\"/>", "<rect fill=\"url(https://example.org/a)\"/>", "<rect/><style>@import 'a.css';</style>", "<rect/><style>a{fill:u\\72l(//example.org)}</style>", "<rect/><foreignObject/>", "<rect>", "<rect/><?xml-stylesheet href=\"a\"?>"] { assert!(with(bad).is_err(), "{bad}") }
        // The size is the picture's; a namespace left out is put in.
        assert!(check("<svg viewBox=\"0 0 100 100\"><rect/></svg>", 200, 100).unwrap_err().to_string().contains("0 0 200 100"));
        assert!(check("<svg viewBox=\"0,0,200,100\"><rect/></svg>", 200, 100).unwrap().starts_with("<svg xmlns="));
    }

    #[test]
    fn likeness_counts_what_is_drawn_and_not_the_ground() {
        let empty = RgbImage::from_pixel(200, 100, Rgb([255, 255, 255]));
        assert!(compare(&bar(100), &empty).likeness < 1.);
        // A thing out of its place counts for less the nearer it is, though neither overlaps with where it belongs.
        let mark = |at: u32| RgbImage::from_fn(200, 100, |x, y| if (at..at + 4).contains(&x) && (20..80).contains(&y) { Rgb([0, 0, 0]) } else { Rgb([255, 255, 255]) });
        assert!(compare(&mark(50), &mark(60)).likeness > compare(&mark(50), &mark(120)).likeness + 5.);
        assert_eq!((compare(&empty, &empty).likeness, compare(&bar(100), &bar(100)).likeness), (100., 100.));
        assert!(compare(&bar(100), &bar(99)).likeness > 97.);
        // On a wash the bar counts as it does on white: the wash alone is not half of the likeness.
        let washed = |width: u32| RgbImage::from_fn(200, 100, |x, y| if bar(width).get_pixel(x, y).0 == [0, 0, 0] { Rgb([0, 0, 0]) } else { Rgb([(250 - x / 5) as u8, (252 - y / 4) as u8, 250]) });
        let (nothing, half) = (washed(0), compare(&washed(100), &washed(50)).likeness);
        assert!(compare(&washed(100), &nothing).likeness < 1. && (half - compare(&bar(100), &bar(50)).likeness).abs() < 5., "{half}");
        // The place apart is where the bar is too short, x 70 to 120.
        let (x, y, w, h) = compare(&bar(100), &bar(50)).apart[0];
        assert!(x < 120 && x + w > 70 && y < 60 && y + h > 30, "{:?}", (x, y, w, h));
        // A ground that shows through is laid on white, and told of.
        let glass = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(10, 10, image::Rgba([0, 0, 0, 0])));
        assert_eq!((on_white(&glass).0.get_pixel(3, 3).0, on_white(&glass).1), ([255, 255, 255], true));
    }
}
