//! A workspace dock over Project's worktree snapshots.

use std::{collections::HashSet, ops::Range, path::PathBuf};

use fs::Fs;
use gpui::{
    Action, App, AppContext as _, ClickEvent, ClipboardItem, Context, Entity, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels,
    ReadGlobal as _, Render, Role, ScrollStrategy, SharedString, StatefulInteractiveElement,
    Styled, TaskExt as _, UniformListScrollHandle, WeakEntity, Window, actions, div,
    prelude::FluentBuilder as _, px, uniform_list,
};
use newvim_module::{Keymap, Module};
use project::{Entry, Event, Project, ProjectEntryId, ProjectPath, Worktree, WorktreeId};
use settings::{DockSide, ProjectPanelSettingsContent, Settings as _, SettingsStore};
use theme::ActiveTheme as _;
use util::paths::compare_rel_paths_by;
use workspace::{
    HideStatusItem, Panel, Workspace,
    dock::{DockPosition, PanelEvent},
    item::PreviewTabsSettings,
    notifications::NotifyTaskExt as _,
    ui::{Color, Icon, IconName, IconSize},
};
use zed_actions::{
    project_panel::{Toggle, ToggleFocus},
    workspace::{CopyPath, CopyRelativePath, OpenWithSystem},
};

actions!(
    project_panel,
    [
        /// Collapses the selected folder or selects the parent.
        CollapseSelectedEntry,
        /// Collapses the folders below each project root.
        CollapseAllEntries,
        /// Expands the selected folder or selects its first child.
        ExpandSelectedEntry,
        /// Opens the selected file or toggles the selected folder.
        Open,
        /// Opens the selected file as a regular tab or toggles the selected folder.
        OpenPermanent,
        /// Selects the parent folder of the current entry.
        SelectParent,
        /// Reveals the selected local entry in the system file manager.
        RevealInFileManager,
    ]
);

pub const MODULE: Module = Module::new("project-tree", "Browse the open project's files", init)
    .keymap(Keymap::Inline(
        r#"[
        {
            "context": "ProjectPanel",
            "bindings": {
                "enter": "project_panel::OpenPermanent",
                "space": "project_panel::Open",
                "up": "menu::SelectPrevious",
                "down": "menu::SelectNext",
                "home": "menu::SelectFirst",
                "end": "menu::SelectLast",
                "left": "project_panel::CollapseSelectedEntry",
                "right": "project_panel::ExpandSelectedEntry",
                "escape": "menu::Cancel"
            }
        }
    ]"#,
    ));

fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, window, cx| {
        workspace.register_action(|workspace, _: &ToggleFocus, window, cx| {
            workspace.toggle_panel_focus::<ProjectTree>(window, cx);
        });
        workspace.register_action(|workspace, _: &Toggle, window, cx| {
            if !workspace.toggle_panel_focus::<ProjectTree>(window, cx) {
                workspace.close_panel::<ProjectTree>(window, cx);
            }
        });

        if let Some(window) = window {
            let project = workspace.project().clone();
            let workspace_handle = cx.weak_entity();
            let panel = cx.new(|cx| ProjectTree::new(project, workspace_handle, window, cx));
            workspace.add_panel(panel, window, cx);
        }
    })
    .detach();
}

