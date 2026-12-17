//! A whole-document check is one user question, even when it takes many batches.
//! Only progress reported by the local citation tools can renew its step budget.
use super::{ChatItem, MAX_CHAT_STEPS};
use serde_json::Value;
use wisp_core::{ai, citecheck, compact};

pub(super) const SAVE: &str = "record_citation_checks";
const STUCK_NOTE: &str = "系统检测到连续多步没有新增或复核完成的记录。说明本批无法保存的具体原因和未完成范围，勿声称已全部检查。";

pub(super) fn stalled() -> String {
    tf!(
        "引文核查未能推进，已暂停。已保存的结果会保留，可用 /citecheck 从未完成处恢复。",
        "Citation checking paused because no new results were saved. Run /citecheck to resume unfinished checks."
    )
}

pub(super) fn reading(name: &str) -> bool {
    matches!(name, "read_manuscript_citations" | "read_citations")
}

fn whole(question: &str) -> bool {
    let Some(command) = question.trim().strip_prefix('/') else { return false };
    let (name, args) = command.split_once(char::is_whitespace).unwrap_or((command, ""));
    name == citecheck::NAME && citecheck::whole(args).is_some()
}

/// A manual resume can be the first turn after reopening an interrupted chat.
/// Do not inherit this behaviour across unrelated questions or a single-sentence check.
pub(super) fn requested(question: &str, earlier: &[ChatItem], resuming: bool) -> bool {
    let more = |s: &str| matches!(s.trim(), "继续" | "继续上次没做完的回答") || s.trim().eq_ignore_ascii_case("continue");
    if !resuming && !more(question) {
        return whole(question);
    }
    earlier
        .iter()
        .rev()
        .find_map(|item| match item {
            ChatItem::User { text, .. } if !more(text) => Some(whole(text)),
            _ => None,
        })
        .unwrap_or(false)
}

#[derive(Default)]
pub(crate) struct Run {
    // The original question remains on the wire. The full transcript stays in Chat::messages.
    prompt: Option<Value>,
    keep_history: bool,
    turn_start: usize,
    advanced_at: usize,
    best: std::collections::HashMap<String, u64>,
    target: Option<String>,
    pending: Option<(u64, u64, u64)>,
    reminders: u8,
}

impl Run {
    pub(super) fn start(active: bool, wire: &[Value]) -> Self {
        Self { prompt: wire.last().filter(|_| active).cloned(), ..Self::default() }
    }

    pub(super) fn active(&self) -> bool {
        self.prompt.is_some()
    }

    pub(super) fn prepare(&self, name: &str, args: &mut Value) {
        if !self.active() || !args.is_object() {
            return;
        }
        if name == SAVE {
            args["deferInvalid"] = Value::Bool(true);
        } else if reading(name) && args["details"] != true && args["numbers"].is_null() {
            args["resume"] = Value::Bool(true);
        } else {
            return;
        }
        // Bound the next batch, not the number of results we accept. Each
        // sentence may itself require checking several different sources.
        if args["limit"].as_u64().is_none_or(|n| n > 5) {
            args["limit"] = Value::from(5);
        }
    }

    pub(super) fn begin_turn(&mut self, wire_len: usize) {
        self.turn_start = wire_len
    }

    pub(super) fn at_limit(&self, steps: usize) -> bool {
        steps.saturating_sub(self.advanced_at) >= MAX_CHAT_STEPS
    }

