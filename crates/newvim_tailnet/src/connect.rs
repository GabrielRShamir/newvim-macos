//! Connecting to the chosen device: a modal for progress and passwords, then a new
//! window holding the remote folder. The local window is left as it was.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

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
use ui::prelude::*;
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
    let delegate = Arc::new(Delegate {
        modal: modal.clone(),
        window: window.window_handle(),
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
        modal
            .update(cx, |modal, cx| match connected {
                Ok(()) => cx.emit(DismissEvent),
                Err(error) => {
                    log::error!("Tailscale remote open failed: {error:#}");
                    modal.failure = Some(format!("{error:#}").into());
                    modal.asking = None;
                    cx.notify();
                }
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
        // The device may have no internet access; this computer fetches the server instead.
        upload_binary_over_ssh: true,
        ..Default::default()
    }))
}

use crate::server_release::MANIFEST as SERVER_MANIFEST_NAME;

/// The server program to copy to a device of this `platform`: an archive bundled in the
/// app, installed or cached in the data folder, or else downloaded from NewVim's signed
/// GitHub release (as Rex.app does). The remote side unpacks it, so it must be compressed.
async fn server_binary(
    platform: RemotePlatform,
    release_channel: ReleaseChannel,
    version: Option<&Version>,
) -> Result<PathBuf> {
    let current_exe = std::env::current_exe().ok();
    let data_dir = paths::remote_servers_dir();
    let search_dirs = server_search_dirs(current_exe.as_deref(), data_dir);
    let expected_version = version.map(|version| remote::server_version(release_channel, version));
    let not_found = match find_server_binary(
        platform,
        expected_version.as_deref(),
        &search_dirs,
        data_dir,
    ) {
        Ok(path) => return Ok(path),
        Err(error) => error,
    };
    let Some(expected) = expected_version else {
        return Err(not_found);
    };
    let (os, arch) = (platform.os.as_str(), platform.arch.as_str());
    let release = crate::server_release::Release {
        platform_key: &format!("{os}-{arch}"),
        archive_name: &server_archive_name(os, arch),
        server_version: &expected,
        channel: release_channel.dev_name(),
    };
    crate::server_release::get(&release, data_dir)
        .await
        .map_err(|error| {
            anyhow::anyhow!(
                "Could not download the NewVim server program for this device: {error:#}. \
                 No local copy was usable either: {not_found:#}"
            )
        })
}

/// Ordered search directories for bundled or installed `newvim-remote-server` archives.
///
/// Inside a macOS `.app` bundle (`.../Contents/MacOS/<exe>`), checks
/// `Contents/Resources/remote_servers` first so non-executable payload archives stay out
/// of `Contents/MacOS` and satisfy macOS bundle signing rules.
fn server_search_dirs(current_exe: Option<&Path>, data_servers_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(exe_dir) = current_exe.and_then(|exe| exe.parent()) {
        if exe_dir.file_name().and_then(|name| name.to_str()) == Some("MacOS")
            && let Some(contents_dir) = exe_dir.parent()
            && contents_dir.file_name().and_then(|name| name.to_str()) == Some("Contents")
        {
            dirs.push(contents_dir.join("Resources").join("remote_servers"));
        }
        dirs.push(exe_dir.join("remote_servers"));
        dirs.push(exe_dir.to_path_buf());
    }
    if !dirs.iter().any(|dir| dir == data_servers_dir) {
        dirs.push(data_servers_dir.to_path_buf());
    }
    dirs
}

fn find_server_binary(
    platform: RemotePlatform,
    expected_server_version: Option<&str>,
    search_dirs: &[PathBuf],
    data_servers_dir: &Path,
) -> Result<PathBuf> {
    let os = platform.os.as_str();
    let arch = platform.arch.as_str();
    let name = server_archive_name(os, arch);
    let platform_key = format!("{os}-{arch}");
    let mut skipped_reasons = Vec::new();

    for folder in search_dirs {
        let candidate = folder.join(&name);
        let manifest_path = folder.join(SERVER_MANIFEST_NAME);
        if manifest_path.is_file() {
            match validate_manifest_for_archive(
                &manifest_path,
                &platform_key,
                &name,
                expected_server_version,
            ) {
                Ok(()) => {
                    if candidate.is_file() {
                        return Ok(candidate);
                    }
                    skipped_reasons.push(format!(
                        "{} has {SERVER_MANIFEST_NAME} but is missing \"{name}\"",
                        folder.display()
                    ));
                }
                Err(reason) => {
                    skipped_reasons.push(format!("{}: {reason}", folder.display()));
                }
            }
        } else if candidate.is_file() {
            return Ok(candidate);
        }
    }

    if !skipped_reasons.is_empty() {
        anyhow::bail!(
            "No matching NewVim server archive \"{name}\" was found ({}). \
             Install the matching server pack or run scripts/build_remote_server.sh and copy \"{name}\" into {}",
            skipped_reasons.join("; "),
            data_servers_dir.display()
        );
    }

    anyhow::bail!(
        "This device needs the NewVim server program and this computer has no copy of it. \
         Run scripts/build_remote_server.sh and copy \"{name}\" into {}",
        data_servers_dir.display()
    )
}

