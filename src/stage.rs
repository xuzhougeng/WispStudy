//! The stage over 圆桌's column (`roundtable.rs`): a table, the host at its left end and the guests behind it, drawn
//! as the pixel researcher is (`mascot.rs`), each guest in a colour and a hat of its own.
//!
//! When the guests are asked, they walk in from the right one after another, hop once at their seat and say what
//! they said they would say coming in (`Guest::intro`), each line over its head while the next one walks in
//! (`entrance`). Then the table lives in beats (`idle`): whoever is speaking bobs with three dots over its head and the
//! others turn to look at it; a speech that came puts its one line over its speaker for a while; a guest that moved
//! from what it held wears a mark; the host searches, writes, or waits for the person with a foot tapping. What the
//! person said shows at the stage's foot.
//!
//! Every picture is a function of its beat (`frame`), so a beat that draws what the last one drew is not drawn
//! (`Beats::resting`): a table where nobody speaks is drawn when somebody blinks. Under the setting that turns
//! 工作动画 off the stage is one still picture.

use crate::mascot::{self, Beats, Gaze};
use crate::theme::{self, text_px, Theme};
use gpui::*;
use std::rc::Rc;

/// How high the stage is.
pub(crate) const STAGE_H: f32 = 184.;
/// A cell of the figures, before it is made a whole number of the screen's pixels.
const CELL: f32 = 3.;
/// Where a figure's top is, behind the table; where the table's top is, and its front's foot.
const FIGURE_TOP: f32 = 92.;
const TABLE_TOP: f32 = 110.;
const TABLE_FOOT: f32 = 144.;
const FLOOR: f32 = 156.;
/// The table's ends, from the stage's sides.
const TABLE_INSET: f32 = 12.;
/// Beats of the entrance, and of the table at rest.
const ENTER_MS: u64 = 100;
const IDLE_MS: u64 = 150;
const IDLE_BEATS: usize = 48;
/// How fast a guest walks in, in pixels a beat; how long its hop is; how long its line stays before the next walks in,
/// and the last one's.
const STEP: f32 = 12.;
const JUMP: [f32; 6] = [1., 2., 3., 3., 2., 1.];
const INTRO_HOLD: usize = 26;
const LAST_HOLD: usize = 40;
/// How long a line said stays over its speaker, and the person's words at the foot.
const SAID_MS: u64 = 9000;

/// What the host does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Host {
    Searching,
    Writing,
    Waiting,
    Resting,
    Glad,
}

/// What a guest does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Doing {
    Sitting,
    Speaking,
    Failed,
}

/// A guest as the stage shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Figure {
    pub id: usize,
    pub name: SharedString,
    /// Its colour and hat: its place among the guests that were asked.
    pub look: usize,
    pub doing: Doing,
    /// It moved from what it held in the last round.
    pub moved: bool,
    pub intro: SharedString,
    /// The line of what it last said in the round under way, by a key of its own.
    pub gist: Option<(SharedString, SharedString)>,
}

/// What the stage shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scene {
    /// The talk's id, which the stage's beats are kept under.
    pub id: String,
    pub width: f32,
    /// Chairs set while nobody has come yet.
    pub seats: usize,
    pub host: Host,
    pub host_line: Option<SharedString>,
    pub figures: Vec<Figure>,
    /// The figures from this one on walk in; those before it sit from the start.
    pub entering: usize,
    /// What the person last said, by a key of its own.
    pub said: Option<(SharedString, SharedString)>,
    pub done: bool,
}

/// One figure in one beat.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sprite {
    /// The guest's number; 0 is the host.
    id: usize,
    /// Its middle, and its top, in pixels of the stage.
    x: f32,
    y: f32,
    gaze: Gaze,
    feet: [bool; 2],
    squat: bool,
    /// 0 is the host.
    look: usize,
    grey: bool,
    mark: bool,
}

/// A line over a figure in one beat.
#[derive(Clone, Debug, PartialEq)]
struct Bubble {
    x: f32,
    /// How far up its foot is.
    bottom: f32,
    width: f32,
    text: SharedString,
}

