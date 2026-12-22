//! On to the next section by the wheel: 写作 shows one section at a time, and a person at the end of it who goes on
//! turning the wheel means the next one, as one at its top who goes on turning it back means the one before
//! (`manuscript::turn`). The next section is also a line at the foot of the page, for a click.
//!
//! What has to be told apart is a push against the end from the run that got there: a trackpad goes on sending
//! for a second or more after the fingers left it, and that is no wish for another section. So a push counts only
//! when it began with the page already at its end, and a run goes on until the wheel rests or the fingers are put
//! down anew. What is left of the push that turned the page is kept from the section it came to.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::*;
use std::time::{Duration, Instant};
use wisp_core::manuscript;

/// The wheel still for this long ends a run of it: what comes after is a new one.
const REST: Duration = Duration::from_millis(220);
/// The same after a push that turned the page, whose rest may come late: a section is laid out in between.
const REST_TURNED: Duration = Duration::from_millis(450);
/// How far a push goes against the end before it is meant, in pixels: more than a finger laid down moves, and
/// about two notches of a wheel.
const FAR: f32 = 110.;

/// What a turn of the wheel comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wheel {
    /// The page's own: it scrolls, or stands at its end.
    Pass,
    /// Nobody's: what is left of a push that turned the page.
    Spent,
    /// On to the next section (`true`), or back to the one before.
    Turn(bool),
}

/// The run of the wheel going on over the section on show.
#[derive(Default)]
pub struct Push {
    /// When the wheel last turned.
    last: Option<Instant>,
    /// Whether the run began at the page's top and at its end, and has not left it since.
    top: bool,
    end: bool,
    /// How far it went against that end.
    far: f32,
    /// It turned the page: the rest of it does nothing.
    spent: bool,
}

impl Push {
    /// The wheel turned by `by` (under 0 is down the page) at `now`, with the page at its top or its end (both, when all
    /// of it is in view). `down`: the fingers were just put on the trackpad.
    fn wheel(&mut self, now: Instant, down: bool, by: f32, (top, end): (bool, bool)) -> Wheel {
        let rest = if self.spent { REST_TURNED } else { REST };
        if down || self.last.is_none_or(|last| now.duration_since(last) >= rest) { *self = Push { top, end, ..Push::default() } }
        self.last = Some(now);
        if self.spent { return Wheel::Spent }
        // Away from an end, the way back to it is reading, and the run no longer one that began there.
        (self.top, self.end) = (self.top && top, self.end && end);
        if by == 0. { return Wheel::Pass }
        let forward = by < 0.;
        if !(if forward { self.end } else { self.top }) {
            self.far = 0.;
            return Wheel::Pass;
        }
        // Turned round, it is a push the other way.
        self.far = if self.far * by < 0. { by } else { self.far + by };
        if self.far.abs() < FAR { return Wheel::Pass }
        self.spent = true;
        Wheel::Turn(forward)
    }
}

impl Workspace {
    /// The section the one on show goes on to, or back to: its id, and whether the one on show is under it.
    fn turn_to(&self, forward: bool) -> Option<(String, bool)> {
        let writing = &self.lib.as_ref()?.writing;
        let sections = &writing.current()?.sections;
        let at = sections.iter().position(|s| s.id == writing.section_id)?;
        let to = manuscript::turn(sections, at, forward)?;
        Some((sections[to].id.clone(), manuscript::under(sections, to).contains(&at)))
    }

    /// The wheel over the section on show, before the page hears it. `true` keeps it from the page.
    fn turn_wheel(&mut self, event: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Scrolling by itself (autoscroll.rs) stops at the section's end: nobody pushes on there.
        if self.autoscroll.read(cx).on() { return false }
        let Some(lib) = self.lib.as_mut() else { return false };
        let writing = &mut lib.writing;
        let scroll = if writing.reading { lib.citing.read_scroll.clone() } else { writing.editor_scroll.clone() };
        let by = event.delta.pixel_delta(px(20.));
        // Held with ⌘ or Ctrl it sizes, and sideways it is a wide table's.
        if event.modifiers.secondary() || event.modifiers.control || by.x.abs() > by.y.abs() { return false }
        let (seen, most) = (-f32::from(scroll.offset().y), f32::from(scroll.max_offset().height));
        let forward = match writing.turn.wheel(Instant::now(), matches!(event.touch_phase, TouchPhase::Started), f32::from(by.y), (seen <= 1., seen >= most - 1.)) {
            Wheel::Pass => return false,
            Wheel::Spent => return true,
            Wheel::Turn(forward) => forward,
        };
        // A unit of the version being edited is put away by a press outside it, not by the wheel.
        if writing.reading && writing.translate.editing.is_some() { return true }
        let Some((to, over)) = self.turn_to(forward) else { return true };
        // The keyboard stays where it was: the wheel may be turned over the page while something is typed beside it.
        let typing = window.focused(cx);
        self.run(Cmd::PickSection(to), window, cx);
        if let Some(typing) = typing { window.focus(&typing) }
        // Back is to the end of the one before, where the reading left it; of the section this one is under, to the end
        // of its own text, which its subsections follow.
        if !forward && let Some(lib) = self.lib.as_mut() {
            let writing = &mut lib.writing;
            match (over, writing.reading) {
                (true, true) => {}
                (true, false) => writing.seek.reveal_at(writing.editor.read(cx).text().len()),
                (false, _) => scroll.scroll_to_bottom(),
            }
        }
        cx.notify();
        true
    }

