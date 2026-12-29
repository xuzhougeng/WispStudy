//! `picture_to_svg`: a picture of the 图片库 or of this computer drawn anew as an SVG (`vectorize`), written as a new
//! file. The drawing itself, which asks a model round after round, is lent (`Reach::trace`).

use super::{attached, number, text};
use crate::store::Store;
use crate::vectorize::{Ended, Job, MOST_ROUNDS, ROUNDS, Trace, rounds_said};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The picture `image` names, and is read from: a figure of the library by its id, else a file. With it, the folder a new file goes to
/// when none is said, and the name it takes: beside a file, among the person's documents for a figure.
fn named(store: &Store, image: &str) -> Result<(PathBuf, PathBuf, String)> {
    if image.is_empty() { bail!("请给出图片库里图的 ID，或本机图片文件的路径。") }
    if let Some(figure) = store.list_figures()?.into_iter().find(|figure| figure.id == image) {
        let folder = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| store.root().to_path_buf());
        return Ok((store.figure_path(&figure), folder, crate::archive::file_stem(figure.headline(), "figure").chars().take(80).collect()));
    }
    let path = std::fs::canonicalize(image).with_context(|| format!("图片库里没有这个 ID，也打不开这个文件：{image}"))?;
    let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = path.file_stem().map_or_else(|| "picture".into(), |stem| stem.to_string_lossy().to_string());
    Ok((path, folder, stem))
}

pub(super) fn to_svg(store: &Store, args: &Value, trace: Option<Trace>, given: &[Vec<u8>]) -> Result<Value> {
    let trace = trace.ok_or_else(|| anyhow!("此运行环境没有提供模型；请使用桌面应用或 wisp 命令。"))?;
    let image = text(args, "image")?;
    // One given with a question has no file: it is named by its place, and what is made of it goes to the person's documents.
    let (path, folder, stem) = match attached(image) {
        Some(n) if n < given.len() => (None, dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| store.root().to_path_buf()), image.trim().to_string()),
        Some(_) if given.is_empty() => bail!("提问里没有附带图片，找不到「{}」。请用户把图片粘贴到输入框再发送，或给出图片文件的路径。", image.trim()),
        Some(_) => bail!("提问里只附带了 {} 张图片，没有「{}」。", given.len(), image.trim()),
        None => named(store, image).map(|(path, folder, stem)| (Some(path), folder, stem))?,
    };
    let rounds = number(args, "rounds", ROUNDS, MOST_ROUNDS)?.max(1);
    // Looked at before the minutes the drawing takes, not after them.
    let output = match text(args, "output")? {
        "" => (1..).map(|n| folder.join(if n == 1 { format!("{stem}.svg") } else { format!("{stem} ({n}).svg") })).find(|path| !path.exists()).unwrap_or_default(),
        output => PathBuf::from(output),
    };
    if !output.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) { bail!("输出路径应是 .svg 文件：{}", output.display()) }
    if output.exists() { bail!("{} 已存在，不会覆盖。请换一个文件名。", output.display()) }
    if let Some(folder) = output.parent().filter(|folder| !folder.as_os_str().is_empty() && !folder.is_dir()) { bail!("没有这个文件夹：{}", folder.display()) }
    let picture = match &path {
        Some(path) => {
            let size = std::fs::metadata(path).with_context(|| format!("图片读不出来：{}", path.display()))?.len();
            if size > crate::figure::MAX_BYTES as u64 { bail!("这张图片太大了（{} MB）。", size / 1_000_000) }
            std::fs::read(path).with_context(|| format!("图片读不出来：{}", path.display()))?
        }
        None => given[attached(image).unwrap_or_default()].clone(),
    };
    if crate::figure::picture_kind(&picture).is_none() { bail!("{} 不是 PNG、JPEG 或 WebP 图片。", path.map_or_else(|| image.to_string(), |path| path.display().to_string())) }

    let traced = trace(&Job { picture: &picture, rounds, wish: text(args, "wish")? }).map_err(anyhow::Error::msg)?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&output).with_context(|| format!("无法创建 {}（已有文件不会覆盖）", output.display()))?;
    std::io::Write::write_all(&mut file, traced.svg.as_bytes()).with_context(|| format!("无法写入 {}", output.display()))?;
    let tenth = |likeness: f32| (likeness as f64 * 10.).round() / 10.;
    let mut note = "图是模型照着原图重画的，不是原始数据：请对照原图核对文字、数字和数据点的位置。".to_string();
    match &traced.ended {
        Ended::Rounds => note.push_str("轮数用完时模型还在改，多给几轮可能更像。"),
        Ended::Failed(why) => note.push_str(&format!("后面一轮没有成功（{why}），保存的是在那之前最好的一版。")),
        Ended::Stopped => note.push_str("用户按了停止，保存的是停止前最像的一版。"),
        Ended::Done | Ended::Settled => {}
    }
    Ok(json!({
        "path": output, "bytes": traced.svg.len(), "width": traced.width, "height": traced.height, "model": traced.model,
        "likeness": tenth(traced.likeness), "ended": traced.ended.key(),
        "rounds": rounds_said(&traced.rounds, Some(traced.saved)),
        "note": note,
    }))
}

#[cfg(test)]
mod tests {
    use crate::tools::tests::{no_download, offline, sample};
    use crate::tools::{Reach, attached, beyond, call, call_with, describe_call, describe_result};
    use crate::vectorize::{Ended, Job, Round, Traced};
    use serde_json::json;
    use std::cell::RefCell;