/// One beat of the stage: the figures, the lines over them, and the dots of those speaking.
#[derive(Clone, Debug, PartialEq)]
struct Frame {
    sprites: Vec<Sprite>,
    bubbles: Vec<Bubble>,
    /// Over a speaker: how many dots, and where.
    typing: Vec<(f32, usize)>,
}

/// The middle of each place at the table, the host's first: the guests there are, or the chairs set for them.
fn places(scene: &Scene) -> Vec<f32> {
    let slots = 1 + if scene.figures.is_empty() { scene.seats } else { scene.figures.len() };
    let span = scene.width - 2. * TABLE_INSET;
    let spacing = span / slots as f32;
    (0..slots).map(|n| TABLE_INSET + spacing * (n as f32 + 0.5)).collect()
}

fn spacing(scene: &Scene) -> f32 {
    let places = places(scene);
    if places.len() > 1 { places[1] - places[0] } else { scene.width }
}

/// When each figure that walks in starts and reaches its place, in beats of the entrance.
fn timeline(scene: &Scene) -> Vec<(usize, usize)> {
    let places = places(scene);
    let mut start = 0;
    let mut times = vec![];
    for n in scene.entering..scene.figures.len() {
        let way = (scene.width + 20. - places[n + 1]).max(0.);
        let arrive = start + (way / STEP).ceil() as usize;
        times.push((start, arrive));
        start = arrive + JUMP.len() + INTRO_HOLD;
    }
    times
}

/// How many beats the entrance has.
fn entrance_beats(scene: &Scene) -> usize {
    timeline(scene).last().map_or(1, |(_, arrive)| arrive + JUMP.len() + LAST_HOLD)
}

/// The width of a line over one figure: the whole stage where it is alone, else its share of the table, so that
/// lines over two figures side by side do not meet.
fn bubble_width(scene: &Scene, alone: bool) -> f32 {
    if alone { (scene.width - 24.).min(260.) } else { (spacing(scene) - 8.).clamp(90., 240.) }
}

