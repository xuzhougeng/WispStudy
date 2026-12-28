//! Word drawings in reading order. Use the reader's references and page numbers, so unused media
//! are ignored and an image placed twice remains two occurrences for comparison.

use super::{Figure, LONGEST, MOST_FIGURES, Proposed, RgbImage, Source, keep, pages, proposed};
use std::path::Path;
use wisp_core::{epub::Kind, figure, figref, flowing};

pub(super) fn figures(path: &Path, source: usize, folder: &Path, tag: &str, line: &mut Source, figures: &mut Vec<(Figure, Vec<Proposed>)>) -> Result<(), String> {
    let book = flowing::open(path).map_err(|err| err.to_string())?;
    line.pages = book.pages.len();
    let mut skipped = false;
    for (at, piece) in book.pieces.iter().enumerate() {
        let Kind::Picture { file, alt } = &piece.kind else { continue };
        if figures.len() >= MOST_FIGURES { return Err(format!("图已经有 {MOST_FIGURES} 张，没有再读。")) }
        let Some(picture) = book.picture(file).and_then(|bytes| decode(&bytes)) else {
            skipped = true;
            continue;
        };
        let name = format!("{tag}s{source}-w{at}.png");
        keep(&picture, folder, &name)?;
        let label = book.pieces.get(at + 1).and_then(|next| caption(&next.text.text))
            .or_else(|| caption(alt)).unwrap_or_default().to_string();
        let figure = Figure { source, label, page: book.page_of(at) + 1, picture: name, w: picture.width() as usize, h: picture.height() as usize, ..Default::default() };
        figures.push((figure, proposed(&picture)));
    }
    if skipped { return Err("DOCX 中有图片无法读取，已跳过。".into()) }
    Ok(())
}

fn caption(text: &str) -> Option<&str> {
    let (end, _) = figure::opening(text)?;
    let label = text[..end].trim();
    (figref::key_of(label)?.kind != figref::Kind::Table).then_some(label)
}

fn decode(bytes: &[u8]) -> Option<RgbImage> {
    if let Some(pdf) = emf_pdf(bytes) {
        // A vector original has no fixed pixel size. Draw at 300 dpi up to the usual page limit.
        let mut picture = None;
        pages::draw_unmarked(pdf.to_vec(), |page| page == 0, 1, |w, h| (300.0_f32 / 72.).min(LONGEST / w.max(h).max(1.)), &mut |_, drawn| {
            picture = image::RgbaImage::from_raw(drawn.width, drawn.height, drawn.rgba)
                .map(|page| image::DynamicImage::ImageRgba8(page).into_rgb8());
            Ok(())
        }).ok()?;
        return picture;
    }
    image::load_from_memory(bytes).ok().map(|picture| picture.into_rgb8())
}

