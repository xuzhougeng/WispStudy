//! A small, closed subset of Excel syntax. A fill moves only relative A1 coordinates. Numeric
//! checks accept finite arithmetic and single rectangles of numeric cells from the selected table.
//! No cell is evaluated recursively, and no name, external reference or macro is resolved.

use super::Pos;
use crate::table::{column_at, column_name};
use std::fmt::Write;

const MAX_EXPRESSION: usize = 1024;
const MAX_DEPTH: usize = 20;
const MAX_RANGE: usize = 10_000;

/// Find actual calls, including inside other functions. Skip quoted strings and sheet names
/// (doubled delimiters escape a quote), structured references and longer names like MYRAND.
pub(super) fn random(text: &str) -> Vec<&'static str> {
    let mut names = vec![];
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' | '\'' => while let Some(c) = chars.next() {
                if c == ch && chars.next_if_eq(&ch).is_none() { break }
            },
            '[' => {
                let mut depth = 1;
                for c in chars.by_ref() {
                    if c == '[' { depth += 1 }
                    if c == ']' { depth -= 1 }
                    if depth == 0 { break }
                }
            }
            _ if identifier(ch) => {
                let mut token = String::from(ch);
                while let Some(c) = chars.next_if(|c| identifier(*c)) { token.push(c) }
                while chars.next_if(|c| c.is_whitespace()).is_some() {}
                if chars.peek() != Some(&'(') { continue }
                token.make_ascii_uppercase();
                let word = builtin(&token);
                if let Some(name) = ["RAND", "RANDBETWEEN", "RANDARRAY"].into_iter().find(|name| *name == word)
                    && !names.contains(&name) { names.push(name) }
            }
            _ => {}
        }
    }
    names
}

fn identifier(c: char) -> bool { c.is_alphanumeric() || matches!(c, '_' | '.' | '\\') }

fn builtin(name: &str) -> &str {
    let name = name.strip_prefix("_XLFN.").unwrap_or(name);
    name.strip_prefix("_XLWS.").unwrap_or(name)
}

/// A reference, possibly with a fixed row or column. Never wrap a reference past a sheet edge.
fn reference(s: &str) -> Option<(Pos, bool, bool)> {
    let col_fixed = s.starts_with('$');
    let s = s.strip_prefix('$').unwrap_or(s);
    let n = s.bytes().take_while(u8::is_ascii_alphabetic).count();
    let col = column_at(&s[..n])?;
    let row_fixed = s[n..].starts_with('$');
    let digits = s[n..].strip_prefix('$').unwrap_or(&s[n..]);
    if digits.starts_with('0') { return None }
    let row: usize = digits.parse().ok()?;
    (row <= 1_048_576).then_some(((row, col), row_fixed, col_fixed))
}

fn consume_number(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) { i += 1 }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) { i += 1 }
    }
    if bytes.get(i) == Some(&b'E') {
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) { i += 1 }
        while bytes.get(i).is_some_and(u8::is_ascii_digit) { i += 1 }
    }
    text[..i].parse::<f64>().ok()?.is_finite().then_some(i)
}

/// Also used with identical endpoints to normalise the spelling of the centre formula.
/// Do not silently turn a space between references (Excel intersection) into concatenation.
pub(super) fn shift(text: &str, from: Pos, to: Pos) -> Option<String> {
    if text.is_empty() || text.len() > MAX_EXPRESSION || !text.is_ascii() { return None }
    let upper = text.to_ascii_uppercase();
    let mut rest = upper.trim();
    let mut out = String::new();
    while !rest.is_empty() {
        let b = rest.as_bytes()[0];
        if b.is_ascii_whitespace() {
            rest = rest.trim_start();
            if out.ends_with(|c: char| c.is_ascii_alphanumeric() || c == ')')
                && rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '$') { return None }
        } else if b.is_ascii_digit() || b == b'.' {
            let n = consume_number(rest)?;
            out.push_str(&rest[..n]);
            rest = &rest[n..];
        } else if b.is_ascii_alphabetic() || matches!(b, b'$' | b'_') {
            let n = rest.bytes().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'$' | b'.' | b'_')).count();
            let word = &rest[..n];
            rest = &rest[n..];
            if rest.trim_start().starts_with('(') {
                out.push_str(builtin(word));
            } else {
                let ((mut row, mut col), fixed_row, fixed_col) = reference(word)?;
                if !fixed_row { row = row.checked_add(to.0)?.checked_sub(from.0)? }
                if !fixed_col { col = col.checked_add(to.1)?.checked_sub(from.1)? }
                if !(1..=1_048_576).contains(&row) || col >= 16_384 { return None }
                if fixed_col { out.push('$') }
                out.push_str(&column_name(col));
                if fixed_row { out.push('$') }
                write!(&mut out, "{row}").ok()?;
            }
        } else if b"+-*/():,".contains(&b) {
            out.push(b as char);
            rest = &rest[1..];
        } else {
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}

struct Calculation<'a> {
    text: &'a str,
    value: &'a mut dyn FnMut(Pos) -> Option<f64>,
}

pub(super) fn calculate(text: &str, value: &mut dyn FnMut(Pos) -> Option<f64>) -> Option<f64> {
    if text.len() > MAX_EXPRESSION || !text.is_ascii() { return None }
    let mut calc = Calculation { text, value };
    let answer = calc.expression(0, 0)?;
    (calc.text.is_empty() && answer.is_finite()).then_some(answer)
}

impl<'a> Calculation<'a> {
    fn take(&mut self, token: char) -> bool {
        if let Some(rest) = self.text.strip_prefix(token) { self.text = rest; true } else { false }
    }

