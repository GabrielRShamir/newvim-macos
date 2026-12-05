//! Find the local Tailscale CLI and read the tailnet's peers from it.
//!
//! This crate has no network code: it runs `<cli> status --json`, where `<cli>` is the
//! installed `tailscale` binary or the opt-in `newvim-tsnet` helper (same output shape), and
//! parses the result. Calls block; the UI runs them on a background task.

use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// A Tailscale CLI that answers `status --json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cli {
    pub path: PathBuf,
    pub kind: CliKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliKind {
    /// The system's Tailscale; plain `ssh <peer>` reaches the tailnet.
    Installed,
    /// The `newvim-tsnet` helper; SSH must go through `newvim-tsnet proxy %h %p`.
    Helper,
}

/// Why a status could not be read. Each variant needs a different message in the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No Tailscale CLI and no helper binary was found.
    NotInstalled,
    /// Tailscale is installed but its service is not running or is switched off.
    Stopped(String),
    /// The node must be logged in; `auth_url` is the login page when Tailscale gave one.
    NeedsLogin { auth_url: Option<String> },
    /// The CLI's output was not the JSON we expect.
    BadOutput(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::NotInstalled => write!(f, "Tailscale is not installed"),
            Error::Stopped(message) => write!(f, "Tailscale is not running: {message}"),
            Error::NeedsLogin {
                auth_url: Some(url),
            } => write!(f, "Log in to Tailscale: {url}"),
            Error::NeedsLogin { auth_url: None } => write!(f, "Tailscale needs you to log in"),
            Error::BadOutput(message) => write!(f, "unexpected Tailscale output: {message}"),
        }
    }
}

impl std::error::Error for Error {}

/// What one run of a program produced.
#[derive(Clone, Debug, Default)]
pub struct Output {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs programs. Tests substitute canned output.
pub trait Runner {
    fn run(&self, program: &Path, args: &[&str]) -> io::Result<Output>;
}

/// Runs programs with `std::process`, blocking the calling thread.
pub struct SystemRunner;

impl Runner for SystemRunner {
    #[allow(clippy::disallowed_methods)] // Blocking is the contract: callers use a background task.
    fn run(&self, program: &Path, args: &[&str]) -> io::Result<Output> {
        newvim_ledger::record_process_start(program);
        let output = std::process::Command::new(program).args(args).output()?;
        Ok(Output {
            success: output.status.success(),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }
}

/// The tailnet as this node sees it. Peers are sorted online first, then by host name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// Tailscale's backend state as reported, e.g. `"Running"` or `"Starting"`.
    pub backend_state: String,
    /// The MagicDNS suffix, e.g. `example-tailnet.ts.net`.
    pub magic_dns_suffix: String,
    /// This machine; `None` before the node has ever logged in.
    pub this_node: Option<Peer>,
    pub peers: Vec<Peer>,
}

/// One node on the tailnet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Peer {
    #[serde(rename = "HostName", deserialize_with = "or_default")]
    pub host_name: String,
    /// MagicDNS name with its trailing dot, e.g. `devbox.example-tailnet.ts.net.`.
    #[serde(rename = "DNSName", deserialize_with = "or_default")]
    pub dns_name: String,
    #[serde(rename = "OS", deserialize_with = "or_default")]
    pub os: String,
    #[serde(rename = "Online", deserialize_with = "or_default")]
    pub online: bool,
    #[serde(rename = "TailscaleIPs", deserialize_with = "or_default")]
    pub tailscale_ips: Vec<String>,
    #[serde(rename = "UserID", deserialize_with = "or_default")]
    pub user_id: u64,
    /// The owner's display name, empty when the status had no entry for `user_id`.
    #[serde(skip)]
    pub user: String,
    /// The peer's SSH host keys as `known_hosts` key fields (`ssh-ed25519 AAAA...`).
    /// Non-empty exactly when the peer runs Tailscale SSH.
    #[serde(rename = "sshHostKeys", deserialize_with = "or_default")]
    pub ssh_host_keys: Vec<String>,
}

impl Peer {
    /// Online and running Tailscale SSH, so a remote project can be opened on it.
    pub fn can_open_remotely(&self) -> bool {
        self.online && self.runs_ssh()
    }

    /// Whether the peer runs Tailscale SSH.
    pub fn runs_ssh(&self) -> bool {
        !self.ssh_host_keys.is_empty()
    }

    /// `known_hosts` lines pinning this peer's host keys for `host`, so the first
    /// connection needs no "are you sure?" prompt and a changed key is refused.
    pub fn known_hosts(&self, host: &str) -> String {
        self.ssh_host_keys
            .iter()
            .map(|key| format!("{host} {key}\n"))
            .collect()
    }

