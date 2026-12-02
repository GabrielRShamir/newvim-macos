use crate::{Edit, Flavor, parse, todo_sequences, visible_lines};
use std::ops::Range;

struct Item {
    line: usize,
    indent: usize,
    parent: Option<usize>,
    checkbox: Option<(usize, u8)>,
}

/// Toggle a task checkbox, updating child and ancestor states and statistics cookies.
///
/// A mixed checkbox becomes checked. Cookies count fully checked direct task
/// children; a heading counts top-level tasks in its own section. Edits are
/// nonoverlapping and refer to the original text.
pub fn toggle_checkbox(text: &str, flavor: Flavor, line: usize) -> Vec<Edit> {
    let lines = visible_lines(text, flavor);
    let headings = parse(&lines, flavor, &todo_sequences(&lines, flavor));
    let heading = headings
        .iter()
        .rev()
        .map(|entry| &entry.heading)
        .find(|entry| entry.lines.start <= line);
    let start = heading.map_or(0, |entry| entry.lines.start + 1);
    let end = headings
        .iter()
        .map(|entry| &entry.heading)
        .find(|entry| entry.lines.start > line)
        .map_or(lines.len(), |entry| entry.lines.start);
    let mut items: Vec<Item> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for (row, &(offset, body, visible)) in lines.iter().enumerate().take(end).skip(start) {
        if !visible || body.trim().is_empty() {
            continue;
        }
        let content = body.trim_start_matches([' ', '\t']);
        let leading = body.len() - content.len();
        let indent = body[..leading].bytes().fold(0, |column, byte| {
            if byte == b'\t' {
                (column / 8 + 1) * 8
            } else {
                column + 1
            }
        });
        while stack
            .last()
            .is_some_and(|index| items[*index].indent >= indent)
        {
            stack.pop();
        }
        let Some(payload) = list_payload(content) else {
            continue;
        };
        if flavor == Flavor::Markdown && indent >= 4 && stack.is_empty() {
            continue;
        }
        let checkbox = match payload.as_bytes() {
            [b'[', state @ (b' ' | b'X' | b'x' | b'-'), b']', tail @ ..]
                if tail.is_empty() || matches!(tail[0], b' ' | b'\t') =>
            {
                Some((offset + body.len() - payload.len() + 1, *state))
            }
            _ => None,
        };
        let parent = stack.last().copied();
        stack.push(items.len());
        items.push(Item {
            line: row,
            indent,
            parent,
            checkbox,
        });
    }
    let Some(index) = items.iter().position(|item| item.line == line) else {
        return Vec::new();
    };
    let Some((_, state)) = items[index].checkbox else {
        return Vec::new();
    };
    let replacement = if checked(state) { b' ' } else { b'X' };
    let mut states: Vec<_> = items
        .iter()
        .map(|item| item.checkbox.map(|(_, state)| state))
        .collect();
    let mut changed = vec![false; items.len()];
    changed[index] = true;
    for child in index..items.len() {
        if child == index || items[child].parent.is_some_and(|p| changed[p]) {
            changed[child] = true;
            if states[child].is_some() {
                states[child] = Some(replacement);
            }
        }
    }

    let mut edits = Vec::new();
    let mut counts = vec![(0, 0, 0); items.len() + 1];
    for (index, item) in items.iter().enumerate().rev() {
        let (done, total, partial) = counts[index];
        if changed[index] && total > 0 {
            let (offset, body, _) = lines[item.line];
            cookie_edits(&mut edits, offset, body, done, total);
            if states[index].is_some() {
                states[index] = Some(if done == total {
                    b'X'
                } else if done + partial == 0 {
                    b' '
                } else {
                    b'-'
                });
            }
        }
        if let Some(parent) = item.parent {
            changed[parent] |= changed[index];
        }
        let parent = item.parent.unwrap_or(items.len());
        if let Some(state) = states[index] {
            let count = &mut counts[parent];
            count.0 += usize::from(checked(state));
            count.1 += 1;
            count.2 += usize::from(state == b'-');
            let (offset, old) = item.checkbox.unwrap();
            if old != state && !(checked(old) && checked(state)) {
                edits.push(Edit {
                    range: offset..offset + 1,
                    text: char::from(state).to_string(),
                });
            }
        } else {
            counts[parent].0 += done;
            counts[parent].1 += total;
            counts[parent].2 += partial;
        }
    }
    if let Some(heading) = heading {
        let (offset, body, _) = lines[heading.lines.start];
        let (done, total, _) = counts[items.len()];
        cookie_edits(&mut edits, offset, body, done, total);
    }
    edits.sort_unstable_by_key(|edit| edit.range.start);
    edits
}

fn checked(state: u8) -> bool {
    matches!(state, b'X' | b'x')
}

fn list_payload(content: &str) -> Option<&str> {
    let bytes = content.as_bytes();
    let marker = match bytes {
        [b'-' | b'+' | b'*', ..] => 1,
        _ => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits == 0 || !matches!(bytes.get(digits), Some(b'.' | b')')) {
                return None;
            }
            digits + 1
        }
    };
    let rest = &content[marker..];
    if rest.starts_with([' ', '\t']) {
        Some(rest.trim_start_matches([' ', '\t']))
    } else {
        None
    }
}

fn cookie_edits(edits: &mut Vec<Edit>, offset: usize, body: &str, done: usize, total: usize) {
    for (start, tail) in body
        .match_indices('[')
        .map(|(start, _)| (start, &body[start + 1..]))
    {
        let Some((cookie, _)) = tail.split_once(']') else {
            continue;
        };
        let number = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        let replacement = if cookie.strip_suffix('%').is_some_and(number) {
            format!(
                "{}%",
                done.saturating_mul(100).checked_div(total).unwrap_or(0)
            )
        } else if cookie
            .split_once('/')
            .is_some_and(|(n, d)| number(n) && number(d))
        {
            format!("{done}/{total}")
        } else {
            continue;
        };
        if replacement != cookie {
            let range: Range<usize> = offset + start + 1..offset + start + 1 + cookie.len();
            edits.push(Edit {
                range,
                text: replacement,
            });
        }
    }
}