    #[test]
    fn a_picture_becomes_a_new_svg_beside_it() {
        let (root, _) = sample();
        let picture = root.join("model.png");
        let mut bytes = std::io::Cursor::new(vec![]);
        image::RgbImage::new(20, 10).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        std::fs::write(&picture, bytes.get_ref()).unwrap();
        // Without a model lent, the tool says so.
        assert!(call(&root, "picture_to_svg", &json!({"image": picture}), &offline, &no_download).unwrap_err().contains("没有提供模型"));
        let asked = RefCell::new(vec![]);
        let trace = |job: &Job| {
            asked.borrow_mut().push((job.rounds, job.wish.to_string(), job.picture.len()));
            let rounds = vec![Round { number: 1, likeness: Some(80.), kept: true, svg: "<svg></svg>".into() }, Round { number: 2, likeness: Some(96.44), kept: true, svg: "<svg/>".into() }];
            Ok(Traced { svg: "<svg/>".into(), width: 20, height: 10, likeness: 96.44, rounds, saved: 2, ended: Ended::Rounds, model: "m".into() })
        };
        let lent = |args| call_with(&root, "picture_to_svg", &args, &offline, &no_download, Reach { trace: Some(&trace), ..Default::default() });
        let made = lent(json!({"image": picture, "rounds": "3", "wish": "字体用 Arial"})).unwrap();
        assert_eq!((made["likeness"].as_f64(), made["ended"].as_str(), made["rounds"][1]["likeness"].as_f64()), (Some(96.4), Some("rounds"), Some(96.4)));
        assert!(made["path"].as_str().unwrap().ends_with("model.svg") && made["note"].as_str().unwrap().contains("多给几轮"));
        assert_eq!(std::fs::read_to_string(root.join("model.svg")).unwrap(), "<svg/>");
        assert_eq!(describe_result(&Ok(made.clone())), "画了 2 轮，和原图的相似度 96%");
        // The rounds as they are read back for the pictures under the call: the second is the file.
        let shown = crate::vectorize::rounds_shown(&crate::tools::kept_output(&made.to_string()));
        assert_eq!(shown.iter().map(|round| (round.number, round.likeness, round.saved)).collect::<Vec<_>>(), [(1, 80., false), (2, 96.4, true)]);
        // While it is drawn too; a round that drew nothing has no picture to stand under.
        let going = crate::vectorize::rounds_shown(&crate::vectorize::so_far(&[Round { number: 1, likeness: Some(80.), kept: true, svg: "<svg/>".into() }, Round { number: 2, ..Default::default() }, Round { number: 3, likeness: Some(70.), ..Default::default() }]));
        assert_eq!(going.iter().map(|round| (round.number, round.kept, round.saved)).collect::<Vec<_>>(), [(1, true, false), (3, false, false)]);
        assert!(crate::vectorize::rounds_shown("完成").is_empty() && crate::vectorize::rounds_shown("{}").is_empty());
        // A second time beside the first; a file already there is never written over, and that is said before a model is asked.
        assert!(lent(json!({"image": picture})).unwrap()["path"].as_str().unwrap().ends_with("model (2).svg"));
        assert_eq!(*asked.borrow(), [(3, "字体用 Arial".to_string(), bytes.get_ref().len()), (6, String::new(), bytes.get_ref().len())]);
        for (args, why) in [
            (json!({"image": picture, "output": root.join("model.svg")}), "不会覆盖"),
            (json!({"image": picture, "output": root.join("model.png")}), ".svg"),
            (json!({"image": picture, "output": root.join("none/a.svg")}), "没有这个文件夹"),
            (json!({"image": root.join("model.svg")}), "不是 PNG"),
            (json!({"image": "F-none"}), "没有这个 ID"),
            (json!({}), "image"),
        ] {
            let error = lent(args).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        assert_eq!(asked.borrow().len(), 2);
        // A picture pasted into the conversation is named by its place there, and asks for no yes: it was given.
        let given = [vec![1, 2, 3], bytes.get_ref().clone()];
        let pasted = |image: &str, given: &[Vec<u8>], output: &str| call_with(&root, "picture_to_svg", &json!({"image": image, "output": root.join(output)}), &offline, &no_download, Reach { trace: Some(&trace), given, ..Default::default() });
        assert!(pasted("附图 2", &given, "pasted.svg").unwrap()["path"].as_str().unwrap().ends_with("pasted.svg"));
        assert!(pasted("附图", &given, "a.svg").unwrap_err().contains("附图 不是 PNG"));
        assert!(pasted("附图 3", &given, "a.svg").unwrap_err().contains("只附带了 2 张"));
        assert!(pasted("附图 1", &[], "a.svg").unwrap_err().contains("粘贴到输入框"));
        assert_eq!(["附图", "附图 2", "附图3", "附图 0", "图 1", "附图说明.png"].map(attached), [Some(0), Some(1), Some(2), None, None, None]);
        assert_eq!(beyond(&root, "picture_to_svg", &json!({"image": "附图 1"}), &[], &[]), None);
        // The picture goes to a model: one that is neither in the library nor given with the question is the person's to allow.
        let own = root.join("own");
        assert_eq!(beyond(&own, "picture_to_svg", &json!({"image": picture}), &[], &[]), Some(picture.canonicalize().unwrap()));
        assert_eq!(beyond(&own, "picture_to_svg", &json!({"image": picture}), std::slice::from_ref(&root), &[]), None);
        assert_eq!(beyond(&own, "picture_to_svg", &json!({"image": "F-1"}), &[], &[]), None);
        assert_eq!(describe_call("picture_to_svg", &json!({"image": picture, "rounds": 3, "output": "/a/b.svg"})), "图片转 SVG：model.png · 最多 3 轮");
        std::fs::remove_dir_all(root).ok();
    }
}
