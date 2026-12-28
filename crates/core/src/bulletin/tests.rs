use super::*;
use crate::time::now_iso;
use crate::model::Paper;
use crate::sources::Found;
use serde_json::json;

fn store(name: &str) -> Store {
    let dir = std::env::temp_dir().join(format!("wisp-bulletin-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Store::in_memory(&dir).unwrap()
}

fn paper(title: &str, doi: &str, abstract_text: &str) -> Paper {
    Paper { title: title.into(), doi: doi.into(), abstract_text: abstract_text.into(), authors: "Zhang, T; Li, W".into(), year: Some(2026), ..Default::default() }
}

/// Papers a search brought at a moment.
fn bring(store: &mut Store, at: &str, papers: Vec<Paper>) -> Vec<String> {
    let (batch, result) = store.import_batch("S1", "检索", Found { papers, ..Default::default() }, 10, true).unwrap();
    store.db.execute("UPDATE import_batches SET started_at = ?1 WHERE id = ?2", params![at, batch.id]).unwrap();
    result.added.into_iter().map(|p| p.id).collect()
}

fn at(day: u32, hour: u32) -> String {
    use chrono::TimeZone;
    iso(Local.with_ymd_and_hms(2026, 12, day, hour, 0, 0).unwrap().timestamp_millis())
}

fn issue(level: Level, from: &str, to: &str) -> Bulletin {
    Bulletin { id: crate::model::new_id("BU"), level, from: from.into(), to: to.into(), title: level.label().to_string(), ..Default::default() }
}

#[test]
fn an_issue_is_due_once_in_each_unit_of_the_calendar() {
    // 2026-12-21 is a Monday.
    assert!(due(Level::Weekly, None, &at(21, 8)));
    assert!(!due(Level::Weekly, Some(&at(21, 8)), &at(27, 23)));
    assert!(due(Level::Weekly, Some(&at(27, 23)), &at(28, 0)));
    assert!(!due(Level::Daily, Some(&at(21, 0)), &at(21, 23)));
    assert!(due(Level::Daily, Some(&at(21, 23)), &at(22, 0)));
    assert!(!due(Level::Yearly, Some(&at(1, 0)), &at(31, 23)));
    // A clock set back.
    assert!(!due(Level::Daily, Some(&at(22, 0)), &at(21, 0)));
}

#[test]
fn a_longer_level_is_made_of_the_shorter_and_the_gaps_are_filled() {
    let mut quiet = issue(Level::Daily, &at(22, 8), &at(23, 8));
    quiet.quiet = true;
    let all = [issue(Level::Daily, &at(21, 8), &at(22, 8)), quiet, issue(Level::Daily, &at(25, 8), &at(26, 8))];
    let (issues, gaps) = cover(&all, Level::Weekly, &at(21, 8), &at(28, 8));
    assert_eq!(issues.len(), 3);
    // The quiet day says that nothing came; the two no issue covers are read anew.
    assert_eq!(gaps, [(at(23, 8), at(25, 8)), (at(26, 8), at(28, 8))]);
    // With no week made, a month goes down to the days.
    let (issues, gaps) = cover(&all, Level::Monthly, &at(21, 8), &at(28, 8));
    assert_eq!((issues.len(), gaps.len()), (3, 2));
    assert_eq!(cover(&all, Level::Daily, &at(21, 8), &at(22, 8)).1, [(at(21, 8), at(22, 8))]);
}

const REPLY: &str = r#"```json
{"title": "转换效率到了 74%", "summary": "一篇新文献报道效率为 74.2% [N1]。另一篇说有 99.9% [N1]。",
 "agree": [{"text": "[N1] 支持原来的说法。", "new": ["N1"], "held": ["LIB1"]}, {"text": "没有对照的一条 [N1]。", "new": ["N1"], "held": ["LIB9"]}],
 "shake": [{"text": "[N1] 在低温下得到相反的结果。", "new": ["N1"], "held": ["LIB1"], "quote": "Conversion fell at low temperature", "heldQuote": "Conversion does not depend on temperature"},
           {"text": "引句对不上 [N1]。", "new": ["N1"], "held": ["LIB1"], "quote": "This was never written anywhere", "heldQuote": "Conversion does not depend on temperature"}],
 "fresh": [{"text": "只有一篇 [N1]。", "new": ["N1"]}],
 "first": {"paper": "N1", "why": "它直接检验了你的前提 [N7]。"}}
```"#;

#[test]
fn what_does_not_hold_against_the_papers_is_left_out() {
    let mut store = store("reply");
    store.import_records(vec![paper("Conversion of plastids at any temperature", "10.1234/held", "Conversion does not depend on temperature in our hands.")]).unwrap();
    bring(&mut store, &at(22, 9), vec![paper("Conversion of plastids revisited", "10.1234/new", "Conversion fell at low temperature. The efficiency was 74.2% overall.")]);
    let info = LibraryInfo { topic: "plastid conversion".into(), bulletins: vec![Level::Weekly], ..Default::default() };
    let ask = Ask { model: &|_, words| { assert!(words.contains("[N1] Conversion of plastids revisited") && words.contains("[LIB1] Conversion of plastids at any temperature")); Ok(REPLY.into()) }, name: "m", x: None, fetch: &|_| Err("no".into()) };
    let made = make(&mut store, &info, Level::Weekly, "zh", &at(28, 8), &ask).unwrap();
    // 74 is no figure of the paper, 74.2 is: the title is the program's then, and the sentence with 99.9 is gone.
    assert_eq!(made.title, "新到 1 篇");
    assert_eq!(made.summary, "一篇新文献报道效率为 74.2% [1]。");
    assert_eq!((made.agree.len(), made.shake.len(), made.fresh.len()), (1, 1, 0));
    assert_eq!(made.shake[0].held, [1]);
    assert_eq!(made.first.as_ref().unwrap().why, "它直接检验了你的前提。");
    assert_eq!((made.number, made.came, made.read, made.papers.len(), made.held.len()), (1, 1, 1, 1, 1));
    assert_eq!(made.papers[0].basis, "abstract");
    // Kept, and the next is not due before the next week.
    assert_eq!(store.bulletins(None).unwrap(), std::slice::from_ref(&made));
    assert!(due_levels(&store, &info, &at(30, 8)).unwrap().is_empty());
    assert!(made.markdown().contains("松动") && made.html("库", "#6A4CC6").contains("<mark>"));
}

#[test]
fn nothing_new_asks_no_model_and_is_not_listed() {
    let mut store = store("quiet");
    let info = LibraryInfo { bulletins: vec![Level::Daily], ..Default::default() };
    let ask = Ask { model: &|_, _| panic!("asked"), name: "m", x: None, fetch: &|_| Err("no".into()) };
    assert!(make(&mut store, &info, Level::Daily, "zh", &at(28, 8), &ask).unwrap().quiet);
    assert!(store.bulletins(None).unwrap().is_empty());
    assert_eq!(due_levels(&store, &info, &at(28, 20)).unwrap(), []);
    assert_eq!(due_levels(&store, &info, &at(29, 8)).unwrap(), [Level::Daily]);
}

#[test]
fn a_week_reads_its_days_and_not_their_papers_again() {
    let mut store = store("rollup");
    let abstract_text = "Conversion fell at low temperature in every line we grew.";
    bring(&mut store, &at(22, 9), vec![paper("Conversion of plastids revisited", "10.1234/new", abstract_text)]);
    let info = LibraryInfo { bulletins: vec![Level::Daily, Level::Weekly], ..Default::default() };
    let day = Ask { model: &|_, _| Ok(r#"{"title": "低温下转换变慢", "summary": "新文献看了低温 [N1]。", "first": {"paper": "N1", "why": "先读它。"}}"#.into()), name: "m", x: None, fetch: &|_| Err("no".into()) };
    make(&mut store, &info, Level::Daily, "zh", &at(23, 8), &day).unwrap();
    bring(&mut store, &at(24, 9), vec![paper("Stomata at dawn", "10.1234/late", "Stomata open before the light comes.")]);
    let week = Ask {
        model: &|_, words| {
            assert!(words.contains("## 日报") && words.contains("新文献看了低温 [N2]。"), "{words}");
            // The day's paper is given by its title, the one no day covers with its abstract.
            assert!(!words.contains(abstract_text) && words.contains("Stomata open before"));
            Ok(r#"{"title": "两件事", "summary": "一件是低温 [N2]，一件是气孔 [N1]。"}"#.into())
        },
        name: "m",
        x: None,
        fetch: &|_| Err("no".into()),
    };
    let made = make(&mut store, &info, Level::Weekly, "zh", &at(28, 8), &week).unwrap();
    assert_eq!((made.came, made.read, made.made_from.clone()), (2, 1, vec![(Level::Daily, 1)]));
    assert_eq!(made.summary, "一件是低温 [1]，一件是气孔 [2]。");
    assert_eq!(made.papers[0].title, "Conversion of plastids revisited");
    assert_eq!(made.papers[0].basis, "abstract");
}

#[test]
fn a_paper_spoken_of_on_x_comes_in_and_is_marked() {
    let mut store = store("x");
    let mut info = LibraryInfo { topic: "roots".into(), bulletins: vec![Level::Weekly], ..Default::default() };
    info.x = xposts::Watch { on: true, handles: vec!["alice".into()], words: String::new() };
    let post = |request: &crate::ai::HttpRequest| {
        assert_eq!(request.body["tools"][0]["allowed_x_handles"], json!(["alice"]));
        let text = json!({"posts": [{"url": "https://x.com/alice/status/1", "handle": "alice", "paper": "https://arxiv.org/abs/2612.01234", "title": "", "note": "根的一篇新预印本"}, {"url": "https://x.com/alice/status/2", "handle": "alice", "paper": "", "title": "", "note": "在聊开会"}]}).to_string();
        Ok(json!({"citations": ["https://x.com/i/status/1", "https://x.com/i/status/2"], "output": [{"type": "message", "content": [{"text": text}]}], "usage": {"server_side_tool_usage_details": {"x_posts_fetched": 9}}}))
    };
    let xml = "<feed><entry><id>http://arxiv.org/abs/2612.01234v1</id><title>Roots that remember</title><summary>Roots remember drought.</summary><published>2026-12-20T00:00:00Z</published></entry></feed>";
    let now = now_iso();
    let ask = Ask { model: &|_, words| { assert!(words.contains("@alice")); Ok(r#"{"title": "根会记住干旱", "summary": "一篇预印本 [N1]。"}"#.into()) }, name: "m", x: Some(AskX { key: "k".into(), post: &post }), fetch: &|_| Ok(xml.into()) };
    let made = make(&mut store, &info, Level::Weekly, "zh", &now, &ask).unwrap();
    assert_eq!((made.came, made.posts, made.talk.len()), (1, 9, 1));
    assert_eq!(made.papers[0].by, ["alice"]);
    // It waits in 筛选 as what a search brings does.
    assert_eq!(store.inbox().unwrap().len(), 1);
}

#[test]
fn a_program_reads_the_issues() {
    let root = std::env::temp_dir().join(format!("wisp-bulletin-tools-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let info = crate::libraries::create(&root, "库", "", "blue").unwrap();
    let no = |_: &str| -> Result<String, String> { Err("no".into()) };
    let ask = |name: &str, args: serde_json::Value| crate::tools::call(&root, name, &args, &no, &|_| Err("no".into()));
    assert!(ask("read_bulletin", json!({})).unwrap_err().contains("还没有出过简报"));
    let mut store = Store::open(&info.dir).unwrap();
    store.save_bulletin(&issue(Level::Weekly, &at(14, 8), &at(21, 8))).unwrap();
    store.save_bulletin(&issue(Level::Daily, &at(21, 8), &at(22, 8))).unwrap();
    assert_eq!(ask("list_bulletins", json!({})).unwrap()["total"], 2);
    assert_eq!(ask("read_bulletin", json!({})).unwrap()["level"], "daily");
    assert!(ask("read_bulletin", json!({"level": "weekly"})).unwrap()["markdown"].as_str().unwrap().starts_with("# 周报"));
    assert!(ask("list_bulletins", json!({"level": "hourly"})).is_err());
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn what_was_published_years_ago_is_no_news() {
    let mut store = store("older");
    let mut old = paper("Plastids, a classic", "10.1234/old", "Known for long.");
    old.year = Some(2012);
    let ids = bring(&mut store, &at(22, 9), vec![paper("Plastids this year", "10.1234/now", "Found just now."), old]);
    assert_eq!(store.arrivals(&at(21, 0), &at(28, 0)).unwrap(), [ids[0].clone()]);
    let info = LibraryInfo { topic: "plastids".into(), ..Default::default() };
    let material = material::gather(&store, &info, Level::Weekly, "zh", &at(21, 0), &at(28, 0), Default::default()).unwrap();
    assert_eq!((material.came, material.older, material.news.len()), (1, 1, 1));
    assert!(material.issue().method().contains("另有 1 篇是往年发表的"));
}

#[test]
fn a_summary_may_say_what_a_paper_it_names_says() {
    let mut store = store("named");
    let mut held = paper("Plastids do not change within two days", "10.1234/held", "No plastid changed within 48 hours.");
    (held.authors, held.year) = ("Ito, K; Sugi, M".into(), Some(2023));
    store.import_records(vec![held]).unwrap();
    bring(&mut store, &at(22, 9), vec![paper("Plastids change fast", "10.1234/new", "Plastids changed within 14 hours.")]);
    let info = LibraryInfo { topic: "plastids".into(), ..Default::default() };
    let answer = r#"{"title": "变化可以很快", "summary": "[N1] 在 14 小时内看到变化，而 Ito 2023 在 48 小时内没有看到。有人说是 77 小时 [N1]。"}"#;
    let ask = Ask { model: &|_, _| Ok(answer.into()), name: "m", x: None, fetch: &|_| Err("no".into()) };
    let made = make(&mut store, &info, Level::Weekly, "zh", &at(28, 0), &ask).unwrap();
    assert_eq!(made.summary, "[1] 在 14 小时内看到变化，而 Ito 2023 在 48 小时内没有看到。");
}

#[test]
fn what_a_week_held_against_the_library_stands_in_its_month() {
    let mut store = store("carried");
    store.import_records(vec![paper("Conversion of plastids at any temperature", "10.1234/held", "Conversion does not depend on temperature in our hands.")]).unwrap();
    bring(&mut store, &at(22, 9), vec![paper("Conversion of plastids revisited", "10.1234/new", "Conversion fell at low temperature.")]);
    let info = LibraryInfo { topic: "plastid conversion".into(), ..Default::default() };
    let shake = |quote: &str| format!(r#"{{"title": "低温", "summary": "看低温 [N1]。", "shake": [{{"text": "[N1] 相反。", "new": ["N1"], "held": ["LIB1"], "quote": "{quote}", "heldQuote": "Conversion does not depend on temperature"}}]}}"#);
    let answers = [shake("Conversion fell at low temperature"), shake("Conversion of plastids revisited")];
    let ask = |answer: &str, level, now: &str, store: &mut Store| make(store, &info, level, "zh", now, &Ask { model: &|_, _| Ok(answer.into()), name: "m", x: None, fetch: &|_| Err("no".into()) }).unwrap();
    assert_eq!(ask(&answers[0], Level::Weekly, &at(28, 8), &mut store).shake.len(), 1);
    // The month was handed the week's words and the paper's title: the title it quotes is no finding, the week's quotation is.
    let month = ask(&answers[1], Level::Monthly, &at(28, 9), &mut store);
    assert_eq!((month.shake.len(), month.shake[0].quote.as_str()), (1, "Conversion fell at low temperature"));
}
