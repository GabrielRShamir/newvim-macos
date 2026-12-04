//! The agenda: scheduled items, deadlines and open TODOs from every `.org` file in the
//! open folders, soonest first. Click a row to go to its heading.

use std::path::PathBuf;

use editor::Editor;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString,
    Subscription, Task, TaskExt as _, WeakEntity, Window, actions,
};
use language::Point;
use newvim_org::{AgendaKind, Date};
use project::Project;
use ui::prelude::*;
use workspace::{
    OpenOptions, SplitDirection, Workspace,
    item::{Item, ItemEvent},
};

actions!(
    org,
    [
        /// Lists scheduled items, deadlines and open TODOs from the Org files in this folder.
        Agenda
    ]
);

pub(crate) fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &Agenda, window, cx| {
            let existing = workspace.items_of_type::<AgendaPage>(cx).next();
            if let Some(existing) = existing {
                existing.update(cx, |page, cx| page.scan(cx));
                workspace.activate_item(&existing, true, true, window, cx);
                return;
            }
            let (handle, project) = (cx.entity().downgrade(), workspace.project().clone());
            let page = cx.new(|cx| AgendaPage::new(handle, project, cx));
            // Beside the editor, like Emacs's default; an empty window just shows it.
            if workspace.active_pane().read(cx).items_len() == 0 {
                workspace.add_item_to_active_pane(Box::new(page), None, true, window, cx);
            } else {
                workspace.split_item(SplitDirection::Right, Box::new(page), window, cx);
            }
        });
    })
    .detach();
}

/// One line of the agenda, owned so it outlives the file contents it was read from.
#[derive(Debug, PartialEq)]
struct Row {
    /// Heading of the group this row belongs to: "Today", a date, "No date".
    day: SharedString,
    /// "09:30 Deadline", "Scheduled", "To do".
    when: SharedString,
    todo: Option<SharedString>,
    title: SharedString,
    file: SharedString,
    path: PathBuf,
    line: usize,
}

fn rows(files: &[(PathBuf, String)], today: Date) -> Vec<Row> {
    let files = files
        .iter()
        .map(|(path, text)| (path.as_path(), text.as_str()));
    newvim_org::agenda(files, None)
        .into_iter()
        .map(|entry| {
            let kind = match entry.kind {
                AgendaKind::Todo => "To do",
                AgendaKind::Scheduled => "Scheduled",
                AgendaKind::Deadline => "Deadline",
            };
            let when = match entry.timestamp.and_then(|stamp| stamp.time) {
                Some((hour, minute)) => format!("{hour:02}:{minute:02} {kind}"),
                None => kind.to_string(),
            };
            Row {
                day: day_label(entry.timestamp.map(|stamp| stamp.date), today).into(),
                when: when.into(),
                todo: entry.todo.map(|todo| todo.to_string().into()),
                title: entry.title.to_string().into(),
                file: entry
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
                    .into(),
                path: entry.path.to_path_buf(),
                line: entry.line,
            }
        })
        .collect()
}

fn day_label(date: Option<Date>, today: Date) -> String {
    let Some(date) = date else {
        return "No date".into();
    };
    let (year, month, day) = date.parts();
    let iso = format!("{year:04}-{month:02}-{day:02}");
    if date == today {
        "Today".into()
    } else if Some(date) == today.add_days(1) {
        "Tomorrow".into()
    } else if date < today {
        format!("{iso}, overdue")
    } else {
        iso
    }
}

fn today() -> Date {
    // shortcut: falls back to UTC where the local offset cannot be read (some Linux
    // setups), so "Today" can be off by one near midnight there.
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    Date::new(now.year() as u16, now.month() as u8, now.day()).expect("the clock gives a real date")
}

pub struct AgendaPage {
    focus_handle: FocusHandle,
    workspace: WeakEntity<Workspace>,
    project: Entity<Project>,
    /// `None` while the files are being read.
    rows: Option<Vec<Row>>,
    _scan: Task<()>,
    _rescan_on_change: Subscription,
}

impl AgendaPage {
    fn new(
        workspace: WeakEntity<Workspace>,
        project: Entity<Project>,
        cx: &mut Context<Self>,
    ) -> Self {
        let rescan_on_change = cx.subscribe(&project, |page, _, event, cx| {
            if let project::Event::WorktreeUpdatedEntries(_, changes) = event
                && changes
                    .iter()
                    .any(|(path, _, _)| path.extension() == Some("org"))
            {
                page.scan(cx);
            }
        });
        let mut page = Self {
            focus_handle: cx.focus_handle(),
            workspace,
            project,
            rows: None,
            _scan: Task::ready(()),
            _rescan_on_change: rescan_on_change,
        };
        page.scan(cx);
        page
    }

    // shortcut: reads files from disk, again whenever an .org file changes on disk;
    // unsaved edits are not seen. Read open buffers if the agenda should show them.
    fn scan(&mut self, cx: &mut Context<Self>) {
        let project = self.project.read(cx);
        let fs = project.fs().clone();
        let files: Vec<PathBuf> = project
            .visible_worktrees(cx)
            .flat_map(|worktree| {
                let worktree = worktree.read(cx).snapshot();
                worktree
                    .files(false, 0)
                    .map(|entry| worktree.absolutize(&entry.path))
                    .filter(|path| path.extension().is_some_and(|extension| extension == "org"))
                    .collect::<Vec<_>>()
            })
            .collect();
        let today = today();
        self._scan = cx.spawn(async move |this, cx| {
            let rows = cx
                .background_spawn(async move {
                    let mut texts = Vec::new();
                    for path in files {
                        if let Ok(text) = fs.load(&path).await {
                            texts.push((path, text));
                        }
                    }
                    rows(&texts, today)
                })
                .await;
            this.update(cx, |this, cx| {
                this.rows = Some(rows);
                cx.notify();
            })
            .ok();
        });
    }

