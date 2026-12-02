//! Windowless Org editing and shared Markdown outline operations.

use std::ops::Range;

mod agenda;
mod checkbox;
mod links;
mod table;
#[cfg(test)]
mod tests;

pub use agenda::{AgendaEntry, AgendaKind, Date, Timestamp, agenda};
pub use checkbox::toggle_checkbox;
pub use links::{Link, LinkTarget, link_at};
pub use table::{TableMotion, edit_table};

/// A replacement in the original text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// Half-open UTF-8 byte range.
    pub range: Range<usize>,
    /// Replacement text.
    pub text: String,
}

/// The document syntax used by shared operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    /// Org headings and lists.
    Org,
    /// Markdown ATX headings and task lists.
    Markdown,
}

/// An outline entry borrowing from the source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading<'a> {
    /// Heading depth, starting at one.
    pub level: usize,
    /// Org TODO keyword, if present.
    pub todo: Option<&'a str>,
    /// Org priority letter, if present.
    pub priority: Option<char>,
    /// Heading text with syntax and metadata removed.
    pub title: &'a str,
    /// Trailing Org tags in source order.
    pub tags: Vec<&'a str>,
    /// Half-open zero-based line range of the heading and its descendants.
    pub lines: Range<usize>,
}

/// Parse headings in source order.
pub fn outline(text: &str, flavor: Flavor) -> Vec<Heading<'_>> {
    let lines = visible_lines(text, flavor);
    parse(&lines, flavor, &todo_sequences(&lines, flavor))
        .into_iter()
        .map(|entry| entry.heading)
        .collect()
}

/// Return the body and descendants that a fold hides, excluding the heading line.
pub fn fold_range(heading: &Heading<'_>) -> Option<Range<usize>> {
    let start = heading.lines.start + 1;
    (start < heading.lines.end).then_some(start..heading.lines.end)
}

/// Cycle one heading through folded, children and subtree, preserving outside folds.
///
/// Pass the line ranges currently folded. States with identical folds are skipped.
pub fn cycle_visibility(
    text: &str,
    flavor: Flavor,
    line: usize,
    folded: &[Range<usize>],
) -> Vec<Range<usize>> {
    let headings = outline(text, flavor);
    let Some(index) = headings.iter().position(|h| h.lines.start == line) else {
        return folded.to_vec();
    };
    let heading = &headings[index];
    let Some(full) = fold_range(heading) else {
        return folded.to_vec();
    };
    let mut inside = Vec::new();
    let mut outside = Vec::new();
    for range in folded {
        if range.start < full.end && range.end > full.start {
            inside.push(range.start.max(full.start)..range.end.min(full.end));
            if range.start < full.start {
                outside.push(range.start..full.start);
            }
            if range.end > full.end {
                outside.push(full.end..range.end);
            }
        } else {
            outside.push(range.clone());
        }
    }
    let mut cursor = full.start;
    let mut children = Vec::new();
    for child in &headings[index + 1..] {
        if child.lines.start >= full.end {
            break;
        }
        if child.lines.start >= cursor {
            if cursor == full.start && cursor < child.lines.start {
                children.push(cursor..child.lines.start);
            }
            children.extend(fold_range(child));
            cursor = child.lines.end;
        }
    }
    let next = if same_folds(&inside, std::slice::from_ref(&full)) {
        children
    } else if !inside.is_empty() && same_folds(&inside, &children) {
        Vec::new()
    } else {
        vec![full]
    };
    outside.extend(next);
    outside.sort_unstable_by_key(|range| range.start);
    outside
}

/// Cycle the whole outline through overview, contents and show all.
///
/// Overview exposes root headings. Contents exposes all headings. Text before
/// the first heading stays visible in both states.
pub fn cycle_global_visibility(
    text: &str,
    flavor: Flavor,
    folded: &[Range<usize>],
) -> Vec<Range<usize>> {
    let headings = outline(text, flavor);
    let mut end = 0;
    let mut overview = Vec::new();
    for heading in &headings {
        if heading.lines.start >= end {
            overview.extend(fold_range(heading));
            end = heading.lines.end;
        }
    }
    let contents: Vec<_> = headings
        .iter()
        .enumerate()
        .filter_map(|(index, heading)| {
            let start = heading.lines.start + 1;
            let end = headings
                .get(index + 1)
                .map_or(heading.lines.end, |next| next.lines.start);
            (start < end).then_some(start..end)
        })
        .collect();
    if same_folds(folded, &overview) {
        if same_folds(&overview, &contents) {
            Vec::new()
        } else {
            contents
        }
    } else if same_folds(folded, &contents) && !folded.is_empty() {
        Vec::new()
    } else {
        overview
    }
}

