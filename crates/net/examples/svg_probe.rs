//! How well does a model draw a picture anew as an SVG (`vectorize`, the tool `picture_to_svg`)? One picture is given to
//! each of the models named, all at once, and every round's likeness is printed with how long the whole took. What each
//! drew is written beside the others, as an SVG and as a PNG of it, to be looked at: the likeness is a measure, not an eye.
//! `--held a.svg,b.svg` in place of `--models` asks no model: it prints how alike these are to the picture.
//! `--picture` may be an SVG: it is made pixels first, and what the models drew can be held against how it was drawn.
//!
//!     cargo run -p wisp_net --example svg_probe -- --picture a.png --models kimi/k3,deepseek/deepseek-v4-pro
//!         [--base http://127.0.0.1:3425/v1] [--key …] [--rounds 6] [--wish …] [--out folder] [--protocol openai|anthropic|responses] [--effort low]

use wisp_core::ai::{Profile, Protocol};
use wisp_core::vectorize::{Job, ROUNDS};
use wisp_net::vectorize;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let (Some(picture), Some(models)) = (value("--picture"), value("--models").or(value("--held"))) else {
        eprintln!("usage: svg_probe --picture <file> --models <a,b> [--base <url>] [--key …] [--rounds 6] [--wish …] [--out folder] [--protocol openai|anthropic|responses] [--effort low]");
        std::process::exit(2);
    };
    // A picture whose drawing is known: an SVG is made pixels first, and only those are shown to the models.
    let bytes = if picture.ends_with(".svg") { vectorize::shown(picture.as_ref()) } else { std::fs::read(&picture).map_err(|error| error.to_string()) }.unwrap_or_else(|error| {
        eprintln!("{picture}: {error}");
        std::process::exit(2);
    });
    // Drawings already there, held against the picture and no model asked: two builds of the loop compared by one measure.
    if let Some(files) = value("--held") {
        let of = image::load_from_memory(&bytes).expect("a picture").to_rgb8();
        for file in files.split(',') {
            let likeness = std::fs::read_to_string(file).map_err(|error| error.to_string()).and_then(|svg| vectorize::draw(&svg, of.width(), of.height())).map(|drawn| wisp_core::vectorize::compare(&of, &drawn).likeness);
            println!("{file} · {likeness:?}");
        }
        return;
    }
    let protocol = match value("--protocol").as_deref() {
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        _ => Protocol::OpenAI,
    };
    let (rounds, wish) = (value("--rounds").and_then(|n| n.parse().ok()).unwrap_or(ROUNDS), value("--wish").unwrap_or_default());
    let out = std::path::PathBuf::from(value("--out").unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out).ok();
    std::thread::scope(|scope| {
        for model in models.split(',').map(str::trim).filter(|model| !model.is_empty()) {
            let profile = Profile { protocol, base_url: value("--base").unwrap_or_else(|| "http://127.0.0.1:3425/v1".into()), api_key: value("--key").unwrap_or_else(|| "x".into()), model: model.into(), effort: value("--effort").unwrap_or_default(), ..Default::default() };
            let (bytes, wish, out) = (&bytes, &wish, &out);
            scope.spawn(move || {
                let started = std::time::Instant::now();
                let made = vectorize::trace_with(&profile, &Job { picture: bytes, rounds, wish }, &|| false, &mut |round| {
                    println!("{model} · round {} · {} · {} · {:.0} s", round.number, round.likeness.map_or("no drawing".into(), |likeness| format!("{likeness:.1}")), if round.kept { "kept" } else { "not kept" }, started.elapsed().as_secs_f32());
                });
                match made {
                    Ok(made) => {
                        let file = out.join(format!("{}.svg", model.replace('/', "-")));
                        println!("=== {model} · {:.1} · {} rounds · ended {:?} · {} bytes · {} <text> · {:.0} s", made.likeness, made.rounds.len(), made.ended, made.svg.len(), made.svg.matches("<text").count(), started.elapsed().as_secs_f32());
                        let written = std::fs::write(&file, &made.svg).map_err(|error| error.to_string()).and_then(|()| vectorize::shown(&made.svg)).and_then(|png| std::fs::write(file.with_extension("png"), png).map_err(|error| error.to_string()));
                        if let Err(error) = written { println!("!!! {model}: {error}") }
                    }
                    Err(error) => println!("!!! {model}: {error} · {:.0} s", started.elapsed().as_secs_f32()),
                }
            });
        }
    });
}