    #[cfg(test)]
    pub(crate) fn titles(&self) -> Vec<String> {
        self.rows
            .iter()
            .flatten()
            .map(|row| row.title.to_string())
            .collect()
    }

    pub(crate) fn open(
        &mut self,
        path: PathBuf,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let page = cx.entity();
        let project_path = self.project.read(cx).find_project_path(&path, cx);
        let opened = workspace.update(cx, |workspace, cx| {
            // Open in the editor beside the agenda, so the agenda stays on screen.
            let own_pane = workspace.pane_for(&page);
            let other_pane = workspace
                .panes()
                .iter()
                .find(|pane| Some(*pane) != own_pane.as_ref())
                .map(|pane| pane.downgrade());
            match project_path {
                Some(project_path) => {
                    workspace.open_path(project_path, other_pane, true, window, cx)
                }
                None => workspace.open_abs_path(path, OpenOptions::default(), window, cx),
            }
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Some(editor) = opened.await?.downcast::<Editor>() {
                editor.update_in(cx, |editor, window, cx| {
                    editor.go_to_singleton_buffer_point(Point::new(line as u32, 0), window, cx);
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    fn render_row(&self, index: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let hover = cx.theme().colors().element_hover;
        let (path, line) = (row.path.clone(), row.line);
        h_flex()
            .id(("agenda-row", index))
            .w_full()
            .px_2()
            .py_1()
            .gap_3()
            .rounded_sm()
            .cursor_pointer()
            .hover(|row| row.bg(hover))
            .child(
                div().w(rems(8.)).flex_none().child(
                    Label::new(row.when.clone())
                        .size(LabelSize::Small)
                        .color(Color::Muted),
                ),
            )
            .when_some(row.todo.clone(), |this, todo| {
                this.child(Label::new(todo).color(Color::Accent))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Label::new(row.title.clone()).truncate()),
            )
            .child(
                Label::new(row.file.clone())
                    .size(LabelSize::Small)
                    .color(Color::Muted),
            )
            .on_click(
                cx.listener(move |this, _, window, cx| this.open(path.clone(), line, window, cx)),
            )
            .into_any_element()
    }
}

impl Render for AgendaPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = Vec::new();
        let mut day: Option<&SharedString> = None;
        for (index, row) in self.rows.iter().flatten().enumerate() {
            if day != Some(&row.day) {
                day = Some(&row.day);
                list.push(
                    div()
                        .pt_3()
                        .px_2()
                        .child(Label::new(row.day.clone()).color(Color::Muted))
                        .into_any_element(),
                );
            }
            list.push(self.render_row(index, row, cx));
        }
        let empty = match &self.rows {
            None => Some("Reading Org files…"),
            Some(rows) if rows.is_empty() => Some(
                "Nothing scheduled and no open TODOs in this folder's .org files. \
                 A heading such as \"* TODO Write report\" with \"SCHEDULED: <2026-12-05 Sat>\" on the next line shows up here.",
            ),
            Some(_) => None,
        };

        v_flex()
            .id("agenda")
            .key_context("OrgAgenda")
            .track_focus(&self.focus_handle)
            .size_full()
            .p_6()
            .bg(cx.theme().colors().editor_background)
            .overflow_y_scroll()
            .child(
                h_flex()
                    .justify_between()
                    .child(Headline::new("Agenda").size(HeadlineSize::Large))
                    .child(
                        Button::new("refresh", "Refresh")
                            .label_size(LabelSize::Small)
                            .on_click(cx.listener(|this, _, _, cx| this.scan(cx))),
                    ),
            )
            .when_some(empty, |this, text| {
                this.child(div().pt_3().child(Label::new(text).color(Color::Muted)))
            })
            .children(list)
    }
}

impl EventEmitter<ItemEvent> for AgendaPage {}

impl Focusable for AgendaPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Item for AgendaPage {
    type Event = ItemEvent;

    fn tab_content_text(&self, _detail: usize, _cx: &App) -> SharedString {
        "Agenda".into()
    }

    fn show_toolbar(&self) -> bool {
        false
    }

    fn to_item_events(event: &Self::Event, f: &mut dyn FnMut(ItemEvent)) {
        f(*event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_grouped_by_day_and_name_their_heading() {
        let today = Date::new(2026, 12, 2).unwrap();
        let text = "* TODO Write report\n  SCHEDULED: <2026-12-02 Wed 09:30>\n\
                    * TODO Pay rent\n  DEADLINE: <2026-11-30 Mon>\n\
                    * TODO Someday\n* Notes\n"
            .to_string();
        let rows = rows(&[(PathBuf::from("/notes/work.org"), text)], today);
        let seen: Vec<_> = rows
            .iter()
            .map(|row| {
                (
                    row.day.as_ref(),
                    row.when.as_ref(),
                    row.title.as_ref(),
                    row.line,
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("2026-11-30, overdue", "Deadline", "Pay rent", 2),
                ("Today", "09:30 Scheduled", "Write report", 0),
                ("No date", "To do", "Someday", 4),
            ]
        );
        assert_eq!(rows[0].file.as_ref(), "work.org");
        assert_eq!(rows[0].todo.as_deref(), Some("TODO"));
    }

    #[test]
    fn tomorrow_is_named() {
        let today = Date::new(2026, 12, 31).unwrap();
        assert_eq!(day_label(Date::new(2027, 1, 1), today), "Tomorrow");
        assert_eq!(day_label(Date::new(2027, 1, 2), today), "2027-01-02");
    }
}
