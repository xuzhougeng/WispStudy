//! How a manuscript is laid out in the files it is exported as, one choice for Word and for LaTeX: the pages, the
//! letters and the spaces, never the words. A manuscript keeps the one it was given (`Manuscript::layout`), as it
//! keeps its citation style. One that came from a Word file goes back into that file, whose own layout stands; these
//! are for the documents made here.
//!
//! A row here is a thing to send somewhere, not a taste: a new one is a journal's own document class, or a form no
//! row has. A university's thesis is none of them, each has rules of its own and a template to begin from.

/// The page and the letters of a manuscript's file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// As a journal asks for a submission: widely spaced, its lines numbered.
    #[default]
    Manuscript,
    /// To be read: one column, close lines, no numbers beside them.
    Reading,
    /// As a paper is printed: small letters in two columns under a title over both.
    Columns,
    /// Elsevier's journals: `elsarticle` in LaTeX. Their Word submissions are plain manuscripts.
    Elsevier,
    /// The IEEE's journals: `IEEEtran` in LaTeX, its measures in Word.
    Ieee,
}

/// Each with the key it is kept by, what it is called and what it looks like, in the order they are offered.
pub const LAYOUTS: [(Layout, &str, &str, &str); 5] = [
    (Layout::Manuscript, "manuscript", "投稿手稿", "行距宽，带行号"),
    (Layout::Reading, "reading", "阅读稿", "单栏，行距紧"),
    (Layout::Columns, "columns", "双栏论文", "小字号，两栏"),
    (Layout::Elsevier, "elsevier", "Elsevier 期刊", "elsarticle，带行号"),
    (Layout::Ieee, "ieee", "IEEE 期刊", "IEEEtran，两栏"),
];

impl Layout {
    /// The layout a key names; one nobody knows (a later build's) is a manuscript's.
    pub fn from_key(key: &str) -> Layout {
        LAYOUTS.iter().find(|row| row.1 == key).map_or(Layout::Manuscript, |row| row.0)
    }

    pub fn key(self) -> &'static str {
        LAYOUTS.iter().find(|row| row.0 == self).map_or("", |row| row.1)
    }

    /// What it is called, in Chinese: a label to translate where it is shown.
    pub fn label(self) -> &'static str {
        LAYOUTS.iter().find(|row| row.0 == self).map_or("", |row| row.2)
    }

    /// Whether the text runs in two columns.
    pub fn columns(self) -> bool {
        matches!(self, Layout::Columns | Layout::Ieee)
    }

    /// Whether the lines are numbered, and the title page is a page of its own.
    pub fn submitted(self) -> bool {
        matches!(self, Layout::Manuscript | Layout::Elsevier)
    }

    /// How many letters a line holds, near enough: that of a column, and that of the page.
    pub fn letters(self) -> (usize, usize) {
        match self {
            Layout::Manuscript | Layout::Elsevier => (76, 76),
            Layout::Reading => (84, 84),
            Layout::Columns | Layout::Ieee => (48, 100),
        }
    }

    /// Whether a table whose columns hold so many letters at the most is set over both columns.
    pub fn spreads(self, widths: &[usize]) -> bool {
        self.columns() && widths.iter().map(|width| width + 2).sum::<usize>() > self.letters().0
    }

    /// Whether a picture of so many pixels is set over both columns: one made wide, of several panels as a rule.
    pub fn spreads_picture(self, width: u32, height: u32) -> bool {
        self.columns() && width >= 900 && width as u64 * 10 >= height as u64 * 17
    }
}

/// How a Word document made here is set (`manuscript::word_file`): lengths in twentieths of a point, letters in half points.
pub(crate) struct Look {
    pub page: (u32, u32),
    /// Top, right, bottom, left.
    pub margin: [u32; 4],
    /// The space between two columns; one column without.
    pub columns: Option<u32>,
    pub numbered: bool,
    /// The text, its captions and its reference list, the title, a heading of the first level.
    pub size: u32,
    pub small: u32,
    pub title: u32,
    pub heading: u32,
    /// Between the lines of a paragraph of text (240 is single), and of what is set tighter than the text: the title,
    /// the lines of the title page and a reference list's entries.
    pub line: u32,
    pub close: u32,
    /// Of a paragraph's first line.
    pub indent: u32,
    /// After a paragraph of text, after a caption and after an entry of the list.
    pub gap: u32,
    pub after_caption: u32,
    pub after_entry: u32,
    pub jc: &'static str,
    pub heading_font: &'static str,
    /// Over and under a heading of the first level, the second, and the rest.
    pub over: [u32; 3],
    pub under: [u32; 3],
    /// Between a figure and its legend under it.
    pub legend: u32,
    /// Over the title, under it, and under the line of the authors.
    pub apart: [u32; 3],
}

