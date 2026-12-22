//! Scrolling with the middle button, as a browser on Windows does it. A click of the middle button over something that
//! scrolls up and down sets a point; from then on what is under that point scrolls by itself toward where the pointer
//! is, the faster the farther away it is, until any button or key is pressed or the wheel is turned. Held instead of
//! clicked, it scrolls for as long as the button is down.
//!
//! It works everywhere at once because it is the wheel: each frame the window is sent a wheel event at the point, and
//! whatever answers the wheel there scrolls. Each window has one `Autoscroll`: its `ear` is the first child of the
//! window's root and the entity itself the last (a layer over everything, which draws the pointer).
//!
//! What moves with the middle button held already (the pages of a PDF) keeps that (`drags_itself`): there only a click
//! that stays where it is begins it.

use crate::theme::Theme;
use gpui::*;
use std::time::Instant;

/// How far from the point the pointer goes before anything moves, in pixels.
const DEAD: f32 = 15.;
/// A press that moved no farther than this is a click.
const STILL: f32 = 4.;
/// The most it goes, in pixels a second.
const FASTEST: f32 = 8000.;
/// A frame that took longer than this scrolls no farther than one that took this long, in seconds.
const LONG_FRAME: f32 = 0.05;
/// How large the mark at the pointer is while nothing moves.
const MARK: f32 = 26.;

/// How fast it goes with the pointer `by` below the point (above it, under 0), in pixels a second. The curve is
/// Chromium's: slow enough to read by near the point, a page in a blink at the window's edge.
fn speed(by: f32) -> f32 {
    if by.abs() <= DEAD { return 0. }
    (by.abs().powf(2.2) * 0.008).min(FASTEST).copysign(by)
}

/// The middle button is down.
struct Press {
    at: Point<Pixels>,
    /// What was pressed follows the pointer itself while the button is down.
    dragged: bool,
}

/// It is scrolling, or stands ready to.
struct Run {
    /// The point: what is under it scrolls.
    from: Point<Pixels>,
    pointer: Point<Pixels>,
    /// The button that began it is still down.
    held: bool,
    /// When it last scrolled.
    last: Instant,
    /// Any key ends it.
    _keys: Subscription,
}

pub struct Autoscroll {
    press: Option<Press>,
    run: Option<Run>,
    /// The runs so far: the frames of one that ended find another number here.
    runs: usize,
    /// The wheel event going round is our own.
    sending: bool,
}

/// What the press going round fell on moves with the middle button by itself (`drags_itself`).
#[derive(Default)]
struct Dragged(bool);

impl Global for Dragged {}

/// Said by what answers a press of the middle button with a drag of its own: only a click there begins to scroll.
pub fn drags_itself(cx: &mut App) {
    cx.default_global::<Dragged>().0 = true;
}

