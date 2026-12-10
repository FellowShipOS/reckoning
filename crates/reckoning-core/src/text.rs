//! A calendar file as text: every line is kept exactly as it was read, and
//! only the lines an edit touches are written anew.

use crate::{Error, Result};

/// One logical line. `raw` is what's in the file, folds and line ending
/// included; the rest is what it means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    raw: String,
    /// Upper case; empty for a line that isn't a property.
    pub name: String,
    pub params: Vec<(String, String)>,
    pub value: String,
}

impl Line {
    pub fn new(name: &str, params: &[(&str, &str)], value: &str) -> Line {
        let mut whole = name.to_string();
        for (key, v) in params {
            let v = v.replace('"', "'");
            let quoted = if v.contains([':', ';', ',']) { format!("\"{v}\"") } else { v };
            whole.push_str(&format!(";{key}={quoted}"));
        }
        whole.push(':');
        whole.push_str(value);
        Line {
            raw: fold(&whole),
            name: name.to_string(),
            params: params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            value: value.to_string(),
        }
    }

    fn read(raw: String) -> Line {
        let mut whole = String::with_capacity(raw.len());
        for (n, part) in raw.split_inclusive('\n').enumerate() {
            let part = part.trim_end_matches(['\r', '\n']);
            let skip = if n > 0 { part.chars().next().map_or(0, char::len_utf8) } else { 0 };
            whole.push_str(&part[skip..]);
        }
        let (name, params, value) = split(whole.trim_start_matches('\u{feff}')).unwrap_or_default();
        Line { raw, name, params, value }
    }

    pub fn param(&self, key: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// The value of a text property, its escapes undone.
    pub fn text(&self) -> String {
        unescape(&self.value)
    }
}

type Parts = (String, Vec<(String, String)>, String);

/// NAME;PARAM=value;PARAM="quoted":value
fn split(line: &str) -> Option<Parts> {
    let (mut quoted, mut from, mut pieces) = (false, 0, Vec::new());
    let mut value = None;
    for (at, ch) in line.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            ';' | ':' if !quoted => {
                pieces.push(&line[from..at]);
                from = at + 1;
                if ch == ':' {
                    value = Some(&line[from..]);
                    break;
                }
            }
            _ => {}
        }
    }
    let name = pieces.first()?.to_ascii_uppercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let params = pieces[1..]
        .iter()
        .map(|p| {
            let (key, v) = p.split_once('=').unwrap_or((p, ""));
            (key.to_ascii_uppercase(), v.trim_matches('"').to_string())
        })
        .collect();
    Some((name, params, value?.to_string()))
}

/// Lines no longer than 75 bytes, never cutting a character in two.
fn fold(line: &str) -> String {
    let mut out = String::new();
    let mut used = 0;
    for ch in line.chars() {
        if used + ch.len_utf8() > 75 {
            out.push_str("\r\n ");
            used = 1;
        }
        out.push(ch);
        used += ch.len_utf8();
    }
    out.push_str("\r\n");
    out
}

pub fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace(['\n', '\r'], "\\n")
}

pub fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        match (ch, ch == '\\') {
            (_, true) => match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(next) => out.push(next),
                None => out.push('\\'),
            },
            _ => out.push(ch),
        }
    }
    out
}

/// BEGIN to END, as positions among the lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub begin: usize,
    pub end: usize,
    pub parent: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    lines: Vec<Line>,
    parts: Vec<Part>,
}

impl Document {
    pub fn parse(text: &str) -> Result<Document> {
        let mut raws: Vec<String> = Vec::new();
        for part in text.split_inclusive('\n') {
            match raws.last_mut() {
                Some(last) if part.starts_with([' ', '\t']) && !last.trim().is_empty() => last.push_str(part),
                _ => raws.push(part.to_string()),
            }
        }
        Document::from_lines(raws.into_iter().map(Line::read).collect())
    }

