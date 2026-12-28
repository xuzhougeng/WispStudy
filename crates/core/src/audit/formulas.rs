//! Workbook checks use the stored expressions as evidence. Never run a workbook. Cells are addressed
//! in the original sheet (row from 1, column from 0), even after a table is split or turned sideways.
//! Only selected data cells can supply operands. The neighbour check compares two independent fills
//! into the very same address, never across a spacer or from a single example.

mod expression;

use super::cells::{Finding, Place, number};
use super::copies::general;
use super::sheet::Table;
use crate::table::{RowInfo, column_at, column_name};
use std::collections::{BTreeMap, HashMap, HashSet};

type Pos = (usize, usize);

fn address((row, col): Pos) -> String { format!("{}{row}", column_name(col)) }

const MAX_FORMULAS: usize = 100_000;
const MAX_BYTES: usize = 8 << 20;
const MAX_TEXT: usize = 8192;
const MAX_READS: usize = 1_000_000;
const PER_KIND: usize = 10;

/// The workbook reader supplies saved values separately. An empty cache still occupies a cell
/// during table detection. The marker is removed before any numeric checks or excerpts are made.
const EMPTY: &str = "（公式无缓存）";

#[derive(Default)]
pub(super) struct Sheet {
    cells: BTreeMap<Pos, String>,
    shared: HashMap<u32, (Pos, String)>,
    // Exceptions to the table's printed numbers: text, or precision beyond its twelve digits.
    original: HashMap<Pos, Option<f64>>,
    bytes: usize,
    omitted: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Data {
    cells: BTreeMap<Pos, String>,
    original: HashMap<Pos, Option<f64>>,
}

impl Data {
    pub(super) fn len(&self) -> usize { self.cells.len() }
}

impl Sheet {
    /// A block starting directly with a calculation can be as small as one cell. Do not
    /// consume it as a header. Leave labelled rows to the ordinary orientation heuristics.
    pub(super) fn starts_with_data(&self, row: &super::sheet::Row) -> bool {
        if self.cells.is_empty() { return false }
        let mut formula = false;
        for (col, value) in row.cells.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
            if self.cells.contains_key(&(row.number, row.column + col)) { formula = true }
            else if number(value).is_none() { return false }
        }
        formula
    }

    pub(super) fn read(&mut self, row: usize, info: RowInfo, raw: &[String], line: &mut Vec<String>) {
        for (col, (value, shown)) in raw.iter().zip(line.iter()).enumerate() {
            if value != shown && let Some(n) = number(value) { self.original.insert((row, col), Some(n)); }
        }
        for col in info.numeric_text { self.original.insert((row, col), None); }
        for (col, formula) in info.formulas {
            if self.cells.len() >= MAX_FORMULAS || self.bytes >= MAX_BYTES {
                self.omitted += 1;
                continue;
            }
            let at = (row, col);
            let source = formula.text.trim().trim_start_matches('=').trim();
            let mut text = if source.len() > MAX_TEXT { String::new() } else { source.to_string() };
            if let Some(id) = formula.shared {
                if text.is_empty() {
                    if let Some((base, source)) = self.shared.get(&id) {
                        text = expression::shift(source, *base, at).unwrap_or_default();
                    }
                } else {
                    self.shared.insert(id, (at, text.clone()));
                }
            }
            self.bytes += text.len();
            self.cells.insert(at, text);
            if col >= line.len() { line.resize(col + 1, String::new()) }
            if line[col].is_empty() { line[col] = EMPTY.into() }
        }
    }

    pub(super) fn attach(mut self, tables: &mut [Table], file: &str, name: &str, checks: &mut Vec<String>) {
        if self.cells.is_empty() { return }
        for table in tables {
            if self.cells.is_empty() { break }
            let axes = Axes::new(&table.place);
            for (&row, &r) in &axes.rows {
                for (&col, &c) in &axes.cols {
                    let pos = (row, col);
                    let (i, j) = if axes.sideways { (r, c) } else { (c, r) };
                    let Some(cell) = table.columns.get_mut(i).and_then(|column| column.cells.get_mut(j)) else { continue };
                    if let Some(value) = self.original.remove(&pos) { table.formulas.original.insert(pos, value); }
                    if let Some(formula) = self.cells.remove(&pos) {
                        if cell == EMPTY { cell.clear() }
                        table.formulas.cells.insert(pos, formula);
                    }
                }
            }
        }
        if self.omitted > 0 {
            checks.push(format!("{file} · {name} 达到公式读取上限，另有 {} 格公式未检查。", self.omitted));
        }
        if !self.cells.is_empty() {
            checks.push(format!("{file} · {name} 有 {} 格公式未归入数据区，未检查。", self.cells.len()));
        }
    }
}