fn validate_manifest_for_archive(
    manifest_path: &Path,
    platform_key: &str,
    expected_filename: &str,
    expected_server_version: Option<&str>,
) -> Result<()> {
    let bytes = std::fs::read(manifest_path)
        .with_context(|| format!("reading {}", manifest_path.display()))?;
    let manifest: serde_json::Value = serde_json::from_slice(&bytes)
        .with_context(|| format!("invalid JSON in {}", manifest_path.display()))?;

    let schema_version = manifest.get("schema_version").and_then(|v| v.as_u64());
    if schema_version != Some(1) {
        anyhow::bail!("unsupported {SERVER_MANIFEST_NAME} schema_version");
    }

    let found_version = manifest
        .get("server_version")
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .context("missing server_version in manifest.json")?;

    if let Some(expected) = expected_server_version
        && found_version != expected
    {
        anyhow::bail!("server pack version is {found_version}, expected {expected}");
    }

    if let Some(archives) = manifest.get("archives").and_then(|v| v.as_object()) {
        let entry = archives
            .get(platform_key)
            .with_context(|| format!("platform {platform_key} is not in {SERVER_MANIFEST_NAME}"))?;
        let listed_filename = entry.get("filename").and_then(|v| v.as_str());
        if listed_filename != Some(expected_filename) {
            anyhow::bail!(
                "{SERVER_MANIFEST_NAME} lists {listed_filename:?} for {platform_key}, expected \"{expected_filename}\""
            );
        }
    }

    Ok(())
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
        release_channel: ReleaseChannel,
        version: Option<Version>,
        cx: &mut AsyncApp,
    ) -> Task<Result<PathBuf>> {
        self.set_status(
            Some("Getting the NewVim server program for this device…"),
            cx,
        );
        cx.background_spawn(async move {
            server_binary(platform, release_channel, version.as_ref()).await
        })
    }

    fn set_status(&self, status: Option<&str>, cx: &mut AsyncApp) {
        let status = status.unwrap_or("Connecting…").to_string();
        cx.update(|cx| {
            self.modal
                .update(cx, |modal, cx| {
                    modal.status = status.into();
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
            failure: None,
            password,
            asking: None,
            _cancel: cancel,
        }
    }

    fn ask(
        &mut self,
        prompt: String,
        tx: oneshot::Sender<EncryptedPassword>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            .map(|modal| match (&self.failure, &self.asking) {
                (Some(failure), _) => modal
                    .child(Label::new("Could not connect").color(Color::Error))
                    .child(Label::new(failure.clone()).size(LabelSize::Small))
                    .child(
                        Label::new("Press Enter to close")
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    ),
                (None, Some((prompt, _))) => modal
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
                (None, None) => modal
                    .child(Label::new(self.status.clone()).color(Color::Muted))
                    .child(
                        Label::new("Press Escape to stop")
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    ),
            })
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
    use remote::{RemoteArch, RemoteOs};

    fn write_manifest(dir: &Path, server_version: &str, platform_key: &str, filename: &str) {
        let manifest = serde_json::json!({
            "schema_version": 1,
            "channel": "dev",
            "app_version": "0.1.0",
            "commit": server_version,
            "server_version": server_version,
            "archives": {
                platform_key: {
                    "filename": filename,
                }
            }
        });
        std::fs::write(
            dir.join(SERVER_MANIFEST_NAME),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn server_archive_names_match_the_build_script() {
        for (os, arch, expected) in [
            ("macos", "x86_64", "newvim-remote-server-macos-x86_64.gz"),
            ("macos", "aarch64", "newvim-remote-server-macos-aarch64.gz"),
            ("linux", "x86_64", "newvim-remote-server-linux-x86_64.gz"),
            ("linux", "aarch64", "newvim-remote-server-linux-aarch64.gz"),
            (
                "windows",
                "x86_64",
                "newvim-remote-server-windows-x86_64.zip",
            ),
            (
                "windows",
                "aarch64",
                "newvim-remote-server-windows-aarch64.zip",
            ),
        ] {
            assert_eq!(server_archive_name(os, arch), expected);
        }
    }

    #[test]
    fn macos_app_bundle_searches_contents_resources_first() {
        let exe = Path::new("/Applications/NewVim.app/Contents/MacOS/newvim");
        let data = Path::new("/Users/test/Library/Application Support/NewVim/remote_servers");
        let dirs = server_search_dirs(Some(exe), data);
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/Applications/NewVim.app/Contents/Resources/remote_servers"),
                PathBuf::from("/Applications/NewVim.app/Contents/MacOS/remote_servers"),
                PathBuf::from("/Applications/NewVim.app/Contents/MacOS"),
                data.to_path_buf(),
            ]
        );
    }

    #[test]
    fn finds_bundled_archive_with_matching_manifest() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle_exe = tmp.path().join("NewVim.app/Contents/MacOS/newvim");
        let resources_dir = tmp
            .path()
            .join("NewVim.app/Contents/Resources/remote_servers");
        let data_dir = tmp.path().join("data/remote_servers");
        std::fs::create_dir_all(bundle_exe.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&resources_dir).unwrap();
        std::fs::create_dir_all(&data_dir).unwrap();

        let archive_name = "newvim-remote-server-linux-x86_64.gz";
        let archive_path = resources_dir.join(archive_name);
        std::fs::write(&archive_path, b"compressed").unwrap();
        write_manifest(&resources_dir, "abc1234", "linux-x86_64", archive_name);

        let dirs = server_search_dirs(Some(&bundle_exe), &data_dir);
        let found = find_server_binary(
            RemotePlatform {
                os: RemoteOs::Linux,
                arch: RemoteArch::X86_64,
            },
            Some("abc1234"),
            &dirs,
            &data_dir,
        )
        .unwrap();
        assert_eq!(found, archive_path);
    }

    #[test]
    fn rejects_stale_manifest_and_falls_through_to_matching_data_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled_dir = tmp.path().join("bundled");
        let data_dir = tmp.path().join("data");
        std::fs::create_dir_all(&bundled_dir).unwrap();
        std::fs::create_dir_all(&data_dir).unwrap();

        let archive_name = "newvim-remote-server-windows-aarch64.zip";
        std::fs::write(bundled_dir.join(archive_name), b"old-zip").unwrap();
        write_manifest(&bundled_dir, "old-commit", "windows-aarch64", archive_name);

        let platform = RemotePlatform {
            os: RemoteOs::Windows,
            arch: RemoteArch::Aarch64,
        };
        let dirs = vec![bundled_dir, data_dir.clone()];

        // With only the stale pack present, lookup fails clearly instead of uploading stale bytes.
        let err = find_server_binary(platform, Some("new-commit"), &dirs, &data_dir).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("old-commit"), "unexpected error: {msg}");
        assert!(msg.contains("new-commit"), "unexpected error: {msg}");

        // Once the matching archive is in data_dir, lookup falls through and finds it.
        let fresh_archive = data_dir.join(archive_name);
        std::fs::write(&fresh_archive, b"new-zip").unwrap();
        write_manifest(&data_dir, "new-commit", "windows-aarch64", archive_name);

        let found = find_server_binary(platform, Some("new-commit"), &dirs, &data_dir).unwrap();
        assert_eq!(found, fresh_archive);
    }

    #[test]
    fn accepts_manual_archive_without_manifest() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("remote_servers");
        std::fs::create_dir_all(&data_dir).unwrap();

        let archive = data_dir.join("newvim-remote-server-macos-aarch64.gz");
        std::fs::write(&archive, b"manual-build").unwrap();

        let found = find_server_binary(
            RemotePlatform {
                os: RemoteOs::MacOs,
                arch: RemoteArch::Aarch64,
            },
            Some("any-version"),
            std::slice::from_ref(&data_dir),
            &data_dir,
        )
        .unwrap();
        assert_eq!(found, archive);
    }

    #[test]
    fn rejects_corrupt_manifest() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("remote_servers");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::write(data_dir.join("newvim-remote-server-linux-aarch64.gz"), b"x").unwrap();
        std::fs::write(data_dir.join(SERVER_MANIFEST_NAME), b"{not valid json").unwrap();

        let err = find_server_binary(
            RemotePlatform {
                os: RemoteOs::Linux,
                arch: RemoteArch::Aarch64,
            },
            Some("abc"),
            std::slice::from_ref(&data_dir),
            &data_dir,
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("invalid JSON"));
    }
}
