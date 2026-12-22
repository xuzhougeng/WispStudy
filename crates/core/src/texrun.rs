//! The TeX on the person's own computer: which program sets a manuscript written in LaTeX, how it is run, and what its
//! log says went wrong. The app brings none and downloads none: it is set up once, on its own page of the settings
//! (`Settings::tex`), by hand or by an assistant that runs commands on the computer, which is handed a prompt
//! (`prompt`). `wisp_net::tex` runs what is said here.
//!
//! Two kinds are known: a TeX distribution (TeX Live, MacTeX, TinyTeX, MiKTeX), whose `xelatex` and `pdflatex` stand in
//! one folder with `bibtex`, and Tectonic, one program that fetches the packages a document asks for.

use crate::latex;
use crate::plugin::home;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What the person set: the path of `xelatex` (or any program beside it) or of `tectonic`. Empty is what is found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Setup {
    pub program: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Distribution,
    Tectonic,
}

/// A TeX on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engine {
    pub kind: Kind,
    /// Its program: a path, or a name a shell finds.
    pub program: String,
}

impl Engine {
    /// The kind a program is of, by its name: one that is neither is asked as a distribution's.
    pub fn of(program: &str) -> Engine {
        let name = program.rsplit(['/', '\\']).next().unwrap_or(program).to_lowercase();
        Engine { kind: if name.starts_with("tectonic") { Kind::Tectonic } else { Kind::Distribution }, program: program.to_string() }
    }

    /// The program `name` of a distribution, beside the one that is known.
    fn beside(&self, name: &str) -> String {
        match self.program.rfind(['/', '\\']) {
            Some(at) => format!("{}{name}{}", &self.program[..at + 1], if self.program.to_lowercase().ends_with(".exe") { ".exe" } else { "" }),
            None => name.to_string(),
        }
    }

    /// The folder its programs stand in, which they look for one another on the PATH in.
    pub fn folder(&self) -> Option<&Path> {
        Path::new(&self.program).parent().filter(|folder| folder.is_absolute())
    }

    /// What is run for a document, in order, in its folder. No text can start a program: the shell is shut.
    pub fn steps(&self, xelatex: bool, bib: bool) -> Vec<Step> {
        let step = |program: String, args: &[&str], fault: bool, seconds: u64| Step { program, args: args.iter().map(|arg| arg.to_string()).collect(), fault, seconds };
        match self.kind {
            // The first run fetches the packages.
            Kind::Tectonic => vec![step(self.program.clone(), &["--untrusted", "--keep-logs", "--keep-intermediates", "-Z", "continue-on-errors", latex::MAIN], true, 900)],
            Kind::Distribution => {
                let set = || step(self.beside(if xelatex { "xelatex" } else { "pdflatex" }), &["-interaction=nonstopmode", "-file-line-error", "-no-shell-escape", latex::MAIN], true, 300);
                if bib { vec![set(), step(self.beside("bibtex"), &["main"], false, 60), set(), set()] } else { vec![set(), set()] }
            }
        }
    }
}

/// One program to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub program: String,
    pub args: Vec<String>,
    /// Whether its failing says the document has faults.
    pub fault: bool,
    /// How long it may take.
    pub seconds: u64,
}

/// The programs looked for on this computer, in order, when none is set: a distribution first, which has every package
/// at hand. A program that is a path is asked only where the file is; the names at the end are for a shell to find.
pub fn candidates(setup: &Setup) -> Vec<Engine> {
    if let Some(program) = home(&setup.program) { return vec![Engine::of(&program)] }
    let mut found: Vec<PathBuf> = usual().into_iter().filter(|path| path.is_file()).collect();
    found.dedup();
    let mut out: Vec<Engine> = found.iter().map(|path| Engine::of(&path.display().to_string())).collect();
    out.extend(["xelatex", "tectonic"].map(Engine::of));
    out.sort_by_key(|engine| engine.kind == Kind::Tectonic);
    out
}