/// Map either orientation back to (column index, data index) for the same evidence as other checks.
struct Axes {
    rows: BTreeMap<usize, usize>,
    cols: BTreeMap<usize, usize>,
    sideways: bool,
}

impl Axes {
    fn new(place: &Place) -> Self {
        let (rows, cols) = if place.sideways { (&place.across, &place.along) } else { (&place.along, &place.across) };
        Self {
            rows: rows.iter().enumerate().filter_map(|(n, s)| Some((s.parse().ok()?, n))).collect(),
            cols: cols.iter().enumerate().filter_map(|(n, s)| Some((column_at(s)?, n))).collect(),
            sideways: place.sideways,
        }
    }

    fn index(&self, (row, col): Pos) -> Option<Pos> {
        let (r, c) = (*self.rows.get(&row)?, *self.cols.get(&col)?);
        Some(if self.sideways { (r, c) } else { (c, r) })
    }
}

fn preview(text: &str) -> String {
    let mut short: String = text.chars().take(120).collect();
    if short.len() < text.len() { short.push('…') }
    short.replace(['\r', '\n', '\t'], " ")
}

/// A short, reproducible trace beside the calculated value. The range itself remains in the formula.
const INPUTS: usize = 8;

fn operands(inputs: &[(Pos, f64)]) -> String {
    if inputs.is_empty() { return String::new() }
    let mut terms: Vec<_> = inputs.iter().take(INPUTS).map(|&(at, v)| format!("{}={}", address(at), general(v, 15))).collect();
    if inputs.len() > INPUTS { terms.push("…".into()) }
    format!("（引用格 {}）", terms.join("、"))
}

