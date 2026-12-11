//! The stage over 圆桌's column (`roundtable.rs`): a table, the host at its left end and the guests behind it, drawn
//! as the pixel researcher is (`mascot.rs`), each guest in a colour and a hat of its own.
//!
//! When the guests are asked, they walk in from the right one after another, hop once at their seat and say what
//! they said they would say coming in (`Guest::intro`), each line over its head while the next one walks in
//! (`entrance`). Then the table lives in beats (`idle`): whoever is still thinking up its speech bobs with three dots
//! over its head and the others turn to look at it; a guest that moved from what it held wears a mark; the host
//! searches, writes, or waits for the person with a foot tapping. What the person said shows at the stage's foot.
//!
//! The speeches of a round are written side by side, but the stage has them said one after another as they come
//! (`Turn`, kept in time by `roundtable.rs`): the speaker stands up and its one line is typed out over it; one it
//! answers is named over the line, startles and looks at it, the others too; one that changed its mind has a bulb
//! light up. A guest whose speech came and whose turn has not has its hand up. The guest the person chose to read
//! (`Scene::spot`) stands in a light. A speech that objects to a guest at the table, or presses one, is shouted first
//! (`shout`): the speaker jumps up with a hand raised, a spiked burst in its colour bursts over the stage with the
//! word in it, the stage shakes and the one it is aimed at startles; then the line is typed as any other.
//!
//! Every picture is a function of its beat (`frame`), so a beat that draws what the last one drew is not drawn
//! (`Beats::resting`): a table where nobody speaks is drawn when somebody blinks. Under the setting that turns
//! 工作动画 off the stage is one still picture.

use crate::mascot::{self, Beats, Gaze};
use crate::theme::{self, text_px, Theme};
use gpui::*;
use std::rc::Rc;
use wisp_core::roundtable::Retort;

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
/// How long the person's words stay at the stage's foot.
const SAID_MS: u64 = 9000;
/// Beats of a turn: getting up, then a character typed a beat, then the line held to be read.
const TALK_MS: u64 = 90;
const HOLD: usize = 18;
/// How long the one answered shakes, and how long its mark stays after the line is typed.
const STARTLE: usize = 8;
/// Beats of a shout before its line, and of them those the stage shakes in.
const SHOUT: usize = 12;
const SHAKE: usize = 5;
/// A shout's burst: its middle down the stage, its widest and its height, and how far each of its spikes reaches,
/// the valleys between them at `VALLEY`.
const BURST_Y: f32 = 46.;
const BURST_W: f32 = 190.;
const BURST_H: f32 = 64.;
const REACH: [f32; 16] = [1.0, 0.86, 0.95, 0.82, 1.0, 0.9, 0.84, 0.97, 0.88, 1.0, 0.83, 0.93, 0.86, 0.99, 0.85, 0.92];
const VALLEY: f32 = 0.7;
/// How big the burst is in its first beats: it bursts out, past its size, and settles.
const GROW: [f32; 3] = [0.55, 1.12, 1.0];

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
    /// Its speech came and waits for its turn.
    pub queued: bool,
}

/// A speech said at the table: who says it, its line, and whom it answers and how.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Turn {
    /// The beats of the turn are kept under it.
    pub key: SharedString,
    pub speaker: usize,
    /// The guest it answers first, by id, and how.
    pub to: Option<usize>,
    pub retort: Retort,
    pub gist: SharedString,
    /// It changed its mind.
    pub shifts: bool,
    /// What it shouts at `to` before its line, when its caller says (狼人杀's 查杀！); else as `retort` has it.
    pub cry: Option<&'static str>,
    /// The word over its line before the name of `to`, when its caller says (点名); else `retort`'s.
    pub tag: Option<&'static str>,
}

/// What a speech shouts before its line: an objection or a pressing question, aimed at a guest at the table, or the
/// cry its caller gave it.
pub(crate) fn shout(turn: &Turn) -> Option<String> {
    turn.to?;
    if let Some(cry) = turn.cry { return Some(crate::i18n::t(cry).to_string()) }
    match turn.retort {
        Retort::Object => Some(crate::i18n::t("异议！").to_string()),
        Retort::Press => Some(crate::i18n::t("且慢！").to_string()),
        _ => None,
    }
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
    /// The speech being said.
    pub turn: Option<Turn>,
    /// The guest the person is reading, in a light.
    pub spot: Option<usize>,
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
    /// Its hand up; startled by being answered; a bulb lit over it.
    hand: bool,
    startled: bool,
    bulb: bool,
}