/// The stage in one beat: of the entrance (`entering`), or of the table at rest.
fn frame(scene: &Scene, entering: Option<usize>, beat: usize) -> Frame {
    let places = places(scene);
    let head = FIGURE_TOP - 3. * CELL - 6.;
    let speakers: Vec<f32> = scene.figures.iter().enumerate().filter(|(_, figure)| figure.doing == Doing::Speaking).map(|(n, _)| places[n + 1]).collect();
    let mut frame = Frame { sprites: vec![], bubbles: vec![], typing: vec![] };
    // The host, at the head of the table.
    let host_gaze = match scene.host {
        Host::Searching => [Gaze::Left, Gaze::Up, Gaze::Right, Gaze::Up][(beat / 4) % 4],
        Host::Writing => if beat % 16 == 15 { Gaze::Shut } else { Gaze::Down },
        Host::Glad => Gaze::Glad,
        _ if beat % IDLE_BEATS == 30 => Gaze::Shut,
        _ => Gaze::Out,
    };
    let tapping = scene.host == Host::Waiting && matches!(beat % 8, 2 | 4);
    frame.sprites.push(Sprite { id: 0, x: places[0], y: FIGURE_TOP, gaze: host_gaze, feet: [true, !tapping], squat: false, look: 0, grey: false, mark: false });
    let times = timeline(scene);
    // While the guests walk in the host calls each by name and is quiet while it introduces itself; else it says
    // what the table is doing. Beside guests its line keeps to its own share of the table.
    let calling = entering.and_then(|beat| {
        // The guest whose turn it is: from its walking in until the next one starts, the last to the end.
        let n = times.iter().enumerate().position(|(n, _)| times.get(n + 1).is_none_or(|(next, _)| beat < *next))?;
        let (_, arrive) = times[n];
        let figure = scene.figures.get(n + scene.entering)?;
        Some((beat < arrive + 2 || figure.intro.is_empty()).then(|| SharedString::from(tf!("有请「{}」！", "Welcome, “{}”!", figure.name))))
    });
    let host_line = match calling { Some(call) => call, None => scene.host_line.clone() };
    if let Some(line) = host_line { frame.bubbles.push(Bubble { x: places[0], bottom: FIGURE_TOP - 6., width: bubble_width(scene, scene.figures.is_empty()), text: line }) }
    // Who walks in at this beat of the entrance, for those seated to look at.
    let walker = entering.and_then(|beat| times.iter().position(|(start, arrive)| beat >= *start && beat < *arrive + JUMP.len()).map(|n| n + scene.entering));
    for (n, figure) in scene.figures.iter().enumerate() {
        let seat = places[n + 1];
        let mut sprite = Sprite { id: figure.id, x: seat, y: FIGURE_TOP, gaze: Gaze::Out, feet: [true, true], squat: false, look: figure.look, grey: figure.doing == Doing::Failed, mark: figure.moved };
        if let Some(beat) = entering {
            if n >= scene.entering {
                let (start, arrive) = times[n - scene.entering];
                if beat < start { continue }
                if beat < arrive {
                    // Walking in from the right, a foot at a time, bobbing.
                    sprite.x = (scene.width + 20. - STEP * (beat - start) as f32).max(seat);
                    sprite.y -= if beat % 2 == 0 { CELL } else { 0. };
                    sprite.feet = [beat % 2 == 0, beat % 2 == 1];
                    sprite.gaze = Gaze::Left;
                } else if beat < arrive + JUMP.len() {
                    // A hop at its place: down first, up, and down again.
                    let at = beat - arrive;
                    sprite.y -= JUMP[at] * CELL;
                    sprite.squat = at == 0;
                    sprite.gaze = Gaze::Glad;
                }
                // Its line, from its hop until the next one has walked in and hopped.
                let next = times.get(n - scene.entering + 1).map_or(usize::MAX, |(_, arrive)| arrive + 2);
                if beat >= arrive + 2 && beat < next && !figure.intro.is_empty() { frame.bubbles.push(Bubble { x: seat, bottom: head, width: bubble_width(scene, true), text: figure.intro.clone() }) }
            } else if let Some(walker) = walker {
                sprite.gaze = if places[walker + 1] > seat || walker >= n { Gaze::Right } else { Gaze::Left };
            }
            frame.sprites.push(sprite);
            continue;
        }
        match figure.doing {
            Doing::Failed => sprite.gaze = Gaze::Shut,
            Doing::Speaking => {
                // On its feet and bobbing, three dots growing over it.
                if (beat / 3).is_multiple_of(2) { sprite.y -= CELL }
                sprite.gaze = if (beat / 6) % 4 == 3 { Gaze::Up } else { Gaze::Out };
                frame.typing.push((seat, (beat / 3) % 3 + 1));
            }
            Doing::Sitting => {
                // At whoever speaks, the nearest; with nobody, at the reader, a blink now and then.
                let nearest = speakers.iter().min_by(|a, b| (**a - seat).abs().total_cmp(&(**b - seat).abs()));
                sprite.gaze = match nearest {
                    Some(at) if *at < seat => Gaze::Left,
                    Some(_) => Gaze::Right,
                    None if scene.done => Gaze::Glad,
                    None if beat == (n * 11 + 7) % IDLE_BEATS => Gaze::Shut,
                    None => Gaze::Out,
                };
            }
        }
        frame.sprites.push(sprite);
    }
    frame
}

/// The colour of a figure: the host's is the accent, each guest's one of the libraries' colours.
fn colour(look: usize, grey: bool) -> Hsla {
    if grey { return Theme::text_tertiary() }
    if look == 0 { return Theme::accent() }
    const ORDER: [usize; 7] = [3, 1, 2, 4, 5, 6, 0];
    theme::ACCENTS[ORDER[(look - 1) % ORDER.len()]].strong()
}

/// The hat each guest wears, by its look: `#` ink, `y` the warning colour, `a` the guest's own.
const HATS: [[&str; 3]; 6] = [
    ["......#.....", "...######...", "..########.."],
    ["...######...", "...yyyyyy...", ".##########."],
    ["............", "...#####....", "...#########"],
    ["............", "...yy..yy...", "....yyyy...."],
    ["......y.....", "......#.....", "......#....."],
    ["............", "############", "...######..y"],
];
/// The microphone before the host, and the mark of a guest that moved.
const MIC: [&str; 5] = ["##", "##", ".#", ".#", ".#"];
const MOVED: [&str; 5] = ["y", "y", "y", ".", "y"];

