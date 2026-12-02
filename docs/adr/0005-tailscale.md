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
                  pub tailscale_ips: Vec<String>, pub user_id: u64, pub user: String, pub ssh: bool }
impl Peer { pub fn can_open_remotely(&self) -> bool; pub fn ssh_host(&self) -> Option<&str>; }
```

- CLI search order: macOS `/Applications/Tailscale.app/Contents/MacOS/Tailscale`,
  `/opt/homebrew/bin`, `/usr/local/bin`, then `PATH`; Linux `PATH`; Windows
  `%ProgramFiles%\Tailscale\tailscale.exe`, then `PATH`; finally the helper path the caller
  passes.
- `ssh` is true when the peer advertises `sshHostKeys` (it runs Tailscale SSH).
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

## Out of scope

- Peer-to-peer collaboration, Taildrop, Funnel/Serve, exit nodes.
- Any LocalAPI client in Rust (socket or HTTP): the CLI is the interface.
- Shipping or auto-downloading the helper; it is built by hand for now.
- Changing Tailscale state from NewVim (`up`, `down`, login) for the installed Tailscale.

## Open questions

- Should `Peer` expose the raw `sshHostKeys` so the remote-dev layer can write a NewVim
  known_hosts file and skip the first-connect host-key prompt (see
  `docs/research/remote-dev.md` §4)? Needed by integration step 6.
- Where does NewVim keep the remote user per peer (settings vs workspace DB)?
- Distribution of the helper: separate download, or bundled in a "with Tailscale" build?
- Check-mode SSH needs a patch to Zed's `ssh.rs` connect flow (stream stderr, pause the
  17 s timeout). Upstream it, or carry it in `scripts/vendor_zed.py`?
- How NewVim builds and ships its own `remote_server` per host target (see research note).
