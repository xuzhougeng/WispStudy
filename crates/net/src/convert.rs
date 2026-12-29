//! 工具 › 转换文档. No network or model. Run on the background executor, one file at a time.

use crate::pages;
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use wisp_core::{convert::{self, Converted, Kind}, pptx};

pub fn file(path: &Path, target: Kind, editable: bool) -> Result<Converted> {
    let source = Kind::of(path).context("不支持这种文件格式。")?;
    ensure!((source == Kind::Pdf) != (target == Kind::Pdf), "请选择 PDF 和 Word 或 PowerPoint 之间的转换。");
    if target == Kind::Pdf { return office(path, source) }
    let data = std::fs::read(path).context("无法读取文件。")?;
    std::panic::catch_unwind(|| from_pdf(data, target, editable)).unwrap_or_else(|_| Err(anyhow!("无法解析这个 PDF 的结构。")))
}

/// Publish a complete result without replacing anything, even if another window finishes at the
/// same time. Only automatic names acquire a number. An explicit Save As must name a new file.
pub fn save(destination: &Path, bytes: &[u8], number: bool) -> io::Result<PathBuf> {
    let dir = destination.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    let mut path = destination.to_path_buf();
    let mut suffix = 1;
    loop {
        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(err) if number && err.error.kind() == io::ErrorKind::AlreadyExists => {
                temp = err.file;
                suffix += 1;
                let mut name = destination.file_stem().unwrap_or_default().to_os_string();
                name.push(format!(" {suffix}"));
                if let Some(ext) = destination.extension() { name.push("."); name.push(ext) }
                path = dir.join(name);
            }
            Err(err) => return Err(err.error),
        }
    }
}

fn from_pdf(data: Vec<u8>, target: Kind, editable: bool) -> Result<Converted> {
    let (background, layers) = convert::prepare(data, editable)?;
    let mut pictures = vec![];
    let mut bytes = 0usize;
    let scale = |w: f32, h: f32| (2400. / w.max(h)).min(3.);
    let count = pages::draw(background, |_| true, layers.len(), scale, &mut |_, drawn| {
        let png = pages::png(drawn)?;
        bytes += png.len();
        if bytes > 512 * 1024 * 1024 { return Err("页面图片超过 512 MB，请先拆分 PDF。".into()) }
        pictures.push(pptx::Picture::read(png).map_err(|err| err.to_string())?);
        Ok(())
    }).map_err(anyhow::Error::msg)?;
    ensure!(count == layers.len(), "转换时的页面数量不一致。");
    convert::write(target, &layers, &pictures)
}

fn libreoffice() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    for dir in ["ProgramFiles", "ProgramFiles(x86)"].into_iter().filter_map(std::env::var_os) {
        candidates.push(PathBuf::from(dir).join("LibreOffice/program/soffice.com"));
    }
    #[cfg(target_os = "macos")]
    candidates.push(PathBuf::from("/Applications/LibreOffice.app/Contents/MacOS/soffice"));
    let name = if cfg!(windows) { "soffice.com" } else { "soffice" };
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).filter(|dir| dir.is_absolute()).map(|dir| dir.join(name)));
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn export(mut command: Command, program: &str, dir: &Path) -> Result<Converted> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.current_dir(dir);
    crate::plugin::supervise(command, program, String::new(), 180, &|| false).map_err(anyhow::Error::msg)?;
    let bytes = std::fs::read(dir.join("source.pdf")).context("没有生成 PDF，请检查文件是否受保护或损坏。")?;
    ensure!(bytes.starts_with(b"%PDF-"), "导出的文件不是有效的 PDF。");
    let pdf = hayro::hayro_syntax::Pdf::new(bytes.clone()).map_err(|_| anyhow!("导出的文件不是有效的 PDF。"))?;
    let pages = pdf.pages().len();
    ensure!(pages > 0, "这个 PDF 里找不到页面。");
    Ok(Converted { bytes, pages, pictures: 0 })
}

/// Only work on a copy in a private directory. Neither suite ever sees the chosen destination.
/// A separate LibreOffice profile keeps the job away from any interactive instance.
fn office(path: &Path, kind: Kind) -> Result<Converted> {
    let dir = tempfile::Builder::new().prefix("wisp-convert-").tempdir()?;
    let ext = path.extension().and_then(|s| s.to_str()).context("不支持这种文件格式。")?;
    let source = dir.path().join(format!("source.{ext}"));
    std::fs::copy(path, &source).context("无法读取文件。")?;
    #[cfg(windows)]
    let failure = {
        let shell = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let mut command = Command::new(shell);
        command.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", include_str!("convert.ps1")])
            .env("WISP_CONVERT_INPUT", &source).env("WISP_CONVERT_OUTPUT", dir.path().join("source.pdf")).env("WISP_CONVERT_KIND", kind.label());
        match export(command, kind.label(), dir.path()) {
            Ok(done) => return Ok(done),
            Err(err) => err,
        }
    };
    if let Some(soffice) = libreoffice() {
        let profile = url::Url::from_directory_path(dir.path().join("profile")).map_err(|_| anyhow!("无法创建临时目录。"))?;
        let mut command = Command::new(soffice);
        command.arg(format!("-env:UserInstallation={profile}")).args(["--headless", "--norestore", "--convert-to", "pdf", "--outdir"]).arg(dir.path()).arg(source);
        return export(command, "LibreOffice", dir.path());
    }
    #[cfg(windows)]
    bail!(failure.context("无法导出 PDF。请检查是否安装了对应的 Microsoft Office 应用或 LibreOffice。"));
    #[cfg(not(windows))]
    {
        let _ = kind;
        bail!("导出 PDF 需要在本机安装 LibreOffice。")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_documents_are_never_replaced() {
        let root = tempfile::tempdir().unwrap();
        let requested = root.path().join("报告.v2.docx");
        assert_eq!(save(&requested, b"original", true).unwrap(), requested);
        assert_eq!(save(&requested, b"copy", true).unwrap(), root.path().join("报告.v2 2.docx"));
        assert_eq!(save(&requested, b"explicit", false).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&requested).unwrap(), b"original");
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 2);
    }
}