    pub(crate) fn from_lines(lines: Vec<Line>) -> Result<Document> {
        let parts = outline(&lines)?;
        Ok(Document { lines, parts })
    }

    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.raw.as_str()).collect()
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The parts called `name`, as positions in [`Self::parts`].
    pub fn find(&self, name: &str) -> Vec<usize> {
        (0..self.parts.len()).filter(|&p| self.parts[p].name == name).collect()
    }

    pub fn children(&self, part: usize) -> Vec<usize> {
        (0..self.parts.len()).filter(|&p| self.parts[p].parent == Some(part)).collect()
    }

    /// Where a part's own properties called `name` are, not its children's.
    pub fn at(&self, part: usize, name: &str) -> Vec<usize> {
        let Part { begin, end, .. } = self.parts[part];
        let inner: Vec<(usize, usize)> = self.children(part).into_iter().map(|c| (self.parts[c].begin, self.parts[c].end)).collect();
        (begin + 1..end)
            .filter(|&n| self.lines[n].name == name && !inner.iter().any(|&(b, e)| (b..=e).contains(&n)))
            .collect()
    }

    pub fn all(&self, part: usize, name: &str) -> Vec<&Line> {
        self.at(part, name).into_iter().map(|n| &self.lines[n]).collect()
    }

    pub fn get(&self, part: usize, name: &str) -> Option<&Line> {
        self.at(part, name).first().map(|&n| &self.lines[n])
    }

    pub(crate) fn slice(&self, part: usize) -> Vec<Line> {
        let mut lines = self.lines[self.parts[part].begin..=self.parts[part].end].to_vec();
        if let Some(last) = lines.last_mut()
            && !last.raw.ends_with('\n')
        {
            last.raw.push_str("\r\n");
        }
        lines
    }

    /// Put `line` in place of the property it names, or add it.
    pub(crate) fn set(&mut self, part: usize, line: Line) {
        match self.at(part, &line.name).first() {
            Some(&n) => self.lines[n] = line,
            None => self.add(part, line),
        }
    }

    /// Add a property, after the part's others and before its children.
    pub(crate) fn add(&mut self, part: usize, line: Line) {
        let at = self.children(part).first().map_or(self.parts[part].end, |&c| self.parts[c].begin);
        self.insert(at, vec![line]);
    }

    pub(crate) fn remove(&mut self, part: usize, name: &str) {
        for n in self.at(part, name).into_iter().rev() {
            self.lines.remove(n);
        }
        self.relearn();
    }

    pub(crate) fn remove_part(&mut self, part: usize) {
        let Part { begin, end, .. } = self.parts[part];
        self.lines.drain(begin..=end);
        self.relearn();
    }

    pub(crate) fn insert(&mut self, at: usize, lines: Vec<Line>) {
        self.lines.splice(at..at, lines);
        self.relearn();
    }

    fn relearn(&mut self) {
        self.parts = outline(&self.lines).expect("edits keep BEGIN and END in pairs");
    }
}

fn outline(lines: &[Line]) -> Result<Vec<Part>> {
    let mut parts: Vec<Part> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let what = line.value.trim().to_ascii_uppercase();
        match line.name.as_str() {
            "BEGIN" => {
                parts.push(Part { name: what, begin: n, end: n, parent: open.last().copied() });
                open.push(parts.len() - 1);
            }
            "END" => match open.pop() {
                Some(p) if parts[p].name == what => parts[p].end = n,
                _ => return Err(Error::NotCalendar(format!("END:{what} on line {} has no beginning", n + 1))),
            },
            _ => {}
        }
    }
    if let Some(&p) = open.last() {
        return Err(Error::NotCalendar(format!("{} never ends", parts[p].name)));
    }
    if !parts.iter().any(|p| p.name == "VCALENDAR" && p.parent.is_none()) {
        return Err(Error::NotCalendar("there is no calendar in it".into()));
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nX-ODD;WHO=\"a:b;c\":left\r\n  alone\r\nSUMMARY:Old\r\nBEGIN:VALARM\r\nSUMMARY:Not this\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn only_the_edited_line_changes() {
        let mut doc = Document::parse(FILE).unwrap();
        let event = doc.find("VEVENT")[0];
        doc.set(event, Line::new("SUMMARY", &[], "New"));
        assert_eq!(doc.text(), FILE.replace("SUMMARY:Old", "SUMMARY:New"));
    }

    #[test]
    fn reads_folds_and_quoted_parameters() {
        let doc = Document::parse(FILE).unwrap();
        let odd = doc.get(doc.find("VEVENT")[0], "X-ODD").unwrap();
        assert_eq!((odd.param("WHO"), odd.value.as_str()), (Some("a:b;c"), "left alone"));
    }

    #[test]
    fn long_lines_fold_between_characters() {
        let long = "é".repeat(200);
        let line = Line::new("SUMMARY", &[], &long);
        assert!(line.raw.lines().all(|l| l.len() <= 75));
        assert_eq!(Line::read(line.raw.clone()).value, long);
    }

    #[test]
    fn escapes_come_back() {
        for text in ["a, b; c\\d\nnew", "\\n", "plain"] {
            assert_eq!(unescape(&escape(text)), text);
        }
    }

    #[test]
    fn broken_files_are_refused() {
        for bad in ["", "hello", "BEGIN:VCALENDAR\n", "BEGIN:VCALENDAR\nBEGIN:VEVENT\nEND:VCALENDAR\n", "END:VCALENDAR\n"] {
            assert!(Document::parse(bad).is_err(), "{bad:?}");
        }
    }
}
