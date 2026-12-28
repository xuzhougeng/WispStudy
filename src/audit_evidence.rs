//! A type filter and one evidence view, shared by the list, arrow keys and the narrow layout.
//! Pair rows use the rule's actual correspondence, never a zip of independently sorted excerpts.
//! Older records without an unambiguous pairing still show both grids. Never chart a partial column.

use super::{Checking, Cmd, Do, Lead, Reading, Workspace, audit, band_colour, block_grid, cells, fold_line, reading_colour, screen, t, text_px, Theme, ui};
use crate::theme::MONO_FONT;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::audit::{copies, digits};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Ordered, Shared, Tail, Relation, Distribution, Statistics, Workbook, Reordered, Formula, Other,
}

impl Group {
    const ALL: [Self; 10] = [Self::Ordered, Self::Reordered, Self::Formula, Self::Shared, Self::Tail, Self::Relation, Self::Distribution, Self::Statistics, Self::Workbook, Self::Other];

    fn label(self) -> &'static str {
        match self {
            Self::Ordered => "原序重复",
            Self::Shared => "相同数值",
            Self::Reordered => "重排同值",
            Self::Formula => "公式搜索",
            Self::Workbook => "工作簿公式",
            Self::Tail => "尾数相同",
            Self::Relation => "固定关系",
            Self::Distribution => "数字分布",
            Self::Statistics => "统计核对",
            Self::Other => "其他",
        }
    }

    pub(super) fn of(lead: &Lead) -> Self {
        match lead.kind.as_str() {
            "reordered" => Self::Reordered,
            "formula_search" => Self::Formula,
            _ if lead.priority() == audit::Priority::Workbook => Self::Workbook,
            _ if lead.priority() == audit::Priority::Ordered => Self::Ordered,
            "last_digit" | "benford" | "decimal_consistency" | "rounding" => Self::Distribution,
            "stats_labels" | "stats_internal" | "stats_recompute" | "grim" => Self::Statistics,
            "fixed_relation" => Self::Relation,
            "copied_across_sheets" | "copied_values" => match screen::likeness(&lead.kind, &lead.target, &lead.detail).map(|(name, _)| name) {
                Some("尾数相同") => Self::Tail,
                Some("整十差值" | "差值对应" | "比例对应") => Self::Relation,
                Some("数值相同") => Self::Shared,
                _ => Self::Other,
            },
            _ => Self::Other,
        }
    }
}

type Cell = (String, String);
type Pair = [Cell; 2];

fn equal(a: &str, b: &str) -> bool {
    a == b || matches!((cells::Dec::read(a), cells::Dec::read(b)), (Some(x), Some(y)) if x.reduced() == y.reduced())
}

fn address(excerpt: &screen::Excerpt, col: usize, row: &screen::Lined) -> String {
    let Some(head) = excerpt.columns.get(col) else { return String::new() };
    if head.at.is_empty() { return format!("{}[{}]", head.name, row.at) }
    if excerpt.sideways {
        let at = head.at.trim_start_matches("第 ").trim_end_matches(" 行");
        format!("{}{at}", row.at)
    } else { format!("{}{}", head.at, row.at) }
}

/// Old records kept the cells but lost their partners. For shared values the rule listed every
/// combination. Reconstruct tails only if every marked cell has exactly one possible counterpart.
fn old_matches(lead: &Lead, group: Group) -> Vec<Pair> {
    let [left, right] = lead.sides.as_slice() else { return vec![] };
    if !matches!(group, Group::Shared | Group::Tail) || lead.marked > audit::EVIDENCE { return vec![] }
    let marked = |excerpt: &screen::Excerpt| {
        let mut cells = vec![];
        for row in &excerpt.rows {
            for (c, (value, mark)) in row.cells.iter().enumerate() {
                if *mark == 2 { cells.push((address(excerpt, c, row), value.trim().to_owned())) }
            }
        }
        cells
    };
    let (a, b) = (marked(&left.excerpt), marked(&right.excerpt));
    if a.len() + b.len() != lead.marked { return vec![] }
    let mut pairs = vec![];
    let mut used = vec![false; b.len()];
    for x in a {
        let mut found = false;
        let key = copies::tail_key(&x.1, 6);
        for (j, y) in b.iter().enumerate() {
            if group == Group::Tail {
                if x.1 == y.1 || key.is_none() || key != copies::tail_key(&y.1, 6) { continue }
                if found || used[j] { return vec![] }
            } else if x.1 != y.1 { continue }
            if pairs.len() == audit::EVIDENCE / 2 { return vec![] }
            pairs.push([x.clone(), y.clone()]);
            found = true;
            used[j] = true;
        }
        if !found { return vec![] }
    }
    if used.contains(&false) { return vec![] }
    pairs
}

/// A same-table match must have a known axis. An equal value in a third row is not another pairing.
fn pairs(lead: &Lead) -> Vec<Pair> {
    if !lead.pairs.is_empty() { return lead.pairs.clone() }
    let group = Group::of(lead);
    let Some(excerpt) = &lead.excerpt else { return old_matches(lead, group) };
    let cols: Vec<_> = excerpt.columns.iter().enumerate().filter(|(_, h)| h.flagged).map(|(n, _)| n).collect();
    let cell = |r: &screen::Lined, c: usize| {
        let value = &r.cells.get(c)?.0;
        cells::number(value)?;
        Some((address(excerpt, c, r), value.clone()))
    };
    if group == Group::Relation && lead.detail.contains("个对应列均保持同一差值") {
        let rows: Vec<_> = excerpt.rows.iter().filter(|r| r.cells.iter().any(|(_, m)| *m == 2)).collect();
        let [a, b] = rows.as_slice() else { return vec![] };
        return cols.into_iter()
            .filter_map(|c| Some([cell(a, c)?, cell(b, c)?])).collect()
    }
    if let [a, b] = cols.as_slice() && (lead.kind == "fixed_relation" || lead.detail.contains("逐行") || group == Group::Tail) {
        return excerpt.rows.iter().filter(|row| [a, b].iter().all(|c| row.cells.get(**c).is_some_and(|v| v.1 > 0)))
            .filter_map(|row| Some([cell(row, *a)?, cell(row, *b)?]))
            .filter(|[x, y]| group != Group::Tail || copies::shared_tail(&x.1, &y.1) >= 5).collect()
    }
    vec![]
}