/// A line over a figure in one beat.
#[derive(Clone, Debug, PartialEq)]
struct Bubble {
    x: f32,
    /// How far up its foot is.
    bottom: f32,
    width: f32,
    text: SharedString,
    /// Whom the line answers, in its colour, and how (a key of `i18n`).
    to: Option<(SharedString, Hsla)>,
    tag: &'static str,
}

/// A shout in one beat: over whom, in its colour, its word, and how big it is.
#[derive(Clone, Debug, PartialEq)]
struct Burst {
    x: f32,
    colour: Hsla,
    words: SharedString,
    grow: f32,
}

/// One beat of the stage: the figures, the lines over them, the dots of those speaking, a shout, and how far the
/// stage is shaken aside.
#[derive(Clone, Debug, PartialEq)]
struct Frame {
    sprites: Vec<Sprite>,
    bubbles: Vec<Bubble>,
    /// Over a speaker: how many dots, and where.
    typing: Vec<(f32, usize)>,
    burst: Option<Burst>,
    shake: f32,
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
    let mut frame = Frame { sprites: vec![], bubbles: vec![], typing: vec![], burst: None, shake: 0. };
    // The turn under way, once all have walked in: its speaker's and its answered one's places at the table.
    let turn = scene.turn.as_ref().filter(|_| entering.is_none()).and_then(|turn| {
        let speaker = scene.figures.iter().position(|figure| figure.id == turn.speaker)?;
        Some((turn, speaker, turn.to.and_then(|to| scene.figures.iter().position(|figure| figure.id == to)).filter(|to| *to != speaker)))
    });
    // A shout comes before the line: its beats first, and the turn's own after them.
    let lead = turn.filter(|(turn, ..)| shout(turn).is_some()).map_or(0, |_| SHOUT);
    let shouting = turn.is_some() && beat < lead;
    let spoken = beat.saturating_sub(lead);
    if shouting && let Some((turn, speaker, _)) = turn {
        frame.burst = Some(Burst { x: places[speaker + 1], colour: colour(scene.figures[speaker].look, false), words: shout(turn).unwrap_or_default().into(), grow: GROW[beat.min(GROW.len() - 1)] });
        if (1..=SHAKE).contains(&beat) { frame.shake = if beat.is_multiple_of(2) { CELL } else { -CELL } }
    }
    // The host, at the head of the table.
    let host_gaze = match scene.host {
        _ if turn.is_some() => if beat % IDLE_BEATS == 30 { Gaze::Shut } else { Gaze::Right },
        Host::Searching => [Gaze::Left, Gaze::Up, Gaze::Right, Gaze::Up][(beat / 4) % 4],
        Host::Writing => if beat % 16 == 15 { Gaze::Shut } else { Gaze::Down },
        Host::Glad => Gaze::Glad,
        _ if beat % IDLE_BEATS == 30 => Gaze::Shut,
        _ => Gaze::Out,
    };
    let tapping = scene.host == Host::Waiting && matches!(beat % 8, 2 | 4);
    frame.sprites.push(Sprite { id: 0, x: places[0], y: FIGURE_TOP, gaze: host_gaze, feet: [true, !tapping], squat: false, look: 0, grey: false, mark: false, hand: false, startled: false, bulb: false });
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
    // While a guest has the floor the host listens.
    let host_line = match calling { Some(call) => call, None if turn.is_some() => None, None => scene.host_line.clone() };
    if let Some(line) = host_line { frame.bubbles.push(Bubble { x: places[0], bottom: FIGURE_TOP - 6., width: bubble_width(scene, scene.figures.is_empty()), text: line, to: None, tag: "" }) }
    // Who walks in at this beat of the entrance, for those seated to look at.
    let walker = entering.and_then(|beat| times.iter().position(|(start, arrive)| beat >= *start && beat < *arrive + JUMP.len()).map(|n| n + scene.entering));
    for (n, figure) in scene.figures.iter().enumerate() {
        let seat = places[n + 1];
        let mut sprite = Sprite { id: figure.id, x: seat, y: FIGURE_TOP, gaze: Gaze::Out, feet: [true, true], squat: false, look: figure.look, grey: figure.doing == Doing::Failed, mark: figure.moved, hand: false, startled: false, bulb: false };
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
                if beat >= arrive + 2 && beat < next && !figure.intro.is_empty() { frame.bubbles.push(Bubble { x: seat, bottom: head, width: bubble_width(scene, true), text: figure.intro.clone(), to: None, tag: "" }) }
            } else if let Some(walker) = walker {
                sprite.gaze = if places[walker + 1] > seat || walker >= n { Gaze::Right } else { Gaze::Left };
            }
            frame.sprites.push(sprite);
            continue;
        }
        if let Some((turn, speaker, to)) = turn && n == speaker {
            // Up on its feet, its line typed out a character a beat, looking at the one it answers.
            let chars = turn.gist.chars().count();
            let beat = spoken;
            let typed = beat.saturating_sub(JUMP.len()).min(chars);
            let toward = to.map(|to| if to < n { Gaze::Left } else { Gaze::Right });
            if shouting {
                // Shouting: down for a beat, then up high with a hand raised, at the one it is aimed at.
                sprite.squat = frame.burst.as_ref().is_some_and(|burst| burst.grow < 1.);
                if !sprite.squat { sprite.y -= 2. * CELL }
                sprite.gaze = toward.unwrap_or(Gaze::Out);
                sprite.hand = true;
            } else if beat < JUMP.len() {
                sprite.y -= JUMP[beat] * CELL;
                sprite.squat = beat == 0;
                sprite.gaze = Gaze::Glad;
            } else {
                let talking = typed < chars;
                sprite.y -= CELL + if talking && (beat / 2).is_multiple_of(2) { CELL } else { 0. };
                sprite.gaze = toward.unwrap_or(Gaze::Out);
                sprite.bulb = turn.shifts && !talking;
            }
            if typed > 0 {
                let to = to.map(|to| (scene.figures[to].name.clone(), colour(scene.figures[to].look, false)));
                frame.bubbles.push(Bubble { x: seat, bottom: head - CELL, width: bubble_width(scene, true), text: turn.gist.chars().take(typed).collect::<String>().into(), to, tag: turn.tag.unwrap_or(turn.retort.label()) });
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
                // At the one who has the floor; else at whoever is thinking, the nearest; with nobody, at the reader,
                // a blink now and then.
                let floor = turn.map(|(_, speaker, _)| places[speaker + 1]);
                let nearest = floor.as_ref().or_else(|| speakers.iter().min_by(|a, b| (**a - seat).abs().total_cmp(&(**b - seat).abs())));
                sprite.gaze = match nearest {
                    Some(at) if *at < seat => Gaze::Left,
                    Some(_) => Gaze::Right,
                    None if scene.done => Gaze::Glad,
                    None if beat == (n * 11 + 7) % IDLE_BEATS => Gaze::Shut,
                    None => Gaze::Out,
                };
                sprite.hand = figure.queued;
            }
        }
        // The one answered startles when its name is said, or when it is shouted at, and looks at who said it.
        if let Some((said, speaker, Some(to))) = turn && n == to && (shouting || spoken >= JUMP.len()) {
            sprite.gaze = if speaker < n { Gaze::Left } else { Gaze::Right };
            if shouting {
                sprite.startled = beat >= 1;
                if (1..=SHAKE + 2).contains(&beat) { sprite.x += if beat.is_multiple_of(2) { CELL } else { -CELL } }
            } else {
                let at = spoken - JUMP.len();
                if at < STARTLE { sprite.x += if at.is_multiple_of(2) { CELL } else { -CELL } }
                sprite.startled = at < said.gist.chars().count() + STARTLE;
            }
        }
        frame.sprites.push(sprite);
    }
    frame
}

