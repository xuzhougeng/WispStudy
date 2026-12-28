//! The ranking table's panel, reading the files before the first request, and the final vote.
use super::{Do, Find, Shown, guest_colour};
use crate::app::{Cmd, Workspace};
use crate::draft;
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::roundtable::{Roundtable, ranking::{self, MIN_MODELS}};

/// Compare the mean against each criterion's own maximum. Wrap on smaller panes.
fn score_breakdown(means: [f64; 4]) -> Div {
    let en = crate::i18n::is_english();
    div().flex().flex_wrap().gap(px(10.)).children(ranking::RUBRIC.iter().zip(means).map(|(criterion, mean)| {
        let share = (mean as f32 / criterion.max as f32).clamp(0., 1.);
        div().flex().flex_col().flex_1().min_w(text_px(133.)).gap(px(4.))
            .child(div().flex().items_center().justify_between().gap(px(4.)).text_size(text_px(11.5))
                .child(div().text_color(Theme::text_secondary()).child(criterion.label(en)))
                .child(div().text_color(Theme::text()).child(format!("{mean:.2}/{}", criterion.max))))
            .child(div().h(px(4.)).rounded_full().bg(Theme::line())
                .child(div().h_full().w(relative(share)).rounded_full().bg(Theme::accent())))
    }))
}

impl Workspace {
    pub(crate) fn ranking_selected(&self) -> bool {
        self.home.roundtable.as_ref().is_some_and(|s| s.reviewers.is_some())
    }

    fn ranking_files(&self) -> bool {
        self.home.files.len() >= 2 && self.home.files.iter().all(|p| p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf") || ext.eq_ignore_ascii_case("docx")))
            && self.home.pastes.is_empty() && self.home.attachments.is_empty() && self.home.attaching == 0
    }

    pub(crate) fn ranking_ready(&self) -> bool {
        self.ranking_files() && self.home.roundtable.as_ref().is_some_and(|s| !s.reading && s.reviewers.as_ref().is_some_and(|ids| ids.len() >= MIN_MODELS))
    }

    pub(crate) fn ranking_panel(&self, ids: &[String], cx: &mut Context<Self>) -> Div {
        let profiles = self.settings.profiles();
        let ready: Vec<_> = profiles.iter().filter(|p| p.missing().is_none()).collect();
        let n = ready.iter().filter(|p| ids.contains(&p.id)).count();
        let label = tf!("已选 {} 个模型 · 至少 3 个 · 稿件文字将发送给所有选中模型", "{} selected · 3 minimum · All selected models receive the manuscripts’ text", n);
        div().flex().flex_col().gap(px(5.)).px(px(4.)).text_size(text_px(12.)).text_color(Theme::text_secondary())
            .child(div().flex().items_center().gap(px(6.)).child(div().flex_1().min_w_0().when(n < MIN_MODELS, |d| d.text_color(Theme::warning())).child(label))
                .child(ui::ghost_button("rank-settings", Some("settings-gear"), Some(t("打开设置").into())).h(text_px(23.)).on_click(self.on(Cmd::OpenSettings(crate::settings::SettingsPage::Ai), cx))))
            .child(div().id("rank-profiles").max_h(text_px(98.)).overflow_y_scroll().flex().flex_wrap().gap(px(5.)).children(ready.into_iter().map(|p| {
                let checked = ids.contains(&p.id);
                div().id(SharedString::from(format!("rank-{}", p.id))).flex().items_center().gap(px(5.)).px(px(8.)).h(text_px(26.)).rounded(px(6.)).cursor_pointer()
                    .bg(if checked { Theme::accent_soft() } else { Theme::bg_sunken() }).text_color(if checked { Theme::accent() } else { Theme::text_secondary() })
                    .hover(|s| s.opacity(0.8)).when(checked, |d| d.child(ui::icon("check", 12., Theme::accent())))
                    .child(div().min_w_0().truncate().child(p.labelled())).on_click(self.on(Cmd::Draft(draft::Do::Reviewer(p.id.clone())), cx))
            })))
    }

    pub(crate) fn begin_ranking(&mut self, focus: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ranking_files() { return self.fail(t(ranking::PAPERS), cx) }
        let Some(setup) = self.home.roundtable.as_mut().filter(|s| !s.reading) else { return };
        let Some(ids) = &setup.reviewers else { return };
        let profiles: Vec<_> = self.settings.profiles().into_iter().filter(|p| ids.contains(&p.id)).collect();
        if profiles.len() != ids.len() || ranking::panel(&profiles).len() != profiles.len() || profiles.len() < MIN_MODELS {
            return self.fail(t(ranking::MODELS), cx);
        }
        setup.reading = true;
        let selected = ids.clone();
        let paths = self.home.files.clone();
        let files = paths.clone();
        let language = if crate::i18n::is_english() { "en" } else { "zh" };
        let question = focus.clone();
        let work = cx.background_executor().spawn(async move {
            let mut manuscripts = vec![];
            for file in files {
                let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let pages = wisp_core::fulltext::file_pages(&file).map_err(|why| format!("{name} · {}", crate::i18n::reasons(&why)))?;
                let body = pages.join("\n\n");
                if body.trim().is_empty() { return Err(format!("{name} · {}", t("这份稿件里没有读出文字。"))) }
                manuscripts.push((name, body));
            }
            Roundtable::rank(&profiles, manuscripts, &question, language).map_err(|why| t(&why).to_string())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| {
                let Some(setup) = this.home.roundtable.as_mut().filter(|s| s.reading) else { return };
                setup.reading = false;
                cx.notify();
                // Never send a stale selection after editing the box or leaving the page during extraction.
                if setup.reviewers.as_ref() != Some(&selected) || !this.home.open || this.lib.is_some() || this.home.files != paths || !this.ranking_files() || this.home.input.read(cx).text().trim() != focus { return }
                match result {
                    Ok(run) => this.open_table(run, window, cx),
                    Err(why) => this.fail(why, cx),
                }
            }).ok();
        }).detach();
        cx.notify();
    }