/// A local check of the saved workbook, kept apart from inferred relationships and their scores.
pub(super) fn check(table: &Table, findings: &mut Vec<Finding>, checks: &mut Vec<String>) {
    let data = &table.formulas;
    if data.cells.is_empty() { return }
    let axes = Axes::new(&table.place);
    let saved = |pos: Pos| {
        if let Some(value) = data.original.get(&pos) { return *value }
        let (i, j) = axes.index(pos)?;
        number(table.columns.get(i)?.cells.get(j)?)
    };
    let mut remaining = MAX_READS;
    let mut inputs = Vec::with_capacity(INPUTS + 1);
    let mut evaluate = |at, expression: &str, inputs: &mut Vec<(Pos, f64)>| expression::calculate(expression, &mut |operand| {
        if at == operand || remaining == 0 { return None }
        remaining -= 1;
        let value = saved(operand)?;
        if inputs.len() <= INPUTS && !inputs.iter().any(|(pos, _)| *pos == operand) { inputs.push((operand, value)) }
        Some(value)
    });
    let (mut compared, mut missing, mut unread, mut changed, mut mismatches) = (0, 0, 0, 0, 0);
    let mut calls: BTreeMap<_, Vec<Pos>> = BTreeMap::new();
    let mut reported = HashSet::new();
    for (&here, text) in &data.cells {
        let stored = saved(here);
        if stored.is_none() { missing += 1 }
        if text.is_empty() { unread += 1; continue }
        let random = expression::random(text);
        if !random.is_empty() {
            calls.entry((here.1, random.join("、"))).or_default().push(here);
            continue;
        }
        let Some(expr) = expression::shift(text, here, here) else { continue };
        inputs.clear();
        if let Some(value) = stored && let Some(predicted) = evaluate(here, &expr, &mut inputs) {
            compared += 1;
            let difference = value - predicted;
            if difference.abs() > 1e-9 + 1e-8 * value.abs().max(predicted.abs()) {
                mismatches += 1;
                if mismatches <= PER_KIND {
                    let detail = format!("原公式 ={}，保存值 {}。复算为 {}{}，保存值减复算值为 {}。请核对工作簿版本和上次重算时间。", preview(text), general(value, 12), general(predicted, 12), operands(&inputs), general(difference, 8));
                    findings.push(Finding::of("formula_cache", 0., address(here), detail, axes.index(here).into_iter().collect(), vec![]));
                }
            }
        }
        for (dr, dc) in [(1, 0), (0, 1)] {
            let middle = (here.0 + dr, here.1 + dc);
            let end = (here.0 + 2 * dr, here.1 + 2 * dc);
            let Some(other) = data.cells.get(&end) else { continue };
            let Some(index) = axes.index(middle) else { continue };
            let Some(expected) = expression::shift(text, here, middle) else { continue };
            if expression::shift(other, end, middle).as_ref() != Some(&expected) { continue }
            let actual = match data.cells.get(&middle) {
                Some(formula) => {
                    let Some(normal) = expression::shift(formula, middle, middle) else { continue };
                    if normal == expected || !expression::random(formula).is_empty() { continue }
                    format!("公式 ={}", preview(formula))
                }
                None => {
                    let Some(value) = saved(middle) else { continue };
                    format!("常数 {}", general(value, 12))
                }
            };
            if !reported.insert(middle) { continue }
            changed += 1;
            if changed > PER_KIND { continue }
            let mut detail = format!("{} 为 ={}，{} 为 ={}。两侧公式平移到 {} 都是 ={}，该格实际为{actual}。", address(here), preview(text), address(end), preview(other), address(middle), preview(&expected));
            inputs.clear();
            if let Some(value) = evaluate(middle, &expected, &mut inputs) { detail.push_str(&format!("按两侧写法复算为 {}{}。", general(value, 12), operands(&inputs))) }
            detail.push_str("请核对这里是否有单独的计算规则。");
            let cells = [axes.index(here), Some(index), axes.index(end)].into_iter().flatten().collect();
            findings.push(Finding::of("formula_break", 0., address(middle), detail, cells, vec![]));
        }
    }
    let random = calls.values().map(Vec::len).sum::<usize>();
    let omitted = calls.len().saturating_sub(PER_KIND) + changed.saturating_sub(PER_KIND) + mismatches.saturating_sub(PER_KIND);
    for ((col, names), group) in calls.into_iter().take(PER_KIND) {
        let first = group[0];
        let cells: Vec<_> = group.iter().filter_map(|pos| axes.index(*pos)).collect();
        let last = group[group.len() - 1];
        let range = if first == last { address(first) } else if last.0 - first.0 + 1 == group.len() { format!("{}:{}", address(first), address(last)) } else { format!("{} 列", column_name(col)) };
        let target = format!("{range} · {names}");
        let blank = cells.iter().filter(|&&(i, j)| table.columns[i].cells[j].is_empty()).count();
        let absent = if blank > 0 { format!("其中 {blank} 格没有保存值。") } else { String::new() };
        let detail = format!("{} 格公式含随机函数。{absent}{} 的公式为 ={}。请核对这些格用于模拟、抽样、随机分组还是记录测量值。公式的存在不能确定数据来源。", group.len(), address(first), preview(&data.cells[&first]));
        findings.push(Finding::of("random_formula", 0., target, detail, cells, vec![]));
    }
    let mut note = format!("{}：数据区有 {} 格 Excel 公式，{} 格含随机函数，{} 格与两侧写法不同。按本表保存值复算并比较 {} 格，{} 格与缓存不符。未比较 {} 格，其中 {} 格缺少可比较的数值。", table.name, data.len(), random, changed, compared, mismatches, data.len() - compared, missing);
    if unread > 0 { note.push_str(&format!("{unread} 格公式过长或表达式缺失，未能解析。")) }
    if remaining == 0 { note.push_str("已达到本表引用格读取上限。") }
    if omitted > 0 { note.push_str(&format!("另有 {omitted} 条公式线索未展开。")) }
    note.push_str("仅复算简单算术和同表数值区域的常用汇总，跳过跨表引用、缺值和不支持的表达式。公式线索不计分，不参与自动复核。");
    checks.push(note);
}

#[cfg(test)]
mod tests {
    use crate::audit::{Auditing, Given, Kind, Material, Outside, Plan, Priority, screen, sheet, work};
    use crate::docx::Zip;

