//! 工具: what is done with files that need no library, behind one icon of the home page. A card for each: PDF 模式
//! (`pdf_mode.rs`), 转换 (`convert.rs`), 翻译 (`file_translate.rs`), 压缩 (`compress.rs`) and 图片转 SVG (`to_svg.rs`). Each opens over this page, and its 返回 comes back here; gone to from
//! the palette, it comes back to the home page. A new tool is a card more, not an icon more on the home page.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;
use wisp_core::{convert, inplace, shrink};

#[derive(Clone, Debug, PartialEq)]
pub enum Do { Open, Close }

/// How wide a card is, and the room round what stands on the page.
const CARD: f32 = 340.;
const EDGE: f32 = 16.;

impl Workspace {
    /// Whether 工具 or one of its tools is open over the home page, if under something gone to from it.
    pub(crate) fn tools_open(&self) -> bool {
        self.toolbox || self.pdf_mode_open() || self.file_translate.open || self.compress.open || self.convert.open || self.to_svg.open
    }

    /// Whether the page with the cards is what the window shows.
    pub(crate) fn toolbox_shown(&self) -> bool {
        self.toolbox && !self.pdf_mode_open() && !self.file_translate.open && !self.compress.open && !self.convert.open && !self.to_svg.open && self.lib.is_none() && self.settings_view.is_none() && self.tutorials.is_none() && !self.home.open
    }

