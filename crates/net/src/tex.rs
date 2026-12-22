//! Running the TeX on this computer (`wisp_core::texrun`): a manuscript's project is written into a folder of its own,
//! its programs are run there one after another, and what came of it is the PDF, the faults its log tells, or both.
//! The person may stop it at any moment, and what it started goes with it.

use crate::plugin::{probe, supervise};
use std::path::{Path, PathBuf};
use std::process::Command;
use wisp_core::latex::{MAIN, Project, REFERENCES};
use wisp_core::texrun::{Engine, Fault, Kind, Setup, candidates, faults, shown_version};

/// The TeX found on this computer, and what it says it is; or why there is none.
pub fn find(setup: &Setup) -> Result<(Engine, String), String> {
    let mut why = String::new();
    for engine in candidates(setup) {
        match probe(&word(&engine.program)) {
            Ok(said) => return Ok((engine.clone(), shown_version(&engine, &said))),
            Err(err) => why = err,
        }
    }
    Err(if setup.program.trim().is_empty() { "这台电脑上没有找到 TeX。".into() } else { why })
}

/// A program as a shell reads it.
fn word(program: &str) -> String {
    if program.chars().all(|c| c.is_ascii_alphanumeric() || "_-./\\:".contains(c)) && (cfg!(windows) || !program.contains('\\')) { program.to_string() } else if cfg!(windows) { format!("\"{program}\"") } else { format!("'{}'", program.replace('\'', "'\\''")) }
}

/// What a run came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Set {
    /// The PDF, when one came of it, with or without faults.
    pub pdf: Option<PathBuf>,
    pub faults: Vec<Fault>,
    /// What the programs printed last, for a failure the log has no words for.
    pub said: String,
}