/// How many beats a turn has: its shout, getting up, its line typed, the line held, and the last, where the table is
/// at rest.
fn turn_beats(turn: &Turn) -> usize {
    let chars = turn.gist.chars().count();
    let lead = if shout(turn).is_some() { SHOUT } else { 0 };
    lead + JUMP.len() + chars + HOLD + chars / 2 + 1
}

/// How long a turn takes: until its last beat, the table at rest, begins. The window is drawn again then, so the
/// next turn begins in the same frame.
pub(crate) fn turn_length(turn: &Turn) -> std::time::Duration {
    std::time::Duration::from_millis((turn_beats(turn) - 1) as u64 * TALK_MS)
}

/// Each guest's place at the table: its id, its middle and how wide its share is, for the person to choose one.
pub(crate) fn seats(scene: &Scene) -> Vec<(usize, f32, f32)> {
    let (places, spacing) = (places(scene), spacing(scene));
    scene.figures.iter().enumerate().map(|(n, figure)| (figure.id, places[n + 1], spacing)).collect()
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
/// A hand up, beside the head; the mark of one startled; a bulb lit.
const HAND: [&str; 5] = ["aa", "aa", "aa", ".a", ".a"];
const STARTLED: [&str; 5] = ["###.#", "..#.#", ".##.#", ".....", ".#..#"];
const BULB: [&str; 7] = ["y.....y", "..yyy..", ".yyyyy.", ".yyyyy.", "..yyy..", "..###..", "..###.."];
/// The lamp the light comes from.
const LAMP: [&str; 3] = ["..##..", ".####.", "######"];

fn paint(bounds: Bounds<Pixels>, scene: &Scene, frame: &Frame, window: &mut Window) {
    let at = |x: f32, y: f32| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
    let rect = |x: f32, y: f32, w: f32, h: f32, colour: Hsla, window: &mut Window| window.paint_quad(fill(Bounds::new(at(x, y), size(px(w), px(h))), colour));
    let cell = mascot::whole_cell(CELL, window.scale_factor(), false);
    let (face_w, _) = mascot::FACE_CELLS;
    // The chairs set for guests not yet come.
    if scene.figures.is_empty() {
        for x in places(scene).iter().skip(1) { rect(x - 13., TABLE_TOP - 14., 26., 14., Theme::line(), window) }
    }
    // The light the guest being read stands in: from a lamp at the top of the stage down to it, wider as it goes,
    // a warm light that lets what is behind it through.
    if let Some((_, x, wide)) = scene.spot.and_then(|spot| seats(scene).into_iter().find(|(id, ..)| *id == spot)) {
        const BANDS: usize = 18;
        let top = 3. * cell;
        let band = (TABLE_TOP - top) / BANDS as f32;
        let light = if theme::dark() { Theme::text().opacity(0.07) } else { Theme::warning().opacity(0.12) };
        let widest = (wide - 8.).clamp(30., 72.);
        for k in 0..BANDS {
            let w = 12. + (widest - 12.) * k as f32 / (BANDS - 1) as f32;
            rect(x - w / 2., top + band * k as f32, w, band, light, window);
        }
        mascot::paint_grid(at(x - 3. * cell, 0.), cell, &LAMP, |glyph| (glyph == b'#').then(Theme::text_secondary), window);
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
        let right = left + face_w as f32 * cell + 2.;
        if sprite.bulb {
            mascot::paint_grid(at(right, face_top - 6. * cell), cell, &BULB, |glyph| match glyph { b'y' => Some(Theme::warning()), b'#' => Some(Theme::text_secondary()), _ => None }, window);
        } else if sprite.startled {
            mascot::paint_grid(at(right, face_top - 4. * cell), cell, &STARTLED, |glyph| (glyph == b'#').then(Theme::warning), window);
        } else if sprite.mark {
            mascot::paint_grid(at(right, face_top - 4. * cell), cell, &MOVED, |glyph| (glyph == b'y').then(Theme::warning), window);
        }
        if sprite.hand { mascot::paint_grid(at(left - 2. * cell - 2., face_top - 2. * cell), cell, &HAND, |glyph| (glyph == b'a').then_some(body), window) }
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
    if let Some(burst) = &frame.burst { paint_burst(bounds, scene.width, burst, cell, window) }
}

/// Where a shout's burst is on the stage, in its beat: its left and top, its width and height.
fn burst_place(width: f32, burst: &Burst) -> (f32, f32, f32, f32) {
    let (w, h) = ((width - 24.).min(BURST_W) * burst.grow, BURST_H * burst.grow);
    ((burst.x - w / 2.).clamp(8., (width - w - 8.).max(8.)), BURST_Y - h / 2., w, h)
}

/// Whether the cell at `col`, `row` of a burst `cols` by `rows` is inside it, the burst drawn `shrink` cells in from
/// its edge: inside the outline of spikes that reach out to `REACH` of the burst's half-width and fall to `VALLEY`.
fn in_burst(col: i32, row: i32, cols: i32, rows: i32, shrink: f32) -> bool {
    let (a, b) = (cols as f32 / 2. - shrink, rows as f32 / 2. - shrink);
    if a <= 0. || b <= 0. { return false }
    let (dx, dy) = ((col as f32 + 0.5 - cols as f32 / 2.) / a, (row as f32 + 0.5 - rows as f32 / 2.) / b);
    let turns = (dy.atan2(dx) / std::f32::consts::TAU + 1.) * REACH.len() as f32;
    let (k, part) = (turns.floor() as usize % REACH.len(), turns.fract());
    let reach = if part < 0.5 { VALLEY + (REACH[k] - VALLEY) * (1. - 2. * part) } else { VALLEY + (REACH[(k + 1) % REACH.len()] - VALLEY) * (2. * part - 1.) };
    (dx * dx + dy * dy).sqrt() <= reach
}

/// A shout's burst in cells: its outline in ink, filled with the speaker's colour, and the stage lit in that colour
/// for the beat it bursts in. Each row is painted as its runs of cells.
fn paint_burst(bounds: Bounds<Pixels>, width: f32, burst: &Burst, cell: f32, window: &mut Window) {
    let (left, top, w, h) = burst_place(width, burst);
    if burst.grow > 1. { window.paint_quad(fill(Bounds::new(bounds.origin, size(px(width), px(STAGE_H))), burst.colour.opacity(0.10))) }
    let (cols, rows) = ((w / cell).round() as i32, (h / cell).round() as i32);
    for (shrink, colour) in [(0., Theme::text()), (1.6, burst.colour)] {
        for row in 0..rows {
            let mut from: Option<i32> = None;
            for col in 0..=cols {
                match (col < cols && in_burst(col, row, cols, rows, shrink), from) {
                    (true, None) => from = Some(col),
                    (false, Some(start)) => {
                        let at = point(bounds.origin.x + px(left + start as f32 * cell), bounds.origin.y + px(top + row as f32 * cell));
                        window.paint_quad(fill(Bounds::new(at, size(px((col - start) as f32 * cell), px(cell))), colour));
                        from = None;
                    }
                    _ => {}
                }
            }
        }
    }
}

/// The stage of one frame: the picture, and the words over it (names on the table, the lines over the figures).
fn drawn(scene: &Rc<Scene>, frame: Frame, nested: Vec<AnyElement>) -> AnyElement {
    let places = places(scene);
    let spacing = spacing(scene);
    let (s, f) = (scene.clone(), frame.clone());
    let picture = canvas(|_, _, _| (), move |bounds, _, window, _| paint(bounds, &s, &f, window)).absolute().top_0().left(px(frame.shake)).size_full();
    let card = |x: f32, words: SharedString, lit: bool| div().absolute().top(px(TABLE_TOP + 9.)).left(px(x - spacing / 2. + 3.)).w(px(spacing - 6.)).flex().justify_center()
        .child(div().max_w_full().truncate().px(px(5.)).rounded(px(4.)).text_size(text_px(11.)).text_color(if lit { Theme::accent() } else { Theme::text_secondary() }).child(words));
    let mut names = vec![card(places[0], crate::i18n::t("主持人").into(), false)];
    // A figure that has not walked in yet has no name on the table.
    for (n, figure) in scene.figures.iter().enumerate() {
        let seated = frame.sprites.iter().any(|sprite| sprite.id == figure.id && (sprite.x - places[n + 1]).abs() < STEP / 2.);
        let lit = figure.doing == Doing::Speaking || scene.spot == Some(figure.id) || scene.turn.as_ref().is_some_and(|turn| turn.speaker == figure.id);
        if seated { names.push(card(places[n + 1], figure.name.clone(), lit)) }
    }
    let bubbles = frame.bubbles.iter().map(|bubble| line_over(scene.width, bubble.x, bubble.bottom, bubble.width, bubble.text.clone(), bubble.to.clone(), bubble.tag).into_any_element());
    // A shout's word, in the middle of its burst.
    let shouted = frame.burst.as_ref().map(|burst| {
        let (left, top, w, h) = burst_place(scene.width, burst);
        div().absolute().left(px(left)).top(px(top)).w(px(w)).h(px(h)).flex().items_center().justify_center()
            .text_size(px(22. * burst.grow)).font_weight(FontWeight::EXTRA_BOLD).text_color(Theme::on_accent()).child(burst.words.clone())
    });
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
        .children(shouted)
        .children(nested)
        .into_any_element()
}

/// A line over a figure whose middle is `x`, its foot `bottom` down the stage; whom it answers over it, and how.
#[allow(clippy::too_many_arguments)]
fn line_over(width: f32, x: f32, bottom: f32, wide: f32, text: SharedString, to: Option<(SharedString, Hsla)>, tag: &'static str) -> Div {
    let left = (x - wide / 2.).clamp(6., (width - wide - 6.).max(6.));
    let to = to.map(|(name, colour)| div().truncate().text_size(text_px(10.5)).line_height(text_px(14.)).font_weight(FontWeight::MEDIUM).text_color(colour).child(tf!("{}「{}」", "{} “{}”", crate::i18n::t(tag), name)));
    div().absolute().left(px(left)).bottom(px(STAGE_H - bottom)).w(px(wide)).flex().justify_center()
        .child(div().max_w_full().flex().flex_col().px(px(8.)).py(px(4.)).rounded(px(8.)).border_1().border_color(Theme::line_strong()).bg(Theme::bg_body())
            .children(to)
            .child(div().text_size(text_px(11.5)).line_height(text_px(16.)).text_color(Theme::text()).line_clamp(3).child(text)))
}

/// The person's words at the foot, for `SAID_MS` and then gone (a beat that is drawn once).
fn lately(scene: &Rc<Scene>) -> Vec<AnyElement> {
    let mut lines = vec![];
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
    if scene.entering >= scene.figures.len() {
        let Some(turn) = scene.turn.clone() else { return idle(scene) };
        // A turn, played once; its last beat is the table at rest.
        let total = turn_beats(&turn);
        let rest = Rc::new(Scene { turn: None, ..(*scene).clone() });
        let comparing = scene.clone();
        return Beats::new(format!("rt-turn-{}-{}", scene.id, turn.key), total, move |beat| if beat + 1 >= total { idle(rest.clone()) } else { drawn(&scene, frame(&scene, None, beat), lately(&scene)) })
            .every(TALK_MS)
            .once()
            .resting(move |one, other| one + 1 < total && other + 1 < total && frame(&comparing, None, one) == frame(&comparing, None, other))
            .into_any_element();
    }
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
    use super::{entrance_beats, frame, in_burst, places, timeline, turn_beats, Doing, Figure, Host, Scene, Turn, CELL, FIGURE_TOP, IDLE_BEATS, JUMP, SHOUT};
    use crate::mascot::Gaze;
    use gpui::SharedString;
    use wisp_core::roundtable::Retort;

    fn scene(figures: usize, entering: usize) -> Scene {
        let figures = (0..figures).map(|n| Figure { id: n + 1, name: SharedString::from(format!("派{n}")), look: n + 1, doing: Doing::Sitting, moved: false, intro: "我来了".into(), queued: false }).collect();
        Scene { id: "T1".into(), width: 600., seats: 4, host: Host::Resting, host_line: None, figures, entering, said: None, done: false, turn: None, spot: None }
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

    #[test]
    fn a_turn_has_its_line_typed_over_its_speaker_and_the_one_it_answers_startle() {
        let mut scene = scene_at_rest();
        scene.host_line = Some("第二轮".into());
        scene.figures[3].queued = true;
        scene.turn = Some(Turn { key: "2-2".into(), speaker: 2, to: Some(4), retort: Retort::Answer, gist: "对照组呢".into(), shifts: true, cry: None, tag: None });
        let turn = scene.turn.clone().unwrap();
        let at = |beat: usize| frame(&scene, None, beat);
        // Getting up: no line yet, and the host keeps quiet while a guest has the floor.
        assert!(at(1).bubbles.is_empty());
        // Typed a character a beat, naming the one it answers.
        let typing = at(JUMP.len() + 2);
        assert_eq!(typing.bubbles.len(), 1);
        assert_eq!((typing.bubbles[0].text.as_ref(), typing.bubbles[0].to.as_ref().map(|(name, _)| name.as_ref())), ("对照", Some("派3")));
        let (speaker, answered, other) = (typing.sprites[2], typing.sprites[4], typing.sprites[1]);
        assert!(speaker.y < FIGURE_TOP && speaker.gaze == Gaze::Right);
        assert!(answered.startled && answered.gaze == Gaze::Left && other.gaze == Gaze::Right);
        assert!(answered.hand, "its speech waits for its turn");
        // Said, the bulb of one that changed its mind lights; the startle is over by the end.
        let said = at(turn_beats(&turn) - 2);
        assert_eq!(said.bubbles[0].text.as_ref(), "对照组呢");
        assert!(said.sprites[2].bulb && !said.sprites[4].startled && said.sprites[2].y == FIGURE_TOP - CELL);
    }

    #[test]
    fn an_objection_is_shouted_before_its_line_and_shakes_the_stage() {
        let mut scene = scene_at_rest();
        let mut turn = Turn { key: "2-1".into(), speaker: 1, to: Some(3), retort: Retort::Object, gist: "数据不够".into(), shifts: false, cry: None, tag: None };
        scene.turn = Some(turn.clone());
        let at = |beat: usize| frame(&scene, None, beat);
        // The burst comes first, small, then past its size; the stage shakes and the one aimed at startles; no line yet.
        let (first, second) = (at(0), at(1));
        assert!(first.burst.as_ref().is_some_and(|burst| burst.grow < 1. && burst.words == "异议！") && first.bubbles.is_empty());
        assert!(second.burst.as_ref().is_some_and(|burst| burst.grow > 1.) && second.shake != 0.);
        assert!(second.sprites[1].hand && second.sprites[1].y < FIGURE_TOP && second.sprites[3].startled);
        assert!(at(SHOUT - 1).shake == 0. && at(SHOUT - 1).burst.is_some());
        // Then the turn as any other, typed after its hop, named as an objection.
        let typing = at(SHOUT + JUMP.len() + 2);
        assert!(typing.burst.is_none());
        assert_eq!((typing.bubbles[0].text.as_ref(), typing.bubbles[0].tag), ("数据", "反驳"));
        let shouted = turn_beats(&turn);
        // An answer, or an objection to nobody at the table, is not shouted.
        turn.retort = Retort::Answer;
        assert_eq!(shouted, turn_beats(&turn) + SHOUT);
        turn.retort = Retort::Object;
        turn.to = None;
        assert!(super::shout(&turn).is_none());
        // A cry of the caller's own is shouted whatever the retort, and only at someone; its word goes over the line.
        turn.to = Some(3);
        turn.retort = Retort::Answer;
        (turn.cry, turn.tag) = (Some("查杀！"), Some("查杀"));
        scene.turn = Some(turn.clone());
        assert!(frame(&scene, None, 0).burst.as_ref().is_some_and(|burst| burst.words == "查杀！"));
        assert_eq!(frame(&scene, None, SHOUT + JUMP.len() + 2).bubbles[0].tag, "查杀");
        // The burst is spiked: its middle is in it, its corners are not, and its edge comes in and out round it.
        assert!(in_burst(30, 10, 60, 20, 0.) && !in_burst(0, 0, 60, 20, 0.) && !in_burst(59, 19, 60, 20, 0.));
        let edge: Vec<bool> = (0..60).map(|col| in_burst(col, 1, 60, 20, 0.)).collect();
        assert!(edge.windows(2).filter(|pair| pair[0] != pair[1]).count() >= 4, "the top row crosses spikes: {edge:?}");
    }

    fn scene_at_rest() -> Scene {
        scene(4, 4)
    }
}