fn paint(bounds: Bounds<Pixels>, scene: &Scene, frame: &Frame, window: &mut Window) {
    let at = |x: f32, y: f32| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
    let rect = |x: f32, y: f32, w: f32, h: f32, colour: Hsla, window: &mut Window| window.paint_quad(fill(Bounds::new(at(x, y), size(px(w), px(h))), colour));
    let cell = mascot::whole_cell(CELL, window.scale_factor(), false);
    let (face_w, _) = mascot::FACE_CELLS;
    // The chairs set for guests not yet come.
    if scene.figures.is_empty() {
        for x in places(scene).iter().skip(1) { rect(x - 13., TABLE_TOP - 14., 26., 14., Theme::line(), window) }
    }
    for sprite in &frame.sprites {
        let left = sprite.x - face_w as f32 * cell / 2.;
        let body = colour(sprite.look, sprite.grey);
        let face_top = sprite.y + if sprite.squat { cell } else { 0. };
        if sprite.look > 0 {
            let hat = &HATS[(sprite.look - 1) % HATS.len()];
            mascot::paint_grid(at(left, face_top - 3. * cell), cell, hat, |glyph| match glyph {
                b'#' => Some(if sprite.grey { Theme::text_tertiary() } else { Theme::text() }),
                b'y' => Some(Theme::warning()),
                b'a' => Some(body),
                _ => None,
            }, window);
        }
        mascot::paint_guest(at(left, sprite.y), cell, sprite.gaze, sprite.feet, sprite.squat, body, window);
        if sprite.mark { mascot::paint_grid(at(left + face_w as f32 * cell + 2., face_top - 4. * cell), cell, &MOVED, |glyph| (glyph == b'y').then(Theme::warning), window) }
        if sprite.look == 0 { mascot::paint_grid(at(sprite.x + face_w as f32 * cell / 2. + 2., TABLE_TOP - 5. * cell), cell, &MIC, |glyph| (glyph == b'#').then(Theme::text_secondary), window) }
    }
    // The table, over the guests' lower halves, on its legs; the floor.
    rect(TABLE_INSET, TABLE_TOP, scene.width - 2. * TABLE_INSET, 6., Theme::line_strong(), window);
    rect(TABLE_INSET + 4., TABLE_TOP + 6., scene.width - 2. * TABLE_INSET - 8., TABLE_FOOT - TABLE_TOP - 6., Theme::bg_sunken(), window);
    for x in [TABLE_INSET + 14., scene.width - TABLE_INSET - 20.] { rect(x, TABLE_FOOT, 6., FLOOR - TABLE_FOOT, Theme::line_strong(), window) }
    rect(0., FLOOR, scene.width, 1., Theme::line(), window);
    // Each line's tail, down to its figure.
    for bubble in &frame.bubbles {
        for (step, w) in [(0., 8.), (2., 5.), (4., 2.)] { rect(bubble.x - w / 2., bubble.bottom + step, w, 2., Theme::line_strong(), window) }
    }
}

/// The stage of one frame: the picture, and the words over it (names on the table, the lines over the figures).
fn drawn(scene: &Rc<Scene>, frame: Frame, nested: Vec<AnyElement>) -> AnyElement {
    let places = places(scene);
    let spacing = spacing(scene);
    let (s, f) = (scene.clone(), frame.clone());
    let picture = canvas(|_, _, _| (), move |bounds, _, window, _| paint(bounds, &s, &f, window)).absolute().top_0().left_0().size_full();
    let card = |x: f32, words: SharedString, lit: bool| div().absolute().top(px(TABLE_TOP + 9.)).left(px(x - spacing / 2. + 3.)).w(px(spacing - 6.)).flex().justify_center()
        .child(div().max_w_full().truncate().px(px(5.)).rounded(px(4.)).text_size(text_px(11.)).text_color(if lit { Theme::accent() } else { Theme::text_secondary() }).child(words));
    let mut names = vec![card(places[0], crate::i18n::t("主持人").into(), false)];
    // A figure that has not walked in yet has no name on the table.
    for (n, figure) in scene.figures.iter().enumerate() {
        let seated = frame.sprites.iter().any(|sprite| sprite.id == figure.id && (sprite.x - places[n + 1]).abs() < 1.);
        if seated { names.push(card(places[n + 1], figure.name.clone(), figure.doing == Doing::Speaking)) }
    }
    let bubbles = frame.bubbles.iter().map(|bubble| line_over(scene.width, bubble.x, bubble.bottom, bubble.width, bubble.text.clone()).into_any_element());
    let typing = frame.typing.iter().map(|(x, dots)| {
        let left = (x - 17.).clamp(4., scene.width - 38.);
        div().absolute().left(px(left)).bottom(px(STAGE_H - (FIGURE_TOP - 3. * CELL - 6.))).w(px(34.)).h(px(18.)).flex().items_center().justify_center().rounded(px(9.)).border_1().border_color(Theme::line_strong()).bg(Theme::bg_body())
            .text_size(text_px(12.)).line_height(px(12.)).text_color(Theme::text_secondary()).child("·".repeat(*dots)).into_any_element()
    });
    div().relative().flex_none().w(px(scene.width)).h(px(STAGE_H)).overflow_hidden()
        .child(picture)
        .children(names)
        .children(typing)
        .children(bubbles)
        .children(nested)
        .into_any_element()
}