fn settings(cx: &App) -> ProjectPanelSettingsContent {
    SettingsStore::global(cx)
        .merged_settings()
        .project_panel
        .clone()
        .unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct EntryKey(WorktreeId, ProjectEntryId);

struct Row {
    key: EntryKey,
    path: ProjectPath,
    label: SharedString,
    depth: usize,
    directory: bool,
    muted: bool,
    ignored: bool,
}

fn entry_shown(entry: &Entry, settings: &ProjectPanelSettingsContent) -> bool {
    (!entry.is_hidden || !settings.hide_hidden.unwrap_or_default())
        && (!entry.is_ignored || !settings.hide_gitignore.unwrap_or_default())
}

fn expanded(depth: usize, overridden: bool) -> bool {
    (depth == 0) != overridden
}

fn visible_rows(
    worktree: &Worktree,
    fold_overrides: &HashSet<EntryKey>,
    settings: &ProjectPanelSettingsContent,
    rows: &mut Vec<Row>,
) {
    let Some(root) = worktree.root_entry() else {
        return;
    };
    let id = worktree.id();
    let mode = settings.sort_mode.unwrap_or_default().into();
    let order = settings.sort_order.unwrap_or_default().into();
    let mut pending = vec![(root, 0)];
    while let Some((entry, depth)) = pending.pop() {
        let key = EntryKey(id, entry.id);
        let directory = entry.is_dir();
        let label = match entry.path.file_name() {
            Some(name) => name.into(),
            None if worktree.root_name().is_empty() => {
                worktree.abs_path().to_string_lossy().into_owned().into()
            }
            None => worktree.root_name().as_unix_str().to_owned().into(),
        };
        rows.push(Row {
            key,
            path: ProjectPath {
                worktree_id: id,
                path: entry.path.clone(),
            },
            label,
            depth,
            directory,
            muted: entry.is_hidden || entry.is_ignored,
            ignored: entry.is_ignored,
        });
        if directory && expanded(depth, fold_overrides.contains(&key)) {
            let mut children: Vec<_> = worktree
                .child_entries(&entry.path)
                .filter(|child| entry_shown(child, settings))
                .collect();
            children.sort_by(|a, b| {
                compare_rel_paths_by((&a.path, a.is_file()), (&b.path, b.is_file()), mode, order)
            });
            pending.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
        }
    }
}

fn selection_after_refresh(rows: &[Row], old: &Row, index: usize) -> Option<usize> {
    rows.iter()
        .position(|row| row.key == old.key)
        .or_else(|| {
            // Choose the closest visible parent when a row is removed or filtered.
            rows.iter()
                .enumerate()
                .filter(|(_, row)| {
                    row.directory
                        && row.key.0 == old.key.0
                        && old.path.path.starts_with(&row.path.path)
                })
                .max_by_key(|(_, row)| row.depth)
                .map(|(index, _)| index)
        })
        .or_else(|| rows.len().checked_sub(1).map(|last| last.min(index)))
}

struct ProjectTree {
    project: Entity<Project>,
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    fold_overrides: HashSet<EntryKey>,
    rows: Vec<Row>,
    selected: Option<usize>,
    scroll_to_selection: bool,
    saw_folder: bool,
}

impl ProjectTree {
    fn new(
        project: Entity<Project>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |tree, _, cx| {
            tree.scroll_to_selection = true;
            cx.notify();
        })
        .detach();
        cx.on_blur(&focus, window, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<SettingsStore>(|tree, cx| tree.refresh(cx))
            .detach();
        cx.subscribe_in(&project, window, |tree, _, event, window, cx| match event {
            Event::WorktreeAdded(_)
            | Event::WorktreeRemoved(_)
            | Event::WorktreeOrderChanged
            | Event::WorktreePathsChanged { .. }
            | Event::WorktreeUpdatedEntries(_, _) => {
                tree.refresh(cx);
                if !tree.saw_folder && tree.has_folder() {
                    tree.saw_folder = true;
                    if settings(cx).starts_open.unwrap_or(true) {
                        let workspace = tree.workspace.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = workspace.update(cx, |workspace, cx| {
                                workspace.open_panel::<Self>(window, cx);
                            });
                        });
                    }
                }
            }
            Event::ActiveEntryChanged(Some(id))
                if settings(cx).auto_reveal_entries.unwrap_or(true) =>
            {
                tree.reveal(*id, false, cx);
            }
            Event::RevealInProjectPanel(id) => {
                tree.reveal(*id, true, cx);
                cx.emit(PanelEvent::Activate);
            }
            Event::ActivateProjectPanel => cx.emit(PanelEvent::Activate),
            _ => {}
        })
        .detach();

        let mut tree = Self {
            project,
            workspace,
            focus,
            scroll: UniformListScrollHandle::new(),
            fold_overrides: HashSet::new(),
            rows: Vec::new(),
            selected: None,
            scroll_to_selection: false,
            saw_folder: false,
        };
        tree.refresh(cx);
        tree.saw_folder = tree.has_folder();
        tree
    }

    fn has_folder(&self) -> bool {
        self.rows.iter().any(|row| row.depth == 0 && row.directory)
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let project = self.project.read(cx);
        self.fold_overrides
            .retain(|EntryKey(worktree_id, entry_id)| {
                project
                    .worktree_for_id(*worktree_id, cx)
                    .and_then(|tree| tree.read(cx).entry_for_id(*entry_id))
                    .is_some_and(Entry::is_dir)
            });
        let settings = settings(cx);
        let mut rows = Vec::new();
        for worktree in project.visible_worktrees(cx) {
            visible_rows(
                worktree.read(cx),
                &self.fold_overrides,
                &settings,
                &mut rows,
            );
        }

        let previous = self
            .selected
            .and_then(|index| Some((self.rows.get(index)?, index)));
        self.selected = previous
            .and_then(|(row, index)| selection_after_refresh(&rows, row, index))
            .or_else(|| (!rows.is_empty()).then_some(0));
        self.rows = rows;
        cx.notify();
    }

    fn reveal(&mut self, id: ProjectEntryId, explicit: bool, cx: &mut Context<Self>) {
        if let Some(index) = self.rows.iter().position(|row| row.key.1 == id) {
            if explicit || (!self.rows[index].ignored && self.selected != Some(index)) {
                self.select(index, cx);
            }
            return;
        }

        let project = self.project.read(cx);
        let Some(worktree_id) = project.worktree_id_for_entry(id, cx) else {
            return;
        };
        let Some(worktree) = project
            .visible_worktrees(cx)
            .find(|tree| tree.read(cx).id() == worktree_id)
        else {
            return;
        };
        let worktree = worktree.read(cx);
        let Some(entry) = worktree.entry_for_id(id) else {
            return;
        };
        if !explicit && entry.is_ignored {
            return;
        }
        let settings = settings(cx);
        let mut ancestors = Vec::new();
        let mut current = entry;
        loop {
            if !current.path.is_empty() && !entry_shown(current, &settings) {
                return;
            }
            let Some(parent) = current.path.parent() else {
                break;
            };
            let Some(parent) = worktree.entry_for_path(parent) else {
                return;
            };
            ancestors.push((EntryKey(worktree_id, parent.id), parent.path.is_empty()));
            current = parent;
        }
        for (key, root) in ancestors.into_iter().rev() {
            if root {
                self.fold_overrides.remove(&key);
            } else {
                self.fold_overrides.insert(key);
            }
        }
        self.refresh(cx);
        if let Some(index) = self
            .rows
            .iter()
            .position(|row| row.key == EntryKey(worktree_id, id))
        {
            self.select(index, cx);
        }
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.rows.len() {
            self.selected = Some(index);
            self.scroll_to_selection = true;
            cx.notify();
        }
    }

    fn set_expanded(&mut self, index: usize, open: bool, cx: &mut Context<Self>) {
        let row = &self.rows[index];
        let key = row.key;
        if expanded(row.depth, open) {
            self.fold_overrides.insert(key);
        } else {
            self.fold_overrides.remove(&key);
        }
        if open {
            self.project.update(cx, |project, cx| {
                if let Some(task) = project.expand_entry(key.0, key.1, cx) {
                    task.detach_and_log_err(cx);
                }
            });
        }
        self.scroll_to_selection = true;
        self.refresh(cx);
    }

    fn is_expanded(&self, row: &Row) -> bool {
        expanded(row.depth, self.fold_overrides.contains(&row.key))
    }

    fn select_parent(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.selected
            && let Some(parent) = self.rows[..index]
                .iter()
                .rposition(|row| row.depth < self.rows[index].depth)
        {
            self.select(parent, cx);
        }
    }

    fn open_selected(&mut self, permanent: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected else {
            return;
        };
        let row = &self.rows[index];
        if row.directory {
            self.set_expanded(index, !self.is_expanded(row), cx);
        } else if let Some(workspace) = self.workspace.upgrade() {
            let path = row.path.clone();
            workspace.update(cx, |workspace, cx| {
                let preview = !permanent
                    && PreviewTabsSettings::get_global(cx).enable_preview_from_project_panel;
                workspace
                    .open_path_preview(path, None, permanent || !preview, preview, true, window, cx)
                    .detach_and_notify_err(self.workspace.clone(), window, cx);
            });
        }
    }

    fn selected_local_path(&self, cx: &App) -> Option<PathBuf> {
        let path = &self.rows.get(self.selected?)?.path;
        let project = self.project.read(cx);
        if project
            .worktree_for_id(path.worktree_id, cx)?
            .read(cx)
            .is_local()
        {
            project.absolute_path(path, cx)
        } else {
            None
        }
    }

    fn render_row(
        &self,
        index: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let row = &self.rows[index];
        let key = row.key;
        let colors = cx.theme().colors();
        let selected = self.selected == Some(index);
        let focused = selected && self.focus.is_focused(window);
        let open = row.directory && self.is_expanded(row);
        let mut item = div()
            .id(("project-entry", key.1.to_usize()))
            .role(Role::TreeItem)
            .aria_label(row.label.clone())
            .aria_selected(selected)
            .aria_level(row.depth + 1)
            .when(row.directory, |item| item.aria_expanded(open))
            .flex()
            .items_center()
            .h(px(24.))
            .border_l_2()
            .border_color(gpui::transparent_black())
            .pl(px(8. + row.depth as f32 * 14.))
            .pr_2()
            .gap_1()
            .cursor_pointer()
            .overflow_hidden()
            .text_color(if focused {
                colors.text_accent
            } else if row.muted {
                colors.text_muted
            } else {
                colors.text
            })
            .on_click(cx.listener(move |tree, event: &ClickEvent, window, cx| {
                if let Some(index) = tree.rows.iter().position(|row| row.key == key) {
                    tree.focus.focus(window, cx);
                    tree.select(index, cx);
                    if !tree.rows[index].directory || event.click_count() <= 1 {
                        tree.open_selected(event.click_count() > 1, window, cx);
                    }
                }
            }));

        if selected {
            item = item
                .bg(colors.element_selected)
                .border_color(colors.text_accent);
        } else {
            item = item.hover(|style| style.bg(colors.ghost_element_hover));
        }
        item.child(
            div()
                .flex_none()
                .w(px(16.))
                .when(row.directory, |indicator| {
                    indicator.child(
                        Icon::new(if open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(IconSize::Small)
                        .color(if focused {
                            Color::Accent
                        } else {
                            Color::Muted
                        }),
                    )
                }),
        )
        .child(div().min_w_0().truncate().child(row.label.clone()))
    }
}

