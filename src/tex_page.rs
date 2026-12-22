//! TeX in 设置 › 写作: which TeX the manuscripts written in LaTeX are set with (`wisp_core::texrun`, kept as
//! `Settings::tex`). The app brings none and downloads none: it finds the one the person installed, or is told where
//! its program is, and has a prompt to hand to an assistant that runs commands on this computer (WispTerm, Claude
//! Code), which installs one.
//!
//! What was found is the window's and not the page's (`Workspace::tex_found`): 新建稿件 says it, and a manuscript is set
//! with it. It is looked for when one of them needs it, never when the app starts.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::settings::{INPUT_W, button, field_of, group, link_button, note, row, row_said};
use crate::theme::{Theme, text_px};
use crate::write_tex::Do;
use gpui::*;
use std::time::Duration;
use wisp_core::texrun::{self, Engine};

/// What the page holds of it while 设置 is open.
pub(crate) struct Fields {
    program: Entity<TextInput>,
    /// How many times it was typed into: what it holds is put to use once that stops going up for a moment.
    typed: usize,
    /// The prompt that has a TeX installed is on show.
    prompt: bool,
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
    pub(crate) fn tend_tex_fields(&mut self, cx: &mut Context<Self>) {
        let program = self.settings.tex.program.clone();
        let Some(view) = self.settings_view.as_mut() else { return };
        if view.tex.is_none() {
            let input = cx.new(|cx| TextInput::new(t("留空则自动查找"), cx).with_text(&program));
            let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| if *event == InputEvent::Changed { this.tex_typed(cx) });
            view.tex = Some(Fields { program: input, typed: 0, prompt: false, _subscription: subscription });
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

    pub(crate) fn toggle_tex_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = self.settings_view.as_mut().and_then(|view| view.tex.as_mut()) else { return };
        fields.prompt = !fields.prompt;
        cx.notify();
    }

    /// 设置 › 写作's TeX: what was found and where it is, and how one comes to be installed. It stands under the format of new
    /// manuscripts, and is short: most who open the page write no LaTeX.
    pub(crate) fn tex_group(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(fields) = self.settings_view.as_ref().and_then(|view| view.tex.as_ref()) else { return div() };
        let program = row_said(t("TeX 程序"), Some(self.tex_found.line()), field_of(&fields.program, INPUT_W, self.tex_found.none() && !self.settings.tex.program.is_empty(), window, cx));
        let ways = div().flex().items_center().gap(px(4.))
            .child(link_button("tex-prompt-show", if fields.prompt { t("收起") } else { t("查看提示词") }).on_click(self.on(Cmd::Tex(Do::Prompt), cx)))
            .child(button("tex-copy", t("复制提示词")).on_click(self.on(Cmd::Tex(Do::CopyPrompt), cx)));
        // The prompt as it will be copied, for who wants to see what they hand over.
        let prompt = fields.prompt.then(|| div().px(px(16.)).pb(px(12.)).child(div().rounded(px(8.)).bg(Theme::bg_sunken()).px(px(12.)).py(px(9.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(self.selectable("tex-prompt", self.tex_prompt(), cx))));
        let install = div().flex().flex_col().w_full()
            .child(row(t("安装 TeX"), Some(t("把提示词交给 WispTerm、Claude Code 这类能在本机运行命令的助手，它会列出几种装法由你选，装好后回来点「重新检测」。").into()), ways))
            .children(prompt);
        div().flex().flex_col().w_full().gap(px(8.))
            .child(div().flex().items_center().justify_between().gap(px(12.)).px(px(4.))
                .child(div().px(px(4.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_secondary()).child("TeX"))
                .child(button("tex-probe", t("重新检测")).on_click(self.on(Cmd::Tex(Do::Find), cx))))
            .child(group(None, vec![program.into_any_element(), install.into_any_element()]))
            .child(note(t("用 LaTeX 写的稿件由你电脑上的 TeX 排成 PDF。Wisp Study 不带 TeX，也不替你下载；没有它也能写、能预览、能导出，只是排不出 PDF。")))
            .child(note(t("可以填 latexmk、xelatex、pdflatex 或 tectonic 的完整路径。TeX Live、MacTeX、TinyTeX、MiKTeX 和 Tectonic 都可以；写中文需要 ctex 宏包。")))
            .child(note(t("编译时不允许文档运行外部命令（shell escape 关闭），所以 minted 这类要调用外部程序的宏包用不了。")))
    }

    /// To the setting, brought into sight and marked, from where a manuscript has no TeX to be set with.
    pub(crate) fn open_tex_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = None;
        if let Some(entry) = crate::settings_find::row_named("TeX 程序") { self.seek_setting(entry, window, cx) }
    }
}