/// A histogram uses the test's counts (including its treatment of dropped trailing zeros). Reconstruct
/// for a record from before counts were kept only when every cell of the tested column is still there.
fn counts(lead: &Lead) -> Option<Vec<usize>> {
    if !matches!(lead.kind.as_str(), "last_digit" | "benford") { return None }
    let values = if lead.digits.len() == 10 { lead.digits.clone() } else {
        if lead.evidence.len() != lead.marked { return None }
        let numeric: Vec<_> = lead.evidence.iter().filter(|(_, v)| cells::number(v).is_some()).map(|(_, v)| v.trim().to_string()).collect();
        if lead.kind == "last_digit" { digits::last_digit_test(&numeric)?.digits } else { digits::benford_test(&numeric)?.digits }
    };
    (values.len() == 10 && values.iter().any(|n| *n > 0)).then_some(values)
}

fn distribution(lead: &Lead, counts: &[usize]) -> Div {
    let first = lead.kind == "benford";
    let total = counts.iter().map(|n| *n as f64).sum::<f64>();
    let expected = |i: usize| if first { (1. + 1. / i as f64).log10() } else { 0.1 };
    let range = usize::from(first)..10;
    let scale = range.clone().map(|i| expected(i).max(counts[i] as f64 / total)).fold(0., f64::max);
    let peak = range.clone().map(|i| counts[i] as f64 / total - expected(i)).fold(0., f64::max);
    let line = || div().h(px(2.)).bg(Theme::warning());
    let columns = range.map(|i| {
        let share = counts[i] as f64 / total;
        let high = share - expected(i) == peak;
        let height = (96. * share / scale) as f32;
        let guide = (96. * expected(i) / scale) as f32;
        let color = if high { Theme::accent() } else { Theme::accent().opacity(0.42) };
        div().id(("audit-digit", i)).flex().flex_col().flex_1().min_w_0().items_center().gap(px(5.))
            .tooltip(ui::tip(tf!("数字 {i} · {} 次，实际 {:.1}%，期望 {:.1}%", "Digit {i} · {} observations, {:.1}% observed, {:.1}% expected", counts[i], share * 100., expected(i) * 100.)))
            .child(div().relative().flex().flex_col().items_center().justify_end().h(px(124.)).w_full().border_b_1().border_color(Theme::line_strong())
                .child(div().when(guide >= height && guide < height + 20., |d| d.mb(px(guide - height + 2.))).text_size(text_px(11.5)).text_color(if high { Theme::accent() } else { Theme::text_secondary() }).child(counts[i].to_string()))
                .child(div().w(relative(0.6)).max_w(px(42.)).h(px(height)).rounded_t(px(3.)).bg(color))
                .child(line().absolute().left(px(1.)).right(px(1.)).bottom(px(guide))))
            .child(div().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(i.to_string()))
    });
    div().flex().flex_col().gap(px(8.)).p(px(14.)).border_1().border_color(Theme::line()).rounded(px(8.))
        .child(div().flex().flex_wrap().items_center().gap(px(8.)).text_size(text_px(12.)).text_color(Theme::text_secondary())
            .child(div().size(px(9.)).rounded(px(2.)).bg(Theme::accent())).child(tf!("实际次数 · n = {total}", "Observed count · n = {total}"))
            .child(div().flex_1()).child(line().w(px(16.))).child(t(if first { "本福特期望" } else { "均匀期望 10%" })))
        .child(div().flex().children(columns))
}

/// A repeated decimal fragment is counted only among readings with a decimal point.
fn fragments(lead: &Lead) -> Option<Div> {
    if lead.kind != "decimal_consistency" || lead.marked != lead.evidence.len() { return None }
    let mut bins = std::collections::BTreeMap::new();
    let mut total = 0;
    for (_, s) in &lead.evidence {
        if cells::number(s).is_some() && let Some((_, fraction)) = s.trim().split_once('.') {
            *bins.entry(fraction).or_insert(0) += 1;
            total += 1;
        }
    }
    if total == 0 { return None }
    let mut bins: Vec<_> = bins.into_iter().collect();
    bins.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    Some(div().flex().flex_col().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::text_secondary())
        .child(tf!("最常见的小数部分 · 共 {total} 个小数", "Most common fractional parts · {total} decimal values"))
        .children(bins.iter().take(5).map(|(part, n)| div().flex().items_center().gap(px(8.))
            .child(div().font_family(MONO_FONT).child(format!(".{part}")))
            .child(div().flex_1().h(px(9.)).bg(Theme::bg_sunken()).child(div().h_full().w(relative(*n as f32 / total as f32)).bg(Theme::accent())))
            .child(format!("{n}/{total}")))))
}

fn source(run: &audit::Auditing, file: usize, table: &str) -> String {
    let place = run.sheet(file, table).map_or(String::new(), |s| if s.worksheet == table { s.range.clone() } else { format!("{} {}", s.worksheet, s.range) });
    format!("{} · {table} {place}", run.file_name(file))
}