/// A line over a figure whose middle is `x`, its foot `bottom` down the stage.
fn line_over(width: f32, x: f32, bottom: f32, wide: f32, text: SharedString) -> Div {
    let left = (x - wide / 2.).clamp(6., (width - wide - 6.).max(6.));
    div().absolute().left(px(left)).bottom(px(STAGE_H - bottom)).w(px(wide)).flex().justify_center()
        .child(div().max_w_full().px(px(8.)).py(px(4.)).rounded(px(8.)).border_1().border_color(Theme::line_strong()).bg(Theme::bg_body())
            .text_size(text_px(11.5)).line_height(text_px(16.)).text_color(Theme::text()).line_clamp(3).child(text))
}

/// The lines said lately, each over its speaker for `SAID_MS` and then gone (a beat that is drawn once): what each
/// guest last said in the round under way, and the person's words at the foot.
fn lately(scene: &Rc<Scene>) -> Vec<AnyElement> {
    let places = places(scene);
    let head = FIGURE_TOP - 3. * CELL - 6.;
    let mut lines = vec![];
    for (n, figure) in scene.figures.iter().enumerate() {
        let Some((key, gist)) = figure.gist.clone().filter(|_| figure.doing == Doing::Sitting) else { continue };
        let (x, width, wide) = (places[n + 1], scene.width, bubble_width(scene, false));
        lines.push(Beats::new(format!("rt-said-{}-{key}", scene.id), 2, move |beat| if beat == 0 { line_over(width, x, head, wide, gist.clone()).into_any_element() } else { div().into_any_element() }).every(SAID_MS).once().into_any_element());
    }
    if let Some((key, words)) = scene.said.clone() {
        let width = scene.width;
        lines.push(Beats::new(format!("rt-you-{}-{key}", scene.id), 2, move |beat| {
            if beat > 0 { return div().into_any_element() }
            div().absolute().right(px(10.)).bottom(px(6.)).max_w(px((width - 20.).min(300.))).flex().items_center().gap(px(5.)).px(px(8.)).py(px(4.)).rounded(px(8.)).bg(Theme::accent_soft())
                .text_size(text_px(11.5)).line_height(text_px(16.)).text_color(Theme::accent())
                .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(crate::i18n::t("你：")))
                .child(div().min_w_0().line_clamp(2).child(words.clone()))
                .into_any_element()
        }).every(SAID_MS).once().into_any_element());
    }
    lines
}

/// The table at rest, in beats: drawn when its picture changes.
fn idle(scene: Rc<Scene>) -> AnyElement {
    let (drawing, comparing) = (scene.clone(), scene.clone());
    Beats::new(format!("rt-idle-{}", scene.id), IDLE_BEATS, move |beat| drawn(&drawing, frame(&drawing, None, beat), lately(&drawing)))
        .every(IDLE_MS)
        .resting(move |one, other| frame(&comparing, None, one) == frame(&comparing, None, other))
        .into_any_element()
}

