//! A Word file, slides or a workbook made smaller: its pictures written anew by the rule the PDFs have (`super`), every
//! other part as it was.
//!
//! What such a file adds to that rule:
//! - A picture cropped in the document is kept whole in the file. What is counted is what shows: a tenth of a picture
//!   shown keeps `LONGEST` pixels of its own, so nothing on the page gets coarser than an uncropped one would be.
//! - One laid as tiles (a slide's texture, a sheet's background) is laid at its size in pixels: it is left alone.
//! - A PNG that is a photograph, a TIFF and a BMP come out in another format. The part then has another ending, and the
//!   relationships that lead to it and the list of types say so.
//! - The colour profile and the way up a camera noted go with the picture.
//!
//! Left alone: what this cannot read as Word does (EMF, WMF, SVG, GIF), CMYK, a moving PNG, one with a gamma of its own.

use super::{LONGEST, QUALITY, SMALL, Shrunk};
use crate::docx::{Node, Zip, attr, beside, node, related, relationships};
use anyhow::{Result, anyhow, bail};
use image::codecs::{jpeg::JpegEncoder, png};
use image::metadata::Orientation;
use image::{ColorType, DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, imageops::FilterType};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

const LOCKED: &str = "这个文件加了密码，或者是改了扩展名的旧格式，压缩不了：请去掉密码或另存为新格式再试。";
const UNREADABLE: &str = "无法解析这个文件的结构，它可能已经损坏。";
const SIGNED: &str = "这个文件带有数字签名，压缩会让签名失效，所以没有压缩。";
const TYPES: &str = "[Content_Types].xml";
/// What is packed already, or would take long to try: a part with such an ending that is stored bare stays so.
const DENSE: [&str; 17] = ["png", "jpg", "jpeg", "jpe", "gif", "wdp", "mp4", "m4v", "mov", "avi", "wmv", "mpg", "mpeg", "mkv", "mp3", "m4a", "wma"];
/// Video and sound: this does not make them smaller, and says how much of the file they are.
const FILMS: [&str; 13] = ["mp4", "m4v", "mov", "avi", "wmv", "mpg", "mpeg", "mkv", "mp3", "m4a", "wma", "wav", "aac"];

pub(super) fn shrink(data: &[u8]) -> Result<Shrunk> {
    if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) { bail!(LOCKED) }
    let mut zip = Zip::read(data).map_err(|_| anyhow!(UNREADABLE))?;
    if !zip.has(TYPES) { bail!(UNREADABLE) }
    if zip.names().any(|name| name.starts_with("_xmlsignatures/")) { bail!(SIGNED) }
    let before = Zip::read(data).map_err(|_| anyhow!(UNREADABLE))?;
    let written = pictures(&zip);
    let images = written.len();
    // The parts by the names they have now, and what each was called.
    let mut renamed: HashMap<String, String> = HashMap::new();
    let mut taken: HashSet<String> = zip.names().map(str::to_lowercase).collect();
    for (part, picture) in &written {
        zip.set(part, &picture.bytes);
        let Some(ending) = picture.ending else { continue };
        let stem = &part[..part.len() - ending_of(part).len() - 1];
        let name = (1..).map(|n| if n == 1 { format!("{stem}.{ending}") } else { format!("{stem}-{n}.{ending}") }).find(|name| !taken.contains(&name.to_lowercase())).unwrap_or_default();
        taken.insert(name.to_lowercase());
        zip.rename(part, &name);
        renamed.insert(part.clone(), name);
    }
    if !renamed.is_empty() { lead_to(&mut zip, &renamed)? }
    zip.pack(|name| !DENSE.contains(&ending_of(name).as_str()));
    let bytes = zip.write();
    check(&before, &bytes, &written, &renamed)?;
    let films = before.names().filter(|name| FILMS.contains(&ending_of(name).as_str())).map(|name| before.packed(name)).sum();
    Ok(Shrunk { bytes, before: data.len(), images, films })
}

