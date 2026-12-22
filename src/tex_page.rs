//! 设置 › TeX: which TeX the manuscripts written in LaTeX are set with (`wisp_core::texrun`, kept as
//! `Settings::tex`). The app brings none and downloads none: it finds the one the person installed, or is told where
//! its program is, and has a prompt to hand to an assistant that runs commands on this computer (WispTerm, Claude
//! Code), which installs one.
//!
//! What was found is the window's and not the page's (`Workspace::tex_found`): 新建稿件 says it, and a manuscript is set
//! with it. It is looked for when one of them needs it, never when the app starts.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::plugins::step;
use crate::settings::{INPUT_W, SettingsPage, button, field_of, group, note, row_said};
use crate::theme::{Theme, text_px};
use crate::ui;
use crate::write_tex::Do;
use gpui::*;
use std::time::Duration;
use wisp_core::texrun::{self, Engine};

/// The page's field while 设置 is open.
pub(crate) struct Fields {
    program: Entity<TextInput>,
    /// How many times it was typed into: what it holds is put to use once that stops going up for a moment.
    typed: usize,
    _subscription: Subscription,
}

/// What looking for a TeX came to.
#[derive(Default)]
pub(crate) struct Found {
    /// The program it is being looked for under, or was: the setting, empty for whichever there is.
    asked: Option<String>,
    said: Option<Result<(Engine, String), String>>,
}

impl Found {
    pub(crate) fn engine(&self) -> Option<&Engine> {
        self.said.as_ref()?.as_ref().ok().map(|(engine, _)| engine)
    }

    /// Looked for, and none that runs.
    pub(crate) fn none(&self) -> bool {
        matches!(self.said, Some(Err(_)))
    }

    /// How it stands, in words and their colour.
    pub(crate) fn line(&self) -> (SharedString, Hsla) {
        match &self.said {
            None => (t("正在检测…").into(), Theme::text_tertiary()),
            Some(Ok((_, version))) => (version.clone().into(), Theme::success()),
            Some(Err(why)) => (crate::i18n::phrase(why).to_string().into(), Theme::warning()),
        }
    }
}

