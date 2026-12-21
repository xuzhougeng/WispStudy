//! A small, opinionated writing workflow shown beside a manuscript.
//!
//! The workflow turns the writer's attention into four deliberate steps. It
//! reuses the existing direction, source, manuscript and export pages, so it
//! gives the person a route through Wisp Study instead of creating a second
//! editor. The exploration canvas is offered as the place for unfinished ideas.

use crate::app::{Cmd, Page, Workspace};
use crate::i18n::t;
use crate::menus::MenuKind;
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};

struct Step {
    icon: &'static str,
    title: &'static str,
    description: &'static str,
    action: &'static str,
}

const STEPS: [Step; 4] = [
    Step {
        icon: "compass",
        title: "定方向",
        description: "先说清楚核心观点、写作角度和目标读者。",
        action: "去定方向",
    },
    Step {
        icon: "search-check",
        title: "补资料",
        description: "按方向检索，挑选真正支撑文章的证据。",
        action: "去补资料",
    },
    Step {
        icon: "pen-line",
        title: "成稿",
        description: "围绕大纲逐节写作，边写边取舍，不让助手代替判断。",
        action: "继续成稿",
    },
    Step {
        icon: "export",
        title: "发布准备",
        description: "检查标题、引用和译稿，最后再导出交付。",
        action: "准备发布",
    },
];

impl Workspace {
    /// The workflow is deliberately a short panel. It is derived from the
    /// current library and manuscript, so opening another manuscript always
    /// shows the right next step without extra bookkeeping.
    pub(crate) fn render_write_flow(
        &self,
        _width: f32,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let lib = self.lib.as_ref()?;
        let writing = &lib.writing;
        if !writing.flow_open || writing.reading {
            return None;
        }
        let manuscript = writing.current()?;
        let body: String = manuscript
            .sections
            .iter()
            .map(|section| section.body.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let ready = [
            !lib.info.topic.trim().is_empty() || !manuscript.requirement.trim().is_empty(),
            !lib.papers.is_empty(),
            !body.trim().is_empty(),
            !manuscript.title.trim().is_empty() && !body.trim().is_empty(),
        ];
        let next = ready
            .iter()
            .position(|done| !done)
            .unwrap_or(STEPS.len() - 1);

        let status = |done: bool, index: usize| {
            if done {
                (t("已完成"), Theme::success())
            } else if index == next {
                (t("下一步"), Theme::accent())
            } else {
                (t("待完成"), Theme::text_tertiary())
            }
        };
        let stage_command = |index: usize| -> Cmd {
            match index {
                0 => Cmd::SetPage(Page::Ask),
                1 => Cmd::SetPage(Page::Sources),
                2 => Cmd::SetPage(Page::Write),
                _ => Cmd::OpenMenu(MenuKind::ManuscriptExport),
            }
        };
        let cards: Vec<AnyElement> = STEPS
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let (label, color) = status(ready[index], index);
                let current = index == next && !ready[index];
                let action = stage_command(index);
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(172.))
                    .gap(px(7.))
                    .p(px(11.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(if current {
                        Theme::accent().opacity(0.45)
                    } else {
                        Theme::line()
                    })
                    .when(current, |d| d.bg(Theme::accent_soft()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(24.))
                                    .rounded(px(7.))
                                    .bg(color.opacity(0.14))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(ui::icon(step.icon, 14., color)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(text_px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(t(step.title)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(text_px(10.5))
                                    .text_color(color)
                                    .child(label),
                            ),
                    )
                    .child(
                        div()
                            .min_h(px(34.))
                            .text_size(text_px(11.5))
                            .line_height(px(17.))
                            .text_color(Theme::text_secondary())
                            .child(t(step.description)),
                    )
                    .child(
                        ui::secondary_button(("write-flow-step", index), t(step.action))
                            .h(text_px(25.))
                            .px(px(8.))
                            .text_size(text_px(11.5))
                            .when(current, |d| d.text_color(Theme::accent()))
                            .on_click(self.on(action, cx)),
                    )
                    .into_any_element()
            })
            .collect();

        Some(
            div()
                .id("write-flow-panel")
                .flex_none()
                .flex_col()
                .gap(px(10.))
                .mx(px(12.))
                .my(px(8.))
                .p(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(Theme::line())
                .bg(Theme::bg_sunken())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(ui::icon("waypoints", 16., Theme::accent()))
                        .child(div().flex_none().text_size(text_px(14.)).font_weight(FontWeight::SEMIBOLD).child(t("创作流程")))
                        .child(div().flex_1().min_w_0().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(t("把零散想法慢慢收束成一篇属于自己的文章")))
                        .child(ui::ghost_button("write-flow-close", Some("x"), None).size(px(24.)).on_click(self.on(Cmd::WritingFlow(false), cx))),
                )
                .child(div().flex().flex_wrap().gap(px(8.)).children(cards))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .pt(px(2.))
                        .child(ui::icon("layout-grid", 14., Theme::text_secondary()))
                        .child(div().flex_1().min_w_0().text_size(text_px(11.5)).text_color(Theme::text_secondary()).child(t("还没想清楚也可以先开始：把想法、资料和讨论放进灵感白板，再让它们长成方向。")))
                        .child(ui::secondary_button("write-flow-board", t("打开灵感白板")).h(text_px(26.)).px(px(9.)).text_size(text_px(11.5)).on_click(self.on(Cmd::Explore(crate::explore::Do::Start(vec![])), cx))),
                )
                .into_any_element(),
        )
    }
}
