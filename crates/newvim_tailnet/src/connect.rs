//! Connecting to the chosen device: a modal for progress and passwords, then a new
//! window holding the remote folder. The local window is left as it was.

use std::{path::PathBuf, sync::Arc};

use anyhow::{Context as _, Result};
use askpass::EncryptedPassword;
use db::kvp::GlobalKeyValueStore;
use editor::Editor;
use futures::{FutureExt as _, channel::oneshot, select};
use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Context, DismissEvent, Entity, EventEmitter,
    FocusHandle, Focusable, SharedString, Task, WeakEntity, Window,
};
use newvim_tailscale::Peer;
use release_channel::ReleaseChannel;
use remote::{RemoteClientDelegate, RemoteConnectionOptions, RemotePlatform, SshConnectionOptions};
use semver::Version;
use ui::{ButtonLink, CopyButton, prelude::*};
use workspace::{AppState, ModalView, MultiWorkspace, Workspace};

use crate::address::Address;

fn user_key(host: &str) -> String {
    format!("tailscale-user-{host}")
}

/// The user name last used for `host`, else the local one: on a personal tailnet the
/// account usually has the same name on every device.
pub fn remembered_user(host: &str) -> String {
    GlobalKeyValueStore::global()
        .read_kvp(&user_key(host))
        .ok()
        .flatten()
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_default()
}

pub fn open(
    peer: Peer,
    address: Address,
    workspace: WeakEntity<Workspace>,
    app_state: Arc<AppState>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(workspace) = workspace.upgrade() else {
        return;
    };
    let (cancel_tx, mut cancel_rx) = oneshot::channel();
    let title = format!("Connecting to {}", peer.host_name);
    let modal = workspace.update(cx, |workspace, cx| {
        workspace.toggle_modal(window, cx, |window, cx| {
            ConnectModal::new(title, cancel_tx, window, cx)
        });
        workspace.active_modal::<ConnectModal>(cx)
    });
    let Some(modal) = modal.map(|modal| modal.downgrade()) else {
        return;
    };
    let modal_window = window.window_handle();
    let delegate = Arc::new(Delegate {
        modal: modal.clone(),
        window: modal_window,
    });

    cx.spawn(async move |cx| {
        let connected = async {
            let (key, user) = (user_key(&address.host), address.user.clone());
            GlobalKeyValueStore::global()
                .write_kvp(key, user)
                .await
                .ok();
            let options = connection_options(&peer, &address, cx).await?;
            // Closing the modal drops the other end of `cancel_rx`, which also lands here.
            let connection = select! {
                _ = cancel_rx => return anyhow::Ok(()),
                connection = remote::connect(options, delegate.clone(), cx).fuse() => connection?,
            };
            let remote_window = cx.open_window(
                cx.update(|cx| (app_state.build_window_options)(None, cx)),
                {
                    let app_state = app_state.clone();
                    move |window, cx| {
                        let project = project::Project::local(
                            app_state.node_runtime.clone(),
                            app_state.languages.clone(),
                            app_state.fs.clone(),
                            None,
                            project::LocalProjectFlags {
                                init_worktree_trust: false,
                                ..Default::default()
                            },
                            cx,
                        );
                        let workspace =
                            cx.new(|cx| Workspace::new(None, project, app_state, window, cx));
                        cx.new(|cx| MultiWorkspace::new(workspace, window, cx))
                    }
                },
            )?;
            let opened = cx
                .update(|cx| {
                    workspace::open_remote_project_with_new_connection(
                        remote_window,
                        connection,
                        cancel_rx,
                        delegate.clone(),
                        app_state,
                        vec![PathBuf::from(&address.folder)],
                        cx,
                    )
                })
                .await;
            if opened.is_err() {
                remote_window
                    .update(cx, |_, window, _| window.remove_window())
                    .ok();
            }
            opened.map(|_| ())
        }
        .await;
        modal_window
            .update(cx, |_, window, cx| {
                modal
                    .update(cx, |modal, cx| match connected {
                        Ok(()) => cx.emit(DismissEvent),
                        Err(error) => {
                            log::error!("Tailscale remote open failed: {error:#}");
                            modal.failure = Some(format!("{error:#}").into());
                            modal.approval_url = None;
                            modal.asking = None;
                            window.focus(&modal.focus_handle, cx);
                            cx.notify();
                        }
                    })
                    .ok()
            })
            .ok();
    })
    .detach();
}

