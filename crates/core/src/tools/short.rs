//! A tool's result that is too long for a model to be given (`MAX_OUTPUT_BYTES`), made short enough and still JSON.
//! A text cut wherever the room ends is no JSON: it says neither what it kept nor how to read the rest, and a model
//! handed one took the part for the whole or went looking for another way to read it. So a result is shortened by
//! what it is made of: a list keeps its first rows whole, a manuscript its first sections (and one section too long
//! its first paragraphs), a text alone too long its beginning with a mark at its end; and `note` says in words what
//! was left out and, where the tool has a way to it, how to read on.

use crate::bilingual;
use serde_json::{Map, Value, json};

/// What the note about what was left out may take of the room.
const NOTE_ROOM: usize = 1_500;
/// The mark at the end of a text that was cut, and the least of a text worth cutting.
const MARK_ROOM: usize = 120;

/// `value` as a text of at most `room` bytes.
pub(super) fn of(value: &Value, room: usize) -> String {
    let mut short = value.clone();
    let mut said: Vec<String> = vec![];
    let within = room.saturating_sub(NOTE_ROOM);
    if !papers(&mut short, within, &mut said) && !manuscript(&mut short, within, &mut said) { rows(&mut short, within, &mut said, 0) }
    clip(&mut short, within, &mut said);
    if let Some(object) = short.as_object_mut() && !said.is_empty() {
        // What the tool itself noted stays, after what is said of the cut.
        if let Some(own) = object.get("note").and_then(Value::as_str).filter(|own| !own.is_empty()) { said.push(own.to_string()) }
        object.insert("note".into(), json!(said.join("")));
    }
    let text = short.to_string();
    if text.len() <= room { return text }
    // Nothing of it could be told apart (a bare text, numbers without end): cut as a text, which says so.
    let cut = text.floor_char_boundary(room);
    format!("{}\n…[结果过长，只显示了 {} 字节中的前 {cut} 字节；请缩小范围后重试]", &text[..cut], text.len())
}

fn weight(value: &Value) -> usize {
    value.to_string().len()
}

fn weight_of(object: &Map<String, Value>) -> usize {
    serde_json::to_string(object).map_or(0, |text| text.len())
}

/// The first rows of the list `object[key]` that fit `room` with the rest of the object and with `left`, what each
/// row left out adds elsewhere: whole rows, at least one; the others are taken out. How many were kept, of how many.
fn keep_rows(object: &mut Map<String, Value>, key: &str, room: usize, left: &dyn Fn(&Value) -> usize) -> (usize, usize) {
    let Some(rows) = object.get(key).and_then(Value::as_array) else { return (0, 0) };
    // A row and the comma before the next.
    let weights: Vec<usize> = rows.iter().map(|row| weight(row) + 1).collect();
    let apart: Vec<usize> = rows.iter().map(left).collect();
    let rest = weight_of(object).saturating_sub(weights.iter().sum());
    let (of, mut kept) = (rows.len(), rows.len());
    while kept > 1 && rest + weights[..kept].iter().sum::<usize>() + apart[kept..].iter().sum::<usize>() > room { kept -= 1 }
    if let Some(rows) = object.get_mut(key).and_then(Value::as_array_mut) { rows.truncate(kept) }
    (kept, of)
}

/// `list_papers`' answer with as many of its rows as fit: `next` is the `offset` of the first row left out, and
/// the note says so, with the two ways to the rest. False for any other answer.
fn papers(value: &mut Value, room: usize, said: &mut Vec<String>) -> bool {
    let (Some(offset), Some(total)) = (value["offset"].as_u64(), value["total"].as_u64()) else { return false };
    if !value["papers"].is_array() { return false }
    let Some(object) = value.as_object_mut() else { return false };
    // The note and `next` are in the answer whatever was kept: their room is taken first.
    object.insert("next".into(), json!(offset + total));
    let (kept, _) = keep_rows(object, "papers", room, &|_| 0);
    object.insert("next".into(), json!(offset + kept as u64));
    said.push(format!("结果太长，这里只有前 {kept} 篇（符合条件的共 {total} 篇）。接着读把 offset 设为 next；include 少带几项、limit 小一些，一次能读的篇数更多。要对全部文献做统计时，在代码里调用 wisp list_papers --all 一次取全。"));
    true
}

