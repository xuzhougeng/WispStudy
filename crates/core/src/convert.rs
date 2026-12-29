//! Local PDF conversion. The letters that can be set again and a PDF without exactly those letters
//! come from the same interpreter pass. The renderer in wisp_net supplies one background per page.
//! Both Office writers use the same baselines, cell boundaries, measured widths and colours.

mod word;
#[cfg(test)]
mod tests;

use crate::{inplace, pdfpages, pptx};
use anyhow::{Result, ensure};
use std::collections::HashSet;
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

pub const EXTENSIONS: [&str; 5] = ["pdf", "doc", "docx", "ppt", "pptx"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind { Pdf, Word, Slides }

impl Kind {
    pub fn of(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "pdf" => Some(Self::Pdf),
            "doc" | "docx" => Some(Self::Word),
            "ppt" | "pptx" => Some(Self::Slides),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self { Self::Pdf => "pdf", Self::Word => "docx", Self::Slides => "pptx" }
    }

    pub fn label(self) -> &'static str {
        match self { Self::Pdf => "PDF", Self::Word => "Word", Self::Slides => "PowerPoint" }
    }
}

pub struct Converted {
    pub bytes: Vec<u8>,
    pub pages: usize,
    /// For a PDF source, how many pages had no text set again (including intentional picture-only output).
    pub pictures: usize,
}

pub(crate) struct Letter {
    pub index: usize,
    pub text: String,
    pub x: f32,
    pub end: f32,
    pub y: f32,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub serif: bool,
    pub ink: [u8; 3],
}

impl Letter {
    pub fn font(&self) -> &'static str {
        if self.serif { "Noto Serif SC" } else { "Noto Sans SC" }
    }

    pub fn colour(&self) -> String {
        let [r, g, b] = self.ink;
        format!("{r:02X}{g:02X}{b:02X}")
    }

    fn same_style(&self, next: &Self) -> bool {
        (self.size - next.size).abs() < 0.1 && self.ink == next.ink && self.bold == next.bold && self.italic == next.italic && self.serif == next.serif
    }
}

/// A cell is a piece of a line up to a wide gap, often a table column. Its runs keep changes of style.
pub(crate) struct Row {
    pub y: f32,
    pub size: f32,
    pub cells: Vec<Vec<Letter>>,
}

/// Subset fonts often map a shared glyph to its radical rather than the ordinary searchable
/// ideograph. Normalize just those code points, never units, superscripts, symbols or other text.
fn normalize_radicals(text: &mut String) {
    if !text.chars().any(|c| ('\u{2e80}'..='\u{2fd5}').contains(&c)) { return }
    *text = text.chars().map(|c| match c {
        '\u{2f00}'..='\u{2fd5}' | '⺟' => std::iter::once(c).nfkc().next().unwrap_or(c),
        '⻓' => '长', '⻔' => '门', '⻘' => '青', '⻚' => '页', '⻛' => '风', '⻜' => '飞', '⻝' => '食',
        '⻢' => '马', '⻣' => '骨', '⻥' => '鱼', '⻦' => '鸟', '⻨' => '麦', '⻩' => '黄', '⻬' => '齐',
        '⻮' => '齿', '⻰' => '龙', '⻳' => '龟', _ => c,
    }).collect();
}

pub struct Page {
    pub(crate) size: (f32, f32),
    pub(crate) rows: Vec<Row>,
}

impl Page {
    pub(crate) fn read(size: (f32, f32), mut letters: Vec<Letter>) -> (Self, HashSet<usize>) {
        letters.sort_by(|a, b| a.y.total_cmp(&b.y));
        let mut removed = HashSet::new();
        let mut rows: Vec<Row> = vec![];
        let mut bottom = 0.;
        let mut letters = letters.into_iter().peekable();
        while let Some(first) = letters.next() {
            let top = first.y;
            let tolerance = first.size * 0.4;
            let mut line = vec![first];
            while let Some(next) = letters.next_if(|next| next.y - top <= tolerance) { line.push(next) }
            let largest = line.iter().max_by(|a, b| a.size.total_cmp(&b.size)).unwrap();
            let (y, height) = (largest.y, largest.size);
            // Do not pull stacked notation or very tight rows apart. Leave them in the graphic underneath.
            if y + 0.26 * height >= size.1 { continue }
            let tight = y - bottom < height * 0.77;
            if tight {
                // A centred label beside a cell of two lines. Keep its actual baseline on the cell.
                let Some(prev) = rows.last() else { continue };
                if line.iter().any(|g| prev.cells.iter().any(|cell| g.x < cell.last().unwrap().end && g.end > cell[0].x)) { continue }
            }
            line.sort_by(|a, b| a.x.total_cmp(&b.x));
            let mut cells: Vec<Vec<Letter>> = vec![];
            for mut g in line {
                if g.text.trim().is_empty() { continue }
                normalize_radicals(&mut g.text);
                removed.insert(g.index);
                if let Some(cell) = cells.last_mut() && let Some(last) = cell.last_mut() {
                    let gap = (g.x - last.end) / g.size.min(last.size);
                    if gap < 0.8 {
                        if gap > 0.16 { last.text.push(' ') }
                        if last.same_style(&g) {
                            last.text.push_str(&g.text);
                            last.end = g.end;
                        } else {
                            cell.push(g);
                        }
                        continue;
                    }
                }
                cells.push(vec![g]);
            }
            if !cells.is_empty() {
                if tight && let Some(prev) = rows.last_mut() {
                    prev.cells.extend(cells);
                    prev.cells.sort_by(|a, b| a[0].x.total_cmp(&b[0].x));
                    continue;
                }
                rows.push(Row { y, size: height, cells });
                bottom = y + 0.18 * height;
            }
        }
        (Self { size, rows }, removed)
    }
}

/// Returns the pages to draw (without the editable text) and the text to put back on them.
pub fn prepare(data: Vec<u8>, editable: bool) -> Result<(Vec<u8>, Vec<Page>)> {
    let (data, pages) = if editable {
        inplace::layers(data)?
    } else {
        let sizes = pdfpages::look(&data)?.sizes;
        (data, sizes.into_iter().map(|size| Page { size, rows: vec![] }).collect())
    };
    ensure!(pages.len() <= 10_000 && pages.iter().all(|p| [p.size.0, p.size.1].into_iter().all(|v| v.is_finite() && v >= 1.)), "这个 PDF 的页数或页面尺寸超出转换范围。");
    Ok((data, pages))
}

pub fn write(target: Kind, pages: &[Page], backgrounds: &[pptx::Picture]) -> Result<Converted> {
    ensure!(!pages.is_empty() && pages.len() == backgrounds.len(), "转换时的页面数量不一致。");
    let bytes = match target {
        Kind::Word => word::write(pages, backgrounds),
        Kind::Slides => pptx::from_pdf(pages, backgrounds),
        Kind::Pdf => anyhow::bail!("请选择 Word 或 PowerPoint。"),
    };
    Ok(Converted { bytes, pages: pages.len(), pictures: pages.iter().filter(|page| page.rows.is_empty()).count() })
}
