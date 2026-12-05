use super::*;

const RUNNING: &str = include_str!("fixtures/status_running.json");

/// Returns one canned result for any command and records what was run.
struct Canned {
    result: fn() -> io::Result<Output>,
    calls: std::cell::RefCell<Vec<String>>,
}

impl Canned {
    fn new(result: fn() -> io::Result<Output>) -> Self {
        Self {
            result,
            calls: Default::default(),
        }
    }
}

impl Runner for Canned {
    fn run(&self, program: &Path, args: &[&str]) -> io::Result<Output> {
        let call = format!("{} {}", program.display(), args.join(" "));
        self.calls.borrow_mut().push(call);
        (self.result)()
    }
}

fn ok(stdout: &str) -> io::Result<Output> {
    Ok(Output {
        success: true,
        stdout: stdout.as_bytes().to_vec(),
        stderr: Vec::new(),
    })
}

fn names(peers: impl IntoIterator<Item = Peer>) -> Vec<String> {
    peers.into_iter().map(|peer| peer.host_name).collect()
}

#[test]
fn parses_running_status() {
    let status = parse_status(RUNNING.as_bytes()).unwrap();
    assert_eq!(status.backend_state, "Running");
    assert_eq!(status.magic_dns_suffix, "example-tailnet.ts.net");

    let this_node = status.this_node.as_ref().unwrap();
    assert_eq!(this_node.host_name, "My-Laptop");
    assert_eq!(this_node.user, "Alex Example");
    assert!(!this_node.runs_ssh());

    let devbox = &status.peers[0];
    assert_eq!(
        devbox,
        &Peer {
            host_name: "devbox".into(),
            dns_name: "devbox.example-tailnet.ts.net.".into(),
            os: "linux".into(),
            online: true,
            tailscale_ips: vec!["100.100.1.2".into(), "fd7a:115c:a1e0::2".into()],
            user_id: 501,
            user: "Alex Example".into(),
            ssh_host_keys: vec![
                "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEXAMPLEEXAMPLEEXAMPLEEXAMPLEEXAMPLEEXAMPLE"
                    .into()
            ],
        }
    );
    let devbox = &status.peers[0];
    assert!(devbox.runs_ssh());
    assert_eq!(
        devbox.known_hosts("devbox.example-tailnet.ts.net"),
        "devbox.example-tailnet.ts.net ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEXAMPLEEXAMPLEEXAMPLEEXAMPLEEXAMPLEEXAMPLE\n"
    );
}

#[test]
fn peers_sorted_online_first_then_name() {
    let status = parse_status(RUNNING.as_bytes()).unwrap();
    assert_eq!(
        names(status.peers),
        ["devbox", "Phone", "Workstation", "build-server"]
    );
}

#[test]
fn remote_peers_are_online_with_ssh() {
    let status = parse_status(RUNNING.as_bytes()).unwrap();
    assert_eq!(
        names(status.remote_peers().cloned()),
        ["devbox", "Workstation"]
    );
}

#[test]
fn ssh_host_prefers_magic_dns_then_ip() {
    let status = parse_status(RUNNING.as_bytes()).unwrap();
    let hosts: Vec<_> = status.remote_peers().map(Peer::ssh_host).collect();
    assert_eq!(
        hosts,
        [Some("devbox.example-tailnet.ts.net"), Some("100.100.1.5")]
    );
    assert_eq!(Peer::default().ssh_host(), None);
    let v6_first = Peer {
        tailscale_ips: vec!["fd7a:115c:a1e0::2".into(), "100.100.1.2".into()],
        ..Peer::default()
    };
    assert_eq!(v6_first.ssh_host(), Some("100.100.1.2"));
}

#[test]
fn unknown_user_leaves_name_empty() {
    let status = parse_status(RUNNING.as_bytes()).unwrap();
    let workstation = status
        .peers
        .iter()
        .find(|peer| peer.host_name == "Workstation")
        .unwrap();
    assert_eq!(workstation.user, "");
}

#[test]
fn tolerates_nulls_and_missing_fields() {
    let json = r#"{"BackendState":"Running","Self":null,"Peer":null,"User":null,
        "MagicDNSSuffix":null,"Extra":{"x":1}}"#;
    let status = parse_status(json.as_bytes()).unwrap();
    assert_eq!(status.this_node, None);
    assert!(status.peers.is_empty());

    let json = r#"{"BackendState":"Running","Peer":{"k":{"HostName":"bare","TailscaleIPs":null,"sshHostKeys":null}}}"#;
    let peer = &parse_status(json.as_bytes()).unwrap().peers[0];
    assert_eq!(peer.host_name, "bare");
    assert!(!peer.online && !peer.runs_ssh() && peer.tailscale_ips.is_empty());
}

