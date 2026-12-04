//! The Org module: outline folding, TODO states, checkboxes, tables, links and an agenda
//! for `.org` files. Folding, heading levels and checkboxes work in Markdown too.
//!
//! All the text logic is in `newvim_org`, which needs no window. This crate reads the
//! buffer, asks what to change, and applies the answer to the editor. A command that has
//! nothing to do where the cursor is passes the key on, so Tab still indents.

mod agenda;
#[cfg(test)]
mod tests;

use std::{ops::Range, path::PathBuf};

use editor::{Editor, MultiBufferOffset, SelectionEffects, ToPoint as _};
use gpui::{Action, App, Context, TaskExt as _, WeakEntity, Window, actions};
use language::Point;
use multi_buffer::MultiBufferRow;
use newvim_module::{Keymap, Module};
use newvim_org::{Flavor, LinkTarget, TableMotion};
use workspace::OpenOptions;

pub use agenda::Agenda;

actions!(
    org,
    [
        /// On a heading: fold it, then show its subheadings, then show everything.
        /// In a table: line up the columns and go to the next cell.
        Cycle,
        /// Folds the whole outline: top level only, then all headings, then everything.
        /// In a table: line up the columns and go to the previous cell.
        CycleGlobal,
        /// Ticks the checkbox on this line, or moves the heading to its next TODO state.
        Toggle,
        /// Makes this heading one level higher.
        Promote,
        /// Makes this heading one level lower.
        Demote,
        /// Makes this heading and everything under it one level higher.
        PromoteSubtree,
        /// Makes this heading and everything under it one level lower.
        DemoteSubtree,
        /// Follows the link under the cursor.
        OpenLink,
    ]
);

pub const MODULE: Module = Module::new(
    "org",
    "Org outlines, TODOs, checkboxes, tables and agenda; outlines for Markdown",
    init,
)
.keymap(Keymap::Inline(KEYMAP));

/// Alt-arrows and alt-enter are Org's own keys, so they are not taken from Markdown.
const KEYMAP: &str = r#"[
  {
    "context": "Editor && mode == full && !showing_completions && (extension == org || extension == md || extension == markdown)",
    "bindings": {
      "tab": "org::Cycle",
      "shift-tab": "org::CycleGlobal",
      "secondary-enter": "org::Toggle"
    }
  },
  {
    "context": "Editor && mode == full && extension == org",
    "bindings": {
      "alt-left": "org::Promote",
      "alt-right": "org::Demote",
      "alt-shift-left": "org::PromoteSubtree",
      "alt-shift-right": "org::DemoteSubtree",
      "alt-enter": "org::OpenLink"
    }
  }
]"#;

fn init(cx: &mut App) {
    agenda::init(cx);
    cx.observe_new(|editor: &mut Editor, _, cx| {
        if !editor.mode().is_full() {
            return;
        }
        let handle = cx.entity().downgrade();
        register(editor, &handle, |editor, _: &Cycle, window, cx| {
            cycle(editor, false, window, cx)
        });
        register(editor, &handle, |editor, _: &CycleGlobal, window, cx| {
            cycle(editor, true, window, cx)
        });
        register(editor, &handle, |editor, _: &Toggle, window, cx| {
            toggle(editor, window, cx)
        });
        register(editor, &handle, |editor, _: &Promote, window, cx| {
            shift(editor, false, false, window, cx)
        });
        register(editor, &handle, |editor, _: &Demote, window, cx| {
            shift(editor, true, false, window, cx)
        });
        register(editor, &handle, |editor, _: &PromoteSubtree, window, cx| {
            shift(editor, false, true, window, cx)
        });
        register(editor, &handle, |editor, _: &DemoteSubtree, window, cx| {
            shift(editor, true, true, window, cx)
        });
        register(editor, &handle, |editor, _: &OpenLink, window, cx| {
            open_link(editor, window, cx)
        });
    })
    .detach();
}

/// Register `run` for action `A`. When it returns false the key press goes on to
/// whatever else is bound to it.
fn register<A: Action>(
    editor: &mut Editor,
    handle: &WeakEntity<Editor>,
    run: impl Fn(&mut Editor, &A, &mut Window, &mut Context<Editor>) -> bool + 'static,
) {
    let handle = handle.clone();
    editor
        .register_action(move |action: &A, window, cx| {
            let done = handle.update(cx, |editor, cx| run(editor, action, window, cx));
            if !done.unwrap_or(false) {
                cx.propagate();
            }
        })
        .detach();
}

