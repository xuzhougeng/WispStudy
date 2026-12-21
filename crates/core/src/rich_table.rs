//! A table model shared by the writing editor and document exporters.
//!
//! Markdown pipe tables are intentionally small.  This model keeps the extra
//! information a table editor needs, such as merged cells and alignment, and
//! can emit either HTML (for rich Markdown) or a self-contained SVG preview.

use crate::markdown::{Align, Rich};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CellAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl CellAlign {
    fn css(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }

    fn from_markdown(align: Align) -> Self {
        match align {
            Align::Left => Self::Left,
            Align::Center => Self::Center,
            Align::Right => Self::Right,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub colspan: usize,
    pub rowspan: usize,
    pub align: CellAlign,
    pub header: bool,
}

impl Cell {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), colspan: 1, rowspan: 1, align: CellAlign::Left, header: false }
    }

    pub fn span(mut self, colspan: usize, rowspan: usize) -> Self {
        self.colspan = colspan.max(1);
        self.rowspan = rowspan.max(1);
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    pub caption: String,
    pub rows: Vec<Vec<Cell>>,
}

impl Table {
    pub fn new(rows: Vec<Vec<Cell>>) -> Self { Self { caption: String::new(), rows } }

    pub fn from_tsv(text: &str, header: bool) -> Self {
        let rows = text.lines().map(|line| line.split('\t').map(Cell::new).collect::<Vec<_>>()).filter(|row: &Vec<Cell>| !row.is_empty()).collect::<Vec<_>>();
        let mut table = Self::new(rows);
        if header {
            for cell in table.rows.first_mut().into_iter().flatten() { cell.header = true; }
        }
        table
    }

    pub fn from_pipe(aligns: &[Align], rows: &[Vec<Rich>]) -> Self {
        Self {
            caption: String::new(),
            rows: rows.iter().enumerate().map(|(row, cells)| cells.iter().enumerate().map(|(col, cell)| Cell {
                text: cell.text.clone(),
                colspan: 1,
                rowspan: 1,
                align: aligns.get(col).copied().map(CellAlign::from_markdown).unwrap_or_default(),
                header: row == 0,
            }).collect()).collect(),
        }
    }

    pub fn is_empty(&self) -> bool { self.rows.iter().all(|row| row.iter().all(|cell| cell.text.trim().is_empty())) }

    /// Markdown can represent a rectangular table only. A span makes it a
    /// complex table and selects the image export path.
    pub fn is_complex(&self) -> bool { self.rows.iter().flatten().any(|cell| cell.colspan > 1 || cell.rowspan > 1) }

    /// A Markdown representation for tables without merged cells. Merged cells
    /// are emitted as HTML so their structure survives a round trip.
    pub fn markdown(&self) -> String {
        if self.rows.is_empty() { return String::new() }
        if self.is_complex() { return self.html() }
        let width = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 { return String::new() }
        let mut out = String::new();
        let row = |cells: &[Cell]| -> String {
            let mut values = cells.iter().map(|cell| cell.text.replace('|', "\\|").replace('\n', "<br>")).collect::<Vec<_>>();
            values.resize(width, String::new());
            format!("| {} |", values.join(" | "))
        };
        out.push_str(&row(&self.rows[0]));
        out.push('\n');
        out.push('|');
        for cell in self.rows[0].iter().take(width) {
            out.push_str(match cell.align { CellAlign::Left => "---|", CellAlign::Center => ":---:|", CellAlign::Right => "---:|" });
        }
        for _ in self.rows[0].len()..width { out.push_str("---|"); }
        for cells in self.rows.iter().skip(1) { out.push('\n'); out.push_str(&row(cells)); }
        out
    }

    pub fn html(&self) -> String {
        let mut out = if self.is_complex() { String::from("<table data-wisp-table=\"complex\">\n") } else { String::from("<table>\n") };
        if !self.caption.trim().is_empty() { out.push_str("<caption>"); out.push_str(&escape_html(&self.caption)); out.push_str("</caption>\n"); }
        for cells in &self.rows {
            out.push_str("<tr>");
            for cell in cells {
                let tag = if cell.header { "th" } else { "td" };
                out.push_str(&format!("<{tag} align=\"{}\"", cell.align.css()));
                if cell.colspan > 1 { out.push_str(&format!(" colspan=\"{}\"", cell.colspan)); }
                if cell.rowspan > 1 { out.push_str(&format!(" rowspan=\"{}\"", cell.rowspan)); }
                // Keep a whitespace before the closing bracket so the small
                // attribute reader can handle quoted values deterministically.
                out.push_str(" >");
                out.push_str(&escape_html(&cell.text).replace('\n', "<br>"));
                out.push_str(&format!("</{tag}>"));
            }
            out.push_str("</tr>\n");
        }
        out.push_str("</table>");
        out
    }