/// A manuscript read (`read_manuscript`, `read_translation`) with as many of its sections as fit, whole: those left
/// out are listed in `left` to be read one by one. One section that is too long alone (`read_manuscript`'s, which
/// has its text) is its first paragraphs, with the paragraph to read on from. False for any other answer.
fn manuscript(value: &mut Value, room: usize, said: &mut Vec<String>) -> bool {
    let read = |row: &Value| row["body"].is_string() || row["paragraphs"].is_array();
    if !value["language"].is_string() || !value["sections"].as_array().is_some_and(|rows| !rows.is_empty() && rows.iter().all(read)) { return false }
    let Some(object) = value.as_object_mut() else { return false };
    let named = |row: &Value| {
        let mut one = json!({"id": row["id"], "number": row["number"], "name": row["name"]});
        if row["words"].is_number() { one["words"] = row["words"].clone() }
        one
    };
    let all: Vec<Value> = object["sections"].as_array().map(|rows| rows.iter().map(named).collect()).unwrap_or_default();
    object.insert("left".into(), json!([]));
    let (kept, of) = keep_rows(object, "sections", room, &|row| weight(&named(row)) + 1);
    if kept < of {
        object.insert("left".into(), json!(all[kept..]));
        said.push(format!("稿件太长，这里只有前 {kept} 节；没读到的 {} 节列在 left 里，用 section 指定，一节一节接着读。", of - kept));
    } else {
        object.remove("left");
    }
    let over = weight_of(object).saturating_sub(room);
    if kept > 1 || over == 0 { return true }
    // One section alone is too long. Its text is cut where a paragraph ends, so that what is given is the manuscript's
    // own words still; a version's paragraphs are a list, shortened as any list is.
    let Some(row) = object.get_mut("sections").and_then(|list| list.get_mut(0)) else { return true };
    let Some(body) = row["body"].as_str().map(str::to_string) else {
        rows(row, weight(row).saturating_sub(over), said, 1);
        return true;
    };
    let starts = bilingual::paragraph_starts(&body);
    let from = row["fromParagraph"].as_u64().unwrap_or(1).max(1) as usize;
    let most = weight(&json!(body)).saturating_sub(over);
    // As many paragraphs as fit, at least one: up to where the next begins, so that what stands between two is not lost.
    let end = |paragraphs: usize| starts.get(paragraphs).map_or(body.len(), |next| body[..*next].trim_end().len());
    let mut given = starts.len().max(1);
    while given > 1 && weight(&json!(body[..end(given)])) > most { given -= 1 }
    if given < starts.len() {
        row["body"] = json!(body[..end(given)]);
        row["nextParagraph"] = json!(from + given);
        said.push(format!("「{}」这一节太长，这里只有它的第 {from} 到第 {} 段（这一节共 {} 段）；接着读把 section 设为这一节、fromParagraph 设为 {}。", row["name"].as_str().unwrap_or(""), from + given - 1, from + starts.len() - 1, from + given));
    }
    true
}

/// Any other answer: its heaviest list, where that is what makes it too long, keeps the rows that fit, and one row
/// too long alone is looked into the same way.
fn rows(value: &mut Value, room: usize, said: &mut Vec<String>, depth: usize) {
    let Some(object) = value.as_object_mut() else { return };
    let all = weight_of(object);
    if all <= room || depth > 3 { return }
    let heaviest = |is: fn(&Value) -> bool| object.iter().filter(|(_, member)| is(member)).map(|(key, member)| (weight(member), key.clone())).max();
    let Some((_, key)) = heaviest(|member| member.as_array().is_some_and(|list| !list.is_empty())).filter(|(weighs, _)| *weighs >= all - room) else {
        // No list makes it too long: an object inside it may hold the one that does.
        if let Some((weighs, key)) = heaviest(Value::is_object).filter(|(weighs, _)| *weighs >= all - room) { rows(&mut object[&key], room.saturating_sub(all - weighs), said, depth + 1) }
        return;
    };
    let (kept, of) = keep_rows(object, &key, room, &|_| 0);
    if kept < of { said.push(format!("结果过长，{key} 只留了前 {kept} 项（共 {of} 项）；请缩小范围后重试。")) }
    let now = weight_of(object);
    if kept == 1 && now > room && let Some(row) = object.get_mut(&key).and_then(|list| list.get_mut(0)) {
        let alone = weight(row);
        rows(row, room.saturating_sub(now.saturating_sub(alone)), said, depth + 1);
    }
}

