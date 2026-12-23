//! See what 页面颜色 makes of real pages: `cargo run -p wisp_net --release --example page_color_probe -- OUT FILE.pdf:3,5 …`
//! writes each page named (from 1; the first four when none is) as printed, in 护眼 and in 夜间, side by side, as
//! OUT/<file>-<page>.png. Nothing is sent anywhere. The colours are those of `Theme::page_inks`.

use wisp_core::figref;
use wisp_core::page_color::{self, Inks, PageColor, tint};

fn main() {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().expect("OUT FILE.pdf[:pages] …"));
    std::fs::create_dir_all(&out).unwrap();
    for named in args {
        let (file, pages) = match named.rsplit_once(".pdf:") { Some((file, pages)) => (format!("{file}.pdf"), pages.split(',').filter_map(|n| n.parse::<usize>().ok()).collect()), None => (named, vec![1, 2, 3, 4]) };
        let data = std::fs::read(&file).expect(&file);
        let read = figref::file_index(data.clone(), 400).unwrap_or_default();
        let mut laid: Vec<Vec<[f32; 4]>> = vec![];
        wisp_core::pdftext::pages_drawn(data.clone(), 400, &mut |_, _, drawings, size| laid.push(page_color::pictures(drawings, size)));
        let stem = std::path::Path::new(&file).file_stem().unwrap().to_string_lossy().to_string();
        let scale = 1.4;
        wisp_net::pages::draw(data, |page| pages.contains(&(page + 1)), pages.len(), |_, _| scale, &mut |page, drawn| {
            let mut plain = drawn.rgba.clone();
            for pixel in plain.as_chunks_mut::<4>().0 { pixel.swap(0, 2) }
            let found: Vec<[f32; 4]> = read.index.pictures(page).into_iter().chain(laid.get(page).cloned().unwrap_or_default()).collect();
            let kept: Vec<[u32; 4]> = page_color::kept(&plain, drawn.width, scale, &found).into_iter().map(|rect| rect.map(|at| (at * scale).round().max(0.) as u32)).collect();
            let mut sheet = image::RgbImage::new(drawn.width * 3 + 20, drawn.height);
            for (at, (color, inks)) in [(PageColor::Plain, Inks { ground: [255; 3], ink: [0; 3] }), (PageColor::Sepia, Inks { ground: [0xF4, 0xEC, 0xD8], ink: [0; 3] }), (PageColor::Night, Inks { ground: [0x1E; 3], ink: [0xE0; 3] })].into_iter().enumerate() {
                let mut pixels = plain.clone();
                let started = std::time::Instant::now();
                tint(&mut pixels, drawn.width, color, inks, &kept);
                if color == PageColor::Night { println!("{stem} p{} {} of {} kept, {} x {} in {:?}", page + 1, kept.len(), found.len(), drawn.width, drawn.height, started.elapsed()) }
                for y in 0..drawn.height { for x in 0..drawn.width {
                    let i = ((y * drawn.width + x) * 4) as usize;
                    sheet.put_pixel(at as u32 * (drawn.width + 10) + x, y, image::Rgb([pixels[i + 2], pixels[i + 1], pixels[i]]));
                } }
            }
            sheet.save(out.join(format!("{stem}-{}.png", page + 1))).map_err(|err| err.to_string())
        }).unwrap();
    }
}