/// Sets a project in `folder`, which is made and is the project's alone. `stop` is asked while it runs.
pub fn compile(engine: &Engine, project: &Project, folder: &Path, stop: &dyn Fn() -> bool) -> Result<Set, String> {
    let failed = |err: std::io::Error| format!("无法写入编译用的文件夹：{err}");
    std::fs::create_dir_all(folder.join("figures")).map_err(failed)?;
    let mut files: Vec<(&str, &[u8])> = vec![(MAIN, project.tex.as_bytes()), (REFERENCES, project.bib.as_bytes())];
    files.extend(project.pictures.iter().chain(&project.support).map(|(path, bytes)| (path.as_str(), bytes.as_slice())));
    for (name, bytes) in files {
        let path = folder.join(name);
        if let Some(under) = path.parent() { std::fs::create_dir_all(under).map_err(failed)? }
        // One that is there already is left: a picture is read again by its date.
        if std::fs::read(&path).is_ok_and(|there| there == bytes) { continue }
        std::fs::write(&path, bytes).map_err(failed)?;
    }
    let (pdf, log) = (folder.join("main.pdf"), folder.join("main.log"));
    for old in [&pdf, &log] { if old.exists() { std::fs::remove_file(old).map_err(|err| format!("上一次编译的文件正被别的程序占用：{err}"))? } }
    let mut said = String::new();
    for step in engine.steps(project.xelatex, !project.bib.is_empty()) {
        let mut command = Command::new(&step.program);
        command.args(&step.args).current_dir(folder).env("max_print_line", "2000").env("openout_any", "p");
        if let Some(beside) = engine.folder() {
            // The programs of a distribution call one another by name.
            let mut path = vec![beside.to_path_buf()];
            path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
            if let Ok(path) = std::env::join_paths(path) { command.env("PATH", path); }
        } else {
            // A name only a shell finds, with the PATH it sets up.
            command = crate::mcp::shell(&std::iter::once(word(&step.program)).chain(step.args.iter().cloned()).collect::<Vec<_>>().join(" "));
            command.current_dir(folder).env("max_print_line", "2000").env("openout_any", "p");
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        match supervise(command, &step.program, String::new(), step.seconds, stop) {
            Ok(text) => said = text,
            Err(_) if stop() => return Err("已停止。".into()),
            Err(why) => {
                said = why;
                // The faults are in the log; a run that made no page has nothing for the next to read.
                if step.fault && !(engine.kind == Kind::Distribution && pdf.is_file()) { break }
            }
        }
    }
    let log = std::fs::read(&log).map(|bytes| String::from_utf8_lossy(&bytes).to_string()).unwrap_or_default();
    let mut found = faults(&log);
    // Tectonic says on its own streams what stopped it before a log was begun.
    if !found.iter().any(|fault| !fault.warning) && !pdf.is_file() { found = faults(&said) }
    // The line of another file, a package's, is no line of the text's: what was read there does not stand on it.
    let written: Vec<&str> = project.tex.lines().collect();
    for fault in found.iter_mut().filter(|fault| !fault.near.is_empty()) {
        let near = fault.near.trim_start_matches("...");
        let end = near.char_indices().rev().nth(11).map_or(near, |(at, _)| &near[at..]);
        if !fault.line.and_then(|n| written.get(n.checked_sub(1)?)).is_some_and(|line| line.contains(end.trim())) { fault.line = None }
    }
    if found.iter().any(|fault| !fault.warning) {
        // What a faulty run left would be read by the next, and fail it as well.
        for left in ["main.aux", "main.bbl", "main.out"] { let _ = std::fs::remove_file(folder.join(left)); }
    }
    Ok(Set { pdf: pdf.is_file().then_some(pdf), faults: found, said })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A TeX of a few lines of shell, in a folder of its own.
    fn fake(body: &str) -> (Engine, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("wisp tex {}", wisp_core::model::new_id("T")));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("tectonic");
        std::fs::write(&program, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        (Engine::of(&program.display().to_string()), dir)
    }

    #[test]
    fn a_run_gives_the_pdf_and_the_faults() {
        let project = Project { tex: "x".into(), pictures: vec![("figures/a.png".into(), vec![1])], ..Default::default() };
        let (engine, dir) = fake("[ \"$1\" = --version ] && echo 'Tectonic 1' && exit 0\n[ -f figures/a.png ] || exit 9\necho \"LaTeX Warning: Reference \\`q' on page 1 undefined on input line 3.\" > main.log\ncp main.tex main.pdf");
        assert_eq!(find(&Setup { program: engine.program.clone() }).unwrap(), (engine.clone(), "Tectonic 1".into()));
        let set = compile(&engine, &project, &dir.join("run"), &|| false).unwrap();
        assert_eq!((set.pdf, set.faults.len(), set.faults[0].line), (Some(dir.join("run/main.pdf")), 1, Some(3)));
        // One that fails says where, and the PDF of the run before is not taken for its own.
        let (broken, other) = fake("echo 'error: main.tex:7: Undefined control sequence' >&2; exit 1");
        let set = compile(&broken, &project, &dir.join("run"), &|| false).unwrap();
        assert_eq!((set.pdf, set.faults.first().and_then(|fault| fault.line)), (None, Some(7)));
        assert_eq!(compile(&engine, &project, &dir.join("run"), &|| true), Err("已停止。".into()));
        assert!(find(&Setup { program: "/no/such/tectonic".into() }).is_err());
        for dir in [dir, other] { std::fs::remove_dir_all(dir).unwrap() }
    }

    /// Manuscripts in LaTeX set by the TeX of this computer: `cargo test -p wisp_net -- --ignored tex_sets`.
    #[test]
    #[ignore]
    fn tex_sets_a_manuscript_in_every_layout() {
        use wisp_core::{cite::Style, manuscript::Format, store::Store, typeset::LAYOUTS};
        let (engine, version) = find(&Setup::default()).unwrap();
        let dir = std::env::temp_dir().join(format!("wisp-tex-{}", wisp_core::model::new_id("T")));
        for language in ["en", "zh"] { for (_, layout, ..) in LAYOUTS {
            let mut store = Store::in_memory(&dir).unwrap();
            store.import_papers(wisp_core::import::parse_bibtex("@article{Zhang2024, title={Ethylene}, author={Zhang, Wei and Li, Na}, journal={Science}, year={2024}}")).unwrap();
            let made = store.create_piece("A title of *Oryza*", language).unwrap();
            store.set_manuscript_format(&made.id, Format::Tex).unwrap();
            store.set_manuscript_layout(&made.id, layout).unwrap();
            store.save_section_body(&made.sections[0].id, "\\section{Results}\\label{sec:r}\nRoots \\citep{Zhang2024} of \\citet{Zhang2024}, α ≥ 1, \\ce{H2O} in \\SI{5}{\\micro\\metre}; \\cref{eq:a}, Section~\\ref{sec:r}.\n\\begin{equation}\\label{eq:a}\na = β\n\\end{equation}\n\\begin{table}[H]\\centering\\caption{T}\\begin{tabular}{lc}\\toprule a & b \\\\ \\midrule \\multirow{2}{*}{x} & 1 \\\\ & 2 \\\\ \\bottomrule\\end{tabular}\\end{table}\n\\begin{theorem}It holds.\\end{theorem}\n\\begin{proof}Clear.\\end{proof}").unwrap();
            let project = store.manuscript_latex(&store.manuscript(&made.id).unwrap().unwrap(), &Style::Numeric).unwrap();
            let set = compile(&engine, &project, &dir.join(format!("{language}-{layout}")), &|| false).unwrap();
            println!("{version} {language} {layout}: {:?} {:?}", set.pdf, set.faults);
            assert!(set.pdf.is_some() && set.faults.is_empty(), "{language} {layout}\n{}\n{:?}\n{}", set.said, set.faults, project.tex);
        } }
    }

    /// A `.tex` file as the window takes one in, set again.
    fn set_again(engine: &Engine, file: &Path, folder: &Path) -> (Project, Set) {
        let mut store = wisp_core::store::Store::in_memory(&folder.join("library")).unwrap();
        let beside = file.parent().unwrap();
        let mut draft = wisp_core::manuscript::from_tex(&std::fs::read(file).unwrap(), "main.tex", beside);
        let pictures = wisp_core::manuscript::read_pictures(&draft, beside, &|bytes| crate::pages::print(bytes.to_vec()).ok());
        store.bring_pictures(&mut draft, pictures).unwrap();
        let made = store.import_manuscript(&draft, "latex", "main.tex", None).unwrap();
        println!("{}: {:?}", file.display(), made.sections.iter().map(|section| (section.level, section.name.as_str())).collect::<Vec<_>>());
        let project = store.manuscript_latex(&made, &wisp_core::cite::Style::Numeric).unwrap();
        let set = compile(engine, &project, &folder.join("set"), &|| false).unwrap();
        println!("  {:?} {:?}", set.pdf, set.faults);
        (project, set)
    }

    /// Documents in the classes of journals, taken in and set by the TeX of this computer, each by itself:
    /// `cargo test -p wisp_net -- --ignored tex_files`. `WISP_TEX_FILE=/path/to/main.tex` sets that one instead.
    #[test]
    #[ignore]
    fn tex_files_are_set_as_they_were() {
        let (engine, _) = find(&Setup::default()).unwrap();
        let dir = std::env::temp_dir().join(format!("wisp-tex-{}", wisp_core::model::new_id("T")));
        if let Some(file) = std::env::var_os("WISP_TEX_FILE") {
            let (project, set) = set_again(&engine, Path::new(&file), &dir);
            assert!(set.pdf.is_some() && set.faults.iter().all(|fault| fault.warning), "{}\n{:?}", set.said, set.faults);
            return println!("{} pictures, {} left out", project.pictures.len(), project.left_out.len());
        }
        let text = "\\section{Introduction}\\label{sec:i}\nRoots \\cite{Zhang2024}, see Section~\\ref{sec:i}.\n\\begin{equation}\\label{eq:a}E=mc^2\\end{equation}\n\\section{Results}\nMore of Eq.~\\eqref{eq:a}.\n";
        let list = "\\bibliography{refs}\n";
        let whole = |class: &str, front: &str, text: &str, end: &str| format!("\\documentclass{class}\n\\begin{{document}}\n{front}\n{text}{end}\\end{{document}}\n");
        let cases = [
            ("plain", whole("{article}\n\\usepackage{amsmath}\n\\title{T}\\author{A}", "\\maketitle\n\\begin{abstract}Short.\\end{abstract}", text, &format!("\\bibliographystyle{{plain}}{list}"))),
            ("elsevier", whole("[preprint]{elsarticle}\n\\usepackage{amsmath}", "\\begin{frontmatter}\n\\title{T}\n\\author[a]{A}\n\\affiliation[a]{organization={X}}\n\\begin{abstract}\nShort.\n\\end{abstract}\n\\begin{keyword}rice\\end{keyword}\n\\end{frontmatter}", text, &format!("\\bibliographystyle{{elsarticle-num}}{list}"))),
            ("revtex", whole("[aps,prl,reprint]{revtex4-2}\n\\usepackage{amsmath}", "\\title{T}\n\\author{A}\n\\affiliation{X}\n\\begin{abstract}\nShort.\n\\end{abstract}\n\\maketitle", text, list)),
            ("ieee", whole("[journal]{IEEEtran}\n\\usepackage{amsmath,cite}\n\\title{T}\\author{A}", "\\maketitle\n\\begin{abstract}\nShort.\n\\end{abstract}\n\\begin{IEEEkeywords}rice\\end{IEEEkeywords}", text, &format!("\\bibliographystyle{{IEEEtran}}{list}"))),
            ("chinese", whole("{ctexart}\n\\title{水稻}\\author{张}", "\\maketitle\n\\begin{abstract}\n摘要。\n\\end{abstract}", "\\section{引言}\n根向下\n生长 \\cite{Zhang2024}。\n", &format!("\\bibliographystyle{{unsrt}}{list}"))),
            ("algorithm", whole("{article}\n\\usepackage[ruled]{algorithm2e}\n\\usepackage[authoryear]{natbib}\n\\usepackage{styles/own}", "\\title{T}\\maketitle", "\\section{A}\n\\own{x} \\citet{Zhang2024}\n\\begin{algorithm}\n\\KwData{x}\n\\caption{C}\n\\end{algorithm}\n", &format!("\\bibliographystyle{{plainnat}}{list}"))),
        ];
        let failed: Vec<String> = std::thread::scope(|scope| {
            let runs: Vec<_> = cases.iter().map(|(name, tex)| {
                let (engine, folder) = (&engine, dir.join(name));
                scope.spawn(move || {
                    std::fs::create_dir_all(folder.join("styles")).unwrap();
                    std::fs::write(folder.join("styles/own.sty"), "\\ProvidesPackage{styles/own}\\newcommand{\\own}[1]{#1}").unwrap();
                    std::fs::write(folder.join("refs.bib"), "@article{Zhang2024, title={Ethylene}, author={Zhang, Wei and Li, Na}, journal={Science}, year={2024}}").unwrap();
                    std::fs::write(folder.join("main.tex"), tex).unwrap();
                    let (project, set) = set_again(engine, &folder.join("main.tex"), &folder);
                    (set.pdf.is_none() || set.faults.iter().any(|fault| !fault.warning || fault.near.contains("undefined"))).then(|| format!("{name}\n{}\n{:?}\n{}", set.said, set.faults, project.tex))
                })
            }).collect();
            runs.into_iter().filter_map(|run| run.join().unwrap()).collect()
        });
        assert!(failed.is_empty(), "{}", failed.join("\n====\n"));
    }
}