// shortcut: by file extension, as the key bindings are; use the buffer's language once
// untitled Org buffers matter.
pub(crate) fn flavor_of(extension: &str) -> Option<Flavor> {
    match extension.to_ascii_lowercase().as_str() {
        "org" => Some(Flavor::Org),
        "md" | "markdown" => Some(Flavor::Markdown),
        _ => None,
    }
}

/// What a command needs to know about the buffer under the cursor.
struct Doc {
    text: String,
    flavor: Flavor,
    /// Byte offset of the cursor.
    cursor: usize,
    /// Zero-based line of the cursor.
    line: usize,
    /// Where relative file links start from.
    folder: Option<PathBuf>,
}

fn doc(editor: &mut Editor, cx: &mut Context<Editor>) -> Option<Doc> {
    let buffer = editor.buffer().read(cx).as_singleton()?;
    let file = buffer.read(cx).file()?.clone();
    let flavor = flavor_of(file.full_path(cx).extension()?.to_str()?)?;
    let folder = file
        .as_local()
        .and_then(|file| Some(file.abs_path(cx).parent()?.to_path_buf()));
    let snapshot = editor.display_snapshot(cx);
    let head = editor.selections.newest::<Point>(&snapshot).head();
    let buffer = snapshot.buffer_snapshot();
    Some(Doc {
        text: buffer.text(),
        flavor,
        cursor: buffer.point_to_offset(head).0,
        line: head.row as usize,
        folder,
    })
}

fn apply(
    editor: &mut Editor,
    edits: Vec<newvim_org::Edit>,
    cursor: Option<usize>,
    window: &mut Window,
    cx: &mut Context<Editor>,
) -> bool {
    if edits.is_empty() {
        return false;
    }
    editor.transact(window, cx, |editor, window, cx| {
        editor.edit(
            edits.into_iter().map(|edit| {
                (
                    MultiBufferOffset(edit.range.start)..MultiBufferOffset(edit.range.end),
                    edit.text,
                )
            }),
            cx,
        );
        if let Some(cursor) = cursor.map(MultiBufferOffset) {
            editor.change_selections(SelectionEffects::default(), window, cx, |selections| {
                selections.select_ranges([cursor..cursor])
            });
        }
    });
    true
}

fn cycle(editor: &mut Editor, global: bool, window: &mut Window, cx: &mut Context<Editor>) -> bool {
    let Some(doc) = doc(editor, cx) else {
        return false;
    };
    let motion = if global {
        TableMotion::PreviousCell
    } else {
        TableMotion::NextCell
    };
    if doc.flavor == Flavor::Org
        && let Some((edit, cursor)) = newvim_org::edit_table(&doc.text, doc.cursor, motion)
    {
        return apply(editor, vec![edit], Some(cursor), window, cx);
    }
    let headings = newvim_org::outline(&doc.text, doc.flavor);
    let on_heading = headings
        .iter()
        .any(|heading| heading.lines.start == doc.line);
    // Shift-Tab folds the outline from anywhere in an Org file, as Org does. In Markdown
    // it must stay "outdent" inside lists, so there it only acts on a heading.
    if headings.is_empty() || !(on_heading || (global && doc.flavor == Flavor::Org)) {
        return false;
    }
    let folded = folded_lines(editor, cx);
    let folded = if global {
        newvim_org::cycle_global_visibility(&doc.text, doc.flavor, &folded)
    } else {
        newvim_org::cycle_visibility(&doc.text, doc.flavor, doc.line, &folded)
    };
    set_folded_lines(editor, &folded, window, cx);
    true
}

/// The hidden line ranges, in `newvim_org`'s terms: a fold that starts at the end of
/// line 3 and ends on line 7 hides lines 4..8.
fn folded_lines(editor: &mut Editor, cx: &mut Context<Editor>) -> Vec<Range<usize>> {
    let snapshot = editor.display_snapshot(cx);
    let buffer = snapshot.buffer_snapshot();
    snapshot
        .folds_in_range(MultiBufferOffset(0)..buffer.len())
        .map(|fold| {
            let (start, end) = (
                fold.range.start.to_point(buffer),
                fold.range.end.to_point(buffer),
            );
            start.row as usize + 1..end.row as usize + 1
        })
        .filter(|lines| !lines.is_empty())
        .collect()
}

