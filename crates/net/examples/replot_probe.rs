//! 对图 without a window (`wisp_core::audit::replot`, `wisp_net::replot`): a paper's figures held against its source
//! data by real models that run Python or R on this computer, as the column does it.
//!
//! `cargo run --release -p wisp_net --example replot_probe -- PAPER.pdf DATA.xlsx … --out DIR --base URL --key KEY
//! --models a,b [--figures "Fig. 1,Extended Data Fig. 3"] [--python PATH] [--rscript PATH] [--pairs]`
//!
//! It reads the PDF's figures and text, pairs the sheets of the table files with the figures by their names, and
//! prints each pair with the legend and the statistics paragraph found for it (`--pairs` stops there). Then every
//! model checks every pair (or those of `--figures`): what it found is printed (the checks that differ in full, the
//! others counted), with the runs, the time and the tokens; into `DIR/<model>/<figure>/` go the table files, the
//! pictures it drew, `answer.json` and `ran.json`. The plugin is written into `DIR/plugins`.

use std::path::PathBuf;
use std::time::Instant;
use wisp_core::ai::{Profile, Protocol};
use wisp_core::audit::pictures::Source;
use wisp_core::audit::replot::{self, Figure, Sheet, Verdict};
use wisp_net::{pictured, replot as run};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut files, mut out, mut base, mut key, mut models, mut figures, mut python, mut rscript, mut only_pairs) = (vec![], PathBuf::from("replot-out"), String::new(), String::new(), vec![], vec![], String::new(), String::new(), false);
    let mut at = 0;
    while at < args.len() {
        let flag = args[at].clone();
        let mut take = || {
            at += 1;
            args.get(at).cloned().unwrap_or_default()
        };
        match flag.as_str() {
            "--out" => out = PathBuf::from(take()),
            "--base" => base = take(),
            "--key" => key = take(),
            "--models" => models = take().split(',').map(|model| model.trim().to_string()).filter(|model| !model.is_empty()).collect(),
            "--figures" => figures = take().split(',').map(|label| replot::key(label.trim())).collect(),
            "--python" => python = take(),
            "--rscript" => rscript = take(),
            "--pairs" => only_pairs = true,
            file => files.push(PathBuf::from(file)),
        }
        at += 1;
    }
    let Some(pdf) = files.iter().find(|file| pictured::is_pdf(file)).cloned() else { return eprintln!("replot_probe PAPER.pdf DATA.xlsx … --out DIR --base URL --key KEY --models a,b") };
    let tables: Vec<PathBuf> = files.iter().filter(|file| **file != pdf).cloned().collect();
    let found_in = out.join("figures");
    let named = vec![(pdf.clone(), Source { name: pdf.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default(), from: pdf.display().to_string(), ..Default::default() })];
    let (_, found) = match pictured::find(&named, &found_in, "", &mut |_, _, _| {}) {
        Ok(found) => found,
        Err(error) => return eprintln!("!!! {error}"),
    };
    // Numbered as they were found: a record numbers them when it takes them in.
    let read: Vec<Figure> = found.iter().enumerate().map(|(at, (figure, _))| Figure { id: at + 1, label: figure.label.clone() }).collect();
    let pictures: Vec<(usize, PathBuf)> = found.iter().enumerate().map(|(at, (figure, _))| (at + 1, found_in.join(&figure.picture))).collect();
    let text = wisp_core::fulltext::file_pages(&pdf).map(|pages| pages.join("\n\n")).unwrap_or_default();
    let title = text.lines().map(str::trim).find(|line| line.len() > 20).unwrap_or("").to_string();
    let statistics = replot::statistics(&text);
    let mut sheets = vec![];
    let mut rows_of: Vec<((String, String), Vec<Vec<String>>)> = vec![];
    for file in &tables {
        let file_name = file.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        match wisp_core::audit::sheet::read_grids(file) {
            Ok(grids) => for grid in grids {
                sheets.push(Sheet { file: file.display().to_string(), file_name: file_name.clone(), sheet: grid.name.clone(), panels: String::new() });
                rows_of.push(((file_name.clone(), grid.name), grid.rows));
            },
            Err(error) => eprintln!("!!! {file_name}：{error}"),
        }
    }
    let (pairs, unpaired) = replot::pair(&read, sheets);
    println!("《{title}》：{} 张图，{} 对有数据\n统计段落：{}\n", read.len(), pairs.len(), statistics.chars().take(160).collect::<String>().replace('\n', " "));
    for pair in &pairs {
        let legend = replot::legend(&text, &pair.label);
        println!("{}  ← {}", pair.label, pair.sheets.iter().map(|sheet| format!("{}/{}", sheet.file_name, sheet.sheet)).collect::<Vec<_>>().join("，"));
        println!("    图注：{}", legend.as_deref().map_or("（没有找到）".to_string(), |legend| format!("{} 字：{}", legend.chars().count(), legend.chars().take(140).collect::<String>().replace('\n', " "))));
    }
    for sheet in &unpaired { println!("没配上：{} / {}", sheet.file_name, sheet.sheet) }
    if only_pairs || models.is_empty() { return }
    let runtime = wisp_core::plugin::Runtime { python, rscript, ..Default::default() };
    let plugins = out.join("plugins");
    let chosen: Vec<&replot::Pair> = pairs.iter().filter(|pair| figures.is_empty() || figures.contains(&replot::key(&pair.label))).collect();
    for model in &models {
        let profile = Profile { protocol: Protocol::OpenAI, base_url: base.clone(), api_key: key.clone(), model: model.clone(), proxy: "direct".into(), ..Default::default() };
        let (mut all, mut seconds, mut tokens) = ((0, 0, 0), 0.0, (0, 0));
        println!("\n######## {model}");
        for pair in &chosen {
            let Some((_, picture)) = pictures.iter().find(|(id, _)| *id == pair.figure) else { continue };
            let shown: Vec<(&Sheet, &[Vec<String>])> = pair.sheets.iter().filter_map(|sheet| rows_of.iter().find(|((file, name), _)| *file == sheet.file_name && *name == sheet.sheet).map(|(_, rows)| (sheet, rows.as_slice()))).collect();
            let prompt = replot::prompt(&title, pair, replot::legend(&text, &pair.label).as_deref(), &statistics, &shown, "中文");
            let mut names: Vec<(PathBuf, String)> = vec![];
            for sheet in &pair.sheets { if !names.iter().any(|(_, name)| *name == sheet.file_name) { names.push((PathBuf::from(&sheet.file), sheet.file_name.clone())) } }
            let work = out.join(model.replace('/', "_")).join(replot::key(&pair.label));
            let job = run::Job { profile: &profile, plugins: &plugins, runtime: &runtime, work: &work, picture, files: names, prompt };
            let started = Instant::now();
            println!("\n== {}", pair.label);
            let done = run::check(&job, &|| false, &mut |ran| println!("   · {} {} {} 行{}{}", ran.tool, ran.language, ran.code.lines().count(), if ran.failed { " 失败" } else { "" }, if ran.pictures.is_empty() { String::new() } else { format!(" 画了 {}", ran.pictures.join("、")) }));
            let took = started.elapsed().as_secs_f64();
            seconds += took;
            match done {
                Ok(mut done) => {
                    done.answer = done.answer.of(pair);
                    let (d, u, a) = done.answer.counts();
                    all = (all.0 + d, all.1 + u, all.2 + a);
                    tokens = (tokens.0 + done.used.0, tokens.1 + done.used.1);
                    println!("   {took:.0} 秒，{} 轮，{} 次运行，{}k/{}k tokens：不一致 {d}，看不清 {u}，一致 {a}", done.turns, done.ran.len(), done.used.0 / 1000, done.used.1 / 1000);
                    println!("   {}", done.answer.summary);
                    for panel in &done.answer.panels {
                        let counts = panel.checks.iter().fold((0, 0, 0), |(d, u, a), check| match check.verdict { Verdict::Differs => (d + 1, u, a), Verdict::Unclear => (d, u + 1, a), Verdict::Agrees => (d, u, a + 1) });
                        println!("   [{}] {} 重画 {}：✗{} ?{} ✓{}", panel.panel, panel.sheet, if panel.replot.is_empty() { "无" } else { &panel.replot }, counts.0, counts.1, counts.2);
                        for check in panel.checks.iter().filter(|check| check.verdict != Verdict::Agrees) {
                            println!("      {} {} · {}：论文「{}」 数据「{}」 {}", check.verdict.label(), check.about.label(), check.item, check.paper, check.data, check.note);
                        }
                    }
                    let _ = std::fs::write(work.join("answer.json"), serde_json::to_string_pretty(&done.answer).unwrap_or_default());
                    let _ = std::fs::write(work.join("ran.json"), serde_json::to_string_pretty(&done.ran).unwrap_or_default());
                }
                Err(error) => println!("   !!! {took:.0} 秒：{error}"),
            }
        }
        println!("\n{model} 合计：{seconds:.0} 秒，{}k/{}k tokens，不一致 {}，看不清 {}，一致 {}", tokens.0 / 1000, tokens.1 / 1000, all.0, all.1, all.2);
    }
}