fn same_folds(left: &[Range<usize>], right: &[Range<usize>]) -> bool {
    fn union(ranges: &[Range<usize>]) -> Vec<Range<usize>> {
        let mut ranges = ranges.to_vec();
        ranges.sort_unstable_by_key(|range| range.start);
        let mut merged: Vec<Range<usize>> = Vec::new();
        for range in ranges.into_iter().filter(|range| !range.is_empty()) {
            if let Some(last) = merged.last_mut()
                && last.end >= range.start
            {
                last.end = last.end.max(range.end);
            } else {
                merged.push(range);
            }
        }
        merged
    }
    union(left) == union(right)
}

/// Advance an Org heading's TODO keyword. An unmarked heading starts the first sequence.
pub fn cycle_todo(text: &str, line: usize) -> Option<Edit> {
    let lines = visible_lines(text, Flavor::Org);
    let sequences = todo_sequences(&lines, Flavor::Org);
    let entry = parse(&lines, Flavor::Org, &sequences)
        .into_iter()
        .find(|e| e.heading.lines.start == line)?;
    let start = entry.marker.end;
    let body = lines[line].1;
    let rest = &body[entry.marker.len()..];
    if let Some(todo) = entry.heading.todo {
        let (sequence, index) = sequences.iter().find_map(|s| {
            s.words
                .iter()
                .position(|word| *word == todo)
                .map(|index| (s, index))
        })?;
        let keyword_start = start + rest.len() - rest.trim_start().len();
        let keyword_end = keyword_start + todo.len();
        let (end, replacement) = if let Some(next) = sequence.words.get(index + 1) {
            (keyword_end, (*next).to_owned())
        } else {
            let tail = &rest[keyword_end - start..];
            (
                keyword_end + tail.len() - tail.trim_start().len(),
                String::new(),
            )
        };
        Some(Edit {
            range: keyword_start..end,
            text: replacement,
        })
    } else {
        let keyword = sequences.first()?.words.first()?;
        let leading = rest.len() - rest.trim_start().len();
        let offset = start + leading;
        let insert = match (leading == 0, rest.trim_start().is_empty()) {
            (true, _) => format!(" {keyword}"),
            (false, true) => (*keyword).to_owned(),
            (false, false) => format!("{keyword} "),
        };
        Some(Edit {
            range: offset..offset,
            text: insert,
        })
    }
}

/// Raise a heading by one level, optionally raising its descendants too.
pub fn promote_heading(text: &str, flavor: Flavor, line: usize, subtree: bool) -> Vec<Edit> {
    shift_heading(text, flavor, line, subtree, true)
}

/// Lower a heading by one level, optionally lowering its descendants too.
pub fn demote_heading(text: &str, flavor: Flavor, line: usize, subtree: bool) -> Vec<Edit> {
    shift_heading(text, flavor, line, subtree, false)
}

fn shift_heading(
    text: &str,
    flavor: Flavor,
    line: usize,
    subtree: bool,
    promote: bool,
) -> Vec<Edit> {
    let lines = visible_lines(text, flavor);
    let entries = parse(&lines, flavor, &todo_sequences(&lines, flavor));
    let Some(index) = entries.iter().position(|e| e.heading.lines.start == line) else {
        return Vec::new();
    };
    let end = if subtree {
        entries[index].heading.lines.end
    } else {
        line + 1
    };
    let entries: Vec<_> = entries[index..]
        .iter()
        .take_while(|e| e.heading.lines.start < end)
        .collect();
    if entries.iter().any(|e| {
        if promote {
            e.heading.level == 1
        } else {
            flavor == Flavor::Markdown && e.heading.level == 6
        }
    }) {
        return Vec::new();
    }
    entries
        .into_iter()
        .map(|entry| {
            let end = entry.marker.end;
            if promote {
                Edit {
                    range: end - 1..end,
                    text: String::new(),
                }
            } else {
                Edit {
                    range: end..end,
                    text: if flavor == Flavor::Org { "*" } else { "#" }.to_owned(),
                }
            }
        })
        .collect()
}

struct Entry<'a> {
    heading: Heading<'a>,
    marker: Range<usize>,
}

