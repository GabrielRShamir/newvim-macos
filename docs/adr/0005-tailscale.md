# ADR 0005: Tailscale

Status: accepted (2026-12-02). Decisions 1-3 are standing decisions from ADR 0001,
made by the orchestrator on the user's behalf.

## Decisions

1. **Use the installed Tailscale.** The core binary gains no network code. NewVim talks to
   Tailscale by running its CLI, `tailscale status --json`, which fronts the LocalAPI on
   macOS, Linux and Windows.
2. **A `tsnet` helper is separate and opt-in.** `helpers/newvim-tsnet` (Go) is for machines
   without Tailscale installed. `cargo build` never builds it; `scripts/build_tsnet_helper.sh`
   does. It prints the same JSON as `tailscale status --json`, so one parser serves both.
3. **The first job is remote editing**: open a folder on a tailnet peer through Zed's
   remote-dev system over Tailscale SSH. Peer-to-peer collaboration is later.

## `newvim_tailscale` (crate, no gpui)

```rust
pub struct Cli { pub path: PathBuf, pub kind: CliKind }
pub enum CliKind { Installed, Helper }
pub fn find_cli(helper: Option<&Path>) -> Option<Cli>;

pub trait Runner { fn run(&self, program: &Path, args: &[&str]) -> io::Result<Output>; }
pub struct Output { pub success: bool, pub stdout: Vec<u8>, pub stderr: Vec<u8> }
pub struct SystemRunner; // blocking std::process; call from a background task

pub fn status(cli: &Path, runner: &dyn Runner) -> Result<Status, Error>;
pub fn parse_status(json: &[u8]) -> Result<Status, Error>;

pub enum Error { NotInstalled, Stopped(String), NeedsLogin { auth_url: Option<String> }, BadOutput(String) }

pub struct Status { pub backend_state: String, pub magic_dns_suffix: String,
                    pub this_node: Option<Peer>, pub peers: Vec<Peer> } // online first, then name
impl Status { pub fn remote_peers(&self) -> impl Iterator<Item = &Peer>; }

pub struct Peer { pub host_name: String, pub dns_name: String, pub os: String, pub online: bool,
                  pub tailscale_ips: Vec<String>, pub user_id: u64, pub user: String,
                  pub ssh_host_keys: Vec<String> }
impl Peer { pub fn runs_ssh(&self) -> bool; pub fn can_open_remotely(&self) -> bool;
            pub fn ssh_host(&self) -> Option<&str>; pub fn known_hosts(&self, host: &str) -> String; }
```

- CLI search order: macOS `/Applications/Tailscale.app/Contents/MacOS/Tailscale`,
  `/opt/homebrew/bin`, `/usr/local/bin`, then `PATH`; Linux `PATH`; Windows
  `%ProgramFiles%\Tailscale\tailscale.exe`, then `PATH`; finally the helper path the caller
  passes.
- `runs_ssh` is true when the peer advertises `sshHostKeys` (it runs Tailscale SSH);
  `known_hosts` turns those keys into `known_hosts` lines for a host name.
  `ssh_host` is the MagicDNS name without its trailing dot, else the first Tailscale IP.
- Errors map one-to-one to UI states: install Tailscale / start Tailscale / log in (with the
  URL) / report a bug. `BackendState` `NeedsLogin` and `NeedsMachineAuth` are `NeedsLogin`;
  `Stopped`, or a CLI that exits non-zero without JSON (daemon not running), is `Stopped`.
- Dependencies: `serde`, `serde_json`. Tests use a hand-written `ipnstate.Status` fixture
  and a canned `Runner`; Tailscale need not be installed.

## `newvim-tsnet` (helper)

```
newvim-tsnet [-state DIR] [-v] up                 start the node; print the login URL, then "running"
newvim-tsnet [-state DIR] [-v] status [--json]    ipnstate.Status as JSON (same as tailscale status --json)
newvim-tsnet [-state DIR] [-v] proxy HOST PORT    pipe stdin/stdout to HOST:PORT; an ssh ProxyCommand
```

State defaults to `<user config dir>/newvim/tsnet`. The node's hostname is `newvim`.
`TS_AUTHKEY` in the environment (read by tsnet) logs in without a browser. With the helper,
SSH goes through `-o ProxyCommand="newvim-tsnet proxy %h %p"`; the installed Tailscale needs
no proxy.

Built with Go 1.27.4 against `tailscale.com v1.106.3`, `CGO_ENABLED=0 -trimpath -ldflags "-s -w"`:
darwin-arm64 20.9 MB, linux-amd64 22.6 MB, windows-amd64 22.8 MB.

### What Rex's helper taught us

`Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex` (inspected read-only): built with
go1.27.4, `CGO_ENABLED=1`, tags `static,ts_omit_peerapiserver`, `-trimpath`; module
`tailscale.com v1.105.0-pre` (a pre-release from 2026-11-18) with its forks
`github.com/tailscale/wireguard-go` and `gvisor.dev/gvisor`; 65 module dependencies. It
embeds `tailscale.com/tsnet`, `wgengine/netstack` (userspace networking, no TUN),
`feature/ssh`, `tka`, `client/local` and `ipn/*`. Links only system frameworks
(CoreFoundation, Security, libSystem, libresolv, libobjc). 47.6 MB unstripped. Our helper
follows the same shape (tsnet + netstack, no TUN, no root) at under half the size, because it
is stripped and carries none of Rex's own code.

## `newvim_tailnet` (module, feature `tailscale`)

Menu File > Open on Another Device… (`newvim::TailscalePeers`).

1. **Peers.** A modal lists the tailnet's devices, online first. Each row says how it
   will be reached: "Tailscale SSH", "regular SSH" or "offline". If Tailscale is missing,
   stopped or logged out, the modal says so and what to do.
2. **Address.** Enter on a peer offers one editable line, `user@host:folder`
   (`Address::parse`). The user is the one used last for that host, else the local user
   name; the folder defaults to `~`. User and host are restricted to plain name
   characters, because they become `ssh` arguments and a file name.
3. **Connect.** A second modal shows progress and asks for whatever `ssh` asks for
   (password, key passphrase). For peers running Tailscale SSH (`peer.runs_ssh()`),
   check-mode browser approval is handled in `crates/remote/src/transport/tailscale_check.rs`
   (hooked from `ssh.rs`): master `stderr` is streamed live while connecting, any
   `https://login.tailscale.com/<path>` approval URL is surfaced through `set_status` (for
   terminated lines and, after a short idle delay, unterminated banner lines), and the 17 s
   connection timeout is replaced with a bounded 10-minute approval cap. Non-Tailscale SSH
   hosts never trigger check-mode parsing. The modal shows the link with Open in browser
   (click or Enter) and Copy actions, and clears it once authentication proceeds, an askpass
   prompt opens, or the attempt fails. Escape stops the attempt and terminates the `ssh`
   process. On success the folder opens in a **new window**; the local window is
   untouched. On failure the modal shows the error.

Host keys: for a peer that runs Tailscale SSH, the keys Tailscale reports are written to
`<data dir>/tailscale_known_hosts/<host>` and `ssh` is run with
`UserKnownHostsFile=<that file>` and `StrictHostKeyChecking=yes`. There is no first-contact
question and a changed key is refused. Other peers use the user's own `known_hosts`.

Server program: the remote side runs `newvim-remote-server` (the port of Zed's
`remote_server`, `crates/remote_server`, installed under `~/.newvim_server/`). Nothing is
downloaded. NewVim copies its own archive over `ssh` (`upload_binary_over_ssh`):
`newvim-remote-server-<os>-<arch>.gz` beside the app or in `<data dir>/remote_servers`.
`scripts/build_remote_server.sh` builds the server for this machine (and for Linux musl
targets when a cross linker is installed) and writes those archives to
`target/remote_server/dist/`. In the Dev channel client and server must come from the same
commit: the server's version is the commit hash.

The server keeps worktrees, buffers, search, built-in language servers, Git, tasks,
settings and terminals. Removed with the rest of phase 1: Zed client and telemetry, crash
reporting, extension hosting, agents, context servers, notebook kernels, the remote
debugger. Its HTTP client refuses every request. macOS arm64 release binary: 76.1 MB
(not size-tuned; it is a separate program and does not count against the editor).

Not verified: an actual remote session against a live tailnet peer (including live
check-mode Tailscale SSH). No peer on the development tailnet runs Tailscale SSH and the
machine has no key-based SSH target, so check-mode stderr streaming, timeout suspension,
cancellation, and failure handling are verified with controlled subprocess tests on macOS,
while live-tailnet and Windows/Linux native execution remain unverified here.

## Out of scope

- Peer-to-peer collaboration, Taildrop, Funnel/Serve, exit nodes.
- Any LocalAPI client in Rust (socket or HTTP): the CLI is the interface.
- Shipping or auto-downloading the helper; it is built by hand for now.
- Changing Tailscale state from NewVim (`up`, `down`, login) for the installed Tailscale.

## Open questions

- Distribution of the helper: separate download, or bundled in a "with Tailscale" build?
- Distribution of `newvim-remote-server`: one per host target has to ship with the app
  (or be downloadable) before this works without a local build.
- Check-mode Tailscale SSH (a browser approval per connection): implemented in
  `crates/remote/src/transport/tailscale_check.rs` (with a minimal hook in `ssh.rs`) and
  `crates/newvim_tailnet/src/connect.rs` (live stderr streaming, URL display/open/copy,
  and a bounded 10-minute approval cap gated on `peer.runs_ssh()` and
  `https://login.tailscale.com/`); custom control-server hosts (e.g. Headscale) are not
  accepted yet, and a live check-mode tailnet peer plus Windows/Linux runs remain
  unverified.
- The tsnet helper is not wired into the module yet: `find_cli(None)` only looks for the
  installed Tailscale.
