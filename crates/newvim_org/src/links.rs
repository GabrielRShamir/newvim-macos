use crate::{Flavor, visible_lines};
use std::ops::Range;

/// The destination of an Org link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTarget<'a> {
    /// A URL with its scheme.
    Url(&'a str),
    /// A file and an optional Org search suffix.
    File {
        /// The path as written.
        path: &'a str,
        /// Text after the `::` separator.
        search: Option<&'a str>,
    },
    /// An explicit heading search, without the leading asterisk.
    Heading(&'a str),
    /// A custom ID, without the leading hash.
    CustomId(&'a str),
    /// An Org ID, without the `id:` prefix.
    Id(&'a str),
    /// An implicit Org search or named target.
    Fuzzy(&'a str),
}

/// An Org link borrowing its target and description from the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link<'a> {
    /// Half-open UTF-8 byte range of the complete link.
    pub range: Range<usize>,
    /// Classified destination.
    pub target: LinkTarget<'a>,
    /// Optional human-readable description.
    pub description: Option<&'a str>,
}

/// Find the Org bracket link or bare URL covering a UTF-8 byte offset.
pub fn link_at(text: &str, offset: usize) -> Option<Link<'_>> {
    if !text.is_char_boundary(offset) {
        return None;
    }
    let lines = visible_lines(text, Flavor::Org);
    let index = lines
        .partition_point(|entry| entry.0 <= offset)
        .checked_sub(1)?;
    let (start, line, visible) = lines[index];
    if !visible || offset == text.len() {
        return None;
    }
    let boundary = |&(_, line, visible): &(usize, &str, bool)| {
        !visible
            || line.trim().is_empty()
            || line
                .trim_start_matches('*')
                .strip_prefix([' ', '\t'])
                .is_some()
                && line.starts_with('*')
    };
    let first = lines[..=index]
        .iter()
        .rposition(boundary)
        .map_or(0, |row| row + usize::from(row != index));
    let paragraph_start = lines[first].0;
    let paragraph_end = if boundary(&lines[index]) {
        start + line.len()
    } else {
        lines[index + 1..]
            .iter()
            .find(|line| boundary(line))
            .map_or(text.len(), |line| line.0)
    };
    let paragraph = &text[paragraph_start..paragraph_end];
    let mut from = 0;
    while let Some(open) = unescaped(paragraph, "[[", from) {
        if paragraph_start + open > offset {
            break;
        }
        let Some(close) = unescaped(paragraph, "]]", open + 2) else {
            break;
        };
        let range = paragraph_start + open..paragraph_start + close + 2;
        if range.contains(&offset) {
            let body = &paragraph[open + 2..close];
            let (target, description) = unescaped(body, "][", 0).map_or((body, None), |split| {
                (&body[..split], Some(&body[split + 2..]))
            });
            return (!target.is_empty()).then(|| Link {
                range,
                target: classify(target),
                description,
            });
        }
        from = close + 2;
    }

    let cursor = offset - start;
    for (index, _) in line
        .char_indices()
        .take_while(|(index, _)| *index <= cursor)
    {
        if index > 0
            && line[..index].ends_with(|c: char| c.is_alphanumeric() || "_+-./:@".contains(c))
        {
            continue;
        }
        let tail = &line[index..];
        let Some(scheme) = ["http://", "https://", "ftp://", "mailto:"]
            .into_iter()
            .find(|scheme| {
                tail.get(..scheme.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
            })
        else {
            continue;
        };
        let end = tail
            .find(|c: char| c.is_whitespace() || "<>\"'[]".contains(c))
            .unwrap_or(tail.len());
        let mut url = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        while url.ends_with(')')
            && url.bytes().filter(|&b| b == b')').count()
                > url.bytes().filter(|&b| b == b'(').count()
        {
            url = url[..url.len() - 1].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        }
        if url.len() > scheme.len() && (index..index + url.len()).contains(&cursor) {
            return Some(Link {
                range: start + index..start + index + url.len(),
                target: LinkTarget::Url(url),
                description: None,
            });
        }
    }
    None
}

fn unescaped(text: &str, pattern: &str, mut from: usize) -> Option<usize> {
    while let Some(relative) = text[from..].find(pattern) {
        let index = relative + from;
        if text.as_bytes()[..index]
            .iter()
            .rev()
            .take_while(|&&b| b == b'\\')
            .count()
            .is_multiple_of(2)
        {
            return Some(index);
        }
        from = index + 1;
    }
    None
}

fn classify(target: &str) -> LinkTarget<'_> {
    if let Some(title) = target.strip_prefix('*') {
        LinkTarget::Heading(title)
    } else if let Some(id) = target.strip_prefix('#') {
        LinkTarget::CustomId(id)
    } else if let Some(id) = target.strip_prefix("id:") {
        LinkTarget::Id(id)
    } else if let Some(path) = target.strip_prefix("file:").or_else(|| {
        target
            .starts_with(['/', '~'])
            .then_some(target)
            .or_else(|| (target.starts_with("./") || target.starts_with("../")).then_some(target))
    }) {
        let (path, search) = path
            .split_once("::")
            .map_or((path, None), |(path, search)| (path, Some(search)));
        LinkTarget::File { path, search }
    } else if target.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"+.-".contains(&c))
    }) {
        LinkTarget::Url(target)
    } else {
        LinkTarget::Fuzzy(target)
    }
}