/// Where installers put them. A window started from the desktop has not the PATH of a shell.
fn usual() -> Vec<PathBuf> {
    let user = home("~/x").map(|path| PathBuf::from(path).parent().map(Path::to_path_buf).unwrap_or_default()).unwrap_or_default();
    let mut out: Vec<PathBuf> = vec![];
    // `/usr/local/texlive/2026/bin/universal-darwin`, the newest year first.
    let years = |root: &Path, out: &mut Vec<PathBuf>, name: &str| {
        let read = |path: &Path| -> Vec<PathBuf> { std::fs::read_dir(path).map(|list| list.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect()).unwrap_or_default() };
        let mut years = read(root);
        years.sort();
        for year in years.into_iter().rev() { for system in read(&year.join("bin")) { out.push(system.join(name)) } }
    };
    if cfg!(windows) {
        years(Path::new("C:\\texlive"), &mut out, "xelatex.exe");
        for root in [std::env::var("LOCALAPPDATA").unwrap_or_default() + "\\Programs\\MiKTeX", std::env::var("ProgramFiles").unwrap_or_default() + "\\MiKTeX"] { out.push(PathBuf::from(root).join("miktex\\bin\\x64\\xelatex.exe")) }
        out.push(PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("TinyTeX\\bin\\windows\\xelatex.exe"));
        out.push(user.join("scoop\\shims\\tectonic.exe"));
        out.push(user.join(".cargo\\bin\\tectonic.exe"));
        out.push(PathBuf::from("C:\\ProgramData\\chocolatey\\bin\\tectonic.exe"));
    } else {
        out.push("/Library/TeX/texbin/xelatex".into());
        years(Path::new("/usr/local/texlive"), &mut out, "xelatex");
        out.push(user.join("Library/TinyTeX/bin/universal-darwin/xelatex"));
        for system in ["x86_64-linux", "aarch64-linux"] { out.push(user.join(".TinyTeX/bin").join(system).join("xelatex")) }
        for folder in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] { for name in ["xelatex", "tectonic"] { out.push(Path::new(folder).join(name)) } }
        for folder in [".cargo/bin", ".local/bin"] { out.push(user.join(folder).join("tectonic")) }
    }
    out
}

/// What a program says it is, shorter: `XeTeX 3.141592653-2.6-0.999997 (TeX Live 2026)` is `TeX Live 2026`.
pub fn shown_version(engine: &Engine, said: &str) -> String {
    if engine.kind == Kind::Tectonic { return said.trim().to_string() }
    match said.rfind('(').and_then(|at| said[at + 1..].split(')').next()) {
        Some(name) if !name.trim().is_empty() => name.trim().to_string(),
        _ => said.trim().to_string(),
    }
}

/// Something a document has wrong, as the log tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fault {
    /// The line of `main.tex`, from 1 on; none when it is of no line there.
    pub line: Option<usize>,
    /// LaTeX's own words.
    pub said: String,
    /// What it stood at: the end of what was read.
    pub near: String,
    /// A PDF came of it all the same, and only this is missing in it: a reference to nothing.
    pub warning: bool,
}