fn title(lead: &Lead) -> String {
    if lead.priority() == audit::Priority::Workbook { return format!("{} · {}", lead.table, lead.target) }
    if lead.matched.is_some() { return lead.target.clone() }
    if lead.sides.is_empty() { return lead.table.clone() }
    lead.sides.iter().map(|s| s.table.as_str()).collect::<Vec<_>>().join(" ↔ ")
}

// Jump only when the same two source columns occur on both sides. Repeated values can change which
// observations are paired, so check the addresses on each side separately, not pair indices.
fn linked_stretch(ordered: &Lead, other: &Lead) -> Option<usize> {
    if other.kind != "reordered" || other.cut || ordered.cut || ordered.stretches.is_empty()
        || ordered.sides.len() != 2 || other.sides.len() != 2
        || ordered.sides.iter().zip(&other.sides).any(|(a, b)| a.file != b.file || a.table != b.table) { return None }
    let mut start = 0usize;
    for (i, length) in ordered.stretches.iter().enumerate() {
        let end = start.checked_add(*length)?;
        let group = ordered.pairs.get(start..end)?;
        if (0..2).all(|side| group.iter().any(|p| other.pairs.iter().any(|q| p[side].0 == q[side].0))) { return Some(i) }
        start = end;
    }
    None
}

fn subtype(lead: &Lead) -> &'static str {
    let group = Group::of(lead);
    match group {
        Group::Tail | Group::Reordered | Group::Formula => group.label(),
        Group::Relation if lead.kind != "fixed_relation" => screen::likeness(&lead.kind, &lead.target, &lead.detail).map_or(group.label(), |v| v.0),
        Group::Ordered if lead.sides.is_empty() => "表内原序重复",
        Group::Ordered => "跨表连续重复",
        Group::Shared if !lead.sides.is_empty() => "跨表同值",
        _ => cells::kind_label(&lead.kind),
    }
}