/// `ssh` options for `address`. For a peer that runs Tailscale SSH, exactly the host keys
/// Tailscale reports are trusted: no "are you sure?" question on first contact, and a
/// changed key is refused. Any other peer goes through the user's own `known_hosts`.
async fn connection_options(
    peer: &Peer,
    address: &Address,
    cx: &mut AsyncApp,
) -> Result<RemoteConnectionOptions> {
    let mut args = None;
    if peer.runs_ssh() {
        let file = paths::data_dir()
            .join("tailscale_known_hosts")
            .join(&address.host);
        let lines = peer.known_hosts(&address.host);
        // ssh splits this option's value on spaces unless it is quoted.
        args = Some(vec![
            "-o".into(),
            format!("UserKnownHostsFile=\"{}\"", file.display()),
            "-o".into(),
            "StrictHostKeyChecking=yes".into(),
        ]);
        cx.background_spawn(async move {
            std::fs::create_dir_all(file.parent().context("no parent folder")?)?;
            std::fs::write(&file, lines).with_context(|| format!("writing {}", file.display()))
        })
        .await?;
    }
    Ok(RemoteConnectionOptions::Ssh(SshConnectionOptions {
        host: address.host.clone().into(),
        username: Some(address.user.clone()),
        args,
        nickname: Some(peer.host_name.clone()),
        // The device may have no internet access, and there is no download site anyway.
        upload_binary_over_ssh: true,
        allow_tailscale_check_mode: peer.runs_ssh(),
        ..Default::default()
    }))
}

/// The server program to copy to a device of this `platform`: an archive beside this
/// app or in the data folder. The remote side unpacks it, so it must be compressed.
fn server_binary(platform: RemotePlatform) -> Result<PathBuf> {
    let name = server_archive_name(platform.os.as_str(), platform.arch.as_str());
    let beside_app = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.to_path_buf()));
    beside_app
        .into_iter()
        .chain([paths::remote_servers_dir().clone()])
        .map(|folder| folder.join(&name))
        .find(|path| path.is_file())
        .with_context(|| {
            format!(
                "This device needs the NewVim server program and this computer has no copy of it. \
                 Run scripts/build_remote_server.sh and copy \"{name}\" into {}",
                paths::remote_servers_dir().display()
            )
        })
}

/// `scripts/build_remote_server.sh` writes archives under these names.
fn server_archive_name(os: &str, arch: &str) -> String {
    let archive = if os == "windows" { "zip" } else { "gz" };
    format!("newvim-remote-server-{os}-{arch}.{archive}")
}

struct Delegate {
    modal: WeakEntity<ConnectModal>,
    window: AnyWindowHandle,
}

impl RemoteClientDelegate for Delegate {
    fn ask_password(
        &self,
        prompt: String,
        tx: oneshot::Sender<EncryptedPassword>,
        _cancellation: oneshot::Receiver<()>,
        cx: &mut AsyncApp,
    ) {
        // A closed modal drops `tx`, which tells ssh that nobody answered.
        self.window
            .update(cx, |_, window, cx| {
                self.modal
                    .update(cx, |modal, cx| modal.ask(prompt, tx, window, cx))
                    .ok()
            })
            .ok();
    }

    fn get_download_url(
        &self,
        _: RemotePlatform,
        _: ReleaseChannel,
        _: Option<Version>,
        _: &mut AsyncApp,
    ) -> Task<Result<Option<String>>> {
        Task::ready(Ok(None))
    }

    fn download_server_binary_locally(
        &self,
        platform: RemotePlatform,
        _: ReleaseChannel,
        _: Option<Version>,
        _: &mut AsyncApp,
    ) -> Task<Result<PathBuf>> {
        Task::ready(server_binary(platform))
    }

    fn set_status(&self, status: Option<&str>, cx: &mut AsyncApp) {
        let status = status.unwrap_or("Connecting…").to_string();
        cx.update(|cx| {
            self.modal
                .update(cx, |modal, cx| {
                    modal.set_status(status);
                    cx.notify();
                })
                .ok()
        });
    }
}

pub struct ConnectModal {
    focus_handle: FocusHandle,
    title: SharedString,
    status: SharedString,
    approval_url: Option<SharedString>,
    failure: Option<SharedString>,
    password: Entity<Editor>,
    /// What ssh is asking for, and where the answer goes.
    asking: Option<(SharedString, oneshot::Sender<EncryptedPassword>)>,
    /// Dropped with the modal, which stops the connection attempt.
    _cancel: oneshot::Sender<()>,
}