/// The faults a log tells of, in order, each once: the errors, then the references and citations that name nothing.
pub fn faults(log: &str) -> Vec<Fault> {
    // Tectonic breaks its log at 79 characters, whatever stands there.
    let mut joined: Vec<String> = vec![];
    let mut whole = true;
    for line in log.lines() {
        match joined.last_mut().filter(|last| !whole && (last.starts_with("LaTeX Warning") || last.starts_with("Package") || last.starts_with("! "))) { Some(last) => last.push_str(line), None => joined.push(line.to_string()) }
        whole = line.len() != 79;
    }
    let lines: Vec<&str> = joined.iter().map(String::as_str).collect();
    let (mut out, mut warned): (Vec<Fault>, Vec<Fault>) = (vec![], vec![]);
    for (at, line) in lines.iter().enumerate() {
        // `./main.tex:12: Undefined control sequence.`, `error: main.tex:12: …`, `! Undefined control sequence.`
        let line = line.trim_start_matches("error: ").trim_start_matches("./");
        let placed = line.strip_prefix(latex::MAIN).and_then(|rest| rest.strip_prefix(':')).and_then(|rest| rest.split_once(": ")).and_then(|(n, said)| Some((n.parse::<usize>().ok()?, said)));
        let found = match placed { Some((n, said)) => Some((Some(n), said)), None => line.strip_prefix("! ").map(|said| (None, said)) };
        if let Some((mut n, said)) = found {
            let said = said.trim().trim_start_matches("! ").replace("..", ".");
            let said = said.as_str();
            // What follows an error is the end of the run, said again.
            if said.starts_with("==>") || said.starts_with("Emergency stop") && !out.is_empty() || said.starts_with("halted on") || said.is_empty() { continue }
            // `l.12 text read so far`, some lines on.
            let mut near = String::new();
            for next in lines.iter().skip(at + 1).take(12) {
                if let Some((number, read)) = next.strip_prefix("l.").and_then(|rest| rest.split_once(' ')) && let Ok(number) = number.parse::<usize>() {
                    n = n.or(Some(number));
                    near = read.trim().chars().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect();
                    break;
                }
            }
            // An error that is only the end of what an earlier one began.
            if said.starts_with("==> Fatal") || said.starts_with("I can't write") { continue }
            let fault = Fault { line: n, said: said.to_string(), near, warning: false };
            if !out.iter().any(|other| other.line == fault.line && other.said == fault.said) { out.push(fault) }
        } else if let Some(said) = line.split_once("Warning: ").map(|(_, said)| said).filter(|said| said.contains("undefined on input line") && (said.starts_with("Reference") || said.starts_with("Citation"))) {
            let n = said.rsplit(' ').next().and_then(|n| n.trim_end_matches('.').parse().ok());
            let fault = Fault { line: n, said: said.trim().to_string(), near: String::new(), warning: true };
            // Every run says it again; the last is the one that counts, and has the same.
            if !warned.iter().any(|other| other.line == fault.line && other.said == fault.said) { warned.push(fault) }
        }
    }
    out.extend(warned);
    out
}

/// A fault in the person's words, where it is one of those a manuscript has: what it is, and what to do. Empty for
/// another: LaTeX's own words stand for it.
pub fn explained(fault: &Fault, english: bool) -> String {
    let said = fault.said.as_str();
    let between = |open: char, close: char| said.split_once(open).and_then(|(_, rest)| rest.split_once(close)).map(|(name, _)| name.trim()).unwrap_or("");
    let quoted = between('`', '\'');
    let (chinese, meant): (String, String) = if said.starts_with("Undefined control sequence") {
        let name = fault.near.rfind('\\').map_or("", |at| fault.near[at..].trim());
        (format!("没有这个命令：{name}。检查拼写；它属于某个宏包时，在导言区用 \\usepackage 载入。"), format!("There is no command {name}. Check its spelling, or load the package it is from in the preamble."))
    } else if said.contains("Environment") && said.contains("undefined") {
        let name = said.split_whitespace().skip_while(|word| *word != "Environment").nth(1).unwrap_or("");
        (format!("没有这个环境：{name}。检查拼写，或在导言区载入它的宏包。"), format!("There is no environment {name}. Check its spelling, or load its package in the preamble."))
    } else if said.contains("not found") && (said.contains(".sty") || said.contains(".cls")) {
        (format!("这台电脑的 TeX 里没有 {quoted}。装上它所在的宏包再编译。"), format!("The TeX on this computer has no {quoted}. Install the package it is in."))
    } else if said.contains("not found") && quoted.contains('.') || said.contains("Unable to load picture") {
        (format!("找不到文件 {quoted}。"), format!("The file {quoted} was not found."))
    } else if said.starts_with("Missing $ inserted") {
        ("数学符号要写在 $…$ 里；正文里的 _ 和 ^ 写成 \\_ 和 \\^{}。".into(), "Mathematics goes between $…$; in words, _ and ^ are written \\_ and \\^{}.".into())
    } else if said.starts_with("Misplaced alignment tab") {
        ("正文里的 & 写成 \\&。".into(), "In words, & is written \\&.".into())
    } else if said.contains("ended by \\end") || said.contains("Extra \\end") || said.contains("on input line") && said.contains("\\begin") {
        ("\\begin 和 \\end 没有配对。".into(), "A \\begin and its \\end do not match.".into())
    } else if said.starts_with("Extra }") || said.starts_with("Missing }") || said.starts_with("Missing {") || said.starts_with("Too many }") || said.starts_with("Paragraph ended before") || said.starts_with("File ended while") || said.starts_with("Argument of") {
        ("花括号没有配对。".into(), "The braces do not match.".into())
    } else if said.starts_with("Extra alignment tab") {
        ("这一行的列比表格声明的多。".into(), "This row has more columns than the table was given.".into())
    } else if said.contains("already defined") {
        ("这个名字已经有了：把 \\newcommand 换成 \\renewcommand，或换一个名字。".into(), "The name is taken: use \\renewcommand, or another name.".into())
    } else if said.starts_with("Reference") {
        (format!("没有名为 {quoted} 的 \\label。"), format!("There is no \\label called {quoted}."))
    } else if said.starts_with("Citation") {
        (format!("文献库里没有引用键 {quoted}。"), format!("No paper in the library has the citation key {quoted}."))
    } else if said.contains("Option clash") {
        (format!("宏包 {} 载入了两次，选项不同。", between('p', '.').trim_start_matches("ackage ")), "A package is loaded twice with different options.".to_string())
    } else if said.contains("Unicode character") {
        ("pdfLaTeX 不认识这个字符。".into(), "pdfLaTeX does not know this character.".into())
    } else {
        Default::default()
    };
    if english { meant } else { chinese }
}

