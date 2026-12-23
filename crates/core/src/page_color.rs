//! 页面颜色: what a PDF's pages are read in: 原色 (as printed), 护眼 (a warm paper) or 夜间 (light print on a dark
//! ground), the same three as on the phones. Only what is looked at is coloured: a figure cut out of a page, a file
//! written and a page sent to a model are made from the page as it is.
//!
//! 夜间 is not the page inverted. The lightness of a colour is turned round and its hue kept, so a red word stays red
//! and a yellow box a dark yellow; and a figure (or a photograph no caption takes) keeps its own colours, dimmed a
//! little: a photograph is no negative, and the colours of a plot are those its legend and the text speak of. One that
//! is black print on white all the same (a formula set as a picture, a scheme of lines, a page scanned) is turned
//! round with the words (`is_print`).

use crate::pdftext::{Drawing, Ink};

/// What the pages are drawn in, once what was chosen is settled against the window's colours (`PageColor::of`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageColor {
    #[default]
    Plain,
    Sepia,
    Night,
}

/// What may be chosen (`Settings::pdf_color`) and what it is called, in the order it is offered.
pub const CHOICES: [(&str, &str); 4] = [("", "原色"), ("sepia", "护眼"), ("dark", "夜间"), ("auto", "跟随外观")];

impl PageColor {
    /// What a choice comes to in a window that is `dark` or not: 跟随外观 is 夜间 in a dark one, 原色 in a light one.
    /// A word of a later version is 原色.
    pub fn of(choice: &str, dark: bool) -> PageColor {
        match choice {
            "sepia" => PageColor::Sepia,
            "dark" => PageColor::Night,
            "auto" if dark => PageColor::Night,
            _ => PageColor::Plain,
        }
    }

    /// What it is called, as in `CHOICES`.
    pub fn name(self) -> &'static str {
        match self { PageColor::Plain => "原色", PageColor::Sepia => "护眼", PageColor::Night => "夜间" }
    }
}

/// White and black as the page's colour draws them (RGB).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inks {
    pub ground: [u8; 3],
    pub ink: [u8; 3],
}

/// How much of its light a figure keeps on a dark page, of 256.
const DIMMED: u32 = 222;

/// Colour a page (or a part of one) drawn on white, its pixels BGRA and `width` to the row, in place. `kept` are the
/// boxes of what keeps its own colours at night (`kept`), in pixels of it: left, top, right, bottom.
pub fn tint(pixels: &mut [u8], width: u32, color: PageColor, inks: Inks, kept: &[[u32; 4]]) {
    if color == PageColor::Plain || width == 0 { return }
    // What a channel comes to between the ink and the ground.
    let ramp = |at: usize| -> [u8; 256] {
        let (ink, ground) = (inks.ink[at] as i32, inks.ground[at] as i32);
        std::array::from_fn(|v| ((ink * (255 - v as i32) + ground * v as i32 + 127) / 255) as u8)
    };
    let (red, green, blue) = (ramp(0), ramp(1), ramp(2));
    if color == PageColor::Sepia {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            *pixel = [blue[pixel[0] as usize], green[pixel[1] as usize], red[pixel[2] as usize], pixel[3]];
        }
        return;
    }
    // White, which most of a page is.
    let ground = [blue[255], green[255], red[255]];
    let dim = |v: u8| ((v as u32 * DIMMED) >> 8) as u8;
    for (y, row) in pixels.chunks_exact_mut(width as usize * 4).enumerate() {
        let spans: Vec<(usize, usize)> = kept.iter().filter(|[_, y0, _, y1]| (*y0 as usize..*y1 as usize).contains(&y)).map(|[x0, _, x1, _]| (*x0 as usize, *x1 as usize)).collect();
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let [b, g, r, a] = *pixel;
            if spans.iter().any(|(from, to)| (*from..*to).contains(&x)) {
                *pixel = [dim(b), dim(g), dim(r), a];
            } else if [b, g, r] == [255; 3] {
                *pixel = [ground[0], ground[1], ground[2], a];
            } else {
                // `turned` has white as 0: the ramps run from the ground there to the ink.
                let [r, g, b] = turned(r, g, b);
                *pixel = [blue[255 - b as usize], green[255 - g as usize], red[255 - r as usize], a];
            }
        }
    }
}

/// Of the figures and pictures of a page (`rects`, in its points), those that keep their colours at night: all but the
/// ones that are print on white (`is_print`). Told by the page drawn upright at `scale` pixels to the point, once, so
/// that the page, a part of it and its small picture agree. Each is given with its edges moved out to where nothing is
/// printed (`cleared`).
pub fn kept(pixels: &[u8], width: u32, scale: f32, rects: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let (width, height) = (width as usize, pixels.len() / 4 / (width as usize).max(1));
    let at = |v: f32, most: usize| ((v * scale).round().max(0.) as usize).min(most);
    rects.iter().filter_map(|[x0, y0, x1, y1]| {
        let rect = [at(*x0, width), at(*y0, height), at(*x1, width), at(*y1, height)];
        if rect[0] >= rect[2] || rect[1] >= rect[3] || is_print(pixels, width, rect) { return None }
        Some(cleared(pixels, width, height, scale, rect).map(|v| v as f32 / scale))
    }).collect()
}

