//! The Tailscale module: open a folder on another of your devices.
//!
//! Peers come from the Tailscale that is already installed, else from the `newvim-tsnet`
//! helper a "with Tailscale" build ships beside the app (`newvim_tailscale` runs either
//! CLI; this binary contains no network code of its own). Opening a folder uses the
//! editor's remote-project system over `ssh`. A peer that runs Tailscale SSH answers
//! without keys or passwords and has its host keys pinned from Tailscale's own status;
//! any other online peer is reached through its ordinary SSH server. See docs/adr/0005.

mod address;
mod connect;

use std::{path::PathBuf, sync::Arc};

use address::Address;
use editor::Editor;
use gpui::{
    App, AppContext as _, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    SharedString, WeakEntity, Window, actions,
};
use newvim_module::Module;
use newvim_tailscale::{CliKind, Error, Peer, SystemRunner};
use ui::prelude::*;
use workspace::{AppState, ModalView, Workspace};

actions!(
    newvim,
    [
        /// Lists the devices on your tailnet and opens a folder on one of them.
        TailscalePeers
    ]
);

pub const MODULE: Module = Module::new(
    "tailscale",
    "Open a folder on another of your devices over Tailscale",
    init,
);

fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &TailscalePeers, window, cx| {
            let app_state = workspace.app_state().clone();
            let handle = cx.entity().downgrade();
            workspace.toggle_modal(window, cx, |window, cx| {
                PeersModal::new(handle, app_state, window, cx)
            });
        });
    })
    .detach();
}

enum Step {
    Loading,
    /// Tailscale cannot be used right now; the text says what to do about it.
    Unavailable(SharedString),
    Peers(Vec<Peer>),
    /// A peer is chosen; the input holds `user@host:folder` for editing.
    Address(Peer),
}

pub struct PeersModal {
    focus_handle: FocusHandle,
    workspace: WeakEntity<Workspace>,
    app_state: Arc<AppState>,
    step: Step,
    selected: usize,
    input: Entity<Editor>,
    /// Why the last Enter did nothing, shown under the list or the input.
    hint: Option<SharedString>,
    /// The helper the peers came from; SSH must then go through it too.
    helper: Option<PathBuf>,
}

/// Where a "with Tailscale" build puts the helper: next to the app's own executable.
fn bundled_helper() -> Option<PathBuf> {
    let name = format!("newvim-tsnet{}", std::env::consts::EXE_SUFFIX);
    Some(std::env::current_exe().ok()?.parent()?.join(name))
}

/// `NEWVIM_TAILSCALE_HELPER=<path>` uses that helper even when Tailscale is installed,
/// so the helper path can be tried on a machine that has both.
fn forced_helper() -> Option<newvim_tailscale::Cli> {
    let path = PathBuf::from(std::env::var_os("NEWVIM_TAILSCALE_HELPER")?);
    Some(newvim_tailscale::Cli {
        path,
        kind: CliKind::Helper,
    })
}

impl PeersModal {
    fn new(
        workspace: WeakEntity<Workspace>,
        app_state: Arc<AppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            let (helper, status) = cx
                .background_spawn(async {
                    let Some(cli) = forced_helper()
                        .or_else(|| newvim_tailscale::find_cli(bundled_helper().as_deref()))
                    else {
                        return (None, Err(Error::NotInstalled));
                    };
                    let status = newvim_tailscale::status(&cli.path, &SystemRunner);
                    ((cli.kind == CliKind::Helper).then_some(cli.path), status)
                })
                .await;
            this.update(cx, |this, cx| {
                this.step = match status {
                    Ok(status) => Step::Peers(status.peers),
                    Err(error) => Step::Unavailable(explain(&error, helper.is_some()).into()),
                };
                this.helper = helper;
                cx.notify();
            })
        })
        .detach();
        Self {
            focus_handle: cx.focus_handle(),
            workspace,
            app_state,
            step: Step::Loading,
            selected: 0,
            input: cx.new(|cx| Editor::single_line(window, cx)),
            hint: None,
            helper: None,
        }
    }

    fn select_next(&mut self, _: &menu::SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        if let Step::Peers(peers) = &self.step {
            self.selected = (self.selected + 1).min(peers.len().saturating_sub(1));
            cx.notify();
        }
    }

    fn select_previous(
        &mut self,
        _: &menu::SelectPrevious,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = self.selected.saturating_sub(1);
        cx.notify();
    }

    fn cancel(&mut self, _: &menu::Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        match &self.step {
            Step::Peers(peers) => {
                if let Some(peer) = peers.get(self.selected).cloned() {
                    self.choose(peer, window, cx);
                }
            }
            Step::Address(peer) => match Address::parse(&self.input.read(cx).text(cx)) {
                Ok(address) => {
                    let peer = peer.clone();
                    let (workspace, app_state) = (self.workspace.clone(), self.app_state.clone());
                    let helper = self.helper.clone();
                    cx.emit(DismissEvent);
                    // After the dismissal, so the connection modal can take this one's place.
                    window.defer(cx, move |window, cx| {
                        connect::open(peer, address, helper, workspace, app_state, window, cx);
                    });
                }
                Err(problem) => {
                    self.hint = Some(problem.into());
                    cx.notify();
                }
            },
            Step::Loading | Step::Unavailable(_) => {}
        }
    }

    fn choose(&mut self, peer: Peer, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = peer.ssh_host().filter(|_| peer.online) else {
            self.hint = Some(format!("{} is offline.", peer.host_name).into());
            cx.notify();
            return;
        };
        let user = connect::remembered_user(host);
        let line = Address::suggest(&user, host);
        self.input.update(cx, |input, cx| {
            input.set_text(line, window, cx);
            window.focus(&input.focus_handle(cx), cx);
        });
        self.hint = None;
        self.step = Step::Address(peer);
        cx.notify();
    }

    fn render_peer(&self, index: usize, peer: &Peer, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors();
        let (selected_bg, hover_bg) = (colors.element_selected, colors.element_hover);
        // Said per row, because it decides whether a password or key will be needed.
        let note = match (peer.online, peer.runs_ssh()) {
            (false, _) => "offline",
            (true, true) => "Tailscale SSH",
            (true, false) => "regular SSH",
        };
        let peer_for_click = peer.clone();
        h_flex()
            .id(("peer", index))
            .w_full()
            .px_2()
            .py_1()
            .gap_2()
            .rounded_sm()
            .when(index == self.selected, |row| row.bg(selected_bg))
            .hover(|row| row.bg(hover_bg))
            .cursor_pointer()
            .child(Label::new(peer.host_name.clone()).color(if peer.online {
                Color::Default
            } else {
                Color::Muted
            }))
            .child(
                Label::new(peer.os.clone())
                    .size(LabelSize::Small)
                    .color(Color::Muted),
            )
            .child(div().flex_1())
            .child(Label::new(note).size(LabelSize::Small).color(Color::Muted))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = index;
                this.choose(peer_for_click.clone(), window, cx);
            }))
            .into_any_element()
    }
}