impl Workspace {
    pub(super) fn audit_leads(&self, ck: &Checking, width: f32, notices: Vec<AnyElement>, cx: &mut Context<Self>) -> Div {
        let run = &ck.run;
        let entries = ck.entries();
        let exploration = &run.exploration;
        let wide = width >= 720.;
        let list_width = if wide { (width * 0.29).clamp(238., 338.) } else { width - 1. };
        let order = ck.order();
        let current = ck.current.and_then(|id| run.lead(id)).filter(|l| !l.cut);
        let list_only = !wide && (ck.list_only || current.is_none());
        let groups = std::iter::once(None).chain(Group::ALL.map(Some)).enumerate().filter_map(|(i, group)| {
            let n = entries.iter().filter(|l| !l.cut && group.is_none_or(|g| g == Group::of(l))).count();
            if n == 0 && group.is_some() { return None }
            let active = ck.group == group;
            Some(div().id(("audit-filter", i)).flex().items_center().gap(px(6.)).h(text_px(26.)).px(px(8.)).rounded(px(6.)).cursor_pointer()
                .text_size(text_px(12.)).text_color(if active { Theme::accent() } else { Theme::text_secondary() })
                .when(active, |d| d.bg(Theme::accent_soft()).font_weight(FontWeight::MEDIUM)).hover(|s| s.bg(Theme::hover()))
                .child(t(group.map_or("全部", Group::label))).child(n.to_string()).on_click(self.on(Cmd::Audit(Do::Filter(group)), cx)))
        }).collect::<Vec<_>>();
        // Give the wrapping strip its actual pane width during measurement, including in split view.
        let filters = div().flex().flex_none().w(px(width)).flex_wrap().content_start().items_center().gap(px(4.))
            .px(px(12.)).py(px(7.)).border_b_1().border_color(Theme::line())
            .when(!wide && current.is_some(), |d| d.child(ui::secondary_button("audit-list-toggle", t(if list_only { "查看证据" } else { "线索列表" })).h(text_px(26.)).on_click(self.on(Cmd::Audit(Do::List), cx))))
            .children(groups)
            .when(ck.exploring || width < 800., |d| d.child(div().flex_none().w(px(width - 24.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary())
                .child(t(if ck.exploring { audit::EXPLORATORY } else { audit::DISCLAIMER }))));
        let mut panes = div().flex().flex_1().min_h_0().min_w_0();
        if wide || list_only {
            let rows = order.iter().filter_map(|id| run.lead(*id)).map(|lead| self.audit_entry(ck, lead, cx)).collect::<Vec<_>>();
            let struck: Vec<_> = entries.iter().filter(|lead| lead.cut).collect();
            let list = div().id("audit-entries").flex().flex_col().flex_none().w(px(list_width)).h_full().overflow_y_scroll().track_scroll(&ck.list).p(px(8.))
                .when(wide, |d| d.border_r_1().border_color(Theme::line())).children(rows)
                .when(!struck.is_empty(), |d| d.child(div().flex().flex_none().p(px(8.)).child(fold_line("audit-struck", tf!("已划掉 {}", "Struck out {}", struck.len()), ck.struck).on_click(self.on(Cmd::Audit(Do::Struck), cx)))))
                .when(ck.struck, |d| d.children(struck.iter().map(|l| self.audit_entry(ck, l, cx))))
                .when(ck.exploring && exploration.left_out > 0, |d| d.child(div().p(px(8.)).text_size(text_px(12.)).text_color(Theme::text_secondary())
                    .child(tf!("另有 {} 条探索性线索未列出。", "{} additional exploratory leads omitted.", exploration.left_out))))
                .when(!ck.exploring && run.left_out > 0, |d| d.child(div().p(px(8.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(tn!("另有 {n} 条较弱的线索没有列出。", "{n} were not listed.", run.left_out, "weaker lead"))));
            panes = panes.child(list);
        }
        if !list_only {
            let room = (width - if wide { list_width } else { 0. } - 42.).clamp(160., 940.);
            let content = div().flex().flex_none().flex_col().w(px(room)).gap(px(14.)).children(notices)
                .when_some(current, |d, lead| d.child(self.audit_evidence(ck, lead, room, cx)))
                .when(current.is_none(), |d| d.child(div().text_color(Theme::text_secondary()).child(t("已划掉全部线索"))))
                .when(ck.exploring && exploration.compared > 0, |d| d.child(div().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_secondary())
                    .child(tf!("重排搜索比较了 {} 对列。", "Tested {} column pairs. ", exploration.compared))
                    .child(t("每列取 8 至 64 个数，至少匹配 8 对，包含至少 5 种不同取值，覆盖两侧各一半。尝试斜率 ±1、±2、±0.5，每对列保留同值和匹配最多的一条公式，两类分别按不同取值数优先展示前 24 条。"))
                    .when(exploration.limited, |d| d.child(t("本次只搜索了部分列对。")))))
                .when(!ck.exploring, |d| d.child(div().flex().flex_wrap().items_center().gap(px(10.)).pt(px(12.)).border_t_1().border_color(Theme::line())
                    .child(fold_line("audit-about", tn!("筛查了 {n} 张表", "{n} screened", run.sheets.len(), "table"), ck.about).on_click(self.on(Cmd::Audit(Do::About), cx)))
                    .child(div().flex_1())
                    .when(!ck.busy() && current.is_some(), |d| d.child(ui::secondary_button("audit-digest", t("让助手写核查说明")).tooltip(ui::tip(t("划掉的线索不会交过去。每一条都请对照原始记录再下判断。"))).on_click(self.on(Cmd::Audit(Do::Digest), cx))))))
                .when(ck.about, |d| d.child(div().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(t("单位换算、四舍五入、派生的统计表都会留下同样的痕迹。")).child(t("每张表查了什么、没有做什么，在「数据表」里。"))));
            panes = panes.child(div().id("audit-evidence").flex_1().min_w_0().h_full().overflow_y_scroll().track_scroll(&ck.detail).flex().items_start().justify_center().py(px(16.)).child(content));
        }
        div().flex().flex_col().flex_1().min_h_0().child(filters).child(panes)
    }

    fn audit_entry(&self, ck: &Checking, lead: &Lead, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = lead.id;
        let selected = ck.current == Some(id);
        let fresh = !ck.exploring && lead.open() && !lead.seen && !selected;
        let status = if lead.reading == Reading::Unread { t(lead.strength()) } else { t(lead.reading.label()) };
        let ink = if lead.reading == Reading::Unread { band_colour(lead.score) } else { reading_colour(lead.reading) };
        let name = title(lead);
        let tip = if lead.priority() == audit::Priority::Workbook { name.clone() } else { format!("{name} · {}", lead.target) };
        let priority = lead.open() && lead.priority() == audit::Priority::Ordered;
        div().id(("audit-entry", id)).flex().flex_none().flex_col().gap(px(3.)).px(px(9.)).py(px(8.)).rounded(px(6.)).text_size(text_px(12.))
            .when(selected, |d| d.bg(Theme::accent_soft())).hover(|s| s.bg(Theme::hover()))
            .when(!lead.cut, |d| d.cursor_pointer().on_click(self.on(Cmd::Audit(Do::Detail(id)), cx)))
            .child(div().flex().items_center().gap(px(7.))
                .child(div().flex_none().w(text_px(super::NUMBER_W)).text_color(if selected { Theme::accent() } else { Theme::text_secondary() }).font_weight(FontWeight::MEDIUM).child(format!("T{id}")))
                .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(if selected { Theme::accent() } else { Theme::text() }).when(lead.cut, |d| d.line_through()).child(t(subtype(lead))))
                .when(fresh, |d| d.child(div().size(px(5.)).rounded_full().bg(Theme::accent())))
                .when(priority, |d| d.child(div().flex_none().text_size(text_px(11.)).text_color(Theme::accent()).child(t("优先核对"))))
                .when(!lead.cut && !priority && !ck.exploring, |d| d.child(div().flex_none().text_size(text_px(11.)).text_color(ink).child(status)))
                .when(!lead.cut && lead.matched.is_some(), |d| d.child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_secondary()).child(tf!("{} 对", "{} pairs", lead.pairs.len()))))
                .when(lead.cut, |d| d.child(ui::icon_action(("audit-restore", id), "undo-2", Theme::text_secondary(), t("恢复这条线索")).on_click(self.on(Cmd::Audit(Do::Cut(id, false)), cx)))))
            .child(div().id(("audit-entry-name", id)).truncate().text_color(Theme::text_secondary()).tooltip(ui::tip(tip)).child(SharedString::from(ui::one_line(&name))))
    }

    fn audit_evidence(&self, ck: &Checking, lead: &Lead, width: f32, cx: &mut Context<Self>) -> Div {
        let (run, id) = (&ck.run, lead.id);
        let sources = if lead.sides.is_empty() { source(run, lead.file, &lead.table) } else {
            lead.sides.iter().map(|s| source(run, s.file, &s.table)).collect::<Vec<_>>().join("\n")
        };
        let place = if lead.sides.is_empty() { format!("{} · {}", lead.table, lead.target) } else { title(lead) };
        let head = div().flex().flex_col().gap(px(5.))
            .child(div().flex().items_center().gap(px(8.))
                .child(div().min_w_0().flex_1().text_size(text_px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(format!("T{id}  {}", t(subtype(lead)))))
                .when(lead.open() && lead.priority() == audit::Priority::Ordered, |d| d.child(ui::chip(t("优先核对"), Theme::accent(), Theme::accent_soft())))
                .when(ck.exploring, |d| d.child(ui::chip(t("探索 · 不计分"), Theme::text_secondary(), Theme::bg_sunken())))
                .when(!ck.exploring, |d| d.child(ui::chip(t(lead.strength()), band_colour(lead.score), Theme::bg_sunken())))
                .when(lead.reading != Reading::Unread, |d| d.child(ui::chip(t(lead.reading.label()), reading_colour(lead.reading), Theme::bg_sunken())))
                .child(ui::icon_action(("audit-lead-hand", id), "quote", Theme::text_secondary(), t("把这条线索交给对话")).on_click(self.on(Cmd::Audit(Do::Hand(Some(id))), cx)))
                .child(ui::icon_action(("audit-lead-cut", id), "x", Theme::text_secondary(), t("划掉（X）：核对过了，或者不必看；交给对话或复制时不带它")).on_click(self.on(Cmd::Audit(Do::Cut(id, true)), cx))))
            .child(self.selectable(format!("audit-lead-title-{id}"), place, cx).text_size(text_px(14.)).font_weight(FontWeight::MEDIUM).line_height(text_px(21.)).text_color(Theme::text()))
            .child(self.selectable(format!("audit-lead-place-{id}"), sources, cx).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_secondary()));
        let pairs = pairs(lead);
        let selected = ck.pair.and_then(|at| pairs.get(at));
        let mut body = div().flex().flex_col().gap(px(12.)).child(head);
        if let Some(spec) = &lead.matched {
            let n = pairs.len();
            let coverage = |side: usize| {
                let total = spec.sizes[side];
                let table = lead.sides.get(side).map_or("", |source| source.table.as_str());
                let label = format!("{table} · {}", spec.columns[side]);
                let share = n as f32 / total.max(n).max(1) as f32;
                div().flex().flex_col().flex_1().gap(px(5.)).min_w_0()
                    .child(div().flex().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::text_secondary())
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(if side == 0 { "A" } else { "B" }))
                        .child(div().id(("audit-coverage", side)).min_w_0().flex_1().truncate().tooltip(ui::tip(label.clone())).child(label))
                        .child(div().flex_none().text_color(Theme::text()).child(format!("{n} / {total}"))))
                    .child(div().h(px(5.)).rounded_full().bg(Theme::line()).child(div().h_full().rounded_full().w(relative(share)).bg(Theme::accent())))
            };
            body = body.child(div().flex().flex_col().gap(px(9.)).p(px(12.)).bg(Theme::bg_sunken()).rounded(px(7.))
                .child(div().flex().flex_wrap().items_center().gap(px(8.)).text_size(text_px(12.)).text_color(Theme::text_secondary())
                    .child(t(if spec.sizes.iter().any(|size| *size > n) { "允许重排 · 选取子集" } else { "允许重排 · 全部匹配" }))
                    .child(div().flex_1())
                    .child(tf!("匹配到 {} 种不同取值", "{} distinct values matched", spec.distinct))
                    .child(t("每个单元格只用一次")))
                .child(div().flex().gap(px(20.)).child(coverage(0)).child(coverage(1))));
        }
        if !pairs.is_empty() {
            body = body.child(self.audit_pairs(ck, lead, &pairs, width, cx));
        } else if let Some(bins) = counts(lead) {
            body = body.child(distribution(lead, &bins));
        } else if let Some(bars) = fragments(lead) {
            body = body.child(bars);
        }
        if let Some(block) = &lead.block { body = body.child(block_grid(format!("audit-block-{id}").into(), block)) }
        let long = !pairs.is_empty() && (lead.matched.is_some() || lead.detail.chars().count() > 110 || matches!(Group::of(lead), Group::Shared | Group::Tail) || lead.detail.contains("像是"));
        if long {
            body = body.child(div().flex().child(fold_line("audit-rule", t("规则说明").to_string(), ck.rule).on_click(self.on(Cmd::Audit(Do::Rule), cx))));
        }
        if !long || ck.rule {
            body = body.child(self.selectable(format!("audit-lead-detail-{id}"), lead.detail.clone(), cx).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text()));
        }
        if !lead.reason.is_empty() || !lead.check.is_empty() {
            for (label, words, key) in [("模型", &lead.reason, "reason"), ("该核对", &lead.check, "check")] {
                if words.is_empty() { continue }
                body = body.child(div().flex().items_start().gap(px(8.))
                    .child(div().flex_none().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_secondary()).child(t(label)))
                    .child(self.selectable(format!("audit-lead-{key}-{id}"), words.clone(), cx).flex_1().min_w_0().text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text())));
            }
        }
        if let Some(note) = lead.note.checked_sub(1).and_then(|at| run.brief.as_ref()?.notes.get(at)) {
            body = body.child(div().flex().items_start().gap(px(8.)).pl(px(10.)).border_l_2().border_color(Theme::line_strong())
                .child(self.selectable(format!("audit-lead-note-{id}"), format!("N{} {}", lead.note, note.says), cx).flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()))
                .children(note.page.filter(|_| note.found).map(|page| self.audit_page_chip(format!("audit-lead-note-page-{id}").into(), page, note.quote.clone(), cx))));
        }
        if lead.excerpt.is_none() && lead.sides.is_empty() { return body }
        body = body.child(div().flex().items_center().child(fold_line("audit-cells", tf!("原表摘录 · 标记 {} 格", "Source excerpts · {} marked cells", lead.marked), ck.cells).on_click(self.on(Cmd::Audit(Do::Cells), cx))));
        if !ck.cells { return body }
        if let Some((_, means)) = screen::likeness(&lead.kind, &lead.target, &lead.detail) {
            body = body.child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(t(means)));
        }
        if let Some(excerpt) = &lead.excerpt {
            body = body.child(grid(format!("audit-excerpt-{id}"), excerpt, selected, None));
        }
        let across = width >= 620. && lead.sides.len() == 2;
        body.child(div().flex().gap(px(12.)).when(!across, |d| d.flex_col()).children(lead.sides.iter().enumerate().map(|(n, side)| {
            div().flex().min_w_0().flex_col().gap(px(6.)).when(across, |d| d.flex_1())
                .child(div().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(side.table.clone()))
                .child(grid(format!("audit-side-{id}-{n}"), &side.excerpt, selected, Some(n)))
        })))
    }

    fn audit_pairs(&self, ck: &Checking, lead: &Lead, pairs: &[Pair], width: f32, cx: &mut Context<Self>) -> Div {
        let group = Group::of(lead);
        let names = if lead.matched.is_some() { ("A", "B") } else if let [a, b] = lead.sides.as_slice() { (&a.table[..], &b.table[..]) } else { lead.target.split_once(" ↔ ").unwrap_or(("A", "B")) };
        let clipped = pairs.len() >= audit::EVIDENCE / 2 || lead.marked > lead.evidence.len() || (lead.pairs.is_empty() && lead.excerpt.as_ref().is_some_and(|e| e.more_rows > 0));
        let mut start = 0usize;
        let mut ranges = vec![];
        for length in lead.stretches.iter().copied().filter(|n| *n > 0) {
            let end = start.saturating_add(length).min(pairs.len());
            if start >= end { break }
            ranges.push(start..end);
            start = end;
        }
        let related = if group == Group::Ordered {
            ck.run.exploration.leads.iter().find(|l| linked_stretch(lead, l) == Some(ck.stretch)).map(|l| (l.id, 0, "查看重排匹配"))
        } else if group == Group::Reordered {
            ck.run.leads.iter().find_map(|l| linked_stretch(l, lead).map(|i| (l.id, i, "查看原序重复")))
        } else { None };
        let selector = (ranges.len() > 1 || related.is_some()).then(|| div().flex().flex_wrap().items_center().gap(px(6.)).children(ranges.iter().enumerate().map(|(i, r)| {
            let extent = |side: usize| format!("{}:{}", pairs[r.start][side].0, pairs[r.end-1][side].0);
            let active = i == ck.stretch;
            div().id(("audit-stretch", i)).flex().items_center().rounded(px(5.)).px(px(8.)).py(px(4.)).border_1()
                .border_color(if active { Theme::accent() } else { Theme::line() }).text_size(text_px(12.))
                .text_color(if active { Theme::accent() } else { Theme::text_secondary() }).cursor_pointer()
                .when(active, |d| d.bg(Theme::accent_soft())).hover(|s| s.bg(Theme::hover()))
                .child(format!("{} ↔ {}  ·  {}", extent(0), extent(1), r.len()))
                .on_click(self.on(Cmd::Audit(Do::Stretch(i)), cx))
        })).when_some(related, |d, (id, stretch, label)| d.child(div().flex_1()).child(
            ui::secondary_button("audit-related", t(label)).h(text_px(27.)).on_click(self.on(Cmd::Audit(Do::CompareOrder(id, stretch)), cx))
        )));
        let range = ranges.get(ck.stretch).cloned().unwrap_or(0..pairs.len());
        let base = range.start;
        let pairs = &pairs[range];
        let count = pairs.len();
        let ratio = lead.detail.contains("固定比值") || screen::likeness(&lead.kind, &lead.target, &lead.detail).is_some_and(|(label, _)| label == "比例对应");
        let label = match group {
            Group::Reordered | Group::Formula => lead.matched.as_ref().map_or(String::new(), |m| m.equation.clone()),
            Group::Tail => t("高亮相同的尾数").to_string(),
            Group::Relation => t(if ratio { "右值除以左值" } else { "右值减左值" }).to_string(),
            Group::Ordered => tf!("原序对照 · {} / {count} 对相同", "In order · {} of {count} equal", pairs.iter().filter(|[a,b]| equal(&a.1, &b.1)).count()),
            Group::Shared => {
                let values = pairs.iter().map(|[a, _]| a.1.trim()).collect::<std::collections::HashSet<_>>().len();
                tf!("{values} 个值 · {count} 种对应", "{values} distinct values · {count} matches")
            }
            _ => tn!("同值配对 · {n} 对", "{n} with equal values", count, "pair"),
        };
        let headers = div().flex().items_center().gap(px(8.)).px(px(12.)).py(px(8.)).text_color(Theme::text_secondary()).text_size(text_px(12.)).bg(Theme::bg_sunken())
            .child(div().flex_1().min_w_0().child(names.0.to_string())).child(div().flex_none().child(label))
            .child(div().flex_1().min_w_0().text_right().child(names.1.to_string()));
        let rows = pairs.iter().enumerate().map(|(n, [a,b])| {
            let n = n + base;
            let same = equal(&a.1, &b.1);
            let tail = if group == Group::Tail { copies::shared_tail(&a.1, &b.1) } else { 0 };
            let exception = !same && group == Group::Ordered;
            let colour = if exception { Theme::warning() } else { Theme::accent() };
            let link = if group == Group::Formula { "→".into() } else if group == Group::Relation {
                match (cells::number(&a.1), cells::number(&b.1)) {
                    (Some(x), Some(y)) if ratio && x != 0. && (y/x).is_finite() => format!("×{}", copies::general(y/x, 6)),
                    _ if ratio => "—".into(),
                    (Some(x), Some(y)) => format!("{}{}", if y > x { "+" } else { "" }, copies::general(y-x, 6)),
                    _ => "↔".into(),
                }
            } else if same { "=".into() } else if tail > 0 { tf!("{tail} 位", "{tail} digits") } else { "≠".into() };
            let line = || div().flex_1().h(px(1.)).bg(colour.opacity(0.34));
            let side = |(at, value): &Cell, right: bool| {
                let start = if tail == 0 { value.len() } else {
                    value.char_indices().rev().filter(|(_, c)| c.is_ascii_digit()).nth(tail-1).map_or(0, |(i, _)| i)
                };
                div().flex().flex_1().min_w_0().items_center().gap(px(9.)).when(right, |d| d.flex_row_reverse())
                    .child(div().flex_none().text_size(text_px(11.5)).text_color(Theme::text_secondary()).child(at.clone()))
                    .child(div().flex_1())
                    .child(div().flex().flex_none().font_family(MONO_FONT).text_size(text_px(13.)).text_color(Theme::text())
                        .child(value[..start].to_string())
                        .when(tail > 0, |d| d.child(div().bg(Theme::found()).child(value[start..].to_string()))))
            };
            div().id(("audit-match", n)).flex().flex_none().items_center().gap(px(10.)).h(text_px(31.)).px(px(12.)).border_t_1().border_color(Theme::line())
                .when(exception, |d| d.bg(Theme::note())).when(ck.pair == Some(n), |d| d.bg(Theme::accent_soft()))
                .cursor_pointer().hover(|s| s.bg(Theme::hover())).tooltip(ui::tip(t("在原表摘录中突出这一对，再点取消")))
                .child(side(a, false))
                .child(div().flex().w(relative(0.28)).items_center().gap(px(8.)).child(line())
                    .child(div().flex_none().text_size(text_px(12.)).text_color(colour).font_weight(FontWeight::SEMIBOLD).child(link)).child(line()))
                .child(side(b, true)).on_click(self.on(Cmd::Audit(Do::Pair(n)), cx))
        });
        let chars = pairs.iter().flatten().map(|(at,v)| at.chars().count() + v.chars().count()).max().unwrap_or(0);
        let min = (f32::from(text_px(8.)) * chars as f32 * 2. + 90.) / 0.72;
        div().flex().flex_col().gap(px(6.)).children(selector)
            .child(div().id(SharedString::from(format!("audit-pairs-{}-{}", lead.id, base))).overflow_scroll().max_h(text_px(388.)).rounded(px(7.)).border_1().border_color(Theme::line())
                .child(div().flex().flex_col().w(px((width-2.).max(min))).child(headers).children(rows)))
            .when(clipped, |d| d.child(div().text_size(text_px(11.5)).text_color(Theme::text_secondary()).child(t("仅展示已保存的部分配对"))))
    }
}