/// Whether the new file is the old one but for its pictures: every part there, the same byte for byte unless it is a
/// picture written anew or says where one is, and every picture one that opens.
fn check(before: &Zip, after: &[u8], written: &HashMap<String, Picture>, renamed: &HashMap<String, String>) -> Result<()> {
    let same = || -> Result<bool> {
        let after = Zip::read(after)?;
        if after.names().count() != before.names().count() { return Ok(false) }
        for name in before.names() {
            let new = after.get(renamed.get(name).map_or(name, String::as_str))?;
            let fits = match written.get(name) {
                Some(picture) => new.is_some_and(|new| ImageReader::new(Cursor::new(new)).with_guessed_format().ok().and_then(|reader| reader.into_dimensions().ok()) == Some(picture.size)),
                None if !renamed.is_empty() && (name == TYPES || name.ends_with(".rels")) => new.is_some(),
                None => new == before.get(name)?,
            };
            if !fits { return Ok(false) }
        }
        // Each picture is led to as often as it was, under the name it has now.
        let led = |zip: &Zip, part: &str| led_to(zip).get(part).copied().unwrap_or(0);
        Ok(renamed.iter().all(|(old, new)| led(before, old) == led(&after, new) && led(&after, old) == 0))
    };
    if same().unwrap_or(false) { Ok(()) } else { bail!(super::BROKEN) }
}

fn ending_of(part: &str) -> String {
    part.rsplit('/').next().and_then(|file| file.rsplit_once('.')).map(|(_, ending)| ending.to_lowercase()).unwrap_or_default()
}

// ---- where the pictures are shown

/// The part a `.rels` part belongs to.
fn owner(rels: &str) -> Option<String> {
    let (folder, file) = rels.rsplit_once('/')?;
    let folder = folder.strip_suffix("_rels")?;
    Some(format!("{folder}{}", file.strip_suffix(".rels")?))
}

/// How many relationships lead to each part.
fn led_to(zip: &Zip) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for rels in zip.names().filter(|name| name.ends_with(".rels")) {
        let (Some(owner), Ok(xml)) = (owner(rels), zip.text(rels)) else { continue };
        for (_, target) in relationships(&xml) { *counts.entry(beside(&owner, &target)).or_insert(0) += 1 }
    }
    counts
}

/// How a picture is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    /// The largest part of its width and of its height that shows anywhere.
    width: f64,
    height: f64,
    /// Its size in pixels counts where it is shown: laid as tiles, or cropped in a way not read here.
    fixed: bool,
}

/// How each picture is shown, by its part. One nothing here says anything of shows whole.
fn shown(zip: &Zip) -> HashMap<String, Shown> {
    let mut out: HashMap<String, Shown> = HashMap::new();
    for rels in zip.names().filter(|name| name.ends_with(".rels")) {
        let (Some(part), Ok(links)) = (owner(rels), zip.text(rels)) else { continue };
        if !relationships(&links).iter().any(|(kind, _)| kind.ends_with("/image")) { continue }
        let Ok(xml) = zip.text(&part) else { continue };
        let mut note = |id: Option<String>, width: f64, height: f64, fixed: bool| {
            let Some(target) = id.and_then(|id| related(&links, &id)) else { return };
            let now = out.entry(beside(&part, &target)).or_insert(Shown { width, height, fixed });
            *now = Shown { width: now.width.max(width), height: now.height.max(height), fixed: now.fixed || fixed };
        };
        // DrawingML: the picture, then within the same fill how it is cropped and whether it is laid as tiles.
        for (at, _) in xml.match_indices("<a:blip ") {
            let Some((Node::Open(_, tag) | Node::Empty(_, tag), _)) = node(&xml, at) else { continue };
            let fill = &xml[at..];
            let fill = &fill[..fill.find("blipFill>").unwrap_or(fill.len())];
            let crop = fill.find("<a:srcRect").and_then(|at| match node(fill, at) { Some((Node::Open(_, tag) | Node::Empty(_, tag), _)) => Some(tag), _ => None });
            let cut = |side: &str| crop.and_then(|tag| attr(tag, side)).map_or(0., |value| match value.strip_suffix('%') {
                Some(percent) => percent.trim().parse::<f64>().unwrap_or(0.) / 100.,
                None => value.trim().parse::<f64>().unwrap_or(0.) / 100_000.,
            }).clamp(0., 1.);
            note(attr(tag, "r:embed"), 1. - cut("l") - cut("r"), 1. - cut("t") - cut("b"), fill.contains("<a:tile"));
        }
        // VML of older files, and a sheet's background.
        for (tag_name, fixed) in [("<v:imagedata ", false), ("<v:fill ", true), ("<picture ", true)] {
            for (at, _) in xml.match_indices(tag_name) {
                let Some((Node::Open(_, tag) | Node::Empty(_, tag), _)) = node(&xml, at) else { continue };
                note(attr(tag, "r:id"), 1., 1., fixed || tag.contains(" crop"));
            }
        }
    }
    out
}