/// Some Word producers store the original PDF alongside a low-resolution preview in an EMF.
/// Read only the declared PDF in a public EMR_COMMENT_MULTIFORMATS record. Offsets are relative
/// to the public comment identifier. Never play the metafile or search arbitrary data for a PDF.
fn emf_pdf(mut bytes: &[u8]) -> Option<&[u8]> {
    fn number(bytes: &[u8], at: usize) -> Option<usize> {
        Some(u32::from_le_bytes(bytes.get(at..)?.get(..4)?.try_into().ok()?) as usize)
    }
    if number(bytes, 0)? != 1 || bytes.get(40..44)? != b" EMF" { return None }
    while !bytes.is_empty() {
        let size = number(bytes, 4)?;
        if size < 8 { return None }
        let record = bytes.get(..size)?;
        bytes = &bytes[size..];
        if number(record, 0)? != 70 { continue }
        let data = record.get(12..)?.get(..number(record, 8)?)?;
        if !data.starts_with(b"GDIC") || number(data, 4)? != 0x40000004 { continue }
        for entry in data.get(28..)?.as_chunks::<16>().0.iter().take(number(data, 24)?) {
            if !entry.starts_with(b" FDP") { continue }
            let pdf = data.get(number(entry, 12)?..)?.get(..number(entry, 8)?)?;
            if pdf.starts_with(b"%PDF-") { return Some(pdf) }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pictured::{NO_FIGURE, find, is_paper, is_pdf};
    use wisp_core::docx::Zip;

    #[test]
    fn a_word_paper_gives_its_drawings_in_order_and_its_text_to_the_tables() {
        let folder = std::env::temp_dir().join(format!("wisp-word-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("paper.DOCX");
        assert!(is_paper(&path) && !is_pdf(&path) && !is_paper(Path::new("old.doc")));
        let mut zip = Zip::default();
        let picture = r#"<w:p><w:r><w:drawing><a:blip r:embed="a"/></w:drawing></w:r></w:p>"#;
        let body = format!("<w:document><w:body>{picture}<w:p><w:r><w:t>Figure S2. Growth</w:t></w:r></w:p>{picture}<w:p><w:r><w:t>Table 1. Results</w:t></w:r></w:p></w:body></w:document>");
        zip.set("word/document.xml", body.as_bytes());
        zip.set("word/_rels/document.xml.rels", br#"<Relationships><Relationship Id="a" Type="x/image" Target="media/a.png"/></Relationships>"#);
        let mut png = std::io::Cursor::new(Vec::new());
        RgbImage::new(120, 80).write_to(&mut png, image::ImageFormat::Png).unwrap();
        zip.set("word/media/a.png", png.get_ref());
        zip.set("word/media/unused.png", png.get_ref());
        std::fs::write(&path, zip.write()).unwrap();
        let read = || find(&[(path.clone(), Source::default())], &folder, "test-", &mut |_, _, _| {}).unwrap();
        let (sources, figures) = read();
        let pages = flowing::taken(&path).1.unwrap();
        assert_eq!(sources[0].pages, pages.len());
        assert!(sources[0].error.is_empty() && pages.join(" ").contains("Growth"));
        assert_eq!(figures.len(), 2);
        let first = &figures[0].0;
        assert_eq!((first.label.as_str(), first.w, first.h), ("Figure S2", 120, 80));
        assert!(first.page > 0 && figures[1].0.label.is_empty());
        assert_ne!(first.picture, figures[1].0.picture);
        for (figure, _) in figures { std::fs::remove_file(folder.join(figure.picture)).unwrap() }
        zip.set("word/document.xml", b"<w:document><w:body><w:p><w:r><w:t>Text only</w:t></w:r></w:p></w:body></w:document>");
        std::fs::write(&path, zip.write()).unwrap();
        assert_eq!(read().0[0].error, NO_FIGURE);
        std::fs::write(&path, b"broken").unwrap();
        assert!(!read().0[0].error.is_empty());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn reads_only_the_declared_pdf_in_a_multiformat_comment() {
        let pdf = pages::tests::pdf_saying(&[&["Example"]]);
        let mut emf = vec![0; 108];
        emf[..4].copy_from_slice(&1u32.to_le_bytes());
        emf[4..8].copy_from_slice(&108u32.to_le_bytes());
        emf[40..44].copy_from_slice(b" EMF");
        let len = pdf.len() as u32;
        for n in [70, 56 + len, 44 + len, u32::from_le_bytes(*b"GDIC"), 0x40000004, 0, 0, 0, 0, 1, u32::from_le_bytes(*b" FDP"), 0, len, 44] {
            emf.extend(n.to_le_bytes());
        }
        emf.extend(&pdf);
        assert_eq!(emf_pdf(&emf), Some(pdf.as_slice()));
        let picture = decode(&emf).unwrap();
        assert!(picture.pixels().any(|p| p[0] < 128));
        assert!(emf_pdf(&emf[..emf.len() - 1]).is_none());
        emf[160..164].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(emf_pdf(&emf).is_none());
        emf[4..8].fill(0);
        assert!(emf_pdf(&emf).is_none());
    }
}