fn grid(key: String, excerpt: &screen::Excerpt, selected: Option<&Pair>, side: Option<usize>) -> Stateful<Div> {
    let Some(pair) = selected else { return super::excerpt_grid(key.into(), excerpt) };
    let mut copy = excerpt.clone();
    for row in &mut copy.rows {
        for c in 0..row.cells.len() {
            let at = address(excerpt, c, row);
            if pair.iter().enumerate().any(|(i, cell)| side.is_none_or(|n| i == n) && cell.0 == at) { row.cells[c].1 = 3 }
        }
    }
    super::excerpt_grid(key.into(), &copy)
}

#[cfg(test)]
mod tests {
    use super::{Checking, Group, Lead, Reading, audit::{Auditing, Sided}, counts, equal, pairs, screen};

    #[test]
    fn workbook_evidence_is_distinct_from_an_equation_fitted_to_the_values() {
        let leads = ["formula_search", "formula_cache", "formula_break", "random_formula", "last_digit"].into_iter().enumerate()
            .map(|(n, kind)| Lead { id: n + 1, kind: kind.into(), table: "Data".into(), target: "E4".into(), ..Default::default() }).collect();
        let mut ck = Checking::new(Auditing { leads, ..Default::default() }, None);
        ck.group = Some(Group::Workbook);
        assert_eq!(ck.order(), [2, 3, 4]);
        let first = ck.run.lead(2).unwrap();
        assert_eq!(super::title(first), "Data · E4");
        assert_eq!(first.strength(), "人工核对");
        assert_eq!(Group::of(&ck.run.exploration.leads[0]), Group::Formula);
        ck.strike(2, true);
        assert_eq!(ck.order(), [3, 4]);
    }

