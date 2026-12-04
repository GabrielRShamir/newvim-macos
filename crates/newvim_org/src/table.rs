use crate::{Edit, Flavor, visible_lines};
use std::ops::Range;
use unicode_width::UnicodeWidthStr;

/// Cursor movement to perform while aligning an Org table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableMotion {
    /// Keep the cursor in its current cell.
    Align,
    /// Visit the next data cell, appending a row if needed.
    NextCell,
    /// Visit the previous data cell, stopping at the first.
    PreviousCell,
}

enum Row<'a> {
    Rule,
    Cells(Vec<&'a str>),
}

/// Realign the table at a UTF-8 byte offset and return the edit and new absolute cursor.
///
/// Empty cells are padded to the table width. Navigation skips rule rows.
/// Existing line endings and indentation are preserved.
pub fn edit_table(text: &str, cursor: usize, motion: TableMotion) -> Option<(Edit, usize)> {
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let lines = visible_lines(text, Flavor::Org);
    let index = lines
        .partition_point(|&(offset, _, _)| offset <= cursor)
        .checked_sub(1)?;
    let table_line =
        |&(_, line, visible): &(usize, &str, bool)| visible && line.trim_start().starts_with('|');
    if !table_line(&lines[index]) || cursor > lines[index].0 + lines[index].1.len() {
        return None;
    }
    // Inside `#+begin_src` and the like a `|` line is that block's text (a Haskell guard, a pipe).
    let starts = |line: &str, prefix: &str| {
        let line = line.trim_start();
        line.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    let in_block = lines[..index].iter().fold(false, |open, &(_, line, _)| {
        (open || starts(line, "#+begin_")) && !starts(line, "#+end_")
    });
    if in_block {
        return None;
    }
    let first = lines[..index]
        .iter()
        .rposition(|line| !table_line(line))
        .map_or(0, |i| i + 1);
    let end = index
        + lines[index..]
            .iter()
            .take_while(|line| table_line(line))
            .count();
    let start_offset = lines[first].0;
    let end_offset = lines.get(end).map_or(text.len(), |line| line.0);
    let mut rows = Vec::new();
    let mut widths = Vec::new();
    let mut column = 0;
    let mut within = 0;
    for &(offset, line, _) in &lines[first..end] {
        let trimmed = line.trim();
        let body = &trimmed[1..];
        if body.starts_with('-') && body.bytes().all(|b| matches!(b, b'-' | b'+' | b'|')) {
            rows.push(Row::Rule);
            continue;
        }
        let body = body.strip_suffix('|').unwrap_or(body);
        let mut cells = Vec::new();
        let mut start = offset + line.len() - line.trim_start().len() + 1;
        for (col, raw) in body.split('|').enumerate() {
            let cell = raw.trim();
            if offset == lines[index].0 && cursor >= start - 1 {
                column = col;
                within = cursor
                    .saturating_sub(start + raw.len() - raw.trim_start().len())
                    .min(cell.len());
            }
            if col == widths.len() {
                widths.push(0);
            }
            widths[col] = widths[col].max(cell.width());
            cells.push(cell);
            start += raw.len() + 1;
        }
        rows.push(Row::Cells(cells));
    }
    if widths.is_empty() {
        return None;
    }

    let current = index - first;
    let (target_row, target_col) = match (&rows[current], motion) {
        (Row::Cells(_), TableMotion::Align) => (current, column),
        (Row::Cells(_), TableMotion::NextCell) if column + 1 < widths.len() => {
            (current, column + 1)
        }
        (Row::Cells(_), TableMotion::PreviousCell) if column > 0 => (current, column - 1),
        (_, TableMotion::NextCell) => (
            rows.iter()
                .enumerate()
                .skip(current + 1)
                .find(|(_, row)| matches!(row, Row::Cells(_)))
                .map_or(rows.len(), |(index, _)| index),
            0,
        ),
        (_, TableMotion::PreviousCell) => rows
            .iter()
            .enumerate()
            .take(current)
            .rev()
            .find(|(_, row)| matches!(row, Row::Cells(_)))
            .map_or_else(
                || {
                    (
                        rows.iter()
                            .position(|row| matches!(row, Row::Cells(_)))
                            .unwrap(),
                        0,
                    )
                },
                |(index, _)| (index, widths.len() - 1),
            ),
        (Row::Rule, TableMotion::Align) => (current, 0),
    };

    let append = target_row == rows.len();
    if append {
        rows.push(Row::Cells(Vec::new()));
    }
    let mut replacement = String::new();
    let mut new_cursor = start_offset;
    let (last_start, last_body, _) = lines[end - 1];
    let last_eol = &text[last_start + last_body.len()..end_offset];
    let eol = if text[start_offset..end_offset].contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    for (row, value) in rows.iter().enumerate() {
        let (_, body, _) = lines[first + row.min(end - first - 1)];
        replacement.push_str(&body[..body.len() - body.trim_start().len()]);
        replacement.push('|');
        match value {
            Row::Rule => {
                if row == target_row {
                    new_cursor = start_offset + replacement.len();
                }
                for (column, width) in widths.iter().enumerate() {
                    replacement.extend(std::iter::repeat_n('-', width + 2));
                    replacement.push(if column + 1 == widths.len() { '|' } else { '+' });
                }
            }
            Row::Cells(cells) => {
                for (column, width) in widths.iter().enumerate() {
                    let cell = cells.get(column).copied().unwrap_or("");
                    replacement.push(' ');
                    if row == target_row && column == target_col {
                        new_cursor = start_offset
                            + replacement.len()
                            + if motion == TableMotion::Align {
                                within
                            } else {
                                0
                            };
                    }
                    replacement.push_str(cell);
                    replacement.extend(std::iter::repeat_n(' ', width - cell.width() + 1));
                    replacement.push('|');
                }
            }
        }
        let terminator: Range<usize> = if first + row < end {
            let (offset, body, _) = lines[first + row];
            offset + body.len()..lines.get(first + row + 1).map_or(text.len(), |line| line.0)
        } else {
            end_offset - last_eol.len()..end_offset
        };
        if terminator.is_empty() && row + 1 < rows.len() {
            replacement.push_str(eol);
        } else {
            replacement.push_str(&text[terminator]);
        }
    }
    Some((
        Edit {
            range: start_offset..end_offset,
            text: replacement,
        },
        new_cursor,
    ))
}
