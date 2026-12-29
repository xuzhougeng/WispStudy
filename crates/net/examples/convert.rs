//! Run the desktop converter without a window, e.g. convert paper.pdf paper.docx [--image].
use anyhow::{Result, ensure};
use std::path::PathBuf;
use wisp_core::convert::Kind;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(args.len() == 2 || args.len() == 3 && args[2] == "--image", "convert INPUT OUTPUT [--image]");
    let input = PathBuf::from(&args[0]);
    let output = PathBuf::from(&args[1]);
    let target = Kind::of(&output).ok_or_else(|| anyhow::anyhow!("Expected .pdf, .docx or .pptx"))?;
    ensure!(output.extension().unwrap().eq_ignore_ascii_case(target.extension()), "Expected .pdf, .docx or .pptx");
    let made = wisp_net::convert::file(&input, target, args.len() == 2)?;
    wisp_net::convert::save(&output, &made.bytes, false)?;
    println!("{} pages, {} image-only, {} bytes", made.pages, made.pictures, made.bytes.len());
    Ok(())
}