/// How far, in points, an edge goes out to find a line with nothing on it, and how much further it goes for room.
const REACH: f32 = 9.;
const ROOM: f32 = 3.;

/// A box with its edges on blank paper: a figure's box often ends in the middle of a panel's letter or an axis's last
/// word, half of which would then be turned round. An edge with print all the way out stays where it is.
fn cleared(pixels: &[u8], width: usize, height: usize, scale: f32, mut rect: [usize; 4]) -> [usize; 4] {
    let blank = |x: usize, y: usize| pixels.get((y * width + x) * 4..).and_then(|rest| rest.first_chunk::<4>()).is_some_and(|[b, g, r, _]| *b.min(g).min(r) >= 244);
    let (reach, room) = ((REACH * scale) as usize, (ROOM * scale) as usize);
    // Left, top, right, bottom; the sides last see the box as the ones before left it.
    for side in 0..4 {
        let [x0, y0, x1, y1] = rect;
        // The line `out` pixels outside this edge, if the page has one there.
        let line = |out: usize| -> Option<bool> {
            let at = match side { 0 => x0.checked_sub(out + 1)?, 1 => y0.checked_sub(out + 1)?, 2 => Some(x1 + out).filter(|x| *x < width)?, _ => Some(y1 + out).filter(|y| *y < height)? };
            Some(if side % 2 == 0 { (y0..y1).all(|y| blank(at, y)) } else { (x0..x1).all(|x| blank(x, at)) })
        };
        let Some(clear) = (0..reach).map_while(|out| line(out).map(|clear| (out, clear))).find(|(_, clear)| *clear).map(|(out, _)| out) else { continue };
        let out = clear + (clear..clear + room).take_while(|out| line(*out) == Some(true)).count();
        if side < 2 { rect[side] -= out } else { rect[side] += out }
    }
    rect
}

/// The pictures (not drawings) a page of this size lays down, as boxes in its points: what keeps its colours at night
/// before the file has been read for its figures, and beside them. One too small to be a figure (a mark, a character set
/// as a picture) goes with the words, and so does one that is the page itself (a scan).
pub fn pictures(drawings: &[Drawing], page: (f32, f32)) -> Vec<[f32; 4]> {
    let whole = page.0 * page.1 * WHOLE;
    drawings.iter().filter(|drawing| drawing.ink == Ink::Picture && !drawing.pale).map(|drawing| drawing.rect).filter(|[x0, y0, x1, y1]| x1 - x0 >= SMALL && y1 - y0 >= SMALL && (x1 - x0) * (y1 - y0) < whole).collect()
}

const SMALL: f32 = 24.;
/// The part of a page a picture covers that is the page.
const WHOLE: f32 = 0.7;

/// A colour with its lightness turned round and its hue kept. Lightness is weighed so that a pure blue, which is dark
/// to the eye, comes out light enough to read on a dark ground and still blue.
fn turned(r: u8, g: u8, b: u8) -> [u8; 3] {
    if r == g && g == b { return [255 - r; 3] }
    let light = (77 * r as i32 + 128 * g as i32 + 51 * b as i32) >> 8;
    [r, g, b].map(|v| (255 + v as i32 - 2 * light).clamp(0, 255) as u8)
}

/// Whether a part of a page is black print on white: hardly any colour, and nearly all of it white or black with
/// little between (what is between, at the edges of letters, grows with small print).
fn is_print(pixels: &[u8], width: usize, [x0, y0, x1, y1]: [usize; 4]) -> bool {
    // Some forty thousand points of it tell.
    let step = (((x1 - x0) * (y1 - y0) / 40_000) as f32).sqrt().ceil().max(1.) as usize;
    let (mut all, mut white, mut between, mut coloured) = (0_u32, 0_u32, 0_u32, 0_u32);
    for y in (y0..y1).step_by(step) {
        for x in (x0..x1).step_by(step) {
            let Some(&[b, g, r, _]) = pixels.get((y * width + x) * 4..).and_then(|rest| rest.first_chunk::<4>()) else { continue };
            let (high, low) = (r.max(g).max(b), r.min(g).min(b));
            all += 1;
            if high - low > 28 { coloured += 1 }
            if low >= 240 { white += 1 } else if high > 90 { between += 1 }
        }
    }
    all > 0 && white * 100 >= all * 55 && coloured * 200 <= all && between * 100 <= all * 18
}

#[cfg(test)]
mod tests {
    use super::*;

    const NIGHT: Inks = Inks { ground: [30; 3], ink: [224; 3] };