#[test]
fn needs_login_carries_auth_url() {
    let json = r#"{"BackendState":"NeedsLogin","AuthURL":"https://login.tailscale.com/a/abc123","Self":null}"#;
    assert_eq!(
        parse_status(json.as_bytes()),
        Err(Error::NeedsLogin {
            auth_url: Some("https://login.tailscale.com/a/abc123".into())
        })
    );
    let json = r#"{"BackendState":"NeedsLogin","AuthURL":""}"#;
    assert_eq!(
        parse_status(json.as_bytes()),
        Err(Error::NeedsLogin { auth_url: None })
    );
}

#[test]
fn stopped_backend_is_stopped() {
    let json = r#"{"BackendState":"Stopped"}"#;
    assert!(matches!(
        parse_status(json.as_bytes()),
        Err(Error::Stopped(_))
    ));
}

#[test]
fn garbage_is_bad_output() {
    assert!(matches!(
        parse_status(b"not json"),
        Err(Error::BadOutput(_))
    ));
    assert!(matches!(parse_status(b"{}"), Err(Error::BadOutput(_))));
}

#[test]
fn status_runs_cli_with_json_flag() {
    let runner = Canned::new(|| ok(RUNNING));
    let status = status(Path::new("/x/tailscale"), &runner).unwrap();
    assert_eq!(status.peers.len(), 4);
    assert_eq!(*runner.calls.borrow(), ["/x/tailscale status --json"]);
}

#[test]
fn status_maps_process_failures() {
    let missing = Canned::new(|| Err(io::ErrorKind::NotFound.into()));
    assert_eq!(
        status(Path::new("tailscale"), &missing),
        Err(Error::NotInstalled)
    );

    let daemon_down = Canned::new(|| {
        Ok(Output {
            success: false,
            stdout: Vec::new(),
            stderr: b"failed to connect to local Tailscale daemon; not running?\n".to_vec(),
        })
    });
    assert_eq!(
        status(Path::new("tailscale"), &daemon_down),
        Err(Error::Stopped(
            "failed to connect to local Tailscale daemon; not running?".into()
        ))
    );

    let garbage = Canned::new(|| ok("Tailscale 1.0 says hello"));
    assert!(matches!(
        status(Path::new("tailscale"), &garbage),
        Err(Error::BadOutput(_))
    ));
}

#[test]
fn candidate_paths_per_os() {
    let path = std::env::join_paths(["/bin", "/usr/bin"]).unwrap();
    let env = |key: &str| match key {
        "PATH" => Some(path.clone()),
        "ProgramFiles" => Some(OsString::from(r"C:\Program Files")),
        _ => None,
    };

    let mac = candidates("macos", env);
    assert_eq!(
        mac[0],
        Path::new("/Applications/Tailscale.app/Contents/MacOS/Tailscale")
    );
    assert!(mac.contains(&PathBuf::from("/opt/homebrew/bin/tailscale")));
    assert_eq!(mac.last().unwrap(), Path::new("/usr/bin/tailscale"));

    assert_eq!(
        candidates("linux", env),
        [
            PathBuf::from("/bin/tailscale"),
            PathBuf::from("/usr/bin/tailscale")
        ]
    );

    let windows = candidates("windows", env);
    assert_eq!(
        windows[0],
        PathBuf::from(r"C:\Program Files").join(r"Tailscale\tailscale.exe")
    );
    assert_eq!(windows.last().unwrap(), Path::new("/usr/bin/tailscale.exe"));

    assert!(candidates("linux", |_| None).is_empty());
}

#[test]
fn installed_cli_wins_and_helper_is_the_fallback() {
    // Any file that exists stands in for a CLI; nothing is run.
    let exists = std::env::current_exe().unwrap();
    let missing = PathBuf::from("/nonexistent/tailscale");
    let helper = exists.with_file_name("newvim-tsnet");

    let both = pick(vec![missing.clone(), exists.clone()], Some(&exists)).unwrap();
    assert_eq!(both.kind, CliKind::Installed);
    assert_eq!(both.path, exists);

    let fallback = pick(vec![missing.clone()], Some(&exists)).unwrap();
    assert_eq!(fallback.kind, CliKind::Helper);
    assert_eq!(fallback.path, exists);

    assert!(pick(vec![missing.clone()], Some(&helper)).is_none());
    assert!(pick(vec![missing], None).is_none());
}
