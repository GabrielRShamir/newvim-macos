//! The commands against a real editor (no window is shown).

use super::*;
use gpui::{Entity, TestAppContext, VisualTestContext};
use project::{FakeFs, Project};
use serde_json::json;
use util::{path, rel_path::rel_path};
use workspace::{AppState, MultiWorkspace};

async fn open<'a>(
    file: &str,
    text: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Editor>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        AppState::test(cx);
        editor::init(cx);
        init(cx);
    });
    let fs = FakeFs::new(cx.executor());
    let tree =
        json!({ file: text, "other.org": "* TODO Elsewhere\n", "skip.txt": "* TODO Not Org\n" });
    fs.insert_tree(path!("/notes"), tree).await;
    let project = Project::test(fs, [path!("/notes").as_ref()], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project.clone(), window, cx));
    let workspace =
        multi_workspace.read_with(cx, |multi_workspace, _| multi_workspace.workspace().clone());
    let worktree = project.read_with(cx, |project, cx| {
        project.worktrees(cx).next().unwrap().read(cx).id()
    });
    let editor = workspace
        .update_in(cx, |workspace, window, cx| {
            workspace.open_path((worktree, rel_path(file)), None, true, window, cx)
        })
        .await
        .unwrap()
        .downcast::<Editor>()
        .unwrap();
    (editor, cx)
}

fn go_to(editor: &Entity<Editor>, row: u32, column: u32, cx: &mut VisualTestContext) {
    editor.update_in(cx, |editor, window, cx| {
        editor.change_selections(SelectionEffects::default(), window, cx, |selections| {
            selections.select_ranges([Point::new(row, column)..Point::new(row, column)])
        });
    });
}