    pub(super) fn tool_note(&self, steps: usize) -> Option<&'static str> {
        if self.at_limit(steps + 1) {
            return Some(if self.pending() { STUCK_NOTE } else { ai::LAST_STEP_NOTE });
        }
        // Recover before the no-progress limit if the model keeps reading instead
        // of saving or keeps submitting an invalid batch.
        if self.pending() && matches!(steps.saturating_sub(self.advanced_at), 8 | 16) {
            return Some(
                "请立即调用 record_citation_checks 保存当前 citations，哪怕只有一条。不要反复检索同一条。缺证据的如实标为 uncertain，仅提交核实过的摘录。带 review 的复核后填写 reviewed=true 和理由。",
            );
        }
        None
    }

    /// Observe only successful, built-in citation tool results. Repeated reads, duplicate
    /// submissions and toggling a row back into review cannot sustain an endless loop.
    pub(super) fn observe(&mut self, steps: usize, saved: bool, output: &str) -> bool {
        if !self.active() {
            return false;
        }
        let Ok(value) = serde_json::from_str::<Value>(output) else { return false };
        let p = &value["progress"];
        let (Some(target), Some(checked), Some(total), Some(review), Some(done)) = (
            value["manuscript"].as_str().or_else(|| value["paperId"].as_str()),
            p["checked"].as_u64(),
            p["total"].as_u64(),
            p["pendingReview"].as_array(),
            p["finishedReadable"].as_bool(),
        ) else {
            return false;
        };
        let review = review.len() as u64;
        let attention = p["needsAttention"].as_array().map_or(0, Vec::len) as u64;
        if checked.saturating_add(review).saturating_add(attention) > total {
            return false;
        }
        if self.pending.is_some() && self.target.as_deref() != Some(target) {
            return false;
        }
        self.target = Some(target.to_owned());
        self.pending = (!done).then_some((checked, total, review));
        // A failed second pass also exhausts an item, without counting it as checked.
        let score = (checked + attention).saturating_mul(2).saturating_add(review);
        let best = self.best.entry(target.to_owned()).or_default();
        if score <= *best {
            return false;
        }
        *best = score;
        if !saved {
            return false;
        }
        self.advanced_at = steps;
        self.reminders = 0;
        true
    }

    /// The save returns the next batch with all its evidence. Keep the original question
    /// and the entire latest tool exchange together on all three wire protocols.
    pub(super) fn checkpoint(&self, wire: &mut Vec<Value>, profile: &ai::Profile) {
        let Some(prompt) = &self.prompt else { return };
        if self.keep_history || self.turn_start >= wire.len() {
            return;
        }
        let Some(start) = wire[..self.turn_start].iter().rposition(|v| v == prompt) else { return };
        let from = start + 1;
        if from >= self.turn_start {
            return;
        }
        wire.drain(from..self.turn_start);
        compact::unbind_thinking(profile, &[], &mut wire[from..]);
    }

    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Only resume an early answer or an output-length cutoff. A refusal,
    /// another question or a real error must retain the normal stop behaviour.
    pub(super) fn should_resume(&self, turn: &ai::Turn, queued: bool) -> bool {
        self.pending() && !queued && ((turn.calls.is_empty() && turn.runnable()) || matches!(turn.stop.as_str(), "length" | "max_tokens"))
    }

    // Never discard the user's denial when pruning earlier batches.
    pub(super) fn preserve_history(&mut self) {
        self.keep_history = true;
    }

    /// A model's prose about its progress is not proof that the batch was saved.
    /// Limit reminders between real advances, including after a truncated generation.
    pub(super) fn reminder(&mut self, steps: usize) -> Option<String> {
        let (checked, total, review) = self.pending?;
        if self.at_limit(steps) || self.reminders >= 2 {
            return None;
        }
        self.reminders += 1;
        Some(format!(
            "整篇核查还在进行。已保存最终结论 {checked}/{total} 处，待复核 {review} 处。不要停下或请用户回复继续。请立即调用 record_citation_checks 保存未提交的结论，已提交的直接处理返回的下一批。若上次输出过长或批次丢失，用原目标和 resume=true、limit=3 重新读取。证据不足时如实记录 uncertain。直到 progress.finishedReadable=true 再总结。"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(n: u64, review: &[u64], done: bool) -> String {
        json!({"manuscript":"M-1", "progress":{
            "total":155, "checked":n,"pendingReview":review,"finishedReadable":done
        }})
        .to_string()
    }

    fn active() -> Run {
        Run::start(true, &[ai::user_message("/citecheck")])
    }

    #[test]
    fn whole_papers_only_and_explicit_resumes() {
        let ask = |text: &str| ChatItem::User { text: text.into(), images: vec![], prompt: String::new(), files: vec![] };
        for q in ["/citecheck", "/citecheck 全部", "/citecheck P3", "/citecheck [@Test2024]"] {
            assert!(requested(q, &[], false));
            assert!(requested("继续", &[ask(q), ask("继续")], false));
            assert!(requested("Resume previous answer", &[ask(q)], true));
        }
        for q in ["/citecheck Check this sentence [2].", "/cite other text", "hello", "/citecheckOther"] {
            assert!(!requested(q, &[], false));
            assert!(!requested("继续", &[ask("/citecheck"), ask(q)], false));
        }
        let mut ordinary = Run::default();
        assert!(!ordinary.observe(12, true, &report(30, &[], false)));
        assert!(!ordinary.pending() && ordinary.at_limit(MAX_CHAT_STEPS));
    }

    #[test]
    fn only_the_whole_run_enables_recovery_and_limits_the_next_batch() {
        for name in ["read_manuscript_citations", "read_citations", SAVE] {
            let mut args = json!({"limit":20});
            Run::default().prepare(name, &mut args);
            assert_eq!(args, json!({"limit":20}));
            active().prepare(name, &mut args);
            assert_eq!(args["limit"], 5);
            assert_eq!(args[if name == SAVE { "deferInvalid" } else { "resume" }], true);
        }
        let mut detail = json!({"details":true});
        active().prepare("read_citations", &mut detail);
        assert_eq!(detail, json!({"details":true}));
        let mut small = json!({"limit":1});
        active().prepare(SAVE, &mut small);
        assert_eq!(small["limit"], 1);
    }

    #[test]
    fn unsuccessful_reviews_advance_only_once_without_claiming_a_check() {
        let mut run = active();
        assert!(run.observe(10, true, &report(0, &[1], false)));
        let mut output: Value = serde_json::from_str(&report(0, &[], false)).unwrap();
        output["progress"]["needsAttention"] = json!([1]);
        assert!(run.observe(20, true, &output.to_string()));
        assert!(!run.observe(30, true, &output.to_string()));
        assert!(run.reminder(31).unwrap().contains("0/155"));
        assert!(run.at_limit(20 + MAX_CHAT_STEPS));
    }

    #[test]
    fn a_155_citation_run_keeps_going_past_80_and_finishes_reviews() {
        check_155(false);
    }

    #[test]
    fn an_unverifiable_first_quote_cannot_hold_up_the_other_154() {
        check_155(true);
    }

    fn check_155(bad_first: bool) {
        use wisp_core::{model::Paper, store::Store, tools};
        let mut store = Store::in_memory(std::path::Path::new("")).unwrap();
        store
            .add_paper(Paper {
                title: "Root growth".into(),
                authors: "Test, A".into(),
                year: Some(2024),
                abstract_text: "This study describes root development.".into(),
                ..Default::default()
            })
            .unwrap();
        let draft = store.create_manuscript("Review", "en").unwrap();
        let body = (1..=155).map(|n| format!("Observation {n} concerns root development [@Test2024].")).collect::<Vec<_>>().join("\n\n");
        store.save_section_body(&draft.sections[0].id, &body).unwrap();
        let mut call = |name: &str, args: Value| {
            tools::call_in(&mut store, &Default::default(), name, &args, &|_| panic!("offline"), &|_| panic!("offline")).unwrap()
        };
        let mut batch = call("read_manuscript_citations", json!({"manuscript": draft.id,"resume":true,"limit":5}));
        let mut run = active();
        assert!(!run.observe(1, false, &tools::output_text(&batch)));
        assert_eq!(batch["progress"]["total"], 155);
        let mut step = 1;
        let mut resumed = false;
        while run.pending() {
            step += 1;
            assert!(!run.at_limit(step) && step < 50);
            let results = batch["citations"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| {
                    let n = row["n"].as_u64().unwrap();
                    let verdict = if matches!(n, 71 | 77) { "uncertain" } else { "supported" };
                    let quote = if bad_first && n == 1 { "invalid quotation" } else { "root development" };
                    json!({"n":n,"verdict":verdict,"reviewed":row["review"].is_object(),"reason":"Checked the abstract",
                       "evidence":[{"source":1,"page":0,"quote":quote}]})
                })
                .collect::<Vec<_>>();
            let mut args = json!({"manuscript":draft.id,"revision":batch["revision"],"results":results,"limit":20});
            run.prepare(SAVE, &mut args);
            batch = call(SAVE, args);
            assert!(run.observe(step, true, &tools::output_text(&batch)));
            if bad_first && step == 2 {
                assert_eq!(batch["deferred"], json!([1]));
                assert_eq!(batch["citations"][0]["n"], 6);
            }
            if batch["citations"][0]["n"] == 81 {
                step += 1;
                let answer = ai::Turn { message: ai::assistant_message("回复继续"), calls: vec![], stop: "stop".into() };
                assert!(run.should_resume(&answer, false));
                let note = run.reminder(step).unwrap();
                if bad_first {
                    assert!(note.contains("77/155") && note.contains("待复核 3"));
                } else {
                    assert!(note.contains("78/155") && note.contains("待复核 2"));
                }
                resumed = true;
            }
        }
        assert!(resumed && step > MAX_CHAT_STEPS && run.reminder(step + 1).is_none());
        assert_eq!(batch["progress"]["checked"], if bad_first { 154 } else { 155 });
        assert_eq!(batch["progress"]["needsAttention"], if bad_first { json!([1]) } else { json!([]) });
        assert_eq!(batch["progress"]["complete"], !bad_first);
        assert_eq!(batch["progress"]["finishedReadable"], true);
        assert_eq!(batch["progress"]["counts"]["uncertain"], 2);
        assert_eq!(batch["progress"]["pendingReview"], json!([]));
    }

    #[test]
    fn no_infinite_retry_on_duplicate_or_invalid_results() {
        let mut run = active();
        let report = report(80, &[71, 77], false);
        assert!(!run.observe(1, false, &report));
        assert!(run.reminder(2).is_some());
        assert!(!run.observe(3, true, &report));
        assert!(run.reminder(4).is_some());
        assert!(!run.observe(5, true, "invalid result"));
        assert!(run.reminder(6).is_none());
        for n in 7..MAX_CHAT_STEPS {
            assert!(!run.observe(n, n % 2 == 0, &report))
        }
        assert!(run.tool_note(8).unwrap().contains(SAVE));
        assert_eq!(run.tool_note(MAX_CHAT_STEPS - 1), Some(STUCK_NOTE));
        assert!(run.at_limit(MAX_CHAT_STEPS));
    }

    #[test]
    fn only_early_answers_or_length_cutoffs_resume() {
        let mut run = active();
        let answer = |reason: &str| ai::Turn { message: ai::assistant_message("回复继续"), calls: vec![], stop: reason.into() };
        assert!(!run.should_resume(&answer("end"), false));
        run.observe(1, false, &report(80, &[], false));
        for stop in ["end", "stop", "length", "max_tokens"] {
            assert!(run.should_resume(&answer(stop), false));
            assert!(!run.should_resume(&answer(stop), true));
        }
        for stop in ["refusal", "content_filter", "model_context_window_exceeded"] {
            assert!(!run.should_resume(&answer(stop), false));
        }
        assert!(run.observe(22, true, &report(90, &[], false)));
        assert!(run.tool_note(23).is_none());
        assert_eq!(Run::default().tool_note(23), Some(ai::LAST_STEP_NOTE));
        run.observe(25, true, &report(155, &[], true));
        assert!(!run.should_resume(&answer("end"), false));
    }

    #[test]
    fn unavailable_sources_do_not_keep_a_finished_run_alive() {
        let mut run = active();
        assert!(!run.observe(1, false, &report(150, &[], true)));
        assert!(run.reminder(2).is_none());
    }

    #[test]
    fn checkpoints_preserve_question_and_complete_latest_tool_exchange() {
        for protocol in [ai::Protocol::OpenAI, ai::Protocol::Responses, ai::Protocol::Anthropic] {
            let profile = ai::Profile { protocol, ..Default::default() };
            let mut wire = vec![ai::user_message("earlier"), ai::assistant_message("answer"), ai::user_message("/citecheck")];
            let mut run = Run::start(true, &wire);
            let start = wire.clone();
            for n in 1..=50 {
                wire.push(ai::assistant_message("previous batch"));
                run.begin_turn(wire.len());
                let call = match protocol {
                    ai::Protocol::Responses => json!({"type":"function_call","call_id":"call","name":SAVE}),
                    ai::Protocol::OpenAI => json!({"role":"assistant","tool_calls":[{"id":"call"}]}),
                    ai::Protocol::Anthropic => json!({"role":"assistant","content":[{"type":"tool_use","id":"call"}]}),
                };
                wire.push(call.clone());
                let output = report(n, &[], false);
                assert!(run.observe(n as usize, true, &output));
                run.checkpoint(&mut wire, &profile);
                wire.extend(ai::tool_results(protocol, &[("call".into(), output.clone(), false)]));
                assert_eq!(&wire[..start.len()], &start);
                assert_eq!(wire[start.len()], call);
                assert_eq!(compact::results(protocol, &wire), vec![output.as_str()]);
            }
            run.preserve_history();
            wire.push(ai::user_message("declined"));
            run.begin_turn(wire.len());
            wire.push(ai::assistant_message("another answer"));
            let before = wire.clone();
            run.checkpoint(&mut wire, &profile);
            assert_eq!(wire, before);
        }
    }
}
