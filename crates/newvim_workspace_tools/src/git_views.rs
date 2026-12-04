use editor::{Editor, MultiBuffer};
use git::{
    repository::DiffType,
    status::{FileStatus, StatusCode},
};
use gpui::{App, AppContext as _, Context, Entity, Window, actions};
use language::{Buffer, Capability};
use project::git_store::Repository;
use std::fmt::Write as _;
use workspace::{Toast, Workspace, notifications::NotificationId};

actions!(
    git,
    [
        /// Shows index and working tree status for the active local repository.
        Status,
        /// Shows staged and unstaged patches for the active local repository.
        Diff,
    ]
);

pub(crate) fn register(workspace: &mut Workspace) {
    workspace.register_action(|workspace, _: &Status, window, cx| {
        let Some(repo) = local_repository(workspace, cx) else {
            return;
        };
        let snapshot = repo.read(cx).snapshot();
        let mut text = String::new();
        for entry in snapshot.status() {
            let _ = writeln!(
                text,
                "{}  {}",
                status_code(entry.status),
                entry.repo_path.as_unix_str()
            );
        }
        if text.is_empty() {
            text.push_str("Working tree clean.");
        }
        report(
            workspace,
            format!("Git Status — {}", snapshot.display_name()),
            text,
            window,
            cx,
        );
    });
    workspace.register_action(|workspace, _: &Diff, window, cx| {
        let Some(repo) = local_repository(workspace, cx) else {
            return;
        };
        let title = format!("Git Diff — {}", repo.read(cx).snapshot().display_name());
        let (staged, unstaged) = repo.update(cx, |repo, cx| {
            (
                repo.diff(DiffType::HeadToIndex, cx),
                repo.diff(DiffType::HeadToWorktree, cx),
            )
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let text: anyhow::Result<_> =
                async { Ok(diff_report(staged.await??, unstaged.await??)) }.await;
            workspace.update_in(cx, |workspace, window, cx| match text {
                Ok(text) => report(workspace, title, text, window, cx),
                Err(error) => message(workspace, format!("Could not read Git diff: {error}"), cx),
            })
        })
        .detach();
    });
}

fn local_repository(
    workspace: &mut Workspace,
    cx: &mut Context<Workspace>,
) -> Option<Entity<Repository>> {
    let project = workspace.project().read(cx);
    if project.is_local()
        && let Some(repo) = project.active_repository(cx)
    {
        return Some(repo);
    }
    message(
        workspace,
        "Open a local Git repository to view changes.".into(),
        cx,
    );
    None
}

fn message(workspace: &mut Workspace, text: String, cx: &mut Context<Workspace>) {
    workspace.show_toast(
        Toast::new(NotificationId::unique::<Status>(), text).autohide(),
        cx,
    );
}

fn status_code(status: FileStatus) -> String {
    let code = |s| match s {
        StatusCode::Unmodified => ' ',
        StatusCode::Added => 'A',
        StatusCode::Modified => 'M',
        StatusCode::Deleted => 'D',
        StatusCode::Renamed => 'R',
        StatusCode::Copied => 'C',
        StatusCode::TypeChanged => 'T',
    };
    match status {
        FileStatus::Tracked(s) => format!("{}{}", code(s.index_status), code(s.worktree_status)),
        FileStatus::Untracked => "??".into(),
        FileStatus::Ignored => "!!".into(),
        FileStatus::Unmerged(_) => "Conflict".into(),
    }
}

fn diff_report(staged: String, unstaged: String) -> String {
    let mut sections = Vec::new();
    if !staged.is_empty() {
        sections.push(format!("Staged changes\n\n{staged}"));
    }
    if !unstaged.is_empty() {
        sections.push(format!("Unstaged changes\n\n{unstaged}"));
    }
    if sections.is_empty() {
        "No tracked changes. Git Status also lists untracked files.".into()
    } else {
        sections.join("\n")
    }
}

fn report(
    workspace: &mut Workspace,
    title: String,
    text: String,
    window: &mut Window,
    cx: &mut App,
) {
    let buffer = cx.new(|cx| {
        let mut buffer = Buffer::local(text, cx);
        buffer.set_capability(Capability::ReadOnly, cx);
        buffer
    });
    let buffer = cx.new(|cx| MultiBuffer::singleton(buffer, cx).with_title(title));
    let editor = cx.new(|cx| Editor::for_multibuffer(buffer, None, window, cx));
    workspace.add_item_to_active_pane(Box::new(editor), None, true, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use git::status::TrackedStatus;

    #[test]
    fn status_keeps_index_and_worktree_changes_separate() {
        assert_eq!(
            status_code(FileStatus::Tracked(TrackedStatus {
                index_status: StatusCode::Added,
                worktree_status: StatusCode::Modified,
            })),
            "AM"
        );
        assert_eq!(status_code(FileStatus::Untracked), "??");
    }

    #[test]
    fn diff_labels_only_the_sections_that_have_changes() {
        assert_eq!(
            diff_report("one\n".into(), "two\n".into()),
            "Staged changes\n\none\n\nUnstaged changes\n\ntwo\n"
        );
        assert_eq!(
            diff_report(String::new(), "two".into()),
            "Unstaged changes\n\ntwo"
        );
        assert!(diff_report(String::new(), String::new()).contains("No tracked changes"));
    }
}