    #[test]
    fn filtering_and_striking_keep_the_selection_in_the_visible_list() {
        let mut leads: Vec<_> = ["copied_values", "last_digit", "benford", "stats_labels"].into_iter().enumerate()
            .map(|(n, kind)| Lead { id: n + 1, kind: kind.into(), ..Default::default() }).collect();
        leads[0].detail = "两组数值逐行完全相同".into();
        leads[1].reading = Reading::Explained;
        let mut ck = Checking::new(Auditing { leads, ..Default::default() }, None);
        assert_eq!(Group::of(&ck.run.leads[0]), Group::Ordered);
        assert_eq!(ck.order(), [1, 3, 4, 2]);
        ck.group = Some(Group::Distribution);
        ck.select(ck.current);
        assert_eq!(ck.order(), [3, 2]);
        assert_eq!(ck.current, Some(3));
        ck.pair = Some(1);
        ck.strike(3, true);
        assert_eq!((ck.current, ck.pair), (Some(2), None));
        ck.strike(2, true);
        assert_eq!((ck.group, ck.current), (None, Some(1)));
        ck.group = Some(Group::Ordered);
        ck.strike(3, false);
        assert_eq!((ck.group, ck.current), (None, Some(3)));
        assert_eq!(ck.order(), [1, 3, 4]);
    }

