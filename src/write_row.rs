//! 写作's page as a row of panes the person puts in order: the manuscript's outline, the conversation that
//! writes (助手写), the manuscript, and what stands beside it (the reference list there, the panel of 候选句,
//! 批注, 参考文献 and 术语 where the person writes). Each is held by its head and carried past the others
//! (`carry.rs`, `Held::Pane`). Each mode is a row of its own with an order of its own (`Settings::pane_order`
//! under `write` and `write-agent`, `panes::WRITE_ROW` and `AGENT_ROW`): what the person sees is what they
//! put there, and a pane carried past the conversation says nothing of where it stands beside the panel.
//!
//! The row is the window from its top: every pane has the title strip's height of its own over its head, and
//! the corner's two buttons stand over whichever pane is first, drawn over the row and not in a pane, so
//! they stay where they are while a pane is carried from under them. Too narrow for its panes side by side
//! (`write_row` says None), the page is drawn as before: the outline as the sidebar, the manuscript over the
//! conversation or over its panel (`render_write`).

use gpui::{prelude::FluentBuilder, *};
use wisp_core::panes;

use crate::app::{Edge, Talk, Workspace};
use crate::theme::{Theme, text_px};
use crate::ui;

/// The row of the mode: its name in `Settings::pane_order`, and every pane it may have, as they come.
fn row_of(agent: bool) -> (&'static str, &'static [&'static str]) {
    if agent { ("write-agent", &panes::AGENT_ROW) } else { ("write", &panes::WRITE_ROW) }
}

impl Workspace {
    /// 写作's page as a row: its panes in the order the person gave them, each with its width, from the window's
    /// left edge to the paper open at the right. None while there is no manuscript on show, in a conversation
    /// not yet made a library, and where the page is too narrow for the panes of its mode side by side.
    pub(crate) fn write_row(&self, window: &Window) -> Option<Vec<(&'static str, f32)>> {
        if !self.outline_shown() || self.in_draft() { return None }
        let outline = self.sidebar_width(window);
        let page = f32::from(window.viewport_size().width) - self.detail_width(window) - outline;
        let mut drawn: Vec<(&'static str, f32)> = vec![];
        if outline > 0. { drawn.push(("outline", outline)) }
        if self.settings.agent_writing {
            if page < crate::write_agent::STACK_UNDER { return None }
            let references = self.agent_references_width(page);
            let manuscript = self.agent_manuscript_width(page - references);
            drawn.extend([("chat", page - references - manuscript), ("manuscript", manuscript)]);
            if references > 0. { drawn.push(("references", references)) }
        } else {
            if page < crate::write::STACK_UNDER { return None }
            let panel = if self.lib.as_ref().is_some_and(|lib| lib.writing.panel_shown()) { crate::write::panel_width(page) } else { 0. };
            drawn.push(("manuscript", page - panel));
            if panel > 0. { drawn.push(("panel", panel)) }
        }
        let (row, all) = row_of(self.settings.agent_writing);
        Some(self.panes_in_order(row, all, &drawn))
    }

    /// The row drawn: each pane in its place and the one that is carried over all of them (`render_panes`),
    /// the edges that are dragged for a width, and the corner's buttons over the first pane.
    pub(crate) fn render_write_row(&mut self, row: Vec<(&'static str, f32)>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let agent = self.settings.agent_writing;
        let (name, all) = row_of(agent);
        self.begin_panes(name, all, 0., row.clone());
        // The pane that has what the others leave: an edge is dragged on the side of a pane that faces it.
        let rest = if agent { "chat" } else { "manuscript" };
        let rest_at = row.iter().position(|pane| pane.0 == rest).unwrap_or(0);
        // In 助手写 the reference list stands in the manuscript's place where the page has no room for a column more.
        let instead = agent && self.agent_references_open() && !row.iter().any(|pane| pane.0 == "references");
        let moves = self.row_moves();
        let line = |pane: Div, first: bool| pane.when(!first, |d| d.border_l_1().border_color(Theme::line()));
        let frame = |width: f32, ground: Hsla| div().relative().flex().flex_col().flex_none().w(px(width)).h_full().bg(ground);
        let (mut left, mut frames, mut edges) = (0., vec![], vec![]);
        for (at, &(name, width)) in row.iter().enumerate() {
            let first = at == 0;
            // What is inside the pane's line.
            let inner = width - if first { 0. } else { 1. };
            let (pane, ground) = match name {
                "outline" => (line(frame(width, Theme::bg_window()), first).child(self.render_outline(inner, Some(first), window, cx)), Theme::bg_window()),
                "chat" => {
                    let chat = self.render_chat(Talk::Write, window, cx);
                    // A width in pixels: a conversation that shares a row is measured wider than it is drawn.
                    (line(frame(width, Theme::bg_body()), first).child(Self::pane_strip(first)).children(self.render_batch_translation(cx)).child(div().flex_1().min_h_0().w(px(inner)).overflow_hidden().child(chat)), Theme::bg_body())
                }
                "manuscript" => {
                    let ground = if instead { Theme::bg_sunken() } else { Theme::bg_body() };
                    let pane = line(frame(width, ground), first).child(Self::pane_strip(first)).when(!agent, |d| d.children(self.render_batch_translation(cx)));
                    let body = div().relative().flex().flex_1().min_h_0().w(px(inner));
                    let body = if instead { body.flex_col().child(self.agent_references_head(cx)).child(self.render_references(inner, window, cx)) } else { body.child(self.render_manuscript_column(inner, agent, false, window, cx)) };
                    (pane.child(body), ground)
                }
                "references" => (line(frame(width, Theme::bg_sunken()), first).child(Self::pane_strip(first)).child(div().flex().flex_col().flex_1().min_h_0().w(px(inner)).child(self.agent_references_head(cx)).child(self.render_references(inner, window, cx))), Theme::bg_sunken()),
                _ => (line(frame(width, Theme::bg_sunken()), first).child(Self::pane_strip(first)).child(self.render_candidates(inner, false, true, window, cx)), Theme::bg_sunken()),
            };
            // The edge a pane's width is dragged by is the one towards the pane that has the rest: the outline's, and the manuscript's beside the conversation.
            let dragged = match name {
                "outline" => Some(Edge::Sidebar),
                "manuscript" if agent => Some(Edge::Manuscript),
                _ => None,
            };
            if let Some(edge) = dragged.filter(|_| !moves) {
                // The pane reaches from its other edge to the pointer.
                let (at_x, from, way) = if at < rest_at { (left + width, left, 1.) } else { (left, left + width, -1.) };
                edges.push(self.render_pane_edge(edge, at_x, (from, way), cx));
            }
            frames.push((name, width, pane, ground));
            left += width;
        }
        // The corner's buttons, where they stand over the sidebar: over the first pane, whichever that is.
        let roomy = row.first().is_none_or(|first| first.0 != "outline" || first.1 >= ui::traffic_lights_width() + f32::from(text_px(150.)));
        let corner = div().absolute().top(px(Self::corner_top())).left(px(10.)).flex().items_center().h(if ui::custom_titlebar() { px(ui::strip_h()) } else { text_px(28.) }).pl(px(ui::traffic_lights_width())).child(self.corner_buttons(roomy, false, cx));
        self.render_panes("write-page", frames, window).min_w_0().h_full().children(edges).child(corner).into_any_element()
    }

    /// The room over a pane's head, level with the title bar: the window is dragged by it. Where the system draws
    /// the title bar there is none, but over the first pane, whose top the corner's buttons stand in.
    fn pane_strip(first: bool) -> Div {
        if ui::custom_titlebar() { ui::title_strip() } else if first { div().flex_none().h(px(Self::corner_top()) + text_px(28.)) } else { div().flex_none() }
    }

    /// The edge of a pane at `x` of the row: drag it for another width, click it twice for what a double click on that edge does
    /// elsewhere (the outline put away, the manuscript at the width it comes with). `from` is where the pane's other edge
    /// stands and which way it grows from there (`Workspace::edge_from`).
    fn render_pane_edge(&self, edge: Edge, x: f32, from: (f32, f32), cx: &mut Context<Self>) -> AnyElement {
        let held = self.resizing == Some(edge);
        let group = if edge == Edge::Sidebar { "sidebar-edge" } else { "agent-edge" };
        div()
            .id(group)
            .group(group)
            .absolute()
            .top_0()
            .left(px(x - 4.))
            .w(px(9.))
            .h_full()
            .flex()
            .justify_center()
            .cursor_col_resize()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                if event.click_count >= 2 {
                    this.resizing = None;
                    if edge == Edge::Sidebar { this.settings.sidebar_hidden = true } else { this.settings.agent_manuscript_width = 0. }
                    this.save_settings(cx);
                } else {
                    this.resizing = Some(edge);
                    this.edge_from = Some(from);
                }
                cx.notify();
            }))
            // A tap is over before the layer that follows the pointer is drawn: the edge hears the end of it itself.
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
            .child(div().w(px(2.)).h_full().when(held, |d| d.bg(Theme::accent())).when(!held, |d| d.group_hover(group, |s| s.bg(Theme::accent().opacity(0.5)))))
            .into_any_element()
    }
}