impl Render for ProjectTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.scroll_to_selection)
            && let Some(index) = self.selected
        {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }

        let colors = cx.theme().colors();
        div()
            .id("project-tree-panel")
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(colors.panel_background)
            .text_size(px(13.))
            .key_context("ProjectPanel not_editing")
            .track_focus(&self.focus)
            .role(Role::Tree)
            .aria_label("Project files")
            .on_action(cx.listener(|tree, _: &menu::SelectFirst, _, cx| tree.select(0, cx)))
            .on_action(cx.listener(|tree, _: &menu::SelectLast, _, cx| {
                tree.select(tree.rows.len().saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|tree, _: &menu::SelectNext, _, cx| {
                tree.select(tree.selected.map_or(0, |index| index + 1), cx);
            }))
            .on_action(cx.listener(|tree, _: &menu::SelectPrevious, _, cx| {
                tree.select(tree.selected.unwrap_or_default().saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|tree, _: &SelectParent, _, cx| tree.select_parent(cx)))
            .on_action(cx.listener(|tree, _: &CollapseSelectedEntry, _, cx| {
                if let Some(index) = tree.selected
                    && tree.rows[index].directory
                    && tree.is_expanded(&tree.rows[index])
                {
                    tree.set_expanded(index, false, cx);
                } else {
                    tree.select_parent(cx);
                }
            }))
            .on_action(cx.listener(|tree, _: &ExpandSelectedEntry, _, cx| {
                if let Some(index) = tree.selected
                    && tree.rows[index].directory
                {
                    if !tree.is_expanded(&tree.rows[index]) {
                        tree.set_expanded(index, true, cx);
                    } else if tree
                        .rows
                        .get(index + 1)
                        .is_some_and(|row| row.depth > tree.rows[index].depth)
                    {
                        tree.select(index + 1, cx);
                    }
                }
            }))
            .on_action(cx.listener(|tree, _: &CollapseAllEntries, _, cx| {
                tree.fold_overrides.clear();
                tree.scroll_to_selection = true;
                tree.refresh(cx);
            }))
            .on_action(
                cx.listener(|tree, _: &Open, window, cx| tree.open_selected(false, window, cx)),
            )
            .on_action(cx.listener(|tree, _: &OpenPermanent, window, cx| {
                tree.open_selected(true, window, cx)
            }))
            .on_action(cx.listener(|tree, _: &menu::Confirm, window, cx| {
                tree.open_selected(true, window, cx)
            }))
            .on_action(cx.listener(|_, _: &menu::Cancel, window, cx| {
                window.dispatch_action(Box::new(ToggleFocus), cx);
            }))
            .on_action(cx.listener(|tree, _: &CopyPath, _, cx| {
                if let Some(path) = tree
                    .selected
                    .and_then(|index| tree.rows.get(index))
                    .and_then(|row| tree.project.read(cx).absolute_path(&row.path, cx))
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        path.to_string_lossy().into_owned(),
                    ));
                }
            }))
            .on_action(cx.listener(|tree, _: &CopyRelativePath, _, cx| {
                if let Some(row) = tree.selected.and_then(|index| tree.rows.get(index)) {
                    let style = tree.project.read(cx).path_style(cx);
                    let path = row.path.path.display(style);
                    cx.write_to_clipboard(ClipboardItem::new_string(path.to_string()));
                }
            }))
            .on_action(cx.listener(|tree, _: &RevealInFileManager, _, cx| {
                if let Some(path) = tree.selected_local_path(cx) {
                    cx.reveal_path(&path);
                }
            }))
            .on_action(cx.listener(|tree, _: &OpenWithSystem, _, cx| {
                if let Some(path) = tree.selected_local_path(cx) {
                    cx.open_with_system(&path);
                }
            }))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_color(colors.text_muted)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Project"),
            )
            .when(self.rows.is_empty(), |panel| {
                panel.child(
                    div()
                        .px_3()
                        .text_color(colors.text_muted)
                        .child("No folder open"),
                )
            })
            .child(
                uniform_list(
                    "project-tree",
                    self.rows.len(),
                    cx.processor(|tree, range: Range<usize>, window, cx| {
                        (range.start..range.end.min(tree.rows.len()))
                            .map(|index| tree.render_row(index, window, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .min_h_0()
                .track_scroll(&self.scroll),
            )
    }
}

impl Focusable for ProjectTree {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<PanelEvent> for ProjectTree {}

impl Panel for ProjectTree {
    fn persistent_name() -> &'static str {
        "Project Panel"
    }

    fn panel_key() -> &'static str {
        "project_panel"
    }

    fn position(&self, _: &Window, cx: &App) -> DockPosition {
        match settings(cx).dock.unwrap_or(DockSide::Left) {
            DockSide::Left => DockPosition::Left,
            DockSide::Right => DockPosition::Right,
        }
    }

    fn position_is_valid(&self, position: DockPosition) -> bool {
        matches!(position, DockPosition::Left | DockPosition::Right)
    }

    fn set_position(&mut self, position: DockPosition, _: &mut Window, cx: &mut Context<Self>) {
        let dock = match position {
            DockPosition::Left => DockSide::Left,
            DockPosition::Right => DockSide::Right,
            DockPosition::Bottom => return,
        };
        let fs = <dyn Fs>::global(cx);
        settings::update_settings_file(fs, cx, move |settings, _| {
            settings.project_panel.get_or_insert_default().dock = Some(dock);
        });
    }

    fn default_size(&self, _: &Window, cx: &App) -> Pixels {
        px(settings(cx).default_width.map_or(240., |width| width.0))
    }

    fn icon(&self, _: &Window, cx: &App) -> Option<IconName> {
        settings(cx)
            .button
            .unwrap_or(true)
            .then_some(IconName::FileTree)
    }

    fn icon_tooltip(&self, _: &Window, _: &App) -> Option<&'static str> {
        Some("Project Panel")
    }

    fn toggle_action(&self) -> Box<dyn Action> {
        Box::new(ToggleFocus)
    }

    fn starts_open(&self, _: &Window, cx: &App) -> bool {
        settings(cx).starts_open.unwrap_or(true) && self.has_folder()
    }

    fn activation_priority(&self) -> u32 {
        1
    }

    fn hide_button_setting(&self, _: &App) -> Option<HideStatusItem> {
        Some(HideStatusItem::new(|settings| {
            settings.project_panel.get_or_insert_default().button = Some(false);
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use util::rel_path::RelPath;

    fn row(id: usize, path: &str, depth: usize, directory: bool) -> Row {
        let worktree_id = WorktreeId::from_usize(1);
        Row {
            key: EntryKey(worktree_id, ProjectEntryId::from_usize(id)),
            path: ProjectPath {
                worktree_id,
                path: RelPath::from_unix_str(path).unwrap().into(),
            },
            label: path.to_owned().into(),
            depth,
            directory,
            muted: false,
            ignored: false,
        }
    }

    #[test]
    fn selection_tracks_moved_entry_and_falls_back_to_visible_parent() {
        let root = row(0, "", 0, true);
        let parent = row(1, "src", 1, true);
        let file = row(2, "src/main.rs", 2, false);
        let new_file = row(2, "README.md", 1, false);
        let rows = [root, parent, new_file];
        assert_eq!(selection_after_refresh(&rows, &file, 1), Some(2));
        assert_eq!(selection_after_refresh(&rows[..2], &file, 2), Some(1));
        assert_eq!(selection_after_refresh(&rows[..1], &file, 2), Some(0));
        assert_eq!(selection_after_refresh(&[], &file, 2), None);
    }

    #[test]
    fn roots_open_by_default_and_nested_folds_are_independent() {
        assert!(expanded(0, false));
        assert!(!expanded(0, true));
        assert!(!expanded(1, false));
        assert!(expanded(1, true));
    }
}