    #[test]
    fn review_and_exploration_keep_their_own_filter_cuts_and_record() {
        use super::super::Shown;
        let leads = vec![
            Lead { id: 1, kind: "stats_internal".into(), score: 95., ..Default::default() },
            Lead { id: 2, kind: "fixed_relation".into(), score: 99., target: "fit".into(), ..Default::default() },
            Lead { id: 3, kind: "copied_across_sheets".into(), score: 45., stretches: vec![10], ..Default::default() },
            Lead { id: 4, kind: "copied_across_sheets".into(), detail: "2 对行在两张表之间逐格成同一倍数".into(), ..Default::default() },
            // The same readings in two tables are no search: they stay with the review.
            Lead { id: 5, kind: "copied_across_sheets".into(), detail: "高精度数值在两张表里完全相同".into(), ..Default::default() },
        ];
        let mut ck = Checking::new(Auditing { leads, ..Default::default() }, None);
        assert_eq!((ck.current, ck.order()), (Some(3), vec![3, 1, 5]));
        assert_eq!((ck.run.score(), ck.run.unseen(), Group::of(&ck.run.leads[2])), (95., 3, Group::Shared));
        assert!(!ck.record().contains("fit"));
        ck.group = Some(Group::Ordered);
        ck.show(Shown::Explore);
        assert_eq!(ck.order(), [2, 4]);
        assert!(ck.record().contains("fit") && !ck.record().contains("- T3 "));
        ck.strike(2, true);
        assert_eq!(ck.current, Some(4));
        assert!(!ck.record().contains("fit"));
        ck.show(Shown::Tables);
        ck.show(Shown::Leads);
        assert_eq!((ck.group, ck.current), (Some(Group::Ordered), Some(3)));
        assert_eq!(ck.run.counts(), (3, 0, 0));
        ck.show(Shown::Explore);
        assert_eq!(ck.current, Some(4));
        ck.strike(2, false);
        assert_eq!((ck.current, ck.order()), (Some(2), vec![2, 4]));
    }