    #[test]
    fn a_single_uncached_formula_is_a_selectable_table() {
        let mut meta = super::Sheet::default();
        let mut cells = vec![];
        let info = crate::table::RowInfo { formulas: vec![(0, crate::table::Formula { text: "RAND()".into(), shared: None })], ..Default::default() };
        meta.read(1, info, &[], &mut cells);
        let grid = sheet::Grid { name: "Data".into(), rows: vec![cells], cut: false, formulas: meta };
        let tables = grid.tables("file.xlsx", &mut vec![]);
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].range, "A1:A1");
        assert_eq!(tables[0].columns[0].cells, [""]);
        let checked = screen::screen(&tables[0], &[]);
        assert_eq!(checked.findings.len(), 1);
        assert_eq!(checked.findings[0].target, "A1 · RAND");
    }

    fn workbook() -> Vec<u8> {
        let mut zip = Zip::default();
        zip.set("xl/workbook.xml", br#"<workbook><sheets><sheet name="Readings" r:id="a"/><sheet name="Control" r:id="b"/></sheets></workbook>"#);
        zip.set("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="a" Type="x/worksheet" Target="worksheets/a.xml"/><Relationship Id="b" Type="x/worksheet" Target="worksheets/b.xml"/></Relationships>"#);
        zip.set("xl/worksheets/a.xml", br#"<x:worksheet xmlns:x="sheet"><x:sheetData>
            <x:row r="4"><x:c r="C4" t="str"><x:v>Raw</x:v></x:c><x:c t="str"><x:v>Mean</x:v></x:c><x:c t="str"><x:v>Draw</x:v></x:c></x:row>
            <x:row><x:c r="C5"><x:v>2</x:v></x:c><x:c><x:f t="shared" si="0" ref="D5:D6">$C5*2</x:f><x:v>4</x:v></x:c><x:c><x:f t="shared" si="1" ref="E5:E6">RAND()</x:f><x:v>0.25</x:v></x:c></x:row>
            <x:row><x:c r="C6"><x:v>4</x:v></x:c><x:c><x:f t="shared" si="0"/><x:v>8</x:v></x:c><x:c><x:f t="shared" si="1"/></x:c></x:row>
            <x:row><x:c r="C7"><x:v>5</x:v></x:c><x:c><x:v>9</x:v></x:c><x:c><x:f>IF(1,&quot;RAND()&quot;,1)</x:f><x:v>1</x:v></x:c></x:row>
            <x:row><x:c r="C8"><x:v>7</x:v></x:c><x:c><x:f>$C8*2</x:f><x:v>15</x:v></x:c><x:c><x:f>Control!A2</x:f><x:v>1</x:v></x:c></x:row>
            </x:sheetData></x:worksheet>"#);
        zip.set("xl/worksheets/b.xml", br#"<worksheet><sheetData><row><c t="str"><v>Other</v></c></row><row><c><f>_xlfn.RANDARRAY(1,1)</f></c></row></sheetData></worksheet>"#);
        zip.set("xl/vbaProject.bin", b"unused");
        zip.write()
    }

    #[test]
    fn the_staged_run_keeps_only_selected_workbook_evidence_and_never_asks_a_model_for_it() {
        let path = std::env::temp_dir().join(format!("{}.xlsm", crate::model::new_id("wisp-formula-")));
        let bytes = workbook();
        std::fs::write(&path, &bytes).unwrap();
        let grids = sheet::read_grids(&path).unwrap();
        assert_eq!(grids[0].rows[5], ["", "", "4", "8"]);
        assert_eq!(grids[1].rows.len(), 1);
        let files = [path.clone()];
        let given = Given { script: None, files: &files };
        let outside = Outside { ask: &|_, _| panic!("no formula goes to automatic review") };
        let mut run = Auditing::staged("Example", None, vec![Material { name: "raw.xlsm".into(), ..Default::default() }], Plan::default());
        let job = run.next_job().unwrap();
        assert_eq!(job.kind, Kind::Find);
        run.finish(job.step, work(&job, &given, &outside, &|_| {}));
        assert!(run.leads.is_empty());
        assert_eq!(run.found.iter().map(|t| (t.formulas, t.picked)).collect::<Vec<_>>(), [(7, true), (1, true)]);
        run.pick(1, false);
        assert!(run.confirm());
        let job = run.next_job().unwrap();
        run.finish(job.step, work(&job, &given, &outside, &|_| {}));
        assert_eq!(run.sheets.len(), 1);
        assert_eq!(run.sheets[0].range, "C4:E8");
        assert_eq!(run.leads.len(), 3, "{:?}", run.leads);
        assert!(run.leads.iter().all(|l| l.priority() == Priority::Workbook && l.score == 0.));
        assert!(run.done() && run.parts().is_empty() && run.next_job().is_none());
        let find = |kind| run.leads.iter().find(|l| l.kind == kind).unwrap();
        let copied = find("formula_break");
        assert_eq!(copied.target, "D7");
        assert!(copied.detail.contains("=$C7*2") && copied.detail.contains("复算为 10"));
        assert_eq!(copied.evidence.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["D6", "D7", "D8"]);
        let stale = find("formula_cache");
        assert_eq!(stale.target, "D8");
        assert!(stale.detail.contains("复算为 14") && stale.detail.contains("C8=7"));
        let draw = find("random_formula");
        assert_eq!(draw.target, "E5:E6 · RAND");
        assert!(run.record().contains("E6（无保存值）"));
        assert_eq!(draw.evidence, [("E5".to_string(), "0.25".to_string()), ("E6".to_string(), String::new())]);
        let mut reopened: Auditing = serde_json::from_str(&serde_json::to_string(&run).unwrap()).unwrap();
        assert_eq!(reopened, run);
        assert!(run.record().contains("人工核对") && !run.record().contains("RANDARRAY"));
        reopened.cut(draw.id, true);
        assert!(!reopened.record().contains("RAND()"));
        assert!(reopened.choose_again());
        reopened.pick(0, false);
        reopened.pick(1, true);
        assert!(reopened.confirm());
        let job = reopened.next_job().unwrap();
        reopened.finish(job.step, work(&job, &given, &outside, &|_| {}));
        assert_eq!(reopened.leads.len(), 1);
        assert!(reopened.leads[0].detail.contains("RANDARRAY") && reopened.leads[0].evidence[0].0 == "A2");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn neighbours_are_physical_cells_even_in_a_sideways_table() {
        let mut tables = sheet::tables_of("Data", sheet::tests::grid(&[&["WT", "2", "6", "7"], &["KO", "4", "4", "14"]]));
        assert!(tables[0].place.sideways);
        let data = &mut tables[0].formulas;
        data.cells.extend([((2, 1), "B1*2".into()), ((2, 2), "B1*2".into()), ((2, 3), "D1*2".into())]);
        let screened = screen::screen(&tables[0], &[]);
        let hit = screened.findings.iter().find(|f| f.kind == "formula_break").unwrap();
        assert_eq!(hit.cells, [(1, 0), (1, 1), (1, 2)]);
        assert_eq!(hit.target, "C2");
        assert!(hit.detail.contains("=C1*2") && hit.detail.contains("复算为 12"));
        tables[0].place.along = vec!["B".into(), "D".into(), "E".into()];
        tables[0].formulas.cells.remove(&(2, 2));
        assert!(!screen::screen(&tables[0], &[]).findings.iter().any(|f| f.kind == "formula_break"));
    }

    #[test]
    fn a_text_number_a_spacer_or_an_outside_reference_is_not_an_operand() {
        let mut tables = sheet::tables_of("Data", sheet::tests::grid(&[
            &["Raw", "Calculated"], &["12", "1"], &["8", "2"], &["4", "3"], &["2", "4"],
        ]));
        let data = &mut tables[0].formulas;
        data.original.insert((2, 0), None);
        data.cells.extend([((2, 1), "A2*2".into()), ((3, 1), "B3+1".into()), ((4, 1), "SUM(A2:A4)".into()), ((5, 1), "A6+1".into())]);
        assert!(!screen::screen(&tables[0], &[]).findings.iter().any(|f| f.kind == "formula_cache"));
        tables[0].formulas.original.clear();
        assert_eq!(screen::screen(&tables[0], &[]).findings.iter().filter(|f| f.kind == "formula_cache").count(), 2);
        let plain = sheet::tables_of("Data", sheet::tests::grid(&[&["ID", "Text"], &["1", "=RAND()"], &["2", "RAND()"]]));
        assert!(!screen::screen(&plain[0], &[]).findings.iter().any(|f| f.kind == "random_formula"));
    }
}
