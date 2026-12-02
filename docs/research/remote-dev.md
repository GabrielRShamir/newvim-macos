# Remote development over Tailscale SSH: how Zed does it, and what NewVim needs

Research for ADR 0005's first job: open a folder on a tailnet peer. All `path:line`
references are to the upstream Zed checkout used for this branch
(`upstream/zed` at the `feat-modular-roadmap` worktree), read on 2026-12-02. Line numbers
were spot-checked; treat them as "near here" after the next upstream merge.

## 1. Call path: SSH host to open remote workspace

```
entry (dialog, recent project, ssh:// URL)
  -> recent_projects::open_remote_project              recent_projects/src/remote_connections.rs:123
       -> remote::connect (global ConnectionPool)      remote/src/remote_client.rs:387
            -> SshRemoteConnection::new                remote/src/transport/ssh.rs:804
                 (askpass session + ssh ControlMaster)
       -> workspace::open_remote_project_with_new_connection   workspace/src/workspace.rs:12074
            -> RemoteClient::new                       workspace/src/workspace.rs:12090 -> remote/src/remote_client.rs:416
            -> Project::remote                         workspace/src/workspace.rs:12105 -> project/src/project.rs:1493
            -> open_remote_project_inner               workspace/src/workspace.rs:12162
```

### `crates/remote`

- `RemoteConnectionOptions` (`remote/src/remote_client.rs:1408`): `Ssh(SshConnectionOptions)`,
  `Wsl(..)`, `Docker(..)`, plus `Mock` under test-support. NewVim needs only `Ssh`.
- `SshConnectionOptions` (`remote/src/transport/ssh.rs:145`): `host` (`SshConnectionHost`,
  IP or hostname, `ssh.rs:63`), `username`, `port`, `password`, `args` (extra raw ssh
  arguments, which is where a `ProxyCommand` goes), `port_forwards`, `connection_timeout`,
  `nickname`, `upload_binary_over_ssh`. Built from settings via
  `From<settings_content::SshConnection>` (`ssh.rs:158`) or from a typed command line via
  `parse_command_line` (`ssh.rs:1892`), which rejects dangerous flags such as `-F`, `-M`, `-O`.
- `remote::connect(options, delegate, cx) -> Result<Arc<dyn RemoteConnection>>`
  (`remote_client.rs:387`) goes through a global `ConnectionPool` (`remote_client.rs:1296`)
  that dedupes concurrent attempts and reuses live connections.
- `RemoteClient::new(ConnectionIdentifier, Arc<dyn RemoteConnection>, cancel_rx, delegate, cx)
  -> Task<Result<Option<Entity<RemoteClient>>>>` (`remote_client.rs:416`) starts the proxy on
  the host and the RPC channel. `None` means cancelled. `ConnectionIdentifier`
  (`remote_client.rs:355`) is `Setup(u64) | Workspace(i64)` and names the server-side socket
  so reconnects rejoin the same project.
- SSH transport, `SshRemoteConnection::new` (`ssh.rs:804`):
  1. Reuse the user's own live ControlMaster if `ssh -G` + `ssh -O check` find one
     (`find_existing_control_master`, `ssh.rs:723`).
  2. Otherwise start an `AskPassSession` and a master: `ssh -N -o ControlPersist=no
     -o ControlMaster=yes -o ControlPath=<tmp>/ssh.sock` with `SSH_ASKPASS_REQUIRE=force`
     and `SSH_ASKPASS=<script>` (`ssh.rs:309-340`).
  3. Race `askpass.run(17s)` against `wait_connected()` (`ssh.rs:853`,
     `SSH_CONNECTION_PROMPT_TIMEOUT` at `ssh.rs:43`).
  4. Every later command reuses the master via `ControlMaster=no -o ControlPath=...`
     (`ssh.rs:1608-1640`).

### `crates/recent_projects` and `crates/remote_connection`

- `open_remote_project(options, paths, app_state, open_options, cx) ->
  Result<WindowHandle<MultiWorkspace>>` (`recent_projects/src/remote_connections.rs:123`):
  reuses an existing workspace for the same host if alive; otherwise opens a window with a
  placeholder local project (`:237`), shows `RemoteConnectionModal`, builds a
  `RemoteClientDelegate` (`:287`), calls `remote::connect` raced with cancel (`:305`), then
  `open_remote_project_with_new_connection` (`:367`). Errors show Retry/Cancel (`:318`, `:393`).