// ---- the pictures

struct Picture {
    bytes: Vec<u8>,
    size: (u32, u32),
    /// The ending of the format it is in now, when that is another.
    ending: Option<&'static str>,
}

/// The pictures written anew where it pays, by their parts.
fn pictures(zip: &Zip) -> HashMap<String, Picture> {
    let (shown, led, types) = (shown(zip), led_to(zip), zip.text(TYPES).unwrap_or_default());
    // The list of types in the usual words: else a part cannot be given another ending.
    let listed = types.contains("<Types") && types.contains("</Types>");
    let parts: Vec<&str> = zip.names().filter(|name| name.contains("/media/") && ["png", "jpg", "jpeg", "jpe", "tif", "tiff", "bmp", "dib"].contains(&ending_of(name).as_str()) && zip.packed(name) >= SMALL).collect();
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 6);
    let queue = std::sync::Mutex::new(parts.iter());
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let (queue, shown, led, types) = (&queue, &shown, &led, &types);
                scope.spawn(move || {
                    let mut done = vec![];
                    // The lock is let go inside `and_then`, before the picture is worked on.
                    while let Some(&part) = queue.lock().ok().and_then(|mut queue| queue.next()) {
                        let shown = shown.get(part).copied().unwrap_or(Shown { width: 1., height: 1., fixed: false });
                        if shown.fixed { continue }
                        let Ok(Some(data)) = zip.get(part) else { continue };
                        // One listed by its own name, or led to in a way not read here, keeps its name.
                        let free = listed && led.get(part).is_some_and(|count| *count > 0) && !types.contains(&format!("\"/{part}\""));
                        let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rewrite(&data, zip.packed(part), shown, free))).ok().flatten();
                        if let Some(written) = written { done.push((part.to_string(), written)) }
                    }
                    done
                })
            })
            .collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_default()).collect()
    })
}

/// The size a picture is kept at: what shows of it has at most `LONGEST` pixels on its longer side.
fn fitted(width: u32, height: u32, shown: Shown) -> (u32, u32) {
    let longer = (width as f64 * shown.width).max(height as f64 * shown.height);
    if longer <= LONGEST as f64 { return (width, height) }
    let scale = LONGEST as f64 / longer;
    (((width as f64 * scale).round() as u32).max(1), ((height as f64 * scale).round() as u32).max(1))
}