    /// Under the page of a section: hears the wheel before the page does.
    pub(crate) fn turn_listener(cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) { return }
                    if this.update(cx, |this, cx| this.turn_wheel(event, window, cx)) { cx.stop_propagation() }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The foot of a section's page, whose text is `width` wide at the most: the section after it, by its number and
    /// name. None under the last.
    pub(crate) fn render_turn(&self, width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (to, _) = self.turn_to(true)?;
        let manuscript = self.lib.as_ref()?.writing.current()?;
        let at = manuscript.sections.iter().position(|s| s.id == to)?;
        let name = format!("{} {}", manuscript::numbers(&manuscript.sections)[at], manuscript.sections[at].name);
        Some(
            // Centred by a row the column stretches, as what is under a section is (`render_under_section`).
            div()
                .flex()
                .justify_center()
                .px(px(18.))
                .child(
                    div().flex().w_full().max_w(px(width)).pt(px(10.)).pb(px(18.)).child(
                        div()
                            .id("write-turn")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .min_w_0()
                            .h(text_px(26.))
                            .px(px(8.))
                            .mx(px(-8.))
                            .rounded(px(6.))
                            .text_size(text_px(12.))
                            .text_color(Theme::text_tertiary())
                            .cursor_pointer()
                            .hover(|s| s.bg(Theme::hover()).text_color(Theme::text_secondary()))
                            .active(|s| s.bg(Theme::pressed()))
                            .tooltip(ui::tip(t("到底后继续往下滚，也到下一节；到顶后继续往上滚，回到上一节")))
                            .on_click(self.on(Cmd::PickSection(to), cx))
                            .child(div().flex_none().child(t("下一节")))
                            .child(div().min_w_0().truncate().child(name))
                            .child(ui::icon("chevron-down", 12., Theme::text_tertiary())),
                    ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{Push, Wheel};
    use std::time::{Duration, Instant};

    const END: (bool, bool) = (false, true);
    const TOP: (bool, bool) = (true, false);
    const MIDDLE: (bool, bool) = (false, false);
    const ALL: (bool, bool) = (true, true);

    /// Turns of the wheel one after another: after how many milliseconds, whether the fingers were just put down, how far, and where the page is.
    fn run(turns: &[(u64, bool, f32, (bool, bool))]) -> Vec<Wheel> {
        let (mut push, mut now) = (Push::default(), Instant::now());
        turns.iter().map(|&(after, down, by, at)| { now += Duration::from_millis(after); push.wheel(now, down, by, at) }).collect()
    }

    #[test]
    fn a_run_that_comes_to_the_end_stops_there() {
        // A swipe from the middle whose momentum goes on long after the end.
        let mut turns = vec![(0, true, -80., MIDDLE), (16, false, -80., MIDDLE)];
        turns.extend((0..60).map(|_| (16, false, -40., END)));
        assert!(run(&turns).iter().all(|wheel| *wheel == Wheel::Pass));
    }

    #[test]
    fn a_push_begun_at_the_end_goes_on_once() {
        // The wheel rested at the end, then was turned on: the rest of the same push does nothing to the section it came to.
        assert_eq!(run(&[(0, false, -80., MIDDLE), (16, false, -80., END), (300, false, -60., END), (16, false, -60., END), (16, false, -60., TOP), (300, false, -60., ALL)]), [Wheel::Pass, Wheel::Pass, Wheel::Pass, Wheel::Turn(true), Wheel::Spent, Wheel::Spent]);
        // The fingers put down again while the last swipe still runs out: a push of its own.
        assert_eq!(run(&[(0, false, -80., END), (16, true, 0., END), (16, false, -120., END)]), [Wheel::Pass, Wheel::Pass, Wheel::Turn(true)]);
        // After a rest, or with the fingers put down anew, the next one is turned to as well.
        assert_eq!(run(&[(0, false, -120., END), (16, true, -120., ALL), (500, false, -120., ALL)]), [Wheel::Turn(true); 3]);
    }

    #[test]
    fn a_push_back_at_the_top_goes_back() {
        assert_eq!(run(&[(0, false, 60., TOP), (16, false, 60., TOP)]), [Wheel::Pass, Wheel::Turn(false)]);
        // Down from the top is reading.
        assert_eq!(run(&[(0, false, -200., TOP)]), [Wheel::Pass]);
    }

    #[test]
    fn a_push_that_leaves_the_end_is_none() {
        // A little against the end is nothing, and is forgotten by the next push.
        assert_eq!(run(&[(0, false, -60., END), (300, false, -60., END)]), [Wheel::Pass; 2]);
        // Up from the end and down to it again in one run.
        assert_eq!(run(&[(0, false, -60., END), (16, false, 90., END), (16, false, -90., MIDDLE), (16, false, -200., END)]), [Wheel::Pass; 4]);
        // Turned round where all of the section is in view, only what goes one way counts.
        assert_eq!(run(&[(0, false, -90., ALL), (16, false, 60., ALL), (16, false, 60., ALL)]), [Wheel::Pass, Wheel::Pass, Wheel::Turn(false)]);
    }
}