fn set_folded_lines(
    editor: &mut Editor,
    lines: &[Range<usize>],
    window: &mut Window,
    cx: &mut Context<Editor>,
) {
    let buffer = editor.buffer().read(cx).snapshot(cx);
    let last_row = buffer.max_point().row;
    let end_of = |line: usize| {
        let row = (line as u32).min(last_row);
        Point::new(row, buffer.line_len(MultiBufferRow(row)))
    };
    let ranges: Vec<Range<Point>> = lines
        .iter()
        .filter(|lines| lines.start > 0 && lines.start < lines.end)
        .map(|lines| end_of(lines.start - 1)..end_of(lines.end - 1))
        .collect();
    editor.unfold_ranges(&[MultiBufferOffset(0)..buffer.len()], true, false, cx);
    editor.fold_ranges(ranges, false, window, cx);
}

fn toggle(editor: &mut Editor, window: &mut Window, cx: &mut Context<Editor>) -> bool {
    let Some(doc) = doc(editor, cx) else {
        return false;
    };
    let mut edits = newvim_org::toggle_checkbox(&doc.text, doc.flavor, doc.line);
    if edits.is_empty() && doc.flavor == Flavor::Org {
        edits.extend(newvim_org::cycle_todo(&doc.text, doc.line));
    }
    apply(editor, edits, None, window, cx)
}

fn shift(
    editor: &mut Editor,
    demote: bool,
    subtree: bool,
    window: &mut Window,
    cx: &mut Context<Editor>,
) -> bool {
    let Some(doc) = doc(editor, cx) else {
        return false;
    };
    let edits = if demote {
        newvim_org::demote_heading(&doc.text, doc.flavor, doc.line, subtree)
    } else {
        newvim_org::promote_heading(&doc.text, doc.flavor, doc.line, subtree)
    };
    apply(editor, edits, None, window, cx)
}

fn open_link(editor: &mut Editor, window: &mut Window, cx: &mut Context<Editor>) -> bool {
    let Some(doc) = doc(editor, cx) else {
        return false;
    };
    let Some(link) = newvim_org::link_at(&doc.text, doc.cursor) else {
        return false;
    };
    match link.target {
        LinkTarget::Url(url) => cx.open_url(url),
        LinkTarget::File { path, .. } => {
            let (Some(workspace), Some(folder)) = (editor.workspace(), doc.folder) else {
                return false;
            };
            let path = match path.strip_prefix("~/") {
                Some(rest) => util::paths::home_dir().join(rest),
                None => folder.join(path),
            };
            workspace.update(cx, |workspace, cx| {
                workspace
                    .open_abs_path(path, OpenOptions::default(), window, cx)
                    .detach_and_log_err(cx);
            });
        }
        LinkTarget::Heading(title) | LinkTarget::Fuzzy(title) => {
            let headings = newvim_org::outline(&doc.text, doc.flavor);
            let Some(heading) = headings
                .iter()
                .find(|heading| heading.title.eq_ignore_ascii_case(title))
            else {
                return false;
            };
            editor.go_to_singleton_buffer_point(
                Point::new(heading.lines.start as u32, 0),
                window,
                cx,
            );
        }
        // shortcut: needs an index of :ID: and :CUSTOM_ID: properties; add with org-id.
        LinkTarget::CustomId(_) | LinkTarget::Id(_) => return false,
    }
    true
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn flavor_follows_the_file_extension() {
        assert_eq!(flavor_of("org"), Some(Flavor::Org));
        assert_eq!(flavor_of("MD"), Some(Flavor::Markdown));
        assert_eq!(flavor_of("markdown"), Some(Flavor::Markdown));
        assert_eq!(flavor_of("txt"), None);
    }

    #[test]
    fn default_keymap_is_json() {
        let keymap: serde_json::Value = serde_json::from_str(KEYMAP).unwrap();
        assert_eq!(keymap.as_array().map(Vec::len), Some(2));
    }
}