/// What is still too long has its longest texts cut, each to its beginning with a mark that says how much of it there
/// was: the answer stays JSON, and the text says of itself that it is not whole.
fn clip(value: &mut Value, room: usize, said: &mut Vec<String>) {
    let mut cut = 0;
    for _ in 0..64 {
        let over = weight(value).saturating_sub(room);
        if over == 0 { break }
        let mut longest = (0, String::new());
        find_longest(value, &mut String::new(), &mut longest);
        let Some(Value::String(text)) = value.pointer_mut(&longest.1) else { break };
        if text.len() <= MARK_ROOM * 2 { break }
        let (bytes, letters) = (text.len(), text.chars().count());
        let end = text.floor_char_boundary(bytes.saturating_sub(over + MARK_ROOM).max(MARK_ROOM));
        text.truncate(end);
        let kept = text.chars().count();
        text.push_str(&format!("…（这段文字共 {letters} 字，这里只有前 {kept} 字）"));
        cut += 1;
    }
    if cut > 0 { said.push(format!("结果过长，其中 {cut} 段文字只留了开头，各在末尾注明了原有多长；请缩小范围后重试。")) }
}

/// The longest text anywhere in `value`: its length in bytes and the JSON pointer to it.
fn find_longest(value: &Value, at: &mut String, longest: &mut (usize, String)) {
    let was = at.len();
    match value {
        Value::String(text) if text.len() > longest.0 => *longest = (text.len(), at.clone()),
        Value::Array(rows) => {
            for (n, row) in rows.iter().enumerate() {
                at.push_str(&format!("/{n}"));
                find_longest(row, at, longest);
                at.truncate(was);
            }
        }
        Value::Object(object) => {
            for (key, member) in object {
                at.push('/');
                at.push_str(&key.replace('~', "~0").replace('/', "~1"));
                find_longest(member, at, longest);
                at.truncate(was);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::of;
    use crate::store::Store;
    use crate::tools::{MAX_OUTPUT_BYTES, output_text, read_manuscript};
    use serde_json::{Value, json};

    /// A manuscript of these sections in a library of its own.
    fn written(sections: &[(&str, String)]) -> Store {
        let mut store = Store::in_memory(std::path::Path::new("/tmp/wisp-short-test")).unwrap();
        let sections: Vec<(String, String)> = sections.iter().map(|(name, body)| (name.to_string(), body.clone())).collect();
        store.create_manuscript_from_sections("长稿", "zh", &sections, &[]).unwrap();
        store
    }

    fn paragraphs(of: &str, many: usize) -> String {
        (1..=many).map(|n| format!("{of}的第 {n} 段。{}", "低氧下 HIF-1α 稳定并进入细胞核 [@Semenza2012]。".repeat(6))).collect::<Vec<_>>().join("\n\n")
    }

    #[test]
    fn a_long_manuscript_is_its_first_sections_whole_and_says_which_are_left() {
        let names = ["引言", "方法", "结果", "讨论", "展望"];
        let mut store = written(&names.map(|name| (name, paragraphs(name, 60))));
        let all = read_manuscript(&mut store, &json!({})).unwrap();
        assert!(all.to_string().len() > MAX_OUTPUT_BYTES);
        let short = output_text(&all);
        // Still JSON, within the room, and every section it has is as the manuscript has it.
        let read: Value = serde_json::from_str(&short).unwrap();
        let kept = read["sections"].as_array().unwrap();
        assert!(short.len() <= MAX_OUTPUT_BYTES && !kept.is_empty() && kept.len() < 5, "{}", kept.len());
        assert!(kept.iter().zip(all["sections"].as_array().unwrap()).all(|(kept, whole)| kept == whole));
        // Those left out are named, with how long each is, and the note says how to go on.
        let left: Vec<&str> = read["left"].as_array().unwrap().iter().map(|row| row["name"].as_str().unwrap()).collect();
        assert_eq!(left, names[kept.len()..]);
        assert!(read["left"][0]["id"].is_string() && read["left"][0]["words"].as_u64().is_some_and(|words| words > 1000));
        assert!(read["note"].as_str().unwrap().contains(&format!("只有前 {} 节；没读到的 {} 节列在 left 里", kept.len(), left.len())));
        // The length of the whole is said whatever was kept.
        assert_eq!(read["words"], all["words"]);
        // Each of the others fits when read by itself.
        let last = output_text(&read_manuscript(&mut store, &json!({"section": "展望"})).unwrap());
        assert!(serde_json::from_str::<Value>(&last).unwrap()["note"].is_null() && last.contains("展望的第 60 段"));
    }

    #[test]
    fn a_section_too_long_is_read_on_by_its_paragraphs_and_nothing_of_it_is_lost() {
        // A block between two paragraphs that says nothing (a rule) is to stay where it is.
        let body = format!("{}\n\n---\n\n{}", paragraphs("前半", 150), paragraphs("后半", 150));
        let mut store = written(&[("正文", body.clone())]);
        let (mut given, mut from, mut calls) = (vec![], 1, 0);
        loop {
            let args = if from == 1 { json!({"section": "正文"}) } else { json!({"section": "正文", "fromParagraph": from}) };
            let short = output_text(&read_manuscript(&mut store, &args).unwrap());
            let read: Value = serde_json::from_str(&short).unwrap();
            assert!(short.len() <= MAX_OUTPUT_BYTES);
            let section = &read["sections"][0];
            given.push(section["body"].as_str().unwrap().to_string());
            calls += 1;
            let Some(next) = section["nextParagraph"].as_u64() else { break };
            // A part ends where a paragraph ends, and the note says which paragraphs it is and where to go on.
            assert!(given.last().unwrap().ends_with("[@Semenza2012]。") || given.last().unwrap().ends_with("---"));
            assert!(read["note"].as_str().unwrap().contains(&format!("只有它的第 {from} 到第 {} 段（这一节共 300 段）", next - 1)) && read["note"].as_str().unwrap().contains(&format!("fromParagraph 设为 {next}")));
            assert!(next as usize > from && calls < 20);
            from = next as usize;
        }
        assert!(calls > 1);
        assert_eq!(given.join("\n\n"), body);
        // Each paragraph's length is said by its number, whichever part is read: the rule counts with none of them.
        let part = read_manuscript(&mut store, &json!({"section": "正文", "fromParagraph": 299})).unwrap();
        let lengths = part["sections"][0]["paragraphWords"].as_array().unwrap();
        assert_eq!((lengths.len(), lengths[0].as_u64(), part["sections"][0]["words"].as_u64()), (300, Some(crate::manuscript::text_length(body.split("\n\n").next().unwrap()).0 as u64), Some(lengths.iter().filter_map(Value::as_u64).sum())));
        assert!(part["sections"][0]["body"].as_str().unwrap().starts_with("后半的第 149 段。") && part["sections"][0]["fromParagraph"] == 299);
        // A paragraph the section does not have, and a paragraph of no section.
        assert!(read_manuscript(&mut store, &json!({"section": "正文", "fromParagraph": 301})).unwrap_err().to_string().contains("只有 300 段"));
        assert!(read_manuscript(&mut store, &json!({"fromParagraph": 2})).unwrap_err().to_string().contains("和 section 一起用"));
    }

    #[test]
    fn any_other_long_answer_is_shortened_as_json() {
        // A list that is what makes it too long: its first rows, whole.
        let rows: Vec<Value> = (0..300).map(|n| json!({"n": n, "text": "页".repeat(200)})).collect();
        let short = of(&json!({"query": "根", "hits": rows, "kinds": ["a", "b"]}), 20_000);
        let read: Value = serde_json::from_str(&short).unwrap();
        let kept = read["hits"].as_array().unwrap().len();
        assert!(short.len() <= 20_000 && kept > 20 && kept < 40 && read["hits"][kept - 1]["n"] == kept - 1 && read["kinds"] == json!(["a", "b"]), "{kept}");
        assert!(read["note"].as_str().unwrap().contains(&format!("hits 只留了前 {kept} 项（共 300 项）")));
        // A list inside one row that is too long alone, as a version's paragraphs are.
        let short = of(&json!({"language": "zh", "translation": "en", "sections": [{"id": "S-1", "name": "结果", "paragraphs": rows}]}), 20_000);
        let read: Value = serde_json::from_str(&short).unwrap();
        assert!(short.len() <= 20_000 && read["sections"][0]["paragraphs"].as_array().is_some_and(|rows| rows.len() > 20 && rows.len() < 40) && read["note"].as_str().unwrap().contains("paragraphs 只留了前"));
        // A text that is too long alone: its beginning, and it says how much of it there was. What the tool noted stays.
        let short = of(&json!({"file": "a.txt", "note": "共 1 个文件。", "text": "字".repeat(30_000), "lines": 1}), 20_000);
        let read: Value = serde_json::from_str(&short).unwrap();
        let text = read["text"].as_str().unwrap();
        assert!(short.len() <= 20_000 && text.starts_with("字字") && text.contains("这段文字共 30000 字，这里只有前 ") && read["lines"] == 1);
        assert!(read["note"].as_str().unwrap().starts_with("结果过长，其中 1 段文字只留了开头") && read["note"].as_str().unwrap().ends_with("共 1 个文件。"));
        // A short list beside a long text is left whole: the text is what is cut.
        let short = of(&json!({"pages": [1, 2, 3], "text": "字".repeat(30_000)}), 20_000);
        assert_eq!(serde_json::from_str::<Value>(&short).unwrap()["pages"], json!([1, 2, 3]));
    }
}
