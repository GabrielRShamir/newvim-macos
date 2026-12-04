use crate::{Flavor, parse, todo_sequences, visible_lines};
use std::{ops::RangeInclusive, path::Path};

/// A validated Gregorian calendar date, ordered chronologically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    /// Construct a date in years 1 through 9999.
    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        (year > 0
            && year <= 9999
            && month > 0
            && month <= 12
            && day > 0
            && day <= days_in_month(year, month))
        .then_some(Self { year, month, day })
    }

    /// Return the year, month and day.
    pub fn parts(self) -> (u16, u8, u8) {
        (self.year, self.month, self.day)
    }

    /// Move by signed calendar days, returning None outside the supported years.
    pub fn add_days(mut self, mut days: i32) -> Option<Self> {
        if days.unsigned_abs() >= 3_652_059 {
            return None;
        }
        while days != 0 {
            if days > 0 {
                let remaining = i32::from(days_in_month(self.year, self.month) - self.day);
                if days <= remaining {
                    self.day += days as u8;
                    break;
                }
                days -= remaining + 1;
                self.day = 1;
                if self.month == 12 {
                    self.year += 1;
                    self.month = 1;
                } else {
                    self.month += 1;
                }
            } else {
                let remaining = i32::from(self.day - 1);
                if -days <= remaining {
                    self.day -= (-days) as u8;
                    break;
                }
                days += remaining + 1;
                if self.month == 1 {
                    self.year -= 1;
                    self.month = 12;
                } else {
                    self.month -= 1;
                }
                self.day = days_in_month(self.year, self.month);
            }
            if !(1..=9999).contains(&self.year) {
                return None;
            }
        }
        Some(self)
    }
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// An active Org timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp<'a> {
    /// The calendar date.
    pub date: Date,
    /// Optional start time as (hour, minute) in 24-hour local time.
    pub time: Option<(u8, u8)>,
    /// The raw repeater token, such as `.+1w`.
    pub repeater: Option<&'a str>,
}

/// Why a heading appears in the agenda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AgendaKind {
    /// An undated active TODO.
    Todo,
    /// A scheduled start date.
    Scheduled,
    /// A deadline.
    Deadline,
}

/// One agenda occurrence borrowing text and path from its input file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgendaEntry<'a> {
    /// Source file.
    pub path: &'a Path,
    /// Zero-based heading line.
    pub line: usize,
    /// Heading title.
    pub title: &'a str,
    /// Active TODO keyword, when present.
    pub todo: Option<&'a str>,
    /// Occurrence kind.
    pub kind: AgendaKind,
    /// Planning timestamp, when dated.
    pub timestamp: Option<Timestamp<'a>>,
}

/// Collect active agenda entries, sorted by date and time with undated TODOs last.
///
/// Each scheduled date or deadline produces an entry. An active TODO with no
/// planning date produces one undated entry. An inclusive range excludes
/// undated entries and dates outside the range. Repeaters are retained verbatim.
pub fn agenda<'a>(
    files: impl IntoIterator<Item = (&'a Path, &'a str)>,
    range: Option<RangeInclusive<Date>>,
) -> Vec<AgendaEntry<'a>> {
    let mut result = Vec::new();
    for (path, text) in files {
        let lines = visible_lines(text, Flavor::Org);
        let sequences = todo_sequences(&lines, Flavor::Org);
        for entry in parse(&lines, Flavor::Org, &sequences) {
            let h = entry.heading;
            if h.todo.is_some_and(|todo| {
                sequences
                    .iter()
                    .find_map(|s| {
                        s.words
                            .iter()
                            .position(|&word| word == todo)
                            .map(|i| i >= s.done_at)
                    })
                    .unwrap_or(false)
            }) {
                continue;
            }
            let line = h.lines.start;
            let mut push = |kind, timestamp: Option<Timestamp<'a>>| {
                if range
                    .as_ref()
                    .is_none_or(|range| timestamp.is_some_and(|t| range.contains(&t.date)))
                {
                    result.push(AgendaEntry {
                        path,
                        line,
                        title: h.title,
                        todo: h.todo,
                        kind,
                        timestamp,
                    });
                }
            };
            let mut dated = false;
            for &(_, content, visible) in &lines[line + 1..h.lines.end] {
                let content = content.trim_start();
                if !visible
                    || !(content.starts_with("SCHEDULED:")
                        || content.starts_with("DEADLINE:")
                        || content.starts_with("CLOSED:"))
                {
                    break;
                }
                let mut rest = content;
                while let Some((label, tail)) = rest.split_once(':') {
                    let tail = tail.trim_start();
                    let (open, close) = match tail.as_bytes().first() {
                        Some(b'<') => (b'<', '>'),
                        Some(b'[') => (b'[', ']'),
                        _ => break,
                    };
                    let Some((value, after)) = tail[1..].split_once(close) else {
                        break;
                    };
                    let kind = match label {
                        "SCHEDULED" => Some(AgendaKind::Scheduled),
                        "DEADLINE" => Some(AgendaKind::Deadline),
                        _ => None,
                    };
                    if let Some(kind) = kind
                        && open == b'<'
                        && let Some(timestamp) = parse_timestamp(value)
                    {
                        push(kind, Some(timestamp));
                        dated = true;
                    }
                    rest = after.trim_start();
                }
            }
            if !dated && h.todo.is_some() {
                push(AgendaKind::Todo, None);
            }
        }
    }
    result.sort_by_key(|entry| {
        (
            entry.timestamp.is_none(),
            entry.timestamp.map(|t| t.date),
            entry.timestamp.and_then(|t| t.time),
            entry.path,
            entry.line,
            entry.kind,
        )
    });
    result
}

fn parse_timestamp(value: &str) -> Option<Timestamp<'_>> {
    let mut fields = value.split_whitespace();
    let raw = fields.next()?;
    let (year, rest) = raw.split_once('-')?;
    let (month, day) = rest.split_once('-')?;
    if year.len() != 4
        || month.len() != 2
        || day.len() != 2
        || ![year, month, day]
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let date = Date::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?)?;
    let mut time = None;
    let mut repeater = None;
    for field in fields {
        if let Some((hour, minute)) = field.split('-').next().unwrap().split_once(':') {
            let hour = hour.parse().ok()?;
            let minute = minute.parse().ok()?;
            if hour >= 24 || minute >= 60 {
                return None;
            }
            time = Some((hour, minute));
        } else if field.starts_with(['+', '.']) {
            repeater = Some(field);
        }
    }
    Some(Timestamp {
        date,
        time,
        repeater,
    })
}