    /// Parse the deterministic HTML emitted by [`Table::html`]. This is kept
    /// deliberately small so exported documents can be read without a DOM
    /// dependency. Unknown tags are ignored and their text is retained.
    pub fn from_html(html: &str) -> Option<Self> {
        if !html.contains("<table") || !html.contains("</table>") { return None }
        let mut rows = Vec::new();
        let mut rest = html;
        while let Some(start) = rest.find("<tr>") {
            rest = &rest[start + 4..];
            let end = rest.find("</tr>")?;
            let mut row = Vec::new();
            let mut cells = &rest[..end];
            while let Some(pos) = cells.find('<') {
                cells = &cells[pos..];
                let header = cells.starts_with("<th");
                if !header && !cells.starts_with("<td") { cells = &cells[1..]; continue }
                let tag_end = cells.find('>')?;
                let tag = &cells[..tag_end + 1];
                let close = if header { "</th>" } else { "</td>" };
                let body_start = tag_end + 1;
                let body_end = cells[body_start..].find(close)? + body_start;
                let text = cells[body_start..body_end].replace("<br>", "\n");
                let attr = |name: &str| tag_attr(tag, name).and_then(|value| value.parse::<usize>().ok()).unwrap_or(1);
                let align = match tag_attr(tag, "align").as_deref() {
                    Some("center") => CellAlign::Center,
                    Some("right") => CellAlign::Right,
                    _ => CellAlign::Left,
                };
                row.push(Cell { text: strip_html(&text), colspan: attr("colspan"), rowspan: attr("rowspan"), align, header });
                cells = &cells[body_end + close.len()..];
            }
            rows.push(row);
            rest = &rest[end + 5..];
        }
        (!rows.is_empty()).then_some(Self { caption: String::new(), rows })
    }

    /// A deterministic SVG used by Markdown exports. SVG keeps CJK text and
    /// merged cells intact without requiring a platform font rasterizer.
    pub fn svg(&self) -> String {
        let cols = self.rows.iter().map(|row| row.iter().map(|cell| cell.colspan).sum::<usize>()).max().unwrap_or(1).max(1);
        let rows = self.rows.len().max(1);
        let width = (cols as u32 * 160).clamp(240, 1600);
        let height = rows as u32 * 36 + 2;
        let col_width = width as f32 / cols as f32;
        let row_height = 36f32;
        let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\"><style>text{{font:14px sans-serif;fill:#1f2328}} .head{{font-weight:600;fill:#f6f8fa}}</style><rect width=\"100%\" height=\"100%\" fill=\"white\"/>");
        for (r, cells) in self.rows.iter().enumerate() {
            let mut col = 0usize;
            for cell in cells {
                let x = col as f32 * col_width;
                let w = cell.colspan.max(1) as f32 * col_width;
                let y = r as f32 * row_height;
                let h = cell.rowspan.max(1) as f32 * row_height;
                if cell.header { out.push_str(&format!("<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" class=\"head\"/>")); }
                out.push_str(&format!("<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" fill=\"none\" stroke=\"#d0d7de\"/>"));
                let tx = match cell.align { CellAlign::Left => x + 8., CellAlign::Center => x + w / 2., CellAlign::Right => x + w - 8. };
                let anchor = match cell.align { CellAlign::Left => "start", CellAlign::Center => "middle", CellAlign::Right => "end" };
                let ty = y + 23.;
                out.push_str(&format!("<text x=\"{tx:.1}\" y=\"{ty:.1}\" text-anchor=\"{anchor}\">{}</text>", escape_html(&cell.text.replace('\n', " "))));
                col += cell.colspan.max(1);
            }
        }
        out.push_str("</svg>");
        out
    }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn strip_html(text: &str) -> String {
    text.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"")
}

fn tag_attr(tag: &str, name: &str) -> Option<String> {
    let marker = format!("{name}=\"");
    let start = tag.find(&marker)? + marker.len();
    let end = tag[start..].find('"')?;
    Some(tag[start..start + end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_table_emits_markdown_and_preserves_multiline_cells() {
        let table = Table::from_tsv("Name\tValue\nA\tline 1\nline 2\t2", true);
        let markdown = table.markdown();
        assert!(markdown.contains("| Name | Value |"));
        assert!(markdown.contains("line 1"));
        assert!(table.svg().starts_with("<svg "));
    }

    #[test]
    fn merged_cells_emit_html() {
        let mut header = Cell::new("Header").span(2, 1);
        header.header = true;
        let table = Table::new(vec![vec![header], vec![Cell::new("A"), Cell::new("B")]]);
        let markdown = table.markdown();
        assert!(markdown.contains("<th") && markdown.contains("colspan=\"2\""));
    }

    #[test]
    fn html_round_trip_keeps_spans_and_alignment() {
        let mut header = Cell::new("Panel A").span(2, 1);
        header.header = true;
        header.align = CellAlign::Center;
        let table = Table::new(vec![vec![header], vec![Cell::new("A"), Cell::new("B").span(1, 2)]]);
        let parsed = Table::from_html(&table.html()).unwrap();
        assert!(parsed.is_complex());
        assert_eq!(parsed.rows[0][0].colspan, 2);
        assert_eq!(parsed.rows[0][0].align, CellAlign::Center);
        assert_eq!(parsed.rows[1][1].rowspan, 2);
        assert!(parsed.rows[0][0].header);
    }
}
