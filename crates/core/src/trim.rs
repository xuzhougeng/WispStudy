//! 裁白边: what of a PDF's pages is shown when their empty margins are cut away. The ink of every page is found on a
//! small picture of it, and the pages are cut alike, so that they keep one width. Nothing printed is ever cut off: a
//! page with something further out keeps that much more. The one exception is the line a publisher sets sideways in the
//! margin of every page ("Downloaded from … on …"), which is no part of the paper and would keep the margin there.
//! The file is not changed (`src/pdf.rs` draws by the boxes).

/// How much of the margin is left round the ink, in points.
const LEFT: f32 = 10.;
/// What is darker than this in any colour is ink: the paper's white and the noise of its picture are not.
const PAPER: u8 = 238;
/// A publisher's line in the margin: no wider than this, this far from everything else (a page number may stand close to it), and
/// at least this long, in points.
const STAMP: (f32, f32, f32) = (14., 3., 120.);
/// How much of its length has ink: words set sideways one after another. The numbers of a manuscript's lines, as narrow
/// and in the same place, stand apart from one another and are kept.
const DENSE: f32 = 0.8;

/// Where the ink of a page stands, as shares of its width and height: all of it but what may be a publisher's line at
/// either edge, and those.
#[derive(Clone, Debug, PartialEq)]
pub struct Ink {
    pub body: [f32; 4],
    pub stamps: Vec<[f32; 4]>,
}

impl Ink {
    /// All of a page, for one that could not be looked at.
    pub fn whole() -> Ink {
        Ink { body: [0., 0., 1., 1.], stamps: vec![] }
    }
}

/// The ink of a page's picture (four bytes a pixel, rows from the top) drawn at `scale` pixels to the point. None for an
/// empty page.
pub fn ink(width: u32, height: u32, pixels: &[u8], scale: f32) -> Option<Ink> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || pixels.len() < w * h * 4 { return None }
    let pixels = pixels.as_chunks::<4>().0;
    let inked = |x: usize, y: usize| pixels[y * w + x][..3].iter().any(|c| *c < PAPER);
    let columns: Vec<bool> = (0..w).map(|x| (0..h).any(|y| inked(x, y))).collect();
    // The rows with ink between two columns: the first, the one after the last, and how many.
    let rows = |x0: usize, x1: usize| {
        let rows: Vec<usize> = (0..h).filter(|y| (x0..x1).any(|x| inked(x, *y))).collect();
        Some((*rows.first()?, *rows.last()? + 1, rows.len()))
    };
    let (mut x0, mut x1) = (columns.iter().position(|c| *c)?, columns.iter().rposition(|c| *c)? + 1);
    let share = |x0: usize, y0: usize, x1: usize, y1: usize| [x0 as f32 / w as f32, y0 as f32 / h as f32, x1 as f32 / w as f32, y1 as f32 / h as f32];
    let (wide, apart, long) = ((STAMP.0 * scale).ceil() as usize, (STAMP.1 * scale).ceil() as usize, STAMP.2 * scale);
    let is_stamp = |a: usize, b: usize| rows(a, b).filter(|(y0, y1, count)| (y1 - y0) as f32 >= long && *count as f32 >= (y1 - y0) as f32 * DENSE).map(|(y0, y1, _)| share(a, y0, b, y1));
    // The first ink from an edge up to a gap wide enough, with where the ink goes on after it.
    let strip = |columns: &mut dyn Iterator<Item = bool>| {
        let (mut end, mut gap) = (0, 0);
        for (at, on) in columns.enumerate() {
            if on && gap >= apart { return Some((end, at)) }
            (end, gap) = if on { (at + 1, 0) } else { (end, gap + 1) };
            if end > wide { return None }
        }
        None
    };
    let mut stamps = vec![];
    if let Some((end, next)) = strip(&mut columns[x0..x1].iter().copied()) && let Some(stamp) = is_stamp(x0, x0 + end) {
        stamps.push(stamp);
        x0 += next;
    }
    if let Some((end, next)) = strip(&mut columns[x0..x1].iter().rev().copied()) && let Some(stamp) = is_stamp(x1 - end, x1) {
        stamps.push(stamp);
        x1 -= next;
    }
    let (y0, y1, _) = rows(x0, x1)?;
    Some(Ink { body: share(x0, y0, x1, y1), stamps })
}