/// What to do about a Tailscale that cannot be used, in plain words. `helper` is true
/// when the answer came from the bundled helper rather than an installed Tailscale.
fn explain(error: &Error, helper: bool) -> String {
    match (error, helper) {
        (Error::Stopped(detail), true) => format!("NewVim's built-in Tailscale could not start: {detail}"),
        (Error::NeedsLogin { auth_url: Some(url) }, true) => format!("Sign this computer in to your tailnet at {url}, then try again."),
        // The helper waits 10 seconds for a sign-in link; none usually means no network.
        (Error::NeedsLogin { auth_url: None }, true) => "NewVim's built-in Tailscale could not get a sign-in link. Check this computer's internet connection, then try again.".into(),
        (error, _) => explain_installed(error),
    }
}

fn explain_installed(error: &Error) -> String {
    match error {
        Error::NotInstalled => "Tailscale is not installed on this computer. Install it from tailscale.com/download, sign in, and try again.".into(),
        Error::Stopped(_) => "Tailscale is installed but not running. Start Tailscale and try again.".into(),
        Error::NeedsLogin { auth_url: Some(url) } => format!("Tailscale needs you to sign in: {url}"),
        Error::NeedsLogin { auth_url: None } => "Tailscale needs you to sign in. Open Tailscale and log in, then try again.".into(),
        Error::BadOutput(detail) => format!("Tailscale answered in a form NewVim does not understand: {detail}"),
    }
}

impl Render for PeersModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.step {
            Step::Loading => Label::new("Asking Tailscale for your devices…")
                .color(Color::Muted)
                .into_any_element(),
            Step::Unavailable(message) => Label::new(message.clone()).into_any_element(),
            Step::Peers(peers) if peers.is_empty() => {
                Label::new("No other devices on your tailnet yet.")
                    .color(Color::Muted)
                    .into_any_element()
            }
            Step::Peers(peers) => v_flex()
                .id("peers")
                .max_h(rems(20.))
                .overflow_y_scroll()
                .children(
                    peers
                        .iter()
                        .enumerate()
                        .map(|(index, peer)| self.render_peer(index, peer, cx)),
                )
                .into_any_element(),
            Step::Address(_) => {
                let border = cx.theme().colors().border;
                v_flex()
                    .gap_1()
                    .child(
                        Label::new("User, device and folder to open")
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .border_1()
                            .border_color(border)
                            .child(self.input.clone()),
                    )
                    .into_any_element()
            }
        };
        let title = match &self.step {
            Step::Address(peer) => format!("Open a folder on {}", peer.host_name),
            _ => "Open a folder on one of your devices".to_string(),
        };

        v_flex()
            .key_context("TailscalePeers")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .elevation_3(cx)
            .w(rems(34.))
            .p_3()
            .gap_2()
            .child(Headline::new(title).size(HeadlineSize::Small))
            .child(body)
            .when_some(self.hint.clone(), |modal, hint| {
                modal.child(
                    Label::new(hint)
                        .size(LabelSize::Small)
                        .color(Color::Warning),
                )
            })
    }
}

impl EventEmitter<DismissEvent> for PeersModal {}

impl ModalView for PeersModal {}

impl Focusable for PeersModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_errors_do_not_ask_to_start_the_installed_app() {
        let stopped = Error::Stopped("no network".into());
        assert!(explain(&stopped, false).contains("Start Tailscale"));
        assert!(explain(&stopped, true).contains("built-in"));
        let login = Error::NeedsLogin {
            auth_url: Some("https://login.tailscale.com/a/x".into()),
        };
        assert!(explain(&login, true).contains("https://login.tailscale.com/a/x"));
        assert!(explain(&Error::NeedsLogin { auth_url: None }, true).contains("internet"));
        assert_eq!(
            explain(&Error::NotInstalled, true),
            explain(&Error::NotInstalled, false)
        );
    }

    #[test]
    fn bundled_helper_sits_beside_the_executable() {
        let helper = bundled_helper().unwrap();
        assert_eq!(helper.parent(), std::env::current_exe().unwrap().parent());
        assert!(helper.ends_with(format!("newvim-tsnet{}", std::env::consts::EXE_SUFFIX)));
    }
}