impl Autoscroll {
    pub fn new(window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            cx.observe_window_activation(window, |this: &mut Self, window, cx| if !window.is_window_active() { this.end(cx); }).detach();
            Autoscroll { press: None, run: None, runs: 0, sending: false }
        })
    }

    /// Whether it is on: what does more than scroll by the wheel (`write_turn.rs`) leaves that be meanwhile.
    pub fn on(&self) -> bool {
        self.run.is_some()
    }

    fn end(&mut self, cx: &mut Context<Self>) -> Option<Run> {
        let run = self.run.take()?;
        cx.notify();
        Some(run)
    }

    /// The middle button came up at `at`.
    fn release(this: &Entity<Self>, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let click = this.update(cx, |this, cx| {
            let press = this.press.take();
            if let Some(run) = this.run.as_mut().filter(|run| run.held) {
                run.held = false;
                // Held and moved: it was for as long as the button was down.
                if speed(f32::from(at.y - run.from.y)) != 0. { this.end(cx); }
                return None;
            }
            press.filter(|press| press.dragged && f32::from(at.x - press.at.x).hypot(f32::from(at.y - press.at.y)) <= STILL)
        });
        if let Some(press) = click { Self::ask(this, press.at, window, cx) }
    }

    /// Begin at `at`, if anything there scrolls. Asked once the event being answered is over: until then the window
    /// hears no other.
    fn ask(this: &Entity<Self>, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let this = this.clone();
        window.defer(cx, move |window, cx| {
            let answer = Self::send(&this, at, 0., window, cx);
            // A list or a page says there is more of it (`vendor/PATCHES.md` 38); a canvas (思维导图, 探索) keeps the wheel.
            if !answer.default_prevented && answer.propagate { return }
            let me = this.downgrade();
            let here = window.window_handle();
            let keys = cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() != here { return }
                let Some(run) = me.update(cx, |this, cx| this.end(cx)).ok().flatten() else { return };
                // Esc is for this alone; any other key does what it does as well.
                if event.keystroke.key == "escape" { cx.stop_propagation() }
                // The window thinks the pointer at the point still.
                window.defer(cx, move |window, cx| { window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: run.pointer, pressed_button: None, modifiers: Modifiers::default() }), cx); });
            });
            let run = this.update(cx, |this, cx| {
                this.runs += 1;
                this.run = Some(Run { from: at, pointer: at, held: this.press.is_some(), last: Instant::now(), _keys: keys });
                cx.notify();
                this.runs
            });
            window.on_next_frame(move |window, cx| Self::step(this, run, window, cx));
        });
    }

    /// A turn of the wheel at `at`, `by` pixels down the page.
    fn send(this: &Entity<Self>, at: Point<Pixels>, by: f32, window: &mut Window, cx: &mut App) -> DispatchEventResult {
        this.update(cx, |this, _| this.sending = true);
        let answer = window.dispatch_event(PlatformInput::ScrollWheel(ScrollWheelEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(-by))), modifiers: Modifiers::default(), touch_phase: TouchPhase::Moved }), cx);
        this.update(cx, |this, _| this.sending = false);
        answer
    }

    /// A frame of the run numbered `run`: as far as it goes in the time since the last one.
    fn step(this: Entity<Self>, run: usize, window: &mut Window, cx: &mut App) {
        let went = this.update(cx, |this, _| {
            let run = this.run.as_mut().filter(|_| this.runs == run)?;
            let now = Instant::now();
            let took = now.duration_since(std::mem::replace(&mut run.last, now)).as_secs_f32().min(LONG_FRAME);
            Some((run.from, speed(f32::from(run.pointer.y - run.from.y)) * took))
        });
        let Some((from, by)) = went else { return };
        if by != 0. { Self::send(&this, from, by, window, cx); }
        window.on_next_frame(move |window, cx| Self::step(this, run, window, cx));
    }

    /// What hears the mouse for it, the first child of a window's root: first of all while it is on, and a press of the
    /// middle button last of all, when nothing over it took that for itself.
    pub fn ear(this: &Entity<Self>) -> impl IntoElement + use<> {
        let this = this.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let on = this.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        cx.default_global::<Dragged>().0 = false;
                        // Whatever is pressed while it is on ends it, and is for nothing else.
                        if on.update(cx, |this, cx| this.end(cx)).is_some() { cx.stop_propagation() }
                    } else if event.button == MouseButton::Middle && !cx.has_active_drag() {
                        let dragged = cx.default_global::<Dragged>().0;
                        on.update(cx, |this, _| this.press = Some(Press { at: event.position, dragged }));
                        if !dragged { Self::ask(&on, event.position, window, cx) }
                    }
                });
                let on = this.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Middle { Self::release(&on, event.position, window, cx) }
                });
                let on = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture { return }
                    let let_go = on.update(cx, |this, cx| {
                        let Some(run) = this.run.as_mut() else { return false };
                        if run.pointer != event.position {
                            run.pointer = event.position;
                            cx.notify();
                        }
                        run.held && event.pressed_button != Some(MouseButton::Middle)
                    });
                    // The button came up where the window did not hear it.
                    if let_go { Self::release(&on, event.position, window, cx) }
                });
                window.on_mouse_event(move |_: &ScrollWheelEvent, phase, _, cx| {
                    // The person's own wheel: they go on by hand.
                    if phase == DispatchPhase::Capture { this.update(cx, |this, cx| if !this.sending { this.end(cx); }) }
                });
            },
        )
        .absolute()
        .size_0()
    }
}

impl Render for Autoscroll {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some(run) = self.run.as_ref() else { return div().absolute().size_0() };
        let (at, way) = (run.pointer, speed(f32::from(run.pointer.y - run.from.y)));
        // Under it nothing answers the pointer; the wheel goes through.
        div().absolute().top_0().left_0().size_full().block_mouse_except_scroll().cursor(CursorStyle::None).child(
            canvas(|_, _, _| (), move |_, _, window, _| paint_mark(at, way, window)).absolute().size_full(),
        )
    }
}

/// The pointer while it is on: a dot with an arrow the way it goes, or, while nothing moves, with one each way in a ring.
fn paint_mark(at: Point<Pixels>, way: f32, window: &mut Window) {
    let (ink, ground) = (Theme::text(), Theme::bg_body());
    let round = |across: f32| Bounds::centered_at(at, size(px(across), px(across)));
    if way == 0. {
        window.paint_quad(quad(round(MARK), px(MARK / 2.), ground, px(1.25), ink, BorderStyle::Solid));
    }
    // Each is drawn on a rim of the ground, so that it is seen on a page and on a picture alike.
    window.paint_quad(fill(round(6.), ground).corner_radii(px(3.)));
    for down in [false, true] {
        if way != 0. && down != (way > 0.) { continue }
        let sign = if down { 1. } else { -1. };
        let corners = [(-4., 5.), (4., 5.), (0., 9.)].map(|(x, y)| at + point(px(x), px(y * sign)));
        for (mut path, color) in [(PathBuilder::stroke(px(2.5)), ground), (PathBuilder::fill(), ink)] {
            path.move_to(corners[0]);
            path.line_to(corners[1]);
            path.line_to(corners[2]);
            path.close();
            if let Ok(path) = path.build() { window.paint_path(path, color) }
        }
    }
    window.paint_quad(fill(round(4.), ink).corner_radii(px(2.)));
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{DEAD, FASTEST, speed};

    #[test]
    fn it_rests_by_the_point_and_goes_faster_away_from_it() {
        assert_eq!((speed(0.), speed(DEAD), speed(-DEAD)), (0., 0., 0.));
        // It sets off gently, not with a jump.
        assert!(speed(DEAD + 1.) > 0. && speed(DEAD + 1.) < 10.);
        assert!(speed(100.) > 150. && speed(100.) < 250.);
        assert!(speed(300.) > 2000.);
        assert_eq!(speed(-120.), -speed(120.));
        assert_eq!(speed(5000.), FASTEST);
    }
}