fn shown(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> String {
    editor.update_in(cx, |editor, _, cx| editor.display_text(cx))
}

fn cursor(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Point {
    editor.update_in(cx, |editor, _, cx| {
        let snapshot = editor.display_snapshot(cx);
        editor.selections.newest::<Point>(&snapshot).head()
    })
}

#[gpui::test]
async fn tab_cycles_a_heading_through_folded_children_all(cx: &mut TestAppContext) {
    let text = "* A\nbody\n** B\nb body\n* C\n";
    let (editor, cx) = open("notes.org", text, cx).await;
    go_to(&editor, 0, 0, cx);

    // Through the action, as a key press would: this also covers the registration.
    cx.dispatch_action(Cycle);
    assert_eq!(shown(&editor, cx), "* A⋯\n* C\n");
    cx.dispatch_action(Cycle);
    assert_eq!(shown(&editor, cx), "* A⋯\n** B⋯\n* C\n");
    cx.dispatch_action(Cycle);
    assert_eq!(shown(&editor, cx), text);
}

#[gpui::test]
async fn shift_tab_cycles_the_whole_outline(cx: &mut TestAppContext) {
    let text = "* A\nbody\n** B\nb body\n* C\nc body\n";
    let (editor, cx) = open("notes.org", text, cx).await;
    go_to(&editor, 1, 2, cx);

    assert!(editor.update_in(cx, |editor, window, cx| cycle(editor, true, window, cx)));
    assert_eq!(shown(&editor, cx), "* A⋯\n* C⋯\n");
    assert!(editor.update_in(cx, |editor, window, cx| cycle(editor, true, window, cx)));
    assert_eq!(shown(&editor, cx), "* A⋯\n** B⋯\n* C⋯\n");
    assert!(editor.update_in(cx, |editor, window, cx| cycle(editor, true, window, cx)));
    assert_eq!(shown(&editor, cx), text);
}

#[gpui::test]
async fn tab_in_a_table_aligns_it_and_moves_to_the_next_cell(cx: &mut TestAppContext) {
    let (editor, cx) = open("notes.org", "| Item | Qty |\n| Apples | 4 |\n", cx).await;
    go_to(&editor, 0, 2, cx);

    assert!(editor.update_in(cx, |editor, window, cx| cycle(editor, false, window, cx)));
    assert_eq!(shown(&editor, cx), "| Item   | Qty |\n| Apples | 4   |\n");
    assert_eq!(cursor(&editor, cx), Point::new(0, 11));
}

#[gpui::test]
async fn toggle_ticks_a_checkbox_or_advances_a_todo(cx: &mut TestAppContext) {
    let (editor, cx) = open("notes.org", "* TODO Report\n- [ ] Sales\nplain\n", cx).await;

    go_to(&editor, 1, 0, cx);
    assert!(editor.update_in(cx, |editor, window, cx| toggle(editor, window, cx)));
    go_to(&editor, 0, 0, cx);
    assert!(editor.update_in(cx, |editor, window, cx| toggle(editor, window, cx)));
    assert_eq!(shown(&editor, cx), "* DONE Report\n- [X] Sales\nplain\n");

    // Nothing to toggle: the key press must go on to its usual meaning.
    go_to(&editor, 2, 0, cx);
    assert!(!editor.update_in(cx, |editor, window, cx| toggle(editor, window, cx)));
}

#[gpui::test]
async fn demote_and_promote_change_the_heading_level(cx: &mut TestAppContext) {
    let (editor, cx) = open("notes.org", "* A\n** B\n", cx).await;
    go_to(&editor, 0, 0, cx);

    assert!(editor.update_in(cx, |editor, window, cx| shift(
        editor, true, true, window, cx
    )));
    assert_eq!(shown(&editor, cx), "** A\n*** B\n");
    assert!(editor.update_in(cx, |editor, window, cx| shift(
        editor, false, false, window, cx
    )));
    assert_eq!(shown(&editor, cx), "* A\n*** B\n");
}

#[gpui::test]
async fn markdown_keeps_tab_and_shift_tab_outside_headings(cx: &mut TestAppContext) {
    let text = "# Title\n\n- item\n  - nested\n\n## Part\ntext\n";
    let (editor, cx) = open("notes.md", text, cx).await;

    go_to(&editor, 3, 4, cx);
    assert!(!editor.update_in(cx, |editor, window, cx| cycle(editor, false, window, cx)));
    assert!(!editor.update_in(cx, |editor, window, cx| cycle(editor, true, window, cx)));

    go_to(&editor, 5, 0, cx);
    assert!(editor.update_in(cx, |editor, window, cx| cycle(editor, false, window, cx)));
    assert_eq!(
        shown(&editor, cx),
        "# Title\n\n- item\n  - nested\n\n## Part⋯\n"
    );
}

#[gpui::test]
async fn other_files_are_left_alone(cx: &mut TestAppContext) {
    let (editor, cx) = open("notes.txt", "* A\nbody\n", cx).await;
    go_to(&editor, 0, 0, cx);
    assert!(!editor.update_in(cx, |editor, window, cx| cycle(editor, false, window, cx)));
    assert!(!editor.update_in(cx, |editor, window, cx| toggle(editor, window, cx)));
}

#[gpui::test]
async fn a_heading_link_jumps_to_that_heading(cx: &mut TestAppContext) {
    let (editor, cx) = open("notes.org", "* A\nsee [[*Shopping]]\n* Shopping\n", cx).await;
    go_to(&editor, 1, 8, cx);
    assert!(editor.update_in(cx, |editor, window, cx| open_link(editor, window, cx)));
    assert_eq!(cursor(&editor, cx), Point::new(2, 0));
}

#[gpui::test]
async fn agenda_lists_every_org_file_in_the_folder(cx: &mut TestAppContext) {
    let (editor, cx) = open("notes.org", "* TODO Here\n* Done already\n", cx).await;
    cx.dispatch_action(Agenda);
    cx.run_until_parked();

    let workspace = editor
        .read_with(cx, |editor, _| editor.workspace())
        .unwrap();
    let page = workspace.read_with(cx, |workspace, cx| {
        workspace
            .items_of_type::<agenda::AgendaPage>(cx)
            .next()
            .unwrap()
    });
    let mut titles = page.read_with(cx, |page, _| page.titles());
    titles.sort();
    assert_eq!(titles, ["Elsewhere", "Here"]);
}

#[gpui::test]
async fn agenda_stays_beside_the_editor_and_follows_saved_changes(cx: &mut TestAppContext) {
    let (editor, cx) = open("notes.org", "* TODO Here\n", cx).await;
    cx.dispatch_action(Agenda);
    cx.run_until_parked();

    let workspace = editor
        .read_with(cx, |editor, _| editor.workspace())
        .unwrap();
    let page = workspace.read_with(cx, |workspace, cx| {
        workspace
            .items_of_type::<agenda::AgendaPage>(cx)
            .next()
            .unwrap()
    });
    // Opened in its own pane to the right; the editor stays where it was.
    workspace.read_with(cx, |workspace, _| {
        assert_eq!(workspace.panes().len(), 2);
        assert_ne!(workspace.pane_for(&editor), workspace.pane_for(&page));
    });

    // A save on disk updates the agenda without pressing Refresh.
    let fs = workspace.read_with(cx, |workspace, cx| {
        workspace.project().read(cx).fs().clone()
    });
    fs.atomic_write(
        PathBuf::from(path!("/notes/other.org")),
        "* TODO Elsewhere\n* TODO Added\n".into(),
    )
    .await
    .unwrap();
    cx.run_until_parked();
    let mut titles = page.read_with(cx, |page, _| page.titles());
    titles.sort();
    assert_eq!(titles, ["Added", "Elsewhere", "Here"]);

    // A click opens the heading in the editor's pane, so the agenda stays visible.
    page.update_in(cx, |page, window, cx| {
        page.open(PathBuf::from(path!("/notes/other.org")), 1, window, cx)
    });
    cx.run_until_parked();
    workspace.read_with(cx, |workspace, cx| {
        assert_eq!(workspace.panes().len(), 2);
        let agenda_pane = workspace.pane_for(&page).unwrap();
        assert_eq!(agenda_pane.read(cx).items_len(), 1);
        let editor_pane = workspace.pane_for(&editor).unwrap();
        assert_eq!(editor_pane.read(cx).items_len(), 2);
    });
}