impl Workspace {
    pub(crate) fn open_tex_page(&mut self, cx: &mut Context<Self>) {
        let program = self.settings.tex.program.clone();
        let Some(view) = self.settings_view.as_mut() else { return };
        if view.tex.is_none() {
            let input = cx.new(|cx| TextInput::new(t("留空则自动查找"), cx).with_text(&program));
            let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| if *event == InputEvent::Changed { this.tex_typed(cx) });
            view.tex = Some(Fields { program: input, typed: 0, _subscription: subscription });
        }
        self.find_tex(false, cx);
    }

    /// Look for a TeX under the setting as it is: once, or `again`.
    pub(crate) fn find_tex(&mut self, again: bool, cx: &mut Context<Self>) {
        let setup = self.settings.tex.clone();
        if !again && self.tex_found.asked.as_ref() == Some(&setup.program) { return }
        self.tex_found = Found { asked: Some(setup.program.clone()), said: None };
        cx.spawn(async move |this, cx| {
            let asked = setup.program.clone();
            let said = cx.background_executor().spawn(async move { wisp_net::tex::find(&setup) }).await;
            this.update(cx, |this, cx| {
                // Said of a program no longer set: another answer is on its way.
                if this.settings.tex.program != asked { return }
                this.tex_found.said = Some(said);
                this.tex_ready(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn tex_typed(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = self.settings_view.as_mut().and_then(|view| view.tex.as_mut()) else { return };
        fields.typed += 1;
        let typed = fields.typed;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            this.update(cx, |this, cx| {
                if this.settings_view.as_ref().and_then(|view| view.tex.as_ref()).is_none_or(|fields| fields.typed != typed) { return }
                this.save_tex(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn save_tex(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = self.settings_view.as_ref().and_then(|view| view.tex.as_ref()) else { return };
        let program = fields.program.read(cx).text().trim().to_string();
        if program == self.settings.tex.program { return }
        self.settings.tex.program = program;
        self.save_settings(cx);
        self.find_tex(false, cx);
    }

    fn tex_prompt(&self) -> String {
        texrun::prompt(std::env::consts::OS, crate::i18n::is_english())
    }

    pub(crate) fn copy_tex_prompt(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.tex_prompt()));
        self.say(t("已复制安装提示词"), cx);
    }

    pub(crate) fn tex_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(fields) = self.settings_view.as_ref().and_then(|view| view.tex.as_ref()) else { return div().into_any_element() };
        let found = self.tex_found.engine().is_some();
        let program = vec![row_said(t("TeX 程序"), Some(self.tex_found.line()), field_of(&fields.program, INPUT_W, self.tex_found.none() && !self.settings.tex.program.is_empty(), window, cx)).into_any_element()];
        // The prompt as it will be copied: the person sees what they hand over.
        let prompt = div().flex().items_start().w_full().gap(px(8.)).mt(px(6.)).rounded(px(8.)).bg(Theme::bg_sunken()).pl(px(12.)).pr(px(6.)).py(px(6.))
            .child(div().flex().flex_col().flex_1().min_w_0().py(px(3.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(self.selectable("tex-prompt", self.tex_prompt(), cx)))
            .child(ui::icon_action("tex-prompt-copy", "copy", Theme::text_secondary(), t("复制提示词")).on_click(self.on(Cmd::Tex(Do::CopyPrompt), cx)));
        let steps = vec![
            step(1, found, t("把安装提示词交给能在本机运行命令的助手"), t("WispTerm、Claude Code 这类工具都可以。它会先看这台电脑上有没有 TeX，没有就把几种装法和大小告诉你，由你选一种，装好后试编译一份中英文样稿。"), Some(button("tex-copy", t("复制提示词")).on_click(self.on(Cmd::Tex(Do::CopyPrompt), cx)).into_any_element()), Some(prompt.into_any_element())),
            step(2, found, t("回到这里重新检测"), t("找到后，上面会写出它的版本。没有自动找到时，把助手给出的程序路径填进「TeX 程序」。"), Some(button("tex-probe-step", t("重新检测")).on_click(self.on(Cmd::Tex(Do::Find), cx)).into_any_element()), None),
            step(3, false, t("写 LaTeX 稿件"), t("新建稿件时选 LaTeX。写的时候和 Markdown 稿件一样边写边看；点稿件上方的 PDF 按钮，就用这里的 TeX 排出全文。"), None, None),
        ];
        div().flex().flex_col().flex_none().w_full().gap(px(18.))
            .child(div().flex().items_center().justify_between().gap(px(12.)).px(px(4.))
                .child(div().flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("用 LaTeX 写的稿件由你电脑上的 TeX 排成 PDF。Wisp Study 不带 TeX，也不替你下载；没有它也能写、能预览、能导出，只是排不出 PDF。")))
                .child(button("tex-probe", t("重新检测")).on_click(self.on(Cmd::Tex(Do::Find), cx))))
            .child(crate::settings_find::marked(group(Some(t("排版引擎")), program), t("TeX 程序")))
            .child(note(t("可以填 latexmk、xelatex、pdflatex 或 tectonic 的完整路径。TeX Live、MacTeX、TinyTeX、MiKTeX 和 Tectonic 都可以；写中文需要 ctex 宏包。")))
            .child(crate::settings_find::marked(group(Some(t("安装步骤")), steps), t("安装 TeX")))
            .child(note(t("编译时不允许文档运行外部命令（shell escape 关闭），所以 minted 这类要调用外部程序的宏包用不了。")))
            .into_any_element()
    }

    /// To the page, from where a manuscript has no TeX to be set with.
    pub(crate) fn open_tex_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = None;
        self.open_settings(SettingsPage::Tex, window, cx);
    }
}