/// The stage: the guests walking in while some do, the table at rest after.
pub(crate) fn stage(scene: Scene) -> AnyElement {
    let scene = Rc::new(scene);
    if !theme::work_animation() {
        let still = frame(&scene, None, 0);
        return drawn(&scene, still, vec![]);
    }
    if scene.entering >= scene.figures.len() { return idle(scene) }
    let total = entrance_beats(&scene);
    let id = format!("rt-enter-{}-{}-{}", scene.id, scene.entering, scene.figures.len());
    Beats::new(id, total, move |beat| if beat + 1 >= total { idle(scene.clone()) } else { drawn(&scene, frame(&scene, Some(beat), beat), vec![]) })
        .every(ENTER_MS)
        .once()
        .into_any_element()
}

/// How long the entrance of `scene` lasts.
pub(crate) fn entrance_length(scene: &Scene) -> std::time::Duration {
    std::time::Duration::from_millis(entrance_beats(scene) as u64 * ENTER_MS)
}

#[cfg(test)]
mod tests {
    use super::{entrance_beats, frame, places, timeline, Doing, Figure, Host, Scene, FIGURE_TOP, IDLE_BEATS};
    use gpui::SharedString;

    fn scene(figures: usize, entering: usize) -> Scene {
        let figures = (0..figures).map(|n| Figure { id: n + 1, name: SharedString::from(format!("派{n}")), look: n + 1, doing: Doing::Sitting, moved: false, intro: "我来了".into(), gist: None }).collect();
        Scene { id: "T1".into(), width: 600., seats: 4, host: Host::Resting, host_line: None, figures, entering, said: None, done: false }
    }

    #[test]
    fn guests_walk_in_one_after_another_and_end_at_their_places() {
        let scene = scene(3, 0);
        let times = timeline(&scene);
        assert!(times.windows(2).all(|pair| pair[1].0 > pair[0].1), "the next starts once the last has come: {times:?}");
        // Before the first starts walking, only the host is on the stage; at the end, all are in their places.
        assert_eq!(frame(&scene, Some(0), 0).sprites.len(), 2);
        let last = frame(&scene, Some(entrance_beats(&scene) - 1), 0);
        let places = places(&scene);
        assert!(last.sprites.iter().skip(1).zip(&places[1..]).all(|(sprite, place)| sprite.x == *place && sprite.y == FIGURE_TOP));
        // The host calls each in by name while it walks, and is quiet while it says its line.
        let (_, arrive) = times[0];
        let calling = frame(&scene, Some(1), 0);
        assert!(calling.bubbles.len() == 1 && calling.bubbles[0].text.contains("派0"), "{:?}", calling.bubbles.iter().map(|b| b.text.clone()).collect::<Vec<_>>());
        let saying = frame(&scene, Some(arrive + 3), 0);
        assert!(saying.bubbles.len() == 1 && saying.bubbles[0].text == "我来了");
        let second = frame(&scene, Some(times[1].0 + 1), 0);
        assert!(second.bubbles.iter().any(|b| b.text.contains("派1")));
        // Once all are in, it says what the table is doing.
        let seated = super::Scene { entering: 4, host_line: Some("该你了".into()), ..scene_at_rest() };
        assert_eq!(frame(&seated, None, 0).bubbles.iter().map(|b| b.text.to_string()).collect::<Vec<_>>(), vec!["该你了"]);
        // Those seated before need no entrance.
        assert_eq!(timeline(&super::Scene { entering: 3, ..scene }).len(), 0);
    }

    #[test]
    fn a_speaker_has_dots_over_it_and_the_others_look_at_it() {
        let mut scene = scene(3, 3);
        scene.figures[1].doing = Doing::Speaking;
        let frame = frame(&scene, None, 0);
        assert_eq!(frame.typing.len(), 1);
        assert_eq!((frame.sprites[1].gaze, frame.sprites[3].gaze), (crate::mascot::Gaze::Right, crate::mascot::Gaze::Left));
        // At rest the picture changes only when somebody blinks.
        let still = scene_at_rest();
        let changes = (0..IDLE_BEATS).filter(|beat| super::frame(&still, None, *beat) != super::frame(&still, None, (beat + 1) % IDLE_BEATS)).count();
        assert!(changes <= 2 * (still.figures.len() + 1), "{changes}");
    }

    fn scene_at_rest() -> Scene {
        scene(4, 4)
    }
}