    pub(super) fn ranking_rows(&self, rows: &mut Vec<AnyElement>, shown: Shown, cx: &mut Context<Self>) {
        let Some(rt) = self.lib.as_ref().and_then(|lib| lib.roundtable.as_ref()) else { return };
        let run = &rt.run;
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_secondary()).child(words);
        let paper = |i: usize| {
            let entry = &run.papers[i];
            div().text_size(text_px(13.)).line_height(text_px(20.)).text_color(Theme::text()).child(format!("M{}  {}", i + 1, entry.name))
                .when(entry.excerpt, |d| d.child(ui::chip(t("节选"), Theme::warning(), Theme::bg_sunken())))
        };
        if shown == Shown::Overview {
            self.roundtable_doing(rows);
            rows.push(quiet(run.plan.question.clone()).into_any_element());
            let rubric = ranking::RUBRIC.iter().map(|c| format!("{} {}", c.label(crate::i18n::is_english()), c.max)).collect::<Vec<_>>();
            rows.push(quiet(rubric.join(" · ")).into_any_element());
            for i in 0..run.papers.len() { rows.push(paper(i).into_any_element()) }
            for guest in &run.guests {
                rows.push(quiet(format!("{}  {}", guest.name, guest.intro)).text_color(guest_colour(guest.id)).into_any_element());
            }
            return;
        }
        rows.push(quiet(run.ranking_rule().into()).into_any_element());
        rows.push(quiet(run.guests.iter().map(|g| format!("{}  {}", g.name, g.role)).collect::<Vec<_>>().join("   ·   ")).into_any_element());
        rows.push(quiet(t("各项显示复评均分。点击模型的初评 → 复评分数查看评语。").into()).into_any_element());
        let (Some(first), Some(last)) = (run.rounds.first(), run.rounds.last()) else { return };
        for row in &rt.standings {
            let i = row.paper;
            let title = div().flex().items_center().gap(px(10.)).text_size(text_px(13.)).font_weight(FontWeight::MEDIUM)
                .child(quiet(format!("#{}", row.rank)))
                .child(ui::chip(row.grade, Theme::accent(), Theme::accent_soft()).flex_none())
                .child(paper(i).flex_1().min_w_0())
                .child(div().flex_none().text_color(Theme::text()).child(tf!("综合分 {:.2}", "Overall {:.2}", row.mean)));
            let scores = div().flex().flex_wrap().items_center().gap(px(6.)).children(last.speeches.iter().map(|s| {
                let initial = first.speeches.iter().find(|a| a.guest == s.guest).and_then(|a| a.scores.get(i)).map_or_else(|| "–".to_owned(), |v| v.total().to_string());
                let detail = s.scores[i].detail(crate::i18n::is_english());
                let tip = if detail.is_empty() { s.by.clone() } else { format!("{}\n{detail}", s.by) };
                div().id(SharedString::from(format!("rank-vote-{i}-{}", s.guest))).px(px(7.)).py(px(4.)).rounded(px(5.)).bg(Theme::bg_sunken()).text_color(guest_colour(s.guest)).text_size(text_px(12.))
                    .cursor_pointer().hover(|s| s.bg(Theme::hover())).tooltip(ui::tip(tip))
                    .child(format!("R{}  {} → {}", s.guest, initial, s.scores[i].total()))
                    .on_click(self.on(Cmd::Roundtable(Do::Find(Find::Speech(last.n, s.guest))), cx))
            })).child(quiet(tf!("分差 {}", "Spread {}", row.high - row.low)));
            rows.push(div().flex().flex_col().gap(px(10.)).py(px(9.)).border_b_1().border_color(Theme::line())
                .child(title).children(row.means.map(score_breakdown)).child(scores).into_any_element());
        }
        rows.push(quiet(ranking::SCALE.into()).into_any_element());
    }
}
