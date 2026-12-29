use super::*;
use crate::{docx::Zip, pdftext};
use lopdf::{Document, Stream, dictionary};

fn source() -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica-Bold", "Encoding" => "WinAnsiEncoding" });
    let mut kids = vec![];
    for (w, h, content) in [
        (300, 400, "0 0 1 rg 10 30 40 10 re f BT /F 14 Tf 20 360 Td (Title & text) Tj ET BT 3 Tr /F 12 Tf 20 180 Td (Invisible) Tj ET"),
        (400, 300, "0 1 0 rg 30 30 40 50 re f"),
    ] {
        let content = doc.add_object(Stream::new(dictionary! {}, content.as_bytes().into()));
        let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()], "Contents" => content, "Resources" => dictionary! { "Font" => dictionary! { "F" => font } } });
        kids.push(page.into());
    }
    doc.objects.insert(pages, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => 2 }.into());
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    let mut data = vec![];
    doc.save_to(&mut data).unwrap();
    data
}

fn background() -> pptx::Picture {
    let mut bytes = std::io::Cursor::new(vec![]);
    image::RgbImage::new(3, 4).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    pptx::Picture::read(bytes.into_inner()).unwrap()
}

#[test]
fn editable_text_is_replaced_once_and_pages_without_text_remain_pictures() {
    let (art, pages) = prepare(source(), true).unwrap();
    assert!(!pdftext::pages(art).unwrap()[0].contains("Title"));
    for kind in [Kind::Word, Kind::Slides] {
        let made = write(kind, &pages, &[background(), background()]).unwrap();
        assert_eq!((made.pages, made.pictures), (2, 1));
        let zip = Zip::read(&made.bytes).unwrap();
        for name in zip.names().filter(|name| name.ends_with(".xml") || name.ends_with(".rels")) {
            roxmltree::Document::parse(&zip.text(name).unwrap()).unwrap();
        }
        let xml = zip.text(if kind == Kind::Word { "word/document.xml" } else { "ppt/slides/slide1.xml" }).unwrap();
        assert_eq!(xml.matches("Title &amp; text").count(), 1);
        assert!(!xml.contains("Invisible"));
        assert!(xml.contains("0000FF"));
        if kind == Kind::Word {
            assert!(xml.contains(r#"w:orient="landscape""#));
            assert_eq!(xml.matches("<w:sectPr>").count(), 2);
        } else {
            let next = zip.text("ppt/slides/slide2.xml").unwrap();
            assert!(next.contains("<p:pic>") && !next.contains("<a:t>"));
        }
    }
}

#[test]
fn image_mode_keeps_the_pdf_intact_and_rejects_missing_artwork() {
    let input = source();
    let (background_pdf, pages) = prepare(input.clone(), false).unwrap();
    assert_eq!(input, background_pdf);
    assert!(pages.iter().all(|p| p.rows.is_empty()));
    assert!(write(Kind::Word, &pages, &[background()]).is_err());
    assert!(prepare(b"broken".to_vec(), true).is_err());
}

#[test]
fn aligned_columns_become_table_cells_with_searchable_chinese() {
    let mut letters = vec![];
    for (line, y) in [14., 42., 62., 82., 115.].into_iter().enumerate() {
        let cols = if (1..=3).contains(&line) { 3 } else { 1 };
        for col in 0..cols {
            let x = 15. + 70. * col as f32;
            letters.push(Letter { index: letters.len(), text: "再⽣⻓度²".into(), x, end: x + 46., y, size: 10., bold: false, italic: false, serif: false, ink: [0; 3] });
        }
    }
    let (mut page, removed) = Page::read((260., 300.), letters);
    assert_eq!(removed.len(), 11);
    let made = write(Kind::Word, std::slice::from_ref(&page), &[background()]).unwrap();
    let xml = Zip::read(&made.bytes).unwrap().text("word/document.xml").unwrap();
    assert_eq!(xml.matches("<w:tc>").count(), 9);
    assert_eq!(xml.matches("再生长度²").count(), 11);
    // Equally aligned lists inside a diagram must not become a spurious table.
    for cell in page.rows.iter_mut().flat_map(|row| &mut row.cells) { cell[0].text.insert_str(0, "· ") }
    let made = write(Kind::Word, &[page], &[background()]).unwrap();
    let xml = Zip::read(&made.bytes).unwrap().text("word/document.xml").unwrap();
    assert!(!xml.contains("<w:tbl>"));
    assert_eq!(xml.matches("再生长度²").count(), 11);
}

#[test]
fn input_extensions_are_case_insensitive_and_outputs_are_modern() {
    for (name, kind, extension) in [("sample.PDF", Kind::Pdf, "pdf"), ("a.DoC", Kind::Word, "docx"), ("a.PPT", Kind::Slides, "pptx")] {
        assert_eq!(Kind::of(Path::new(name)), Some(kind));
        assert_eq!(kind.extension(), extension);
    }
    assert_eq!(Kind::of(Path::new("a.pdf.exe")), None);
}