    /// Another page over the home page opens: one at a time.
    pub(crate) fn leave_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pdf_mode_open() { self.run(Cmd::PdfMode(crate::pdf_mode::Do::Close), window, cx) }
        (self.toolbox, self.file_translate.open, self.compress.open, self.press.shelf) = (false, false, false, None);
        (self.convert.open, self.to_svg.open) = (false, false);
    }

    /// The home side with none of its other pages open, for one of 工具's to be opened: from 设置, the palette, a toast.
    pub(crate) fn clear_for_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bell.open = false;
        if self.settings_view.is_some() { self.close_settings(window, cx) }
        if self.tutorials.is_some() { self.run(Cmd::Tutorial(crate::tutorial::Do::Close), window, cx) }
        if self.lib.is_some() { self.run(Cmd::GoHome, window, cx) }
        if self.collected.is_some() { self.run(Cmd::Collected(crate::collected::Do::Close), window, cx) }
        if self.written.is_some() { self.run(Cmd::Written(crate::written::Do::Close), window, cx) }
        (self.home.talks.every, self.notebooks, self.press.shelf) = (None, None, None);
        self.home.open = false;
        if self.pdf_mode_open() { self.run(Cmd::PdfMode(crate::pdf_mode::Do::Close), window, cx) }
        (self.file_translate.open, self.compress.open) = (false, false);
        (self.convert.open, self.to_svg.open) = (false, false);
    }

    pub(crate) fn toolbox_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        if what == Do::Open { self.clear_for_tools(window, cx) }
        self.toolbox = what == Do::Open;
        window.focus(&self.focus);
        cx.notify();
    }

    /// Files dropped on the page beside the cards: to the tool that takes them, when only one does.
    pub(crate) fn toolbox_drop(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if paths.iter().all(|path| crate::picture::is_picture(path)) {
            self.run(Cmd::ToSvg(crate::to_svg::Do::Open), window, cx);
            return self.svg_add(paths, cx);
        }
        let (translated, compressed) = (paths.iter().all(|path| inplace::Kind::of(path).is_some()), paths.iter().all(|path| shrink::Kind::of(path).is_some()));
        let converted = paths.iter().all(|path| convert::Kind::of(path).is_some());
        if [translated, compressed, converted].into_iter().filter(|yes| *yes).count() > 1 { return self.say(t("这样的文件不止一个工具能处理：请拖到其中一张卡片上。"), cx) }
        if converted {
            self.run(Cmd::Convert(crate::convert::Do::Open), window, cx);
            return self.convert_add(paths, cx);
        }
        if compressed {
            self.run(Cmd::Compress(crate::compress::Do::Open), window, cx);
            return self.compress_add(paths, cx);
        }
        self.run(Cmd::FileTranslate(crate::file_translate::Do::Open), window, cx);
        self.file_translate_add(paths, cx);
    }

    pub(crate) fn render_toolbox(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let card = |id: &'static str, icon: &'static str, name: &'static str, words: &'static str, takes: &'static str| {
            let accent = theme::accent_of("blue");
            div()
                .id(id)
                .flex()
                .flex_col()
                .flex_none()
                .w(text_px(CARD))
                .max_w_full()
                .gap(px(10.))
                .p(px(18.))
                .rounded(px(12.))
                .border_1()
                .border_color(Theme::line())
                .bg(Theme::bg_body())
                .cursor_pointer()
                .hover(|s| s.border_color(Theme::line_strong()).bg(Theme::hover()))
                .drag_over::<ExternalPaths>(|s, _, _, _| s.border_color(Theme::accent()).bg(Theme::accent_soft()))
                .child(div().flex().flex_none().items_center().justify_center().size(px(36.)).rounded(px(9.)).bg(accent.soft()).child(ui::icon(icon, 19., accent.strong())))
                .child(div().text_size(text_px(15.)).font_weight(FontWeight::SEMIBOLD).child(name))
                .child(div().text_color(Theme::text_secondary()).line_height(text_px(20.)).child(words))
                .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(takes))
        };
        let cards = div()
            .flex()
            .flex_wrap()
            .gap(px(16.))
            .child(
                card("tool-pdf", "files", "PDF", t("把几个 PDF 合成一个，拆开、删页、旋转、签名。"), t("PDF 文件"))
                    .on_click(self.on(Cmd::PdfMode(crate::pdf_mode::Do::Open), cx))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.run(Cmd::PdfMode(crate::pdf_mode::Do::Open), window, cx);
                        this.pdf_mode_add(paths.paths().to_vec(), cx);
                    })),
            )
            .child(
                card("tool-convert", "arrow-left-right", t("转换文档"), t("PDF 转 Word 或 PowerPoint，也可以把 Word 和 PowerPoint 导出为 PDF。"), t("PDF、Word、PowerPoint 文件"))
                    .on_click(self.on(Cmd::Convert(crate::convert::Do::Open), cx))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.run(Cmd::Convert(crate::convert::Do::Open), window, cx);
                        this.convert_add(paths.paths().to_vec(), cx);
                    })),
            )
            .child(
                card("tool-translate", "languages", t("翻译文档"), t("在原来的位置换成译文：版面、图片、表格、公式和引用都不动。"), t("PDF、Word、PowerPoint、EPUB、Markdown 文件"))
                    .on_click(self.on(Cmd::FileTranslate(crate::file_translate::Do::Open), cx))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.run(Cmd::FileTranslate(crate::file_translate::Do::Open), window, cx);
                        this.file_translate_add(paths.paths().to_vec(), cx);
                    })),
            )
            .child(
                card("tool-compress", "shrink", t("压缩文档"), t("把里面过大的图片缩小，方便发送和上传；文字和版面不变。"), t("PDF、Word、PowerPoint、Excel 文件"))
                    .on_click(self.on(Cmd::Compress(crate::compress::Do::Open), cx))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.run(Cmd::Compress(crate::compress::Do::Open), window, cx);
                        this.compress_add(paths.paths().to_vec(), cx);
                    })),
            )
            .child(
                card("tool-svg", "image", t("图片转 SVG"), t("让模型照着图片重画成可以编辑的矢量图，一轮一轮改到像为止。"), t("PNG、JPEG、WebP 图片，也可以直接粘贴"))
                    .on_click(self.on(Cmd::ToSvg(crate::to_svg::Do::Open), cx))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.run(Cmd::ToSvg(crate::to_svg::Do::Open), window, cx);
                        this.svg_add(paths.paths().to_vec(), cx);
                    })),
            );
        let head = ui::column_head().child(div().flex_1().min_w_0().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(t("工具")));
        let body = div()
            .id("toolbox-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(EDGE))
            .child(div().flex().flex_col().gap(px(18.)).child(cards).child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("点开一个，或者把文件直接拖到卡片上。原文件不会被改动，结果总是新文件。"))));
        tool_page("toolbox", self.on(Cmd::Toolbox(Do::Close), cx), head, body)
    }

    #[cfg(debug_assertions)]
    pub(crate) fn toolbox_step(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        match arg.split_once('=') {
            Some(("drop", paths)) => self.toolbox_drop(paths.split('|').map(PathBuf::from).collect(), window, cx),
            _ => self.run(Cmd::Toolbox(if arg == "close" { Do::Close } else { Do::Open }), window, cx),
        }
    }
}

/// A page of 工具: 返回 at the window's corner, its head, and what it holds.
pub(crate) fn tool_page(id: &'static str, back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, head: Div, body: impl IntoElement) -> AnyElement {
    let strip = ui::title_strip()
        .when(!ui::custom_titlebar(), |d| d.h(text_px(28.)))
        .pl(px(10. + ui::traffic_lights_width()))
        .child(ui::ghost_button(SharedString::from(format!("{id}-back")), Some("arrow-left"), Some(t("返回").into())).occlude().on_click(back));
    div()
        .id(id)
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .overflow_hidden()
        .bg(Theme::bg_body())
        .child(strip.mt(px(Workspace::corner_top())))
        .child(head)
        .child(body)
        .into_any_element()
}