    /// One pixel, given and taken as RGB.
    fn one(rgb: [u8; 3], color: PageColor, inks: Inks, kept: &[[u32; 4]]) -> [u8; 3] {
        let mut pixels = [rgb[2], rgb[1], rgb[0], 255];
        tint(&mut pixels, 1, color, inks, kept);
        assert_eq!(pixels[3], 255);
        [pixels[2], pixels[1], pixels[0]]
    }

    #[test]
    fn a_choice_is_settled_against_the_window() {
        assert_eq!((PageColor::of("", true), PageColor::of("sepia", true), PageColor::of("dark", false)), (PageColor::Plain, PageColor::Sepia, PageColor::Night));
        assert_eq!((PageColor::of("auto", true), PageColor::of("auto", false), PageColor::of("green", true)), (PageColor::Night, PageColor::Plain, PageColor::Plain));
    }

    #[test]
    fn white_is_the_ground_and_black_the_ink() {
        let sepia = Inks { ground: [0xF4, 0xEC, 0xD8], ink: [0; 3] };
        assert_eq!((one([255; 3], PageColor::Sepia, sepia, &[]), one([0; 3], PageColor::Sepia, sepia, &[])), (sepia.ground, sepia.ink));
        assert_eq!((one([255; 3], PageColor::Night, NIGHT, &[]), one([0; 3], PageColor::Night, NIGHT, &[])), (NIGHT.ground, NIGHT.ink));
        assert_eq!(one([12, 200, 90], PageColor::Plain, NIGHT, &[]), [12, 200, 90]);
    }

    #[test]
    fn at_night_a_colour_keeps_its_hue_and_a_figure_its_colours() {
        // A dark blue link comes out light, and still blue; a red word red; a pale yellow box dark.
        let [r, g, b] = one([0, 0, 200], PageColor::Night, NIGHT, &[]);
        assert!(b > r && b > g && b > 180, "{r} {g} {b}");
        let [r, g, b] = one([200, 0, 0], PageColor::Night, NIGHT, &[]);
        assert!(r > g + 40 && r > b + 40 && r > 180, "{r} {g} {b}");
        let [r, g, b] = one([255, 250, 205], PageColor::Night, NIGHT, &[]);
        assert!(r < 60 && r >= b, "{r} {g} {b}");
        // In a figure: as it is, a little darker.
        let [r, g, b] = one([200, 100, 0], PageColor::Night, NIGHT, &[[0, 0, 1, 1]]);
        assert!(r > 150 && (r as i32 - 2 * g as i32).abs() <= 2 && b == 0, "{r} {g} {b}");
    }

    #[test]
    fn print_set_as_a_picture_is_turned_round_with_the_words() {
        // A hundred by a hundred, white with a black bar; the same with a colour; a photograph's greys.
        let paint = |f: &dyn Fn(usize, usize) -> [u8; 3]| (0..100).flat_map(|y| (0..100).map(move |x| (x, y))).flat_map(|(x, y)| { let [r, g, b] = f(x, y); [b, g, r, 255] }).collect::<Vec<u8>>();
        let whole = [[0., 0., 50., 50.]];
        assert!(kept(&paint(&|x, _| if x % 10 == 0 { [0; 3] } else { [255; 3] }), 100, 2., &whole).is_empty());
        assert_eq!(kept(&paint(&|x, _| if x % 10 == 0 { [200, 30, 30] } else { [255; 3] }), 100, 2., &whole), whole);
        assert_eq!(kept(&paint(&|x, y| [(x + y) as u8; 3]), 100, 2., &whole), whole);
        // An edge through a letter goes out past it, and a little on; one with print all the way out stays.
        let lettered = paint(&|x, y| if (20..60).contains(&x) && (20..60).contains(&y) { [200, 30, 30] } else if (60..64).contains(&x) && (30..34).contains(&y) || y > 60 && x > 10 { [0; 3] } else { [255; 3] });
        assert_eq!(kept(&lettered, 100, 2., &[[10., 10., 31., 30.5]]), [[7., 7., 35., 30.5]]);
        // Nothing of the page: nothing to keep.
        assert!(kept(&paint(&|_, _| [90; 3]), 100, 2., &[[60., 0., 80., 50.]]).is_empty());
    }

    #[test]
    fn the_pictures_of_a_page_are_no_marks_and_no_scan() {
        let drawn = |rect, ink, pale| Drawing { rect, ink, pale, square: false };
        let page = (600., 800.);
        let photograph = [100., 100., 300., 250.];
        let drawings = [drawn(photograph, Ink::Picture, false), drawn([10., 10., 20., 20.], Ink::Picture, false), drawn([0., 0., 600., 800.], Ink::Picture, false), drawn(photograph, Ink::Fill, false), drawn(photograph, Ink::Picture, true)];
        assert_eq!(pictures(&drawings, page), vec![photograph]);
    }
}