- The modal and the delegate live in `crates/remote_connection` (not `recent_projects`):
  `RemoteConnectionPrompt` (`remote_connection/src/remote_connection.rs:24`),
  `RemoteConnectionModal` (`:47`), `struct RemoteClientDelegate` (`:444`) with its
  `impl remote::RemoteClientDelegate` (`:464`). A headless `BackgroundRemoteClientDelegate`
  (`:641`) serves pooled reconnects and cannot prompt.
- Entry points: the "add server" dialog parses input with `parse_command_line`
  (`recent_projects/src/remote_servers.rs:1597`) and calls `connect` (`:1620`); `zed
  ssh://user@host/path` is parsed in `zed/src/zed/open_listener.rs:195` / `:292` and opened via
  `open_remote_project` (`open_listener.rs:959`).

### `crates/workspace` and `crates/project`

- `open_remote_project_with_new_connection(window, remote_connection, cancel_rx, delegate,
  app_state, paths, cx)` (`workspace/src/workspace.rs:12074`): DB row for the workspace
  (`deserialize_remote_project`, `:12292`), `RemoteClient::new` (`:12090`),
  `Project::remote` (`:12105`), then `open_remote_project_inner` (`:12162`).
  `open_remote_project_with_existing_connection` (`:12133`) reuses a project.
- `Project::remote(remote, client: Arc<Client>, node, user_store: Entity<UserStore>,
  languages, fs, init_worktree_trust, cx)` (`project/src/project.rs:1493`). **It requires
  `client::Client` and `UserStore`**: `Project` keeps `collab_client: Arc<client::Client>`
  (`project.rs:225`) as its RPC handle.

## 2. How `remote_server` reaches the host

### `RemoteClientDelegate` (`remote/src/remote_client.rs:137-160`)

```rust
fn ask_password(&self, prompt: String, tx: oneshot::Sender<EncryptedPassword>,
                cancellation: oneshot::Receiver<()>, cx: &mut AsyncApp);
fn get_download_url(&self, platform: RemotePlatform, release_channel: ReleaseChannel,
                    version: Option<Version>, cx: &mut AsyncApp) -> Task<Result<Option<String>>>;
fn download_server_binary_locally(&self, platform: RemotePlatform, release_channel: ReleaseChannel,
                                  version: Option<Version>, cx: &mut AsyncApp) -> Task<Result<PathBuf>>;
fn set_status(&self, status: Option<&str>, cx: &mut AsyncApp);
```