    fn word(&mut self) -> &'a str {
        let n = self.text.bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'$' | b'.' | b'_')).count();
        let (word, rest) = self.text.split_at(n);
        self.text = rest;
        word
    }

    fn expression(&mut self, min: u8, depth: usize) -> Option<f64> {
        if depth >= MAX_DEPTH { return None }
        let mut x = if self.take('(') {
            let x = self.expression(0, depth + 1)?;
            if !self.take(')') { return None }
            x
        } else if self.take('-') {
            -self.expression(3, depth + 1)?
        } else if self.take('+') {
            self.expression(3, depth + 1)?
        } else if matches!(self.text.as_bytes().first()?, b'0'..=b'9' | b'.') {
            let n = consume_number(self.text)?;
            let x = self.text[..n].parse().ok()?;
            self.text = &self.text[n..];
            x
        } else {
            let word = self.word();
            if self.take('(') {
                let start = reference(self.word())?.0;
                let end = if self.take(':') { reference(self.word())?.0 } else { start };
                if !self.take(')') { return None }
                self.aggregate(word, start, end)?
            } else { (self.value)(reference(word)?.0)? }
        };
        while let Some(&op) = self.text.as_bytes().first() {
            let level = match op { b'+' | b'-' => 1, b'*' | b'/' => 2, _ => break };
            if level < min { break }
            self.text = &self.text[1..];
            let y = self.expression(level + 1, depth + 1)?;
            x = match op { b'+' => x + y, b'-' => x - y, b'*' => x * y, _ if y != 0. => x / y, _ => return None };
            if !x.is_finite() { return None }
        }
        Some(x)
    }

    fn aggregate(&mut self, name: &str, (r, c): Pos, (last, right): Pos) -> Option<f64> {
        if last < r || right < c || (last - r + 1).checked_mul(right - c + 1)? > MAX_RANGE { return None }
        let (mut n, mut sum, mut mean, mut m2) = (0usize, 0., 0., 0.);
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for row in r..=last {
            for col in c..=right {
                let v = (self.value)((row, col))?;
                n += 1;
                sum += v;
                min = min.min(v);
                max = max.max(v);
                let delta = v - mean;
                mean += delta / n as f64;
                m2 += delta * (v - mean);
            }
        }
        match name {
            "SUM" => Some(sum),
            "AVERAGE" => Some(sum / n as f64),
            "COUNT" => Some(n as f64),
            "MIN" => Some(min),
            "MAX" => Some(max),
            "STDEV" | "STDEV.S" if n > 1 => Some((m2 / (n - 1) as f64).sqrt()),
            "STDEVP" | "STDEV.P" => Some((m2 / n as f64).sqrt()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_names_are_calls_not_substrings_or_quoted_labels() {
        assert_eq!(random("IF(A2>0, round(Rand (),2),_xlfn._xlws.RANDARRAY(3))+@RANDBETWEEN(0,1)+RAND()"), ["RAND", "RANDARRAY", "RANDBETWEEN"]);
        for text in [r#"IF(A1,"RAND()","a""RANDARRAY(3)")"#, "'Sheet''s RAND()'!B3", "MYRAND()+sample.RAND()+随机RAND()", "T[[RAND()]]+RAND", "RANDBETWEEN_OLD(1,2)"] {
            assert!(random(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn filling_a_formula_moves_only_relative_coordinates() {
        assert_eq!(shift(" average ($z2:AA$4) + $b$3 / 1e-2", (3, 25), (4, 26)).as_deref(), Some("AVERAGE($Z3:AB$4)+$B$3/1E-2"));
        assert_eq!(shift("A3+$D$1", (3, 2), (2, 2)).as_deref(), Some("A2+$D$1"));
        for text in ["Sheet2!A1", "A1 B2", "INDIRECT(\"A1\")", "[other.xlsx]Data!B2", "$A0", "A1", "A:A"] {
            assert!(shift(text, (3, 2), (2, 1)).is_none(), "{text}");
        }
        assert!(shift("XFD1", (3, 2), (3, 3)).is_none());
        assert!(shift("A1048576", (3, 2), (4, 2)).is_none());
    }

    #[test]
    fn arithmetic_is_bounded_and_uses_only_supplied_finite_numbers() {
        let check = |expr| calculate(expr, &mut |pos| match pos {
            (2, 0) => Some(3.), (2, 1) => Some(5.), (3, 0) => Some(7.), (3, 1) => Some(9.), _ => None,
        });
        for (expr, answer) in [("(-$A2+B$2)*4/2", 4.), ("8-3-2", 3.), ("8/2/2+3*2", 8.),
            ("SUM(A2:B3)", 24.), ("AVERAGE(A2:B3)", 6.), ("MIN(A2:B3)", 3.), ("MAX(A2:B3)", 9.),
            ("COUNT(A2:B3)", 4.), ("STDEV.S(A2:B2)", 2f64.sqrt()), ("STDEV.P(A2:B2)", 1.), ("1E-2+1.5", 1.51)] {
            assert_eq!(check(expr), Some(answer), "{expr}");
        }
        for expr in ["A2/0", "A2^2", "A2+1 @B2", "SUM(A2:C3)", "SUM(B3:A2)", "COUNT(A2:A200001)", "A2:AA4",
            "STDEV(A2)", "1E1000", "1E200*1E200", "SUM([file]S!B2:B3)", "RAND()", "A2()", "A2+", "", "1+2)"] {
            assert_eq!(check(expr), None, "{expr}");
        }
        assert_eq!(check(&format!("{}1{}", "(".repeat(100), ")".repeat(100))), None);
    }
}