const A4: (u32, u32) = (11906, 16838);
const LETTER: (u32, u32) = (12240, 15840);

impl Look {
    /// Every space is greater over a heading than under it, which keeps it with its text. English is set ragged right
    /// in a manuscript, its paragraphs a line's space apart with no indent; Chinese justified, each paragraph's first
    /// line in by two characters and none apart, its headings in a bold face of its own.
    pub fn of(layout: Layout, chinese: bool) -> Look {
        let heading_font = if chinese { "<w:rFonts w:eastAsia=\"SimHei\"/>" } else { "" };
        let manuscript = Look {
            page: A4,
            margin: [1440; 4],
            columns: None,
            numbered: true,
            size: 24,
            small: 24,
            title: 32,
            heading: 28,
            line: if chinese { 360 } else { 480 },
            close: 360,
            indent: if chinese { 480 } else { 0 },
            gap: if chinese { 0 } else { 240 },
            after_caption: 240,
            after_entry: 120,
            jc: if chinese { "both" } else { "left" },
            heading_font,
            over: if chinese { [480, 360, 240] } else { [240, 120, 120] },
            under: if chinese { [240, 120, 120] } else { [120, 0, 0] },
            legend: if chinese { 120 } else { 0 },
            apart: [240, 480, 360],
        };
        match layout {
            Layout::Manuscript | Layout::Elsevier => manuscript,
            Layout::Reading => Look {
                numbered: false,
                size: if chinese { 21 } else { 22 },
                small: if chinese { 18 } else { 19 },
                title: 32,
                heading: 26,
                line: if chinese { 312 } else { 276 },
                close: 276,
                indent: if chinese { 420 } else { 0 },
                gap: if chinese { 0 } else { 120 },
                after_caption: 200,
                after_entry: 60,
                jc: "both",
                over: [280, 200, 160],
                under: [100, 80, 60],
                legend: 80,
                apart: [0, 200, 160],
                ..manuscript
            },
            Layout::Columns | Layout::Ieee => Look {
                page: if layout == Layout::Ieee { LETTER } else { A4 },
                margin: if layout == Layout::Ieee { [1080, 900, 1440, 900] } else { [1200, 960, 1200, 960] },
                columns: Some(if layout == Layout::Ieee { 240 } else { 400 }),
                numbered: false,
                size: 20,
                small: 17,
                title: if layout == Layout::Ieee { 44 } else { 34 },
                heading: 22,
                line: if chinese { 280 } else { 250 },
                close: 240,
                indent: if chinese { 400 } else { 240 },
                gap: 0,
                after_caption: 200,
                after_entry: 40,
                jc: "both",
                over: [220, 160, 120],
                under: [80, 60, 40],
                legend: 60,
                apart: [0, 200, 160],
                ..manuscript
            },
        }
    }

    /// The properties of a stretch of pages, in one column or in as many as the layout has. Every stretch goes on
    /// where the one before it ends.
    pub fn section(&self, one: bool) -> String {
        let [top, right, bottom, left] = self.margin;
        let numbers = if self.numbered { "<w:lnNumType w:countBy=\"1\" w:distance=\"360\" w:restart=\"continuous\"/>" } else { "" };
        // Only a document with columns is of more stretches than one.
        let (kind, columns) = match self.columns {
            None => ("", String::new()),
            Some(_) if one => ("<w:type w:val=\"continuous\"/>", "<w:cols w:space=\"720\"/>".to_string()),
            Some(space) => ("<w:type w:val=\"continuous\"/>", format!("<w:cols w:num=\"2\" w:space=\"{space}\"/>")),
        };
        format!("<w:sectPr><w:footerReference w:type=\"default\" r:id=\"rIdFooter\"/>{kind}<w:pgSz w:w=\"{}\" w:h=\"{}\"/><w:pgMar w:top=\"{top}\" w:right=\"{right}\" w:bottom=\"{bottom}\" w:left=\"{left}\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>{numbers}{columns}</w:sectPr>", self.page.0, self.page.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_is_kept_by_its_key_and_an_unknown_one_is_a_manuscripts() {
        for (layout, key, label, _) in LAYOUTS { assert_eq!((Layout::from_key(key), layout.key(), layout.label()), (layout, key, label)) }
        assert_eq!((Layout::from_key(""), Layout::from_key("poster")), (Layout::Manuscript, Layout::Manuscript));
    }
}