Zed's implementation forwards the two download methods to `AutoUpdater`
(`remote_connection.rs:490`, `:522`). NewVim implements all four itself; the two download
methods return a NewVim-owned URL / local path, or an error ("no remote server for this
platform").

### Version matching (`remote/src/transport/ssh.rs:1018`, `ensure_server_binary`)

- Name: `zed-remote-server-{channel}-{version}` (`version` is `build` on the Dev channel),
  installed under `~/.zed_server/` (`paths/src/paths.rs:69`).
- If `<path> version` succeeds on the host, the binary is reused. There is no protocol
  negotiation: the version is in the file name, so client and server must be the same build.
  The host prunes old ones (`remote_server/src/server.rs:1450`).
- Dev channel with no binary on the host bails unless `ZED_BUILD_REMOTE_SERVER` builds one.

### Three delivery paths

1. **Download on the host** (default; `ssh.rs:1105`): `get_download_url` -> `curl`/`wget` on
   the host (`ssh.rs:1151`) -> `gunzip` + `mv` (`ssh.rs:1293`). On failure falls through to 2.
2. **Download locally, upload** (`upload_binary_over_ssh: true`,
   `settings_content/src/settings_content.rs:1468`; `ssh.rs:1134`): `download_server_binary_locally`
   -> `scp`/`sftp` (`ssh.rs:1251`).
3. **Build locally, upload** (`remote/src/transport.rs:261-481`, compiled only with
   `debug_assertions` or feature `build-remote-server-binary`): `ZED_COPY_REMOTE_SERVER=<path>`
   uploads an existing binary; `ZED_BUILD_REMOTE_SERVER` (default `nocompress`; `never`,
   `false/no/off/0`, `nomusl`) runs `cargo build`/`cargo zigbuild`/`cargo xwin build` for
   `{arch}-unknown-linux-musl` into `target/remote_server/`.

Zed's download URLs come from `auto_update` (`auto_update/src/auto_update.rs:655`, `:598`),
which calls `cloud.zed.dev/releases/{channel}/{version}/asset?asset=zed-remote-server&os&arch`
(`:707`) and adds `metrics_id`/`system_id` when telemetry is on (`:687-695`). **NewVim cannot
use these**: they are Zed's builds (wrong version, protocol may differ) and the call is a cloud
request with telemetry.

### On the host

`remote-server proxy --identifier <id> [--reconnect]` (`remote_server/src/server.rs:71-139`,
`execute_proxy` at `:969`) starts the server daemon if needed and bridges stdio. The client
runs it through the ControlMaster (`ssh.rs:631-681`); the protocol is framed protobuf over the
ssh process's stdin/stdout.

## 3. Crates to vendor, and what must be cut

Already vendored in NewVim at `2c849f1`: `remote`, `askpass`, `rpc`, `proto`, `project`,
`workspace`, `release_channel`, `node_runtime`, `paths` (and `client`, `telemetry`, which
ADR 0002 deletes). Missing: `remote_connection`, `recent_projects`, `remote_server`,
`auto_update`, `extension_host`.

| Crate | Needed for | Deleted-set deps it uses | Cut |
|---|---|---|---|
| `remote` | transport, pool, delegate trait | `telemetry` (`remote/Cargo.toml:41`), one `telemetry::event!` at `remote_client.rs:538` | easy |
| `askpass`, `rpc`, `proto`, `release_channel`, `paths`, `node_runtime` | plumbing | none | none |
| `project` | `Project::remote` | `client` (`project/Cargo.toml:44`, `collab_client` field `project.rs:225`), `credentials_provider` (`:48`) + `zed_credentials_provider` (`:109`, MCP context servers only) | **hard**: replace `Arc<Client>` with an RPC handle |
| `workspace` | window + `open_remote_project_with_new_connection` | `client` (`workspace/Cargo.toml:33`, `client::init` at `workspace.rs:1490`), `telemetry` (`:66`, ~10 events), `agent_settings` -> `language_model` | moderate to hard |
| `remote_connection` | modal + delegate | none directly; pulls `workspace`, and `auto_update` for downloads | **write our own** instead (about 150 lines) |
| `recent_projects` | Zed's server list UI | `telemetry` (3 events), `extension_host` (devcontainer only), pulls `editor`/`project`/`workspace` | skip; NewVim's Tailscale picker replaces it |
| `auto_update` | download URLs | `client` (only for `http_client`), `workspace` | skip; Zed cloud URLs are unusable anyway |
| `remote_server` | the host binary | `client` (`ProjectId`, `ErrorCodeExt`, `ProxySettings`, crash-handler gate), `telemetry` (forwarding thread `server.rs:444`), `extension_host` (`HeadlessExtensionStore`) | moderate; inherits `project` |

The `client` cut in `project` and `workspace` is the same work ADR 0002 already requires;
remote editing adds no new blocker there. The only remote-specific new crates are
`remote_server` (host binary) and a NewVim-owned delegate/modal.

## 4. Tailscale SSH versus plain SSH, from the client

- **Authentication.** With an ACL rule `action: "accept"`, the Tailscale SSH server accepts the
  connection on tailnet identity alone: no key, no password, no askpass prompt. Zed's flow
  already handles "ssh never asks": `wait_connected` wins the race at `ssh.rs:853`. (That
  relies on OpenSSH closing the master's stdout once the session is up; Zed ships this path,
  but it was not tested live for this note.)
- **Check mode.** With `action: "check"` the server holds authentication and sends a banner
  ("Tailscale SSH requires an additional check ... visit https://login.tailscale.com/a/...").
  OpenSSH prints banners to **stderr**; no askpass prompt is opened. In Zed:
  - the master's stderr is only read after ssh exits (`ssh.rs:873-881`), so the URL is never
    shown while connecting;
  - `askpass.run` times out after 17 s when no prompt opened (`askpass/src/askpass.rs:213`,
    `ssh.rs:859`), killing the master while the user may still be in the browser.
  NewVim must stream master stderr during connect, surface any `https://login.tailscale.com/`
  URL through `set_status` (and offer to open it), and suspend the 17 s timeout while a check
  is pending. This is a small patch in `remote/src/transport/ssh.rs`.
- **User name.** Tailscale SSH maps to a local account allowed by the ACL `users` list
  (`autogroup:nonroot`, explicit names). The default (local login name) often does not exist
  on the peer, so the picker should ask for, and remember, a user per peer.
- **Host keys.** Plain `ssh` asks "authenticity of host ... can't be established" on first
  connect, which reaches the user as an askpass yes/no prompt. `tailscale status --json`
  already carries each peer's `sshHostKeys`; writing them to a NewVim-owned known_hosts file
  and passing `-o UserKnownHostsFile=... -o StrictHostKeyChecking=yes` in
  `SshConnectionOptions.args` removes the prompt and pins the keys.
- **Helper (no Tailscale installed).** Add `-o ProxyCommand="<newvim-tsnet> proxy %h %p"` to
  `SshConnectionOptions.args`; ControlMaster works unchanged on top of a ProxyCommand.
- **No Tailscale-specific code exists in Zed** (`grep -i tailscale` finds only a CGNAT comment
  in `http_proxy/src/pinned_host.rs:184`).

## 5. Recommended minimal integration plan

1. Finish the ADR 0002 `client` cut in `project` and `workspace`: `Project::remote` takes an
   RPC handle instead of `Arc<Client>` + `UserStore`. Remove `telemetry::event!` from `remote`.
2. Vendor `remote_server`, cut `client`/`telemetry`/`extension_host` from it, and build it for
   `x86_64`/`aarch64-unknown-linux-musl` (and macOS) under NewVim's own name and version, e.g.
   `newvim-remote-server-{channel}-{version}`, so it never collides with Zed's `~/.zed_server`.
3. Write `newvim_remote` (or a module in `newvim`): a `RemoteClientDelegate` and a small
   connect modal. `download_server_binary_locally` returns a bundled or cached server binary;
   `get_download_url` returns `None` until NewVim publishes releases. Default
   `upload_binary_over_ssh = true` so no host needs internet access.
4. Patch `ssh.rs` connect: read master stderr line by line while connecting; pass Tailscale
   check URLs to `set_status`; disable the 17 s timeout while a check URL is pending.
5. Tailscale module UI: on a background task, `newvim_tailscale::find_cli` + `status`; list
   `Status::remote_peers()`; map errors to "Install Tailscale", "Start Tailscale",
   "Log in (open URL)".
6. On pick: ask for the remote user (remembered per peer) and a folder; build
   `SshConnectionOptions { host: peer.ssh_host(), username, args: known_hosts pinning
   [+ ProxyCommand for the helper], upload_binary_over_ssh: true, nickname: peer.host_name }`.
7. Call `workspace::open_remote_project_with_new_connection` via a trimmed copy of
   `open_remote_project` (window reuse + retry loop, without `recent_projects`).
8. Persist recent remote projects through the existing workspace DB (`deserialize_remote_project`).

### Risks

- **`client` cut in `project`** is the critical path and shared with ADR 0002; remote editing
  cannot ship before it.
- **Server builds per target**: NewVim must build and ship `remote_server` for every host
  OS/arch it supports; mismatched builds fail with no negotiation (exact-version file names).
- **Check-mode UX** depends on the `ssh.rs` stderr patch; without it check-mode peers fail
  after 17 s with no visible reason.
- **Upstream merges**: the `ssh.rs` patch and `remote_server` cuts touch busy upstream files;
  keep them small and listed in `scripts/vendor_zed.py`.
- **Windows hosts**: Tailscale SSH server does not run on Windows peers today; `remote_peers()`
  will simply not list them (no `sshHostKeys`), but users may ask why.
- **Helper first run** needs `newvim-tsnet up` and a browser login before any peer appears.
