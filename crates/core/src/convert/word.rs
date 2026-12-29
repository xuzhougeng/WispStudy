//! A section per original page. Its artwork is anchored behind the first paragraph. Each line is an
//! ordinary editable paragraph, with tab stops for separate columns. No hidden copy of the source text.

use super::{Letter, Page, Row};
use crate::{docx::Zip, manuscript::xml_escape, pptx::Picture};
use std::fmt::Write as _;

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn twips(v: f32) -> i32 { (v * 20.).round() as i32 }

fn artwork(id: usize, w: f32, h: f32) -> String {
    let (cx, cy) = ((w * 12700.).round() as i32, (h * 12700.).round() as i32);
    format!(r#"<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="0" behindDoc="1" locked="0" layoutInCell="1" allowOverlap="1">
<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionV>
<wp:extent cx="{cx}" cy="{cy}"/><wp:wrapNone/><wp:docPr id="{id}" name="Page {id}"/><wp:cNvGraphicFramePr/>
<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic>
<pic:nvPicPr><pic:cNvPr id="{id}" name="Page {id}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="page{id}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>
</pic:pic></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#)
}

fn run(out: &mut String, g: &Letter, scale: f32, id: usize, baseline: f32) {
    let font = g.font();
    let size = (g.size * scale * 2.).round().max(2.) as i32;
    let bold = if g.bold { "<w:b/>" } else { "" };
    let italic = if g.italic { "<w:i/>" } else { "" };
    let width = twips((g.end - g.x) * scale).max(1);
    let colour = g.colour();
    let text = xml_escape(&g.text);
    let offset = ((baseline - g.y) * 2. * scale).round() as i32;
    let rise = if offset == 0 { String::new() } else { format!(r#"<w:position w:val="{offset}"/>"#) };
    write!(out, r#"<w:r><w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:eastAsia="{font}"/>{bold}{italic}<w:color w:val="{colour}"/>{rise}<w:sz w:val="{size}"/><w:fitText w:val="{width}" w:id="{id}"/></w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#).unwrap();
}

fn paragraph(out: &mut String, row: &Row, scale: f32, previous: &mut i32, next: &mut usize, art: &str, section: &str) {
    let bottom = twips((row.y + row.size * 0.24) * scale);
    let height = twips(row.size * 1.36 * scale).min(bottom - *previous).max(1);
    let before = (bottom - *previous - height).max(0);
    *previous = bottom;
    let indent = twips(row.cells[0][0].x * scale);
    out.push_str(r#"<w:p><w:pPr><w:widowControl w:val="0"/><w:tabs>"#);
    for cell in row.cells.iter().skip(1) {
        write!(out, r#"<w:tab w:val="left" w:pos="{}"/>"#, twips(cell[0].x * scale)).unwrap();
    }
    write!(out, r#"</w:tabs><w:wordWrap/><w:autoSpaceDE w:val="0"/><w:autoSpaceDN w:val="0"/><w:snapToGrid w:val="0"/><w:spacing w:before="{before}" w:after="0" w:line="{height}" w:lineRule="exact"/><w:ind w:left="{indent}"/><w:rPr><w:sz w:val="2"/></w:rPr>{section}</w:pPr>{art}"#).unwrap();
    for (n, cell) in row.cells.iter().enumerate() {
        if n > 0 { out.push_str(r#"<w:r><w:rPr><w:sz w:val="2"/></w:rPr><w:tab/></w:r>"#) }
        for span in cell {
            *next += 1;
            run(out, span, scale, *next, row.y);
        }
    }
    out.push_str("</w:p>");
}

/// Require the same left edges on at least three full rows. Smaller vertical gaps continue a
/// cell across lines. Uncertain boundaries (including a spanning cell) stay as tabbed text.
fn table(rows: &[Row]) -> Option<Vec<usize>> {
    let first = rows.first()?;
    if first.cells.len() < 3 || first.cells.len() > 63 { return None }
    // Parallel bullet lists inside a diagram can have perfectly aligned starts as well.
    if first.cells.iter().all(|cell| cell[0].text.starts_with(['·', '•', '▪', '◦'])) { return None }
    if first.cells.windows(2).any(|pair| pair[1][0].x - pair[0][0].x < first.size) { return None }
    let mut starts = vec![0];
    let mut end = 1;
    for (i, row) in rows.iter().enumerate().skip(1) {
        let gap = row.y - rows[i - 1].y;
        if gap > first.size * 3. || (row.size - first.size).abs() > first.size * 0.25 { break }
        let full = row.cells.len() == first.cells.len();
        let columns: Vec<_> = row.cells.iter().filter_map(|cell| first.cells.iter().position(|col| (col[0].x - cell[0].x).abs() < 0.8)).collect();
        if columns.len() != row.cells.len() || columns.windows(2).any(|pair| pair[0] >= pair[1]) { break }
        if row.cells.iter().zip(columns).any(|(cell, n)| first.cells.get(n + 1).is_some_and(|next| cell.last().unwrap().end > next[0].x)) { break }
        if gap > first.size * 1.7 {
            if !full { break }
            starts.push(i);
        }
        end = i + 1;
    }
    if starts.len() < 3 || end == rows.len() { return None }
    starts.push(end);
    Some(starts)
}

/// Zero-margin, fixed-grid table over the original rules and shading. Every column retains
/// its own paragraphs in reading order. Heights are differences of absolute page positions.
fn grid(out: &mut String, rows: &[Row], starts: &[usize], width: f32, scale: f32, previous: &mut i32, next: &mut usize) {
    let mut edges: Vec<f32> = rows[0].cells.iter().map(|cell| cell[0].x).collect();
    let right = rows.iter().flat_map(|row| &row.cells).map(|cell| cell.last().unwrap().end).fold(0., f32::max);
    edges.push((width - edges[0] + rows[0].size).max(right + 3.).min(width));
    let left = twips(edges[0] * scale);
    let total = twips(edges.last().unwrap() * scale) - left;
    let widths: Vec<i32> = edges.windows(2).map(|edge| twips(edge[1] * scale) - twips(edge[0] * scale)).collect();
    write!(out, r#"<w:tbl><w:tblPr><w:tblW w:w="{total}" w:type="dxa"/><w:tblInd w:w="{left}" w:type="dxa"/><w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>"#).unwrap();
    for width in &widths { write!(out, r#"<w:gridCol w:w="{width}"/>"#).unwrap() }
    out.push_str("</w:tblGrid>");
    for pair in starts.windows(2) {
        let band = &rows[pair[0]..pair[1]];
        let last = band.last().unwrap();
        let bottom = twips((last.y + last.size * 0.46) * scale);
        let height = bottom - *previous;
        write!(out, r#"<w:tr><w:trPr><w:cantSplit/><w:trHeight w:val="{height}" w:hRule="exact"/></w:trPr>"#).unwrap();
        for (col, width) in widths.iter().enumerate() {
            write!(out, r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/></w:tcPr>"#).unwrap();
            let mut y = *previous;
            for row in band {
                let Some(cell) = row.cells.iter().find(|cell| (cell[0].x - edges[col]).abs() < 0.8) else { continue };
                let end = twips((cell[0].y + row.size * 0.24) * scale);
                let line = (end - y).min(twips(row.size * 1.36 * scale)).max(1);
                let before = (end - line - y).max(0);
                write!(out, r#"<w:p><w:pPr><w:autoSpaceDE w:val="0"/><w:autoSpaceDN w:val="0"/><w:snapToGrid w:val="0"/><w:spacing w:before="{before}" w:after="0" w:line="{line}" w:lineRule="exact"/><w:rPr><w:sz w:val="2"/></w:rPr></w:pPr>"#).unwrap();
                for span in cell {
                    *next += 1;
                    run(out, span, scale, *next, cell[0].y);
                }
                out.push_str("</w:p>");
                y = end;
            }
            out.push_str("</w:tc>");
        }
        out.push_str("</w:tr>");
        *previous = bottom;
    }
    out.push_str("</w:tbl>");
}

pub(super) fn write(pages: &[Page], backgrounds: &[Picture]) -> Vec<u8> {
    let mut zip = Zip::default();
    zip.set("[Content_Types].xml", br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="jpg" ContentType="image/jpeg"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#);
    zip.set("_rels/.rels", format!(r#"<Relationships xmlns="{RELS}"><Relationship Id="main" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#).as_bytes());
    let mut rels = format!(r#"<Relationships xmlns="{RELS}">"#);
    let mut out = format!(r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="{REL}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>"#);
    let mut next = 0;
    for (n, (page, picture)) in pages.iter().zip(backgrounds).enumerate() {
        let id = n + 1;
        let name = format!("media/page{id}.{}", picture.kind);
        zip.set(&format!("word/{name}"), &picture.bytes);
        write!(rels, r#"<Relationship Id="page{id}" Type="{REL}/image" Target="{name}"/>"#).unwrap();
        let (w, h) = page.size;
        // Word's largest paper size is 22 inches.
        let scale = (1584. / w.max(h)).min(1.);
        let (w, h) = (w * scale, h * scale);
        let art = artwork(id, w, h);
        let orient = if w > h { "landscape" } else { "portrait" };
        let section = format!(r#"<w:sectPr><w:pgSz w:w="{}" w:h="{}" w:orient="{orient}"/><w:pgMar w:top="0" w:right="0" w:bottom="0" w:left="0" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr>"#, twips(w), twips(h));
        let end = if id < pages.len() { section.as_str() } else { "" };
        let mut previous = 0;
        if page.rows.is_empty() {
            write!(out, r#"<w:p><w:pPr><w:spacing w:line="20" w:lineRule="exact"/>{end}</w:pPr>{art}</w:p>"#).unwrap();
        }
        let mut i = 0;
        while i < page.rows.len() {
            if i > 0 && let Some(starts) = table(&page.rows[i..]) {
                let count = *starts.last().unwrap();
                grid(&mut out, &page.rows[i..i + count], &starts, page.size.0, scale, &mut previous, &mut next);
                i += count;
                continue;
            }
            paragraph(&mut out, &page.rows[i], scale, &mut previous, &mut next, if i == 0 { &art } else { "" }, if i + 1 == page.rows.len() { end } else { "" });
            i += 1;
        }
        if id == pages.len() { out.push_str(&section) }
    }
    out.push_str("</w:body></w:document>");
    rels.push_str("</Relationships>");
    zip.set("word/document.xml", out.as_bytes());
    zip.set("word/_rels/document.xml.rels", rels.as_bytes());
    zip.write()
}