    /// The host to give `ssh`: the MagicDNS name, else the first Tailscale IPv4 address.
    /// An IPv6 address has colons, which the `user@host:folder` line cannot carry.
    pub fn ssh_host(&self) -> Option<&str> {
        let dns = self.dns_name.trim_end_matches('.');
        if dns.is_empty() {
            self.tailscale_ips
                .iter()
                .map(String::as_str)
                .find(|ip| !ip.contains(':'))
        } else {
            Some(dns)
        }
    }
}

impl Status {
    /// Peers that [`Peer::can_open_remotely`], in display order.
    pub fn remote_peers(&self) -> impl Iterator<Item = &Peer> {
        self.peers.iter().filter(|peer| peer.can_open_remotely())
    }
}

/// Finds the Tailscale CLI for this OS, falling back to the helper binary at `helper`.
pub fn find_cli(helper: Option<&Path>) -> Option<Cli> {
    pick(
        candidates(std::env::consts::OS, |key| std::env::var_os(key)),
        helper,
    )
}

/// The first of `installed` that exists, else `helper` if it exists.
fn pick(installed: Vec<PathBuf>, helper: Option<&Path>) -> Option<Cli> {
    let installed = installed
        .into_iter()
        .find(|path| path.is_file())
        .map(|path| Cli {
            path,
            kind: CliKind::Installed,
        });
    installed.or_else(|| {
        helper.filter(|path| path.is_file()).map(|path| Cli {
            path: path.to_path_buf(),
            kind: CliKind::Helper,
        })
    })
}

/// Where the Tailscale CLI may live on `os`, in the order to try them.
fn candidates(os: &str, env: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let name = match os {
        "macos" => {
            paths.push("/Applications/Tailscale.app/Contents/MacOS/Tailscale".into());
            paths.push("/opt/homebrew/bin/tailscale".into());
            paths.push("/usr/local/bin/tailscale".into());
            "tailscale"
        }
        "windows" => {
            if let Some(program_files) = env("ProgramFiles") {
                paths.push(PathBuf::from(program_files).join(r"Tailscale\tailscale.exe"));
            }
            "tailscale.exe"
        }
        _ => "tailscale",
    };
    if let Some(path_var) = env("PATH") {
        paths.extend(std::env::split_paths(&path_var).map(|dir| dir.join(name)));
    }
    paths
}

/// Runs `<cli> status --json` and parses it. Only a running (or starting) node is `Ok`.
pub fn status(cli: &Path, runner: &dyn Runner) -> Result<Status, Error> {
    let output = match runner.run(cli, &["status", "--json"]) {
        Ok(output) => output,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(Error::NotInstalled),
        Err(error) => return Err(Error::Stopped(error.to_string())),
    };
    match parse_status(&output.stdout) {
        // A dead daemon makes the CLI exit non-zero with only a message on stderr.
        Err(Error::BadOutput(_)) if !output.success => Err(Error::Stopped(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        )),
        result => result,
    }
}

/// Parses `tailscale status --json` output (`ipnstate.Status`). Unknown fields are ignored.
pub fn parse_status(json: &[u8]) -> Result<Status, Error> {
    let raw: RawStatus =
        serde_json::from_slice(json).map_err(|error| Error::BadOutput(error.to_string()))?;
    match raw.backend_state.as_str() {
        "" => return Err(Error::BadOutput("no BackendState".into())),
        "NeedsLogin" | "NeedsMachineAuth" => {
            return Err(Error::NeedsLogin {
                auth_url: raw.auth_url.filter(|url| !url.is_empty()),
            });
        }
        "Stopped" => return Err(Error::Stopped("Tailscale is switched off".into())),
        _ => {}
    }
    let with_user = |mut peer: Peer| {
        if let Some(user) = raw.user.get(&peer.user_id.to_string()) {
            peer.user = user.display_name.clone();
        }
        peer
    };
    let mut peers: Vec<Peer> = raw.peer.into_values().map(with_user).collect();
    peers.sort_by_cached_key(|peer| (!peer.online, peer.host_name.to_lowercase()));
    Ok(Status {
        backend_state: raw.backend_state,
        magic_dns_suffix: raw.magic_dns_suffix,
        this_node: raw.this_node.map(with_user),
        peers,
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawStatus {
    #[serde(rename = "BackendState", deserialize_with = "or_default")]
    backend_state: String,
    #[serde(rename = "AuthURL")]
    auth_url: Option<String>,
    #[serde(rename = "MagicDNSSuffix", deserialize_with = "or_default")]
    magic_dns_suffix: String,
    #[serde(rename = "Self")]
    this_node: Option<Peer>,
    #[serde(rename = "Peer", deserialize_with = "or_default")]
    peer: HashMap<String, Peer>,
    #[serde(rename = "User", deserialize_with = "or_default")]
    user: HashMap<String, RawUser>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawUser {
    #[serde(rename = "DisplayName", deserialize_with = "or_default")]
    display_name: String,
}

/// Go encodes empty slices and maps as `null`; treat that like a missing field.
fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}