    #[test]
    fn reordered_cells_link_only_to_their_own_stretch_and_files() {
        use super::linked_stretch;
        let pair = |x: &str, y: &str| [(x.into(), "2".into()), (y.into(), "2".into())];
        let sides = vec![Sided::default(), Sided { file: 1, ..Default::default() }];
        let ordered = Lead { pairs: vec![pair("P101", "T201"), pair("Q301", "U401"), pair("Q302", "U402")],
            stretches: vec![1, 2], sides: sides.clone(), ..Default::default() };
        let mut search = Lead { kind: "reordered".into(), pairs: vec![pair("Q301", "U402")], sides, ..Default::default() };
        assert_eq!(linked_stretch(&ordered, &search), Some(1));
        search.sides[1].file = 2;
        assert_eq!(linked_stretch(&ordered, &search), None);
    }

    #[test]
    fn a_partial_column_needs_the_original_digit_counts() {
        let evidence = (1..13).flat_map(|i| (0..10).map(move |d| (format!("A{}", 10*i+d), format!("{i}.{d}")))).collect();
        let mut lead = Lead { kind: "last_digit".into(), marked: 120, evidence, ..Default::default() };
        assert_eq!(counts(&lead), Some(vec![12; 10]));
        lead.evidence.pop();
        assert_eq!(counts(&lead), None);
        lead.digits = vec![12; 10];
        assert_eq!(counts(&lead), Some(vec![12; 10]));
    }

    #[test]
    fn saved_sides_match_by_value_and_never_guess_between_tied_tails() {
        let side = |values: &[&str]| {
            let columns = vec![screen::Headed { at: "B".into(), flagged: true, ..Default::default() }];
            let rows = values.iter().enumerate().map(|(i, v)| screen::Lined {
                at: (i + 1).to_string(), cells: vec![(v.to_string(), 2)], gap: false,
            }).collect();
            Sided { excerpt: screen::Excerpt { columns, rows, ..Default::default() }, ..Default::default() }
        };
        let mut lead = Lead { kind: "copied_across_sheets".into(), detail: "数值完全相同".into(), marked: 5,
            sides: vec![side(&["1.123456", "2.456789"]), side(&["2.456789", "1.123456", "1.123456"])], ..Default::default() };
        let found = pairs(&lead);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0][1].0, "B2");
        lead.detail = "末尾 6 位相同，只差一个短小数".into();
        lead.sides[1] = side(&["3.456789", "4.123456", "5.123456"]);
        assert!(pairs(&lead).is_empty());
        lead.sides[1] = side(&["3.456789", "4.123456"]);
        assert!(pairs(&lead).is_empty());
        lead.marked = 4;
        assert_eq!(pairs(&lead).len(), 2);
    }

    #[test]
    fn old_excerpts_keep_row_identity_and_decimal_precision() {
        let columns = ["B", "C"].map(|at| screen::Headed { at: at.into(), flagged: true, ..Default::default() }).to_vec();
        let rows = [["1", ""], ["", "1"], ["2.0", "2"]].into_iter().enumerate().map(|(n, values)| screen::Lined {
            at: (n+1).to_string(), cells: values.map(|value| (value.to_string(), 2)).to_vec(), gap: false,
        }).collect();
        let lead = Lead { kind: "copied_values".into(), detail: "逐行完全相同".into(), excerpt: Some(screen::Excerpt { columns, rows, ..Default::default() }), ..Default::default() };
        assert_eq!(pairs(&lead), vec![[("B3".into(), "2.0".into()), ("C3".into(), "2".into())]]);
        assert!(equal("2.0", "2"));
        assert!(!equal("2.00000000000000001", "2.0"));
    }
}