/// The picture `data` written smaller than the `packed` bytes it takes in the file, when it can be without changing how
/// it looks. Into another format only when it is `free` to have another name.
fn rewrite(data: &[u8], packed: usize, shown: Shown, free: bool) -> Option<Picture> {
    let format = image::guess_format(data).ok()?;
    match format {
        ImageFormat::Png if chunk(data, b"acTL").is_some() => return None,
        // A gamma of its own, without a profile or the word that it is sRGB, changes how it is drawn.
        ImageFormat::Png if chunk(data, b"gAMA").is_some_and(|gamma| gamma != 45_455u32.to_be_bytes()) && chunk(data, b"sRGB").is_none() && chunk(data, b"iCCP").is_none() => return None,
        ImageFormat::Jpeg if !matches!(components(data)?, 1 | 3) => return None,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Tiff | ImageFormat::Bmp => {}
        _ => return None,
    }
    let mut decoder = ImageReader::with_format(Cursor::new(data), format).into_decoder().ok()?;
    if matches!(decoder.original_color_type(), ExtendedColorType::Cmyk8 | ExtendedColorType::Cmyk16) || matches!(decoder.color_type(), ColorType::Rgb32F | ColorType::Rgba32F) { return None }
    let gray = !decoder.color_type().has_color();
    let profile = decoder.icc_profile().ok().flatten();
    if profile.as_ref().is_some_and(|profile| profile.get(16..20) != Some(if gray { b"GRAY" } else { b"RGB " })) { return None }
    let turned = decoder.orientation().is_ok_and(|turn| turn != Orientation::NoTransforms);
    if turned && format != ImageFormat::Jpeg { return None }
    let exif = if format == ImageFormat::Jpeg { decoder.exif_metadata().ok().flatten() } else { None };
    let picture = DynamicImage::from_decoder(decoder).ok()?;
    let (width, height) = (picture.width(), picture.height());
    let size = fitted(width, height, shown);
    let smaller = size != (width, height);
    // Gray or RGB, with what is transparent only where something is.
    let clear = picture.color().has_alpha() && picture.to_rgba8().pixels().any(|pixel| pixel[3] != 255);
    let mut picture = if clear { DynamicImage::ImageRgba8(picture.into_rgba8()) } else if gray { DynamicImage::ImageLuma8(picture.into_luma8()) } else { DynamicImage::ImageRgb8(picture.into_rgb8()) };
    if smaller { picture = scaled(picture, size) }
    let kind = ExtendedColorType::from(picture.color());
    let as_jpeg = || {
        let mut out = vec![];
        let mut encoder = JpegEncoder::new_with_quality(&mut out, QUALITY);
        if let Some(profile) = &profile { encoder.set_icc_profile(profile.clone()).ok()? }
        if let Some(exif) = &exif { encoder.set_exif_metadata(exif.clone()).ok()? }
        encoder.write_image(picture.as_bytes(), size.0, size.1, kind).ok().map(|()| out)
    };
    let as_png = || {
        let mut out = vec![];
        let mut encoder = png::PngEncoder::new_with_quality(&mut out, png::CompressionType::Default, png::FilterType::Adaptive);
        if let Some(profile) = &profile { encoder.set_icc_profile(profile.clone()).ok()? }
        encoder.write_image(picture.as_bytes(), size.0, size.1, kind).ok().map(|()| out)
    };
    let (bytes, to) = if format == ImageFormat::Jpeg {
        (as_jpeg()?, ImageFormat::Jpeg)
    } else {
        // Lossless unless a JPEG is less than half: then it is a photograph, and a JPEG does not show.
        let kept = format == ImageFormat::Png && !smaller;
        let lossless = if kept { None } else { Some(as_png()?) };
        match (if free && !clear { as_jpeg() } else { None }, lossless) {
            (Some(jpeg), lossless) if jpeg.len() * 2 <= lossless.as_ref().map_or(data.len(), Vec::len) => (jpeg, ImageFormat::Jpeg),
            (_, Some(lossless)) if free || format == ImageFormat::Png => (lossless, ImageFormat::Png),
            _ => return None,
        }
    };
    let ending = (to != format).then_some(if to == ImageFormat::Jpeg { "jpeg" } else { "png" });
    (bytes.len() * 10 <= packed * 9).then_some(Picture { bytes, size, ending })
}

/// Scaled down. What is transparent has a colour too, which must not run into the edge of what is seen: colours are
/// weighed by how much they cover.
fn scaled(picture: DynamicImage, (width, height): (u32, u32)) -> DynamicImage {
    let DynamicImage::ImageRgba8(mut picture) = picture else { return picture.resize_exact(width, height, FilterType::Triangle) };
    for pixel in picture.pixels_mut() {
        let cover = pixel[3] as u32;
        for at in 0..3 { pixel[at] = ((pixel[at] as u32 * cover + 127) / 255) as u8 }
    }
    let mut picture = image::imageops::resize(&picture, width, height, FilterType::Triangle);
    for pixel in picture.pixels_mut() {
        let cover = pixel[3] as u32;
        for at in 0..3 { pixel[at] = (pixel[at] as u32 * 255 + cover / 2).checked_div(cover).unwrap_or(0).min(255) as u8 }
    }
    DynamicImage::ImageRgba8(picture)
}

/// What a chunk of a PNG before its pixels holds.
fn chunk<'a>(png: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut at = 8;
    loop {
        let length = u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?) as usize;
        let found = png.get(at + 4..at + 8)?;
        if found == name { return png.get(at + 8..(at + 8).checked_add(length)?) }
        if found == b"IDAT" || found == b"IEND" { return None }
        at = at.checked_add(length)?.checked_add(12)?;
    }
}