impl ConnectModal {
    fn new(
        title: String,
        cancel: oneshot::Sender<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let password = cx.new(|cx| {
            let mut editor = Editor::single_line(window, cx);
            editor.set_masked(true, cx);
            editor
        });
        Self {
            focus_handle: cx.focus_handle(),
            title: title.into(),
            status: "Connecting…".into(),
            approval_url: None,
            failure: None,
            password,
            asking: None,
            _cancel: cancel,
        }
    }

    fn set_status(&mut self, status: String) {
        self.approval_url =
            remote::tailscale_approval_url(&status).map(|url| url.to_string().into());
        self.status = status.into();
    }

    fn ask(
        &mut self,
        prompt: String,
        tx: oneshot::Sender<EncryptedPassword>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.approval_url = None;
        self.asking = Some((prompt.into(), tx));
        window.focus(&self.password.focus_handle(cx), cx);
        cx.notify();
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if self.failure.is_some() {
            cx.emit(DismissEvent);
        } else if let Some((_, tx)) = self.asking.take() {
            let text = self.password.read(cx).text(cx);
            if let Ok(password) = EncryptedPassword::try_from(text.as_str()) {
                tx.send(password).ok();
            }
            self.password
                .update(cx, |editor, cx| editor.set_text("", window, cx));
            window.focus(&self.focus_handle, cx);
            cx.notify();
        } else if let Some(url) = &self.approval_url {
            cx.open_url(url);
        }
    }

    fn cancel(&mut self, _: &menu::Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
    }
}

impl Render for ConnectModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().colors().border;
        v_flex()
            .key_context("TailscaleConnect")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .elevation_3(cx)
            .w(rems(34.))
            .p_3()
            .gap_2()
            .child(Headline::new(self.title.clone()).size(HeadlineSize::Small))
            .map(
                |modal| match (&self.failure, &self.asking, &self.approval_url) {
                    (Some(failure), _, _) => modal
                        .child(Label::new("Could not connect").color(Color::Error))
                        .child(Label::new(failure.clone()).size(LabelSize::Small))
                        .child(
                            Label::new("Press Enter to close")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        ),
                    (None, Some((prompt, _)), _) => modal
                        .child(Label::new(prompt.clone()).size(LabelSize::Small))
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .border_1()
                                .border_color(border)
                                .child(self.password.clone()),
                        ),
                    (None, None, Some(url)) => modal
                        .child(Label::new("Approve this connection in your browser"))
                        .child(
                            Label::new(url.clone())
                                .size(LabelSize::Small)
                                .color(Color::Muted)
                                .line_clamp(3),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    ButtonLink::new("Open in browser", url.to_string())
                                        .label_size(LabelSize::Small)
                                        .label_color(Color::Accent),
                                )
                                .child(
                                    CopyButton::new("copy-approval-url", url.clone())
                                        .tooltip_label("Copy approval link"),
                                ),
                        )
                        .child(
                            Label::new("Press Enter to open in browser, or Escape to stop")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        ),
                    (None, None, None) => modal
                        .child(Label::new(self.status.clone()).color(Color::Muted))
                        .child(
                            Label::new("Press Escape to stop")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        ),
                },
            )
    }
}

impl EventEmitter<DismissEvent> for ConnectModal {}

impl ModalView for ConnectModal {}

impl Focusable for ConnectModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_archive_names_match_the_build_script() {
        assert_eq!(
            server_archive_name("linux", "x86_64"),
            "newvim-remote-server-linux-x86_64.gz"
        );
        assert_eq!(
            server_archive_name("windows", "aarch64"),
            "newvim-remote-server-windows-aarch64.zip"
        );
    }

    #[test]
    fn approval_url_is_extracted_from_browser_approval_status() {
        assert_eq!(
            remote::tailscale_approval_url(
                "Approve connection in browser: https://login.tailscale.com/a/0123456789abcdef"
            ),
            Some("https://login.tailscale.com/a/0123456789abcdef")
        );
        assert_eq!(
            remote::tailscale_approval_url(
                "Approve connection in browser: https://evil.example.com/a/xyz"
            ),
            None
        );
        assert_eq!(remote::tailscale_approval_url("Connecting"), None);
    }
}