/// The box shown of each page, in its own points: `pages` are their sizes and their ink (`ink`). Pages of one size are cut
/// alike, by where the ink of nine in ten of them ends; one with ink outside that is shown as far as its own goes.
pub fn boxes(pages: &[((f32, f32), Option<Ink>)]) -> Vec<[f32; 4]> {
    let kind = |(w, h): (f32, f32)| (w.round() as i32, h.round() as i32);
    let points = |(w, h): (f32, f32), [x0, y0, x1, y1]: [f32; 4]| [(x0 * w - LEFT).max(0.), (y0 * h - LEFT).max(0.), (x1 * w + LEFT).min(w), (y1 * h + LEFT).min(h)];
    // A line in the margin is a publisher's when most pages have it in the same place; on a page or two it is the paper's.
    let same = |a: &[f32; 4], b: &[f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
    let repeated = |stamp: &[f32; 4]| {
        let with = pages.iter().filter(|(_, ink)| ink.as_ref().is_some_and(|ink| ink.stamps.iter().any(|other| same(stamp, other)))).count();
        with >= 3 && with * 10 >= pages.len() * 6
    };
    let inked: Vec<Option<[f32; 4]>> = pages.iter().map(|(size, ink)| ink.as_ref().map(|ink| {
        let (gone, kept): (Vec<&[f32; 4]>, Vec<&[f32; 4]>) = ink.stamps.iter().partition(|stamp| repeated(stamp));
        let mut shown = points(*size, kept.into_iter().fold(ink.body, |body, stamp| around(body, *stamp)));
        // A line let go of is out of sight whole, not cut in half by the edge.
        for stamp in gone {
            if stamp[2] <= ink.body[0] { shown[0] = shown[0].max(stamp[2] * size.0 + 1.) }
            if stamp[0] >= ink.body[2] { shown[2] = shown[2].min(stamp[0] * size.0 - 1.) }
        }
        shown
    })).collect();
    let mut shared: std::collections::HashMap<(i32, i32), [f32; 4]> = std::collections::HashMap::new();
    for (size, _) in pages {
        if shared.contains_key(&kind(*size)) { continue }
        let alike: Vec<[f32; 4]> = pages.iter().zip(&inked).filter(|((other, _), _)| kind(*other) == kind(*size)).filter_map(|(_, ink)| *ink).collect();
        let edge = |at: usize, low: bool| {
            let mut edges: Vec<f32> = alike.iter().map(|ink| ink[at]).collect();
            edges.sort_by(f32::total_cmp);
            let out = edges.len() / 10;
            edges.get(if low { out } else { edges.len().saturating_sub(1 + out) }).copied()
        };
        let whole = [0., 0., size.0, size.1];
        shared.insert(kind(*size), match (edge(0, true), edge(1, true), edge(2, false), edge(3, false)) { (Some(x0), Some(y0), Some(x1), Some(y1)) if x1 > x0 && y1 > y0 => [x0, y0, x1, y1], _ => whole });
    }
    pages.iter().zip(inked).map(|((size, _), ink)| {
        let shared = shared[&kind(*size)];
        ink.map_or(shared, |ink| around(shared, ink))
    }).collect()
}

/// The box that holds both.
pub fn around(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of 600 by 800 points at half a pixel to the point, with these boxes of it (in pixels) black.
    fn page(black: &[[usize; 4]]) -> Vec<u8> {
        let mut pixels = vec![255u8; 300 * 400 * 4];
        for [x0, y0, x1, y1] in black { for y in *y0..*y1 { for x in *x0..*x1 { pixels[(y * 300 + x) * 4 + 1] = 30 } } }
        pixels
    }

    #[test]
    fn the_ink_of_a_page_is_found() {
        let of = |black: &[[usize; 4]]| ink(300, 400, &page(black), 0.5);
        assert_eq!(of(&[]), None);
        // The noise of a scan's white is no ink.
        let mut pixels = page(&[[30, 40, 270, 360]]);
        pixels[0] = 245;
        let body = [0.1, 0.1, 0.9, 0.9];
        assert_eq!(ink(300, 400, &pixels, 0.5), Some(Ink { body, stamps: vec![] }));
        // A line set sideways in the margin is told apart; the numbers of the lines are not one, nor is a short word.
        assert_eq!(of(&[[30, 40, 270, 360], [3, 100, 7, 300]]), Some(Ink { body, stamps: vec![[0.01, 0.25, 7. / 300., 0.75]] }));
        assert_eq!(of(&[[30, 40, 270, 360], [293, 100, 297, 300]]).unwrap().body, body);
        let numbers: Vec<[usize; 4]> = (0..30).map(|n| [10, 50 + n * 10, 16, 54 + n * 10]).chain([[30, 40, 270, 360]]).collect();
        assert_eq!(of(&numbers).unwrap().body[0], 10. / 300.);
        assert_eq!(of(&[[30, 40, 270, 360], [3, 100, 7, 130]]).unwrap().body[0], 0.01);
        assert_eq!((ink(0, 0, &[], 1.), ink(10, 20, &pixels[..8], 1.)), (None, None));
    }

    #[test]
    fn pages_are_cut_alike_and_nothing_printed_is_lost() {
        let size = (600., 800.);
        let inked = |body| Some(Ink { body, stamps: vec![] });
        let mut pages = vec![(size, inked([0.1, 0.1, 0.9, 0.9])); 19];
        // One wide table, an empty page, and a page of another size.
        pages[3].1 = inked([0.05, 0.1, 1., 0.9]);
        pages.push((size, None));
        pages.push(((800., 600.), inked([0.25, 0.25, 0.75, 0.75])));
        let boxes = boxes(&pages);
        let near = |a: [f32; 4], b: [f32; 4]| assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01), "{a:?} {b:?}");
        let shared = [50., 70., 550., 730.];
        near(boxes[0], shared);
        near(boxes[19], shared);
        near(boxes[3], [20., 70., 600., 730.]);
        near(boxes[20], [190., 140., 610., 460.]);
        // Nothing known of any page: all of it is shown.
        assert_eq!(super::boxes(&[(size, None)]), vec![[0., 0., 600., 800.]]);
        // The same line in the margin of every page is let go of; that of one page is the paper's (a preprint's number).
        let stamped = Some(Ink { body: [0.1, 0.1, 0.9, 0.9], stamps: vec![[0.01, 0.25, 0.02, 0.75]] });
        near(super::boxes(&vec![(size, stamped.clone()); 5])[0], shared);
        // Close to the text it is still out of sight whole.
        let close = Some(Ink { body: [0.1, 0.1, 0.9, 0.9], stamps: vec![[0.07, 0.25, 0.09, 0.75], [0.91, 0.25, 0.93, 0.75]] });
        near(super::boxes(&vec![(size, close); 5])[0], [55., 70., 545., 730.]);
        let mut one = vec![(size, inked([0.1, 0.1, 0.9, 0.9])); 11];
        one[0].1 = stamped;
        near(super::boxes(&one)[0], [0., 70., 550., 730.]);
        near(super::boxes(&one)[1], shared);
    }
}