/// How many colours a JPEG is made of: four are ink.
fn components(jpeg: &[u8]) -> Option<u8> {
    let mut at = 2;
    loop {
        if *jpeg.get(at)? != 0xFF { return None }
        let marker = *jpeg.get(at + 1)?;
        match marker {
            0xFF => at += 1,
            0x01 | 0xD0..=0xD8 => at += 2,
            0xC0..=0xCF if ![0xC4, 0xC8, 0xCC].contains(&marker) => return jpeg.get(at + 9).copied(),
            0xD9 | 0xDA => return None,
            _ => at += 2 + u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]) as usize,
        }
    }
}

// ---- a part under another name

/// The relationships that led to a part lead to it under its new name, and the endings in use have a type.
fn lead_to(zip: &mut Zip, renamed: &HashMap<String, String>) -> Result<()> {
    let every: Vec<String> = zip.names().filter(|name| name.ends_with(".rels")).map(str::to_string).collect();
    for rels in every {
        let Some(owner) = owner(&rels) else { continue };
        let xml = zip.text(&rels)?;
        let (mut out, mut from) = (String::with_capacity(xml.len()), 0);
        for (at, _) in xml.match_indices("<Relationship ") {
            let Some((Node::Open(_, tag) | Node::Empty(_, tag), _)) = node(&xml, at) else { continue };
            let Some(new) = attr(tag, "Target").and_then(|target| renamed.get(&beside(&owner, &target))) else { continue };
            // Only the name of the file is another; the way to it is written as it was.
            let Some(start) = tag.find("Target=").map(|start| start + 8) else { continue };
            let Some(end) = tag[start..].find(['"', '\'']).map(|end| start + end) else { continue };
            let folder = tag[start..end].rfind('/').map_or(start, |slash| start + slash + 1);
            out.push_str(&xml[from..at + folder]);
            out.push_str(&crate::manuscript::xml_escape(new.rsplit('/').next().unwrap_or(new)));
            from = at + end;
        }
        if from == 0 { continue }
        out.push_str(&xml[from..]);
        zip.set(&rels, out.as_bytes());
    }
    let mut types = zip.text(TYPES)?;
    for (ending, kind) in [("jpeg", "image/jpeg"), ("png", "image/png")] {
        let known = types.match_indices("<Default ").any(|(at, _)| matches!(node(&types, at), Some((Node::Open(_, tag) | Node::Empty(_, tag), _)) if attr(tag, "Extension").is_some_and(|known| known.eq_ignore_ascii_case(ending))));
        if known || !renamed.values().any(|name| ending_of(name) == ending) { continue }
        let start = types.find("<Types").ok_or_else(|| anyhow!(UNREADABLE))?;
        let end = start + types[start..].find('>').ok_or_else(|| anyhow!(UNREADABLE))? + 1;
        types.insert_str(end, &format!("<Default Extension=\"{ending}\" ContentType=\"{kind}\"/>"));
    }
    zip.set(TYPES, types.as_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

    /// A photograph (noise over a gradient) or a drawing (flat blocks), `clear` in a corner.
    fn picture(width: u32, height: u32, photo: bool, clear: bool) -> DynamicImage {
        let picture = image::RgbaImage::from_fn(width, height, |x, y| {
            let noise = ((x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) >> 7) as u8 % 48;
            let [r, g, b] = if photo { [(x * 200 / width) as u8 + noise, (y * 200 / height) as u8 + noise, 90 + noise] } else if (x / 300 + y / 300) % 2 == 0 { [255, 255, 255] } else { [20, 60, 160] };
            image::Rgba([r, g, b, if clear && x < width / 4 { 0 } else { 255 }])
        });
        if clear { DynamicImage::ImageRgba8(picture) } else { DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(picture).into_rgb8()) }
    }

    fn encoded(picture: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(vec![]);
        picture.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    /// Slides with one picture as `media/<name>`, shown by `fill` (what stands after the blip in its fill).
    fn deck(name: &str, data: &[u8], fill: &str) -> Vec<u8> {
        let mut zip = Zip::default();
        zip.set(TYPES, br#"<?xml version="1.0"?><Types xmlns="t"><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="tiff" ContentType="image/tiff"/></Types>"#);
        zip.set("_rels/.rels", format!(r#"<Relationships><Relationship Id="rId1" Type="{RELS}/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#).as_bytes());
        zip.set("ppt/presentation.xml", b"<p:presentation/>");
        zip.set("ppt/slides/slide1.xml", format!(r#"<p:sld><p:pic><p:blipFill><a:blip r:embed="rId2"/>{fill}</p:blipFill></p:pic><a:t>Roots</a:t></p:sld>"#).as_bytes());
        zip.set("ppt/slides/_rels/slide1.xml.rels", format!(r#"<Relationships><Relationship Id="rId1" Type="{RELS}/slideLayout" Target="../slideLayouts/slideLayout1.xml"/><Relationship Id="rId2" Type="{RELS}/image" Target="../media/{name}"/></Relationships>"#).as_bytes());
        zip.set(&format!("ppt/media/{name}"), data);
        zip.write()
    }

    /// The one picture of a file: its part, its bytes, its size.
    fn only(bytes: &[u8]) -> (String, Vec<u8>, (u32, u32)) {
        let zip = Zip::read(bytes).unwrap();
        let part = zip.names().find(|name| name.contains("/media/")).unwrap().to_string();
        let data = zip.get(&part).unwrap().unwrap();
        let read = image::load_from_memory(&data).unwrap();
        (part, data, (read.width(), read.height()))
    }

    #[test]
    fn a_photograph_kept_as_png_becomes_a_jpeg_that_the_slide_still_finds() {
        let before = deck("image 12.png", &encoded(&picture(3600, 2700, true, false), ImageFormat::Png), "");
        let shrunk = shrink(&before).unwrap();
        assert!(shrunk.worth() && shrunk.images == 1);
        let (part, data, size) = only(&shrunk.bytes);
        assert_eq!((part.as_str(), size), ("ppt/media/image 12.jpeg", (2400, 1800)));
        assert_eq!(image::guess_format(&data).unwrap(), ImageFormat::Jpeg);
        let zip = Zip::read(&shrunk.bytes).unwrap();
        let rels = zip.text("ppt/slides/_rels/slide1.xml.rels").unwrap();
        assert!(rels.contains(r#"Target="../media/image 12.jpeg""#) && rels.contains("slideLayout1.xml") && rels.ends_with("</Relationships>"), "{rels}");
        assert!(zip.text(TYPES).unwrap().contains(r#"<Default Extension="jpeg" ContentType="image/jpeg"/>"#));
        // The list of types stays the first part, and the slide is what it was.
        assert_eq!(zip.names().next(), Some(TYPES));
        assert_eq!(zip.get("ppt/slides/slide1.xml").unwrap(), Zip::read(&before).unwrap().get("ppt/slides/slide1.xml").unwrap());
        // Once more brings nothing.
        assert!(!shrink(&shrunk.bytes).unwrap().worth());
    }

    #[test]
    fn a_drawing_and_what_is_transparent_stay_lossless() {
        let drawing = shrink(&deck("a.png", &encoded(&picture(6000, 4000, false, false), ImageFormat::Png), "")).unwrap();
        assert_eq!(only(&drawing.bytes).0, "ppt/media/a.png");
        let shrunk = shrink(&deck("a.png", &encoded(&picture(3600, 2700, true, true), ImageFormat::Png), "")).unwrap();
        let (part, data, size) = only(&shrunk.bytes);
        assert_eq!((part.as_str(), size), ("ppt/media/a.png", (2400, 1800)));
        let read = image::load_from_memory(&data).unwrap().into_rgba8();
        assert_eq!((read.get_pixel(10, 10)[3], read.get_pixel(2000, 900)[3]), (0, 255));
    }

    #[test]
    fn a_tiff_is_kept_in_a_format_that_packs() {
        let shrunk = shrink(&deck("a.tiff", &encoded(&picture(1500, 1000, true, false), ImageFormat::Tiff), "")).unwrap();
        assert!(shrunk.worth());
        let (part, _, size) = only(&shrunk.bytes);
        assert_eq!((part.as_str(), size), ("ppt/media/a.jpeg", (1500, 1000)));
    }

    #[test]
    fn what_shows_of_a_cropped_picture_keeps_its_pixels() {
        let photo = encoded(&picture(4800, 1200, true, false), ImageFormat::Jpeg);
        let size = |fill: &str| only(&shrink(&deck("a.jpeg", &photo, fill)).unwrap().bytes).2;
        assert_eq!(size(""), (2400, 600));
        // Three quarters of its width show: they are 2400 pixels. A quarter of it is less than that already.
        assert_eq!(size(r#"<a:srcRect l="25000"/>"#), (3200, 800));
        assert_eq!(size(r#"<a:srcRect l="25%"/>"#), (3200, 800));
        assert_eq!(size(r#"<a:srcRect l="50000" r="25000"/>"#), (4800, 1200));
    }

    #[test]
    fn tiles_are_left_alone() {
        let photo = encoded(&picture(4800, 1200, true, false), ImageFormat::Jpeg);
        assert_eq!(shrink(&deck("a.jpeg", &photo, r#"<a:tile sx="100000"/>"#)).unwrap().images, 0);
    }

    #[test]
    fn the_way_up_and_the_profile_go_with_a_photograph() {
        let photo = picture(3600, 2400, true, false);
        let mut data = vec![];
        let mut encoder = JpegEncoder::new_with_quality(&mut data, 95);
        // One entry, 0x0112 (the way up), is 6: a quarter turn. The profile only has the word that it is of RGB.
        encoder.set_exif_metadata(b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec()).unwrap();
        let profile: Vec<u8> = (0..200).map(|at| if (16..20).contains(&at) { b"RGB "[at - 16] } else { 0 }).collect();
        encoder.set_icc_profile(profile.clone()).unwrap();
        encoder.write_image(photo.as_bytes(), 3600, 2400, ExtendedColorType::Rgb8).unwrap();
        let (_, data, size) = only(&shrink(&deck("a.jpeg", &data, "")).unwrap().bytes);
        assert_eq!(size, (2400, 1600));
        let mut decoder = ImageReader::with_format(Cursor::new(&data), ImageFormat::Jpeg).into_decoder().unwrap();
        assert_eq!(decoder.orientation().unwrap(), Orientation::Rotate90);
        assert_eq!(decoder.icc_profile().unwrap(), Some(profile));
    }

    #[test]
    fn what_cannot_be_kept_whole_is_refused() {
        let said = |data: &[u8]| shrink(data).err().unwrap().to_string();
        assert_eq!(said(&[0xD0, 0xCF, 0x11, 0xE0, 0, 0]), LOCKED);
        assert_eq!(said(b"nothing of the kind"), UNREADABLE);
        let mut zip = Zip::read(&deck("a.png", b"", "")).unwrap();
        zip.set("_xmlsignatures/sig1.xml", b"<Signature/>");
        assert_eq!(said(&zip.write()), SIGNED);
    }

    #[test]
    fn a_film_is_said_to_be_there() {
        let mut zip = Zip::read(&deck("a.png", &encoded(&picture(60, 40, false, false), ImageFormat::Png), "")).unwrap();
        let mut state = 7u32;
        let film: Vec<u8> = (0..300_000).map(|_| { state ^= state << 13; state ^= state >> 17; state ^= state << 5; state as u8 }).collect();
        zip.set("ppt/media/media1.mp4", &film);
        let shrunk = shrink(&zip.write()).unwrap();
        assert!(!shrunk.worth() && shrunk.films > 200_000);
    }

    #[test]
    fn colours_of_a_jpeg_and_chunks_of_a_png_are_read() {
        assert_eq!(components(&encoded(&picture(20, 20, true, false), ImageFormat::Jpeg)), Some(3));
        assert_eq!(components(&encoded(&DynamicImage::new_luma8(20, 20), ImageFormat::Jpeg)), Some(1));
        let png = encoded(&picture(20, 20, true, false), ImageFormat::Png);
        assert!(chunk(&png, b"IHDR").is_some_and(|head| head.len() == 13) && chunk(&png, b"acTL").is_none());
    }
}