/// What the person hands an agent that runs commands on their computer (WispTerm, Claude Code), to have a TeX installed
/// that sets what the app writes: what is needed, the ways to it, and how to tell that it works. `os` is `std::env::consts::OS`.
pub fn prompt(os: &str, english: bool) -> String {
    let (system, ways, program) = match (os, english) {
        ("macos", false) => ("macOS", "轻量：Tectonic，单个程序，用到的宏包编译时自动下载，约几十 MB 起（有 Homebrew 时 `brew install tectonic`）。\n   - 完整：MacTeX，约 6 GB，离线可用（`brew install --cask mactex-no-gui`，或 https://tug.org/mactex/ 的安装包）。\n   - 居中：TinyTeX（https://yihui.org/tinytex/），约 200 MB，缺的宏包用 `tlmgr install` 补。", "which tectonic 或 /Library/TeX/texbin/xelatex"),
        ("macos", true) => ("macOS", "Small: Tectonic, one program that downloads the packages a document uses as it compiles (with Homebrew: `brew install tectonic`).\n   - Full: MacTeX, about 6 GB, works offline (`brew install --cask mactex-no-gui`, or the installer from https://tug.org/mactex/).\n   - Between: TinyTeX (https://yihui.org/tinytex/), about 200 MB, missing packages added with `tlmgr install`.", "`which tectonic`, or /Library/TeX/texbin/xelatex"),
        ("windows", false) => ("Windows", "轻量：Tectonic，单个程序，用到的宏包编译时自动下载（`scoop install tectonic` 或 `choco install tectonic`）。\n   - 居中：MiKTeX（`winget install MiKTeX.MiKTeX`），缺的宏包自动安装；装好后把「自动安装缺少的宏包」设为总是。\n   - 完整：TeX Live，约 8 GB，离线可用（https://tug.org/texlive/）。", "where.exe tectonic 或 where.exe xelatex"),
        ("windows", true) => ("Windows", "Small: Tectonic, one program that downloads the packages a document uses as it compiles (`scoop install tectonic` or `choco install tectonic`).\n   - Between: MiKTeX (`winget install MiKTeX.MiKTeX`), which installs missing packages by itself; set \"install missing packages on the fly\" to always.\n   - Full: TeX Live, about 8 GB, works offline (https://tug.org/texlive/).", "`where.exe tectonic` or `where.exe xelatex`"),
        (_, false) => ("Linux", "轻量：Tectonic，单个程序，用到的宏包编译时自动下载（https://tectonic-typesetting.github.io 的安装说明，或发行版的包）。\n   - 完整：发行版的 TeX Live，例如 `sudo apt install texlive-xetex texlive-latex-extra texlive-science texlive-publishers texlive-bibtex-extra texlive-lang-chinese texlive-fonts-recommended`。", "which tectonic 或 which xelatex"),
        (_, true) => ("Linux", "Small: Tectonic, one program that downloads the packages a document uses as it compiles (see https://tectonic-typesetting.github.io, or the distribution's package).\n   - Full: the distribution's TeX Live, for example `sudo apt install texlive-xetex texlive-latex-extra texlive-science texlive-publishers texlive-bibtex-extra texlive-lang-chinese texlive-fonts-recommended`.", "`which tectonic` or `which xelatex`"),
    };
    let sample = "\\documentclass[UTF8,fontset=fandol]{ctexart}\n\\usepackage{amsmath,booktabs,graphicx,caption,authblk,setspace,lineno,geometry}\n\\usepackage[numbers,sort&compress]{natbib}\n\\usepackage[version=4]{mhchem}\n\\usepackage[hidelinks]{hyperref}\n\\begin{document}\n中文 English $E = mc^2$ \\ce{H2O}\n\\end{document}";
    if english {
        format!(
            "Please install LaTeX on this computer for Wisp Study. Wisp Study writes manuscripts in LaTeX and calls the TeX on my computer to make the PDF; it brings none of its own.\n\n\
1. My system is {system}. First look whether there is a TeX already ({program}). If one is there and passes step 4, install nothing.\n\
2. Otherwise tell me the choices, with the disk space and time each takes, and let me choose:\n   - {ways}\n\
3. Install only what I chose, from its official source or a CTAN mirror near me. Ask me before anything that needs an administrator's password; I type it myself, never ask me for it.\n\
4. Check it in an empty temporary folder: save the text below as test.tex and compile it with `tectonic test.tex` or `xelatex -interaction=nonstopmode test.tex`. A PDF must come out with its Chinese characters. Install the packages that are missing; for a distribution also natbib, gbt7714, elsarticle, IEEEtran, multirow, siunitx, cleveref, ulem, xcolor, makecell, threeparttable, algorithms and tex-gyre.\n\n```latex\n{sample}\n```\n\n\
5. When it is done, delete the temporary folder and tell me the full path of the program (tectonic, or xelatex). In Wisp Study I then click \"Check again\" under TeX in Settings › Writing; if it is not found there, I paste that path."
        )
    } else {
        format!(
            "请帮我在这台电脑上装好 LaTeX，给 Wisp Study 用。Wisp Study 可以用 LaTeX 写稿件，生成 PDF 时调用我电脑上的 TeX，它自己不带。\n\n\
1. 我的系统是 {system}。先看有没有装过（{program}）。已经有并且能通过第 4 步的检查，就什么都不用装。\n\
2. 没有的话，把下面几种选择和各自占的空间、要的时间告诉我，由我来选：\n   - {ways}\n\
3. 只装我选的那一种，从官方来源或离我近的 CTAN 镜像下载（国内可用清华、中科大的镜像）。需要管理员密码的步骤先问我，密码由我自己输入，不要向我要。\n\
4. 在一个空的临时文件夹里检查：把下面的内容存成 test.tex，用 `tectonic test.tex` 或 `xelatex -interaction=nonstopmode test.tex` 编译，要得到 PDF，里面的中文能显示。缺哪个宏包就补哪个；装的是 TeX 发行版时，把 natbib、gbt7714、elsarticle、IEEEtran、multirow、siunitx、cleveref、ulem、xcolor、makecell、threeparttable、algorithms、tex-gyre 也装上。\n\n```latex\n{sample}\n```\n\n\
5. 做完后删掉临时文件夹，告诉我程序的完整路径（tectonic 或 xelatex）。我回到 Wisp Study 的「设置 › 写作」，在 TeX 那里点「重新检测」；没有找到时把这个路径填进去。"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_known_by_its_name_and_the_others_stand_beside_it() {
        // On Windows a path with no drive is not a whole one.
        let bin = if cfg!(windows) { "C:/texlive/2026/bin/windows" } else { "/Library/TeX/texbin" };
        let live = Engine::of(&format!("{bin}/xelatex"));
        assert_eq!((live.kind, live.folder()), (Kind::Distribution, Some(Path::new(bin))));
        assert_eq!(Engine::of("xelatex").folder(), None);
        let programs = |engine: &Engine, xelatex, bib| engine.steps(xelatex, bib).into_iter().map(|step| step.program).collect::<Vec<_>>();
        assert_eq!(programs(&live, false, true), ["pdflatex", "bibtex", "pdflatex", "pdflatex"].map(|name| format!("{bin}/{name}")));
        assert_eq!(programs(&Engine::of("C:\\texlive\\2026\\bin\\windows\\pdflatex.exe"), true, false), ["C:\\texlive\\2026\\bin\\windows\\xelatex.exe"; 2]);
        assert_eq!(programs(&Engine::of("xelatex"), true, false), ["xelatex"; 2]);
        let tectonic = Engine::of("/opt/homebrew/bin/tectonic");
        assert_eq!((tectonic.kind, programs(&tectonic, true, true).len()), (Kind::Tectonic, 1));
        // No document starts a program.
        assert!(tectonic.steps(true, true)[0].args.contains(&"--untrusted".to_string()) && live.steps(true, true).iter().filter(|step| step.fault).all(|step| step.args.contains(&"-no-shell-escape".to_string())));
        assert_eq!(candidates(&Setup { program: " /x/tectonic ".into() }), [Engine::of("/x/tectonic")]);
        assert!(candidates(&Setup::default()).iter().any(|engine| engine.program == "xelatex"));
        assert_eq!(shown_version(&live, "XeTeX 3.141592653-2.6-0.999997 (TeX Live 2026)"), "TeX Live 2026");
        assert_eq!(shown_version(&tectonic, "Tectonic 0.17.0"), "Tectonic 0.17.0");
    }

    #[test]
    fn a_log_says_where_and_what_in_the_persons_words() {
        let log = "(./main.tex\n./main.tex:12: Undefined control sequence.\nl.12 Hello \\foo\n              there\n./main.tex:14: Missing $ inserted.\n<inserted text>\n                $\nl.14 A_\n      b\n! LaTeX Error: Environment itemizee undefined.\n\nSee the LaTeX manual.\nl.20 \\begin{itemizee}\n\nLaTeX Warning: Reference `fig:x' on page 1 undefined on input line 9.\nLaTeX Warning: Reference `fig:x' on page 1 undefined on input line 9.\nPackage natbib Warning: Citation `Nobody2020' on page 1 undefined on input line 11.\n./main.tex:30:  ==> Fatal error occurred, no output PDF file produced!";
        let found = faults(log);
        assert_eq!(found.iter().map(|fault| (fault.line, fault.warning)).collect::<Vec<_>>(), [(Some(12), false), (Some(14), false), (Some(20), false), (Some(9), true), (Some(11), true)]);
        assert!(explained(&found[0], false).contains("\\foo") && explained(&found[1], false).contains("$…$") && explained(&found[2], false).contains("itemizee"));
        assert!(explained(&found[3], true).contains("fig:x") && explained(&found[4], false).contains("Nobody2020"));
        // As Tectonic says it: no file, two marks, its lines broken.
        let (before, after) = ("LaTeX Warning: Reference `", "' on page 1 undefined on inp");
        let tectonic = format!("! ! LaTeX Error: File `nosuch.sty' not found..\n\\@missing ...\nl.3 \\begin\n{before}{}{after}\nut line 7.", "x".repeat(79 - before.len() - after.len()));
        let found = faults(&tectonic);
        assert_eq!((found[0].line, found[0].said.as_str(), found[1].line), (Some(3), "LaTeX Error: File `nosuch.sty' not found.", Some(7)));
        assert!(explained(&found[0], false).contains("nosuch.sty"));
    }

    #[test]
    fn the_prompt_asks_first_and_says_how_to_tell_it_works() {
        for os in ["macos", "windows", "linux"] { for english in [false, true] {
            let said = prompt(os, english);
            for has in ["tectonic", "xelatex", "ctexart", "Wisp Study"] { assert!(said.contains(has), "{has}\n{said}") }
            assert!(said.contains(if english { "let me choose" } else { "由我来选" }));
        } }
    }
}