fn parse<'a>(
    lines: &[(usize, &'a str, bool)],
    flavor: Flavor,
    sequences: &[TodoSequence<'a>],
) -> Vec<Entry<'a>> {
    let mut headings: Vec<Entry<'a>> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for (line, (start, body, visible)) in lines.iter().copied().enumerate() {
        if !visible {
            continue;
        }
        let content = match flavor {
            Flavor::Org => body,
            Flavor::Markdown => body.trim_start_matches(' '),
        };
        let indent = body.len() - content.len();
        let marker = if flavor == Flavor::Org { b'*' } else { b'#' };
        let level = content.bytes().take_while(|b| *b == marker).count();
        let mut title = &content[level..];
        if level == 0
            || (flavor == Flavor::Markdown && (indent > 3 || level > 6))
            || (!title.is_empty() && !title.starts_with([' ', '\t']))
            || (flavor == Flavor::Org && title.is_empty())
        {
            continue;
        }
        let mut todo = None;
        let mut priority = None;
        let mut tags = Vec::new();
        if flavor == Flavor::Org {
            title = title.trim();
            if let Some((base, value)) = trailing_tags(title) {
                title = base;
                tags = value;
            }
            if let Some(word) = title.split_whitespace().next()
                && sequences
                    .iter()
                    .any(|sequence| sequence.words.contains(&word))
            {
                todo = Some(word);
                title = title[word.len()..].trim_start();
            }
            if let [b'[', b'#', letter @ b'A'..=b'Z', b']', ..] = title.as_bytes()
                && title[4..].chars().next().is_none_or(char::is_whitespace)
            {
                priority = Some(char::from(*letter));
                title = title[4..].trim_start();
            }
        } else {
            let tail = title.trim_end();
            let hashes = tail.trim_end_matches('#');
            title = if hashes.ends_with([' ', '\t']) {
                hashes
            } else {
                tail
            }
            .trim();
        }
        while stack
            .last()
            .is_some_and(|index| headings[*index].heading.level >= level)
        {
            headings[stack.pop().unwrap()].heading.lines.end = line;
        }
        stack.push(headings.len());
        let start = start + indent;
        headings.push(Entry {
            heading: Heading {
                level,
                todo,
                priority,
                title,
                tags,
                lines: line..lines.len(),
            },
            marker: start..start + level,
        });
    }
    headings
}

fn trailing_tags(title: &str) -> Option<(&str, Vec<&str>)> {
    let start = title.rfind(char::is_whitespace).map_or(0, |index| {
        index + title[index..].chars().next().unwrap().len_utf8()
    });
    let tags: Vec<_> = title[start..]
        .strip_prefix(':')?
        .strip_suffix(':')?
        .split(':')
        .collect();
    tags.iter()
        .all(|tag| {
            !tag.is_empty()
                && tag
                    .chars()
                    .all(|c| c.is_alphanumeric() || "_@#%".contains(c))
        })
        .then(|| (title[..start].trim_end(), tags))
}

struct TodoSequence<'a> {
    words: Vec<&'a str>,
    done_at: usize,
}

fn todo_sequences<'a>(lines: &[(usize, &'a str, bool)], flavor: Flavor) -> Vec<TodoSequence<'a>> {
    let mut sequences = Vec::new();
    if flavor == Flavor::Markdown {
        return sequences;
    }
    for &(_, line, _) in lines.iter().filter(|entry| entry.2) {
        let Some((key, value)) = line.trim_start().split_once(':') else {
            continue;
        };
        if !(key.eq_ignore_ascii_case("#+TODO") || key.eq_ignore_ascii_case("#+SEQ_TODO")) {
            continue;
        }
        let mut words = Vec::new();
        let mut divider = None;
        for token in value.split_whitespace() {
            let word = token.split('(').next().unwrap();
            if word == "|" {
                divider = Some(words.len());
            } else if !word.is_empty() {
                words.push(word);
            }
        }
        if !words.is_empty() {
            sequences.push(TodoSequence {
                done_at: divider.unwrap_or(words.len() - 1),
                words,
            });
        }
    }
    if sequences.is_empty() {
        sequences.push(TodoSequence {
            words: vec!["TODO", "DONE"],
            done_at: 1,
        });
    }
    sequences
}

fn source_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = 0;
    text.split_inclusive('\n').map(move |raw| {
        let offset = start;
        start += raw.len();
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        (offset, line.strip_suffix('\r').unwrap_or(line))
    })
}

fn visible_lines(text: &str, flavor: Flavor) -> Vec<(usize, &str, bool)> {
    let mut drawer = false;
    let mut fence = None;
    source_lines(text)
        .map(|(offset, line)| {
            let visible = match flavor {
                Flavor::Org => {
                    let trimmed = line.trim();
                    drawer |= trimmed.eq_ignore_ascii_case(":PROPERTIES:");
                    let visible = !drawer;
                    if trimmed.eq_ignore_ascii_case(":END:") {
                        drawer = false;
                    }
                    visible
                }
                Flavor::Markdown => {
                    let trimmed = line.trim_start_matches(' ');
                    let mut visible = fence.is_none();
                    if line.len() - trimmed.len() <= 3
                        && let Some(marker @ (b'`' | b'~')) = trimmed.bytes().next()
                    {
                        let count = trimmed.bytes().take_while(|b| *b == marker).count();
                        let tail = &trimmed[count..];
                        if let Some((open, width)) = fence {
                            if marker == open && count >= width && tail.trim().is_empty() {
                                fence = None;
                            }
                        } else if count >= 3 && (marker == b'~' || !tail.contains('`')) {
                            fence = Some((marker, count));
                            visible = false;
                        }
                    }
                    visible
                }
            };
            (offset, line, visible)
        })
        .collect()
}
