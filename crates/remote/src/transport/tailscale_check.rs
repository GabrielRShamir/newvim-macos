use std::{path::Path, sync::Arc, time::Duration};

use anyhow::{Result, anyhow};
use futures::{
    AsyncReadExt as _, FutureExt as _, SinkExt as _, StreamExt as _,
    channel::{mpsc, oneshot},
    select, select_biased,
};
use gpui::{AsyncApp, BackgroundExecutor, Task};
use util::command::Child;

use crate::RemoteClientDelegate;

/// Bounded wait allowed for a user to finish browser approval in Tailscale SSH check mode.
pub(crate) const CHECK_MODE_APPROVAL_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Idle delay before inspecting an unterminated stderr line for a browser approval URL.
const APPROVAL_IDLE_FLUSH_DELAY: Duration = Duration::from_millis(150);

/// Maximum time to wait for remaining stderr bytes after the SSH process exits.
const STDERR_DRAIN_AFTER_EXIT_TIMEOUT: Duration = Duration::from_secs(2);

/// Maximum time to confirm process exit when Unix stdout closes without `ControlPath`.
const EXIT_CONFIRMATION_TIMEOUT: Duration = Duration::from_millis(500);

/// Cap on captured stderr kept for error reporting (retains the tail so final errors survive).
const MAX_CAPTURED_STDERR_BYTES: usize = 256 * 1024;

/// Cap on a single unterminated stderr line while scanning for approval URLs.
const MAX_PENDING_STDERR_LINE_BYTES: usize = 16 * 1024;

/// Maximum accepted length for a Tailscale approval URL.
const MAX_APPROVAL_URL_BYTES: usize = 2048;

/// Bounded stderr chunk queue capacity during connection establishment.
const STDERR_CHANNEL_CAPACITY: usize = 64;

const TAILSCALE_LOGIN_PREFIX: &str = "https://login.tailscale.com/";
const APPROVAL_STATUS_PREFIX: &str = "Approve connection in browser: ";

/// Extracts the Tailscale approval URL from a status string emitted by this module.
pub fn tailscale_approval_url(status: &str) -> Option<&str> {
    let rest = status.strip_prefix(APPROVAL_STATUS_PREFIX)?.trim_start();
    if !starts_with_ascii_ignore_case(rest, TAILSCALE_LOGIN_PREFIX) {
        return None;
    }
    let end = rest
        .find(is_url_terminator)
        .unwrap_or(rest.len())
        .min(MAX_APPROVAL_URL_BYTES);
    let url = rest[..end].trim_end_matches(is_trailing_punctuation);
    (url.len() > TAILSCALE_LOGIN_PREFIX.len()).then_some(url)
}

fn format_approval_status(url: &str) -> String {
    format!("{APPROVAL_STATUS_PREFIX}{url}")
}

fn starts_with_ascii_ignore_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn is_url_terminator(ch: char) -> bool {
    !ch.is_ascii_graphic() || matches!(ch, '"' | '\'' | '<' | '>' | '`' | '\\')
}

fn is_trailing_punctuation(ch: char) -> bool {
    matches!(ch, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}')
}

/// Extracts a `https://login.tailscale.com/<path>` approval URL from a stderr line.
///
/// Only the official Tailscale login host with a non-empty path is accepted so that
/// unrelated banners or spoofed authorities cannot extend timeouts or plant links.
fn extract_tailscale_approval_url(line: &str) -> Option<String> {
    let bytes = line.as_bytes();
    let prefix_len = TAILSCALE_LOGIN_PREFIX.len();
    if bytes.len() <= prefix_len {
        return None;
    }

    for start in 0..=bytes.len() - prefix_len {
        if !line.is_char_boundary(start) {
            continue;
        }
        let rest = &line[start..];
        if !starts_with_ascii_ignore_case(rest, TAILSCALE_LOGIN_PREFIX) {
            continue;
        }
        let end = rest.find(is_url_terminator).unwrap_or(rest.len());
        let candidate = rest[..end].trim_end_matches(is_trailing_punctuation);
        if candidate.len() <= prefix_len || candidate.len() > MAX_APPROVAL_URL_BYTES {
            continue;
        }
        let path = &candidate[prefix_len..];
        if path.is_empty() {
            continue;
        }
        return Some(format!("{TAILSCALE_LOGIN_PREFIX}{path}"));
    }

    None
}

/// Incrementally scans SSH stderr bytes for Tailscale SSH check-mode approval URLs.
///
/// Handles `\n`, `\r\n`, and `\r`-only line delimiters, arbitrary chunk splits
/// (including mid-URL and mid-UTF-8 sequences), and unterminated trailing lines via
/// [`Self::peek_pending`].
#[derive(Default)]
struct CheckModeStderrParser {
    pending_line: Vec<u8>,
    pending_overflowed: bool,
    last_approval_url: Option<String>,
}

impl CheckModeStderrParser {
    fn push_bytes(&mut self, bytes: &[u8]) -> Option<String> {
        let mut latest_url = None;
        for &byte in bytes {
            if byte == b'\n' || byte == b'\r' {
                if !self.pending_overflowed && !self.pending_line.is_empty() {
                    let mut line_bytes = std::mem::take(&mut self.pending_line);
                    let line = String::from_utf8_lossy(&line_bytes);
                    if let Some(url) = self.record_url(&line) {
                        latest_url = Some(url);
                    }
                    line_bytes.clear();
                    self.pending_line = line_bytes;
                } else {
                    self.pending_line.clear();
                }
                self.pending_overflowed = false;
            } else if !self.pending_overflowed {
                if self.pending_line.len() < MAX_PENDING_STDERR_LINE_BYTES {
                    self.pending_line.push(byte);
                } else {
                    self.pending_overflowed = true;
                }
            }
        }
        latest_url
    }

    /// Inspects an unterminated pending line without discarding it, so an approval URL
    /// without a trailing newline still surfaces after a short idle pause and updates
    /// cleanly if subsequent bytes extend the line.
    fn peek_pending(&mut self) -> Option<String> {
        if self.pending_overflowed || self.pending_line.is_empty() {
            return None;
        }
        let line = String::from_utf8_lossy(&self.pending_line).into_owned();
        self.record_url(&line)
    }

    fn has_pending(&self) -> bool {
        !self.pending_overflowed && !self.pending_line.is_empty()
    }

    fn record_url(&mut self, line: &str) -> Option<String> {
        let url = extract_tailscale_approval_url(line)?;
        if self.last_approval_url.as_deref() == Some(url.as_str()) {
            return None;
        }
        self.last_approval_url = Some(url.clone());
        Some(url)
    }
}

fn append_tail(target: &mut Vec<u8>, bytes: &[u8], limit: usize) {
    if bytes.len() >= limit {
        target.clear();
        target.extend_from_slice(&bytes[bytes.len() - limit..]);
        return;
    }
    let overflow = (target.len() + bytes.len()).saturating_sub(limit);
    if overflow > 0 {
        target.drain(..overflow);
    }
    target.extend_from_slice(bytes);
}

fn spawn_stderr_reader(
    mut stderr: impl futures::AsyncRead + Unpin + Send + 'static,
    executor: &BackgroundExecutor,
) -> (mpsc::Receiver<Vec<u8>>, Task<()>) {
    let (mut tx, rx) = mpsc::channel(STDERR_CHANNEL_CAPACITY);
    let task = executor.spawn(async move {
        let mut forward = true;
        let mut buffer = [0u8; 4096];
        loop {
            match stderr.read(&mut buffer).await {
                Ok(0) => break,
                Ok(n) => {
                    let chunk = &buffer[..n];
                    if forward {
                        if tx.send(chunk.to_vec()).await.is_err() {
                            // Receiver dropped after connection succeeded; keep draining
                            // silently so OpenSSH never receives SIGPIPE or stalls.
                            forward = false;
                            log::debug!(
                                "ssh master stderr: {}",
                                String::from_utf8_lossy(chunk).trim_end()
                            );
                        }
                    } else {
                        log::debug!(
                            "ssh master stderr: {}",
                            String::from_utf8_lossy(chunk).trim_end()
                        );
                    }
                }
                Err(error) => {
                    log::debug!("error reading ssh master stderr: {error}");
                    break;
                }
            }
        }
    });
    (rx, task)
}

async fn drain_stderr(
    stderr_rx: &mut Option<mpsc::Receiver<Vec<u8>>>,
    captured_stderr: &mut Vec<u8>,
    executor: &BackgroundExecutor,
) {
    let Some(rx) = stderr_rx.as_mut() else {
        return;
    };
    let mut drain_timeout = executor.timer(STDERR_DRAIN_AFTER_EXIT_TIMEOUT).fuse();
    loop {
        select_biased! {
            chunk = rx.next().fuse() => match chunk {
                Some(bytes) => append_tail(captured_stderr, &bytes, MAX_CAPTURED_STDERR_BYTES),
                None => {
                    *stderr_rx = None;
                    break;
                }
            },
            _ = drain_timeout => {
                break;
            }
        }
    }
}

/// Waits for the SSH master process to establish a connection while streaming `stderr`.
///
/// When `allow_check_mode` is true (Tailscale SSH peers), any `https://login.tailscale.com/`
/// approval URL emitted on `stderr` is surfaced immediately through `delegate.set_status`
/// and extends the initial connection timeout to `approval_timeout`. Ordinary SSH timeouts,
/// askpass prompts, cancellation, process cleanup, and full stderr failure reporting are
/// preserved. Returns the background stderr drain task to keep attached to the master
/// process for the life of the connection.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn wait_for_master_connection(
    child: &mut Child,
    wait_connected: impl std::future::Future<Output = Result<()>> + Send + 'static,
    askpass: &mut askpass::AskPassSession,
    askpass_opened_rx: oneshot::Receiver<()>,
    control_socket: Option<&Path>,
    allow_check_mode: bool,
    initial_timeout: Duration,
    approval_timeout: Duration,
    delegate: &Arc<dyn RemoteClientDelegate>,
    cx: &mut AsyncApp,
) -> Result<Option<Task<()>>> {
    use askpass::AskPassResult;

    enum LoopOutcome {
        Connected,
        StdoutError(anyhow::Error),
        Exited,
        CancelledByUser,
        TimedOut,
    }

    let executor = cx.background_executor().clone();
    let (mut stderr_rx, stderr_task) = match child.stderr.take() {
        Some(stderr) => {
            let (rx, task) = spawn_stderr_reader(stderr, &executor);
            (Some(rx), Some(task))
        }
        None => (None, None),
    };

    let mut parser = CheckModeStderrParser::default();
    let mut captured_stderr = Vec::new();
    let mut askpass_paused_timeout = false;
    let mut approval_url_shown = false;

    let outcome = {
        let mut wait_connected = std::pin::pin!(wait_connected.fuse());
        let mut process_status = std::pin::pin!(child.status().fuse());
        let mut askpass_run = std::pin::pin!(askpass.run(None).fuse());
        let mut askpass_opened = askpass_opened_rx.fuse();
        let mut timeout_timer = Some(executor.timer(initial_timeout).fuse());
        let mut idle_flush_timer = None;

        loop {
            // Unbiased `select!` ensures a noisy stderr stream cannot starve cancellation,
            // exit detection, connection completion, or timeouts.
            select! {
                chunk = async {
                    match stderr_rx.as_mut() {
                        Some(rx) => rx.next().await,
                        None => std::future::pending().await,
                    }
                }.fuse() => {
                    match chunk {
                        Some(bytes) => {
                            append_tail(&mut captured_stderr, &bytes, MAX_CAPTURED_STDERR_BYTES);
                            if allow_check_mode {
                                if let Some(url) = parser.push_bytes(&bytes) {
                                    approval_url_shown = true;
                                    delegate.set_status(Some(&format_approval_status(&url)), cx);
                                    if !askpass_paused_timeout {
                                        timeout_timer =
                                            Some(executor.timer(approval_timeout).fuse());
                                    }
                                }
                                idle_flush_timer = parser
                                    .has_pending()
                                    .then(|| executor.timer(APPROVAL_IDLE_FLUSH_DELAY).fuse());
                            }
                        }
                        None => {
                            stderr_rx = None;
                            idle_flush_timer = None;
                        }
                    }
                }
                _ = async {
                    match idle_flush_timer.as_mut() {
                        Some(timer) => timer.await,
                        None => std::future::pending().await,
                    }
                }.fuse() => {
                    idle_flush_timer = None;
                    if allow_check_mode && let Some(url) = parser.peek_pending() {
                        approval_url_shown = true;
                        delegate.set_status(Some(&format_approval_status(&url)), cx);
                        if !askpass_paused_timeout {
                            timeout_timer = Some(executor.timer(approval_timeout).fuse());
                        }
                    }
                }
                opened = askpass_opened => {
                    if opened.is_ok() {
                        askpass_paused_timeout = true;
                        timeout_timer = None;
                        if approval_url_shown {
                            approval_url_shown = false;
                            delegate.set_status(Some("Connecting"), cx);
                        }
                    }
                }
                result = askpass_run => {
                    match result {
                        AskPassResult::CancelledByUser => break LoopOutcome::CancelledByUser,
                        AskPassResult::Timedout => break LoopOutcome::TimedOut,
                    }
                }
                _ = process_status => {
                    break LoopOutcome::Exited;
                }
                connect_res = wait_connected => {
                    match connect_res {
                        Ok(()) => break LoopOutcome::Connected,
                        Err(error) => break LoopOutcome::StdoutError(error),
                    }
                }
                _ = async {
                    match timeout_timer.as_mut() {
                        Some(timer) => timer.await,
                        None => std::future::pending().await,
                    }
                }.fuse() => {
                    break LoopOutcome::TimedOut;
                }
            }
        }
    };

    match outcome {
        LoopOutcome::CancelledByUser => {
            child.kill().ok();
            Err(anyhow!("SSH connection canceled").context("Failed to connect to host"))
        }
        LoopOutcome::TimedOut => {
            child.kill().ok();
            Err(anyhow!("connecting to host timed out").context("Failed to connect to host"))
        }
        LoopOutcome::Exited => {
            drain_stderr(&mut stderr_rx, &mut captured_stderr, &executor).await;
            anyhow::bail!(
                "failed to connect: {}",
                String::from_utf8_lossy(&captured_stderr).trim()
            );
        }
        LoopOutcome::StdoutError(error) => {
            if child.try_status()?.is_none() {
                let mut exit_timeout = executor.timer(STDERR_DRAIN_AFTER_EXIT_TIMEOUT).fuse();
                let timed_out = {
                    let mut status = std::pin::pin!(child.status().fuse());
                    select_biased! {
                        _ = status => false,
                        _ = exit_timeout => true,
                    }
                };
                if timed_out {
                    child.kill().ok();
                }
            }
            drain_stderr(&mut stderr_rx, &mut captured_stderr, &executor).await;
            let stderr_text = String::from_utf8_lossy(&captured_stderr);
            let trimmed = stderr_text.trim();
            if trimmed.is_empty() {
                anyhow::bail!("failed to connect: {error}");
            }
            anyhow::bail!("failed to connect: {trimmed}");
        }
        LoopOutcome::Connected => {
            let mut exited = child.try_status()?.is_some();
            if !exited && control_socket.is_some_and(|path| !path.exists()) {
                // On Unix, a failing `ssh` closes stdout slightly before `waitpid` sees
                // the exited process, whereas a connected ControlMaster creates its
                // control socket before closing stdout. Wait briefly to confirm exit
                // without killing a process that may have used a custom ControlPath.
                let mut confirm_timeout = executor.timer(EXIT_CONFIRMATION_TIMEOUT).fuse();
                exited = {
                    let mut status = std::pin::pin!(child.status().fuse());
                    select_biased! {
                        _ = status => true,
                        _ = confirm_timeout => false,
                    }
                };
            }
            if exited {
                drain_stderr(&mut stderr_rx, &mut captured_stderr, &executor).await;
                anyhow::bail!(
                    "failed to connect: {}",
                    String::from_utf8_lossy(&captured_stderr).trim()
                );
            }
            if approval_url_shown {
                delegate.set_status(Some("Connecting"), cx);
            }
            drop(stderr_rx);
            Ok(stderr_task)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn parser_handles_splits_delimiters_and_strict_host_matching() {
        // Split across arbitrary byte boundaries (mid-UTF-8, mid-URL, mid-CRLF).
        let mut parser = CheckModeStderrParser::default();
        assert_eq!(
            parser.push_bytes(b"# Tailscale SSH requires an additional check (\xE2\x80"),
            None
        );
        assert_eq!(
            parser.push_bytes(b"\x94browser).\r\n# To authenticate, visit: https://login."),
            None
        );
        assert_eq!(
            parser.push_bytes(b"tailscale.com/a/split123\r"),
            Some("https://login.tailscale.com/a/split123".to_string())
        );
        assert_eq!(parser.push_bytes(b"\n"), None);

        // Duplicate suppressed; refreshed URL surfaced; OpenSSH fmprintf `\033[0m` stripped.
        assert_eq!(
            parser
                .push_bytes(b"# To authenticate, visit: https://login.tailscale.com/a/split123\n"),
            None
        );
        assert_eq!(
            parser.push_bytes(
                b"# To authenticate, visit: HTTPS://LOGIN.TAILSCALE.COM/a/Refreshed456.\\033[0m\n"
            ),
            Some("https://login.tailscale.com/a/Refreshed456".to_string())
        );

        // Unterminated line surfaces via `peek_pending` and updates if more bytes arrive.
        let mut pending_parser = CheckModeStderrParser::default();
        assert_eq!(
            pending_parser
                .push_bytes(b"# To authenticate, visit: https://login.tailscale.com/a/abc"),
            None
        );
        assert!(pending_parser.has_pending());
        assert_eq!(
            pending_parser.peek_pending(),
            Some("https://login.tailscale.com/a/abc".to_string())
        );
        assert_eq!(
            pending_parser.push_bytes(b"def\n"),
            Some("https://login.tailscale.com/a/abcdef".to_string())
        );

        // Spoofed authorities, arbitrary hosts, bare homepage, and non-HTTPS are rejected.
        let mut hostile_parser = CheckModeStderrParser::default();
        assert_eq!(
            hostile_parser.push_bytes(
                b"Welcome (https://ubuntu.com/advantage)\n\
                  # Tailscale SSH requires an additional check.\n\
                  # To authenticate, visit: https://evil.example.com/a/123\n\
                  # To authenticate, visit: https://login.tailscale.com@evil.com/a/123\n\
                  # To authenticate, visit: https://login.tailscale.com\\@evil.com/a/123\n\
                  # To authenticate, visit: https://login.tailscale.com/\n\
                  # To authenticate, visit: http://login.tailscale.com/a/123\n\
                  # To authenticate, visit: javascript:alert(1)\n"
            ),
            None
        );

        // Status helper requires the exact prefix and Tailscale login host.
        assert_eq!(
            tailscale_approval_url(
                "Approve connection in browser: https://login.tailscale.com/a/0123456789abcdef"
            ),
            Some("https://login.tailscale.com/a/0123456789abcdef")
        );
        assert_eq!(
            tailscale_approval_url("Approve connection in browser: https://evil.example.com/a/1"),
            None
        );
        assert_eq!(
            tailscale_approval_url("See https://login.tailscale.com/a/0123456789abcdef"),
            None
        );
        assert_eq!(tailscale_approval_url("Connecting"), None);
    }

    #[test]
    fn append_tail_preserves_final_error_bytes() {
        let mut buf = Vec::new();
        append_tail(&mut buf, b"0123456789", 8);
        assert_eq!(buf, b"23456789");
        append_tail(&mut buf, b"abcdef", 8);
        assert_eq!(buf, b"89abcdef");
    }

    #[cfg(unix)]
    mod unix_flow_tests {
        use super::*;
        use crate::{RemotePlatform, transport::ssh::SSH_CONNECTION_PROMPT_TIMEOUT};
        use parking_lot::Mutex;
        use release_channel::ReleaseChannel;
        use semver::Version;
        use tempfile::TempDir;
        use util::command::Stdio;

        struct TestDelegate {
            statuses: Arc<Mutex<Vec<Option<String>>>>,
            status_tx: mpsc::UnboundedSender<Option<String>>,
            password_tx: mpsc::UnboundedSender<(
                String,
                oneshot::Sender<askpass::EncryptedPassword>,
                oneshot::Receiver<()>,
            )>,
        }

        impl RemoteClientDelegate for TestDelegate {
            fn ask_password(
                &self,
                prompt: String,
                tx: oneshot::Sender<askpass::EncryptedPassword>,
                cancellation: oneshot::Receiver<()>,
                _cx: &mut AsyncApp,
            ) {
                self.password_tx
                    .unbounded_send((prompt, tx, cancellation))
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
                _: RemotePlatform,
                _: ReleaseChannel,
                _: Option<Version>,
                _: &mut AsyncApp,
            ) -> Task<Result<PathBuf>> {
                Task::ready(Err(anyhow!("unused in test")))
            }

            fn set_status(&self, status: Option<&str>, _cx: &mut AsyncApp) {
                let status = status.map(str::to_owned);
                self.statuses.lock().push(status.clone());
                self.status_tx.unbounded_send(status).ok();
            }
        }

        struct TestFixture {
            delegate: Arc<dyn RemoteClientDelegate>,
            statuses: Arc<Mutex<Vec<Option<String>>>>,
            status_rx: mpsc::UnboundedReceiver<Option<String>>,
            password_rx: mpsc::UnboundedReceiver<(
                String,
                oneshot::Sender<askpass::EncryptedPassword>,
                oneshot::Receiver<()>,
            )>,
            askpass: askpass::AskPassSession,
            askpass_opened_rx: oneshot::Receiver<()>,
        }

        impl TestFixture {
            async fn new(cx: &mut gpui::TestAppContext) -> Self {
                cx.background_executor.allow_parking();
                let statuses = Arc::new(Mutex::new(Vec::new()));
                let (status_tx, status_rx) = mpsc::unbounded();
                let (password_tx, password_rx) = mpsc::unbounded();
                let delegate: Arc<dyn RemoteClientDelegate> = Arc::new(TestDelegate {
                    statuses: statuses.clone(),
                    status_tx,
                    password_tx,
                });

                let (askpass_opened_tx, askpass_opened_rx) = oneshot::channel();
                let askpass_opened_tx = Arc::new(Mutex::new(Some(askpass_opened_tx)));
                let mut async_cx = cx.to_async();
                let askpass_delegate =
                    askpass::AskPassDelegate::new_with_cancellation(&mut async_cx, {
                        let delegate = delegate.clone();
                        let askpass_opened_tx = askpass_opened_tx.clone();
                        move |prompt, tx, cancellation, cx| {
                            if let Some(opened_tx) = askpass_opened_tx.lock().take() {
                                opened_tx.send(()).ok();
                            }
                            delegate.ask_password(prompt, tx, cancellation, cx)
                        }
                    });
                let askpass = askpass::AskPassSession::new(
                    async_cx.background_executor().clone(),
                    askpass_delegate,
                )
                .await
                .unwrap();

                Self {
                    delegate,
                    statuses,
                    status_rx,
                    password_rx,
                    askpass,
                    askpass_opened_rx,
                }
            }
        }

        fn spawn_shell(
            script: &str,
        ) -> (
            Child,
            impl std::future::Future<Output = Result<()>> + Send + 'static,
        ) {
            let mut command = util::command::new_command("/bin/sh");
            command
                .arg("-c")
                .arg(script)
                .kill_on_drop(true)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = command.spawn().unwrap();
            let mut stdout = child.stdout.take().unwrap();
            let wait_connected = async move {
                let mut output = Vec::new();
                stdout.read_to_end(&mut output).await?;
                Ok(())
            };
            (child, wait_connected)
        }

        fn wait_for_file(path: &Path, cx: &mut gpui::TestAppContext) {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !path.exists() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for marker file {}",
                    path.display()
                );
                cx.background_executor.run_until_parked();
                std::thread::sleep(Duration::from_millis(5));
            }
            cx.background_executor.run_until_parked();
        }

        fn extract_askpass_socket_path(script_path: &std::ffi::OsStr) -> PathBuf {
            let script = std::fs::read_to_string(Path::new(script_path)).unwrap();
            let marker = "--askpass=";
            let start = script.find(marker).unwrap() + marker.len();
            let raw = script[start..].split_whitespace().next().unwrap_or("");
            PathBuf::from(raw.trim_matches('\''))
        }

        fn connect_askpass_socket_with_retry(
            socket_path: &Path,
        ) -> Result<std::os::unix::net::UnixStream> {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                match std::os::unix::net::UnixStream::connect(socket_path) {
                    Ok(stream) => return Ok(stream),
                    Err(err)
                        if matches!(
                            err.kind(),
                            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                        ) && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(err) => return Err(err.into()),
                }
            }
        }

        #[gpui::test]
        async fn check_mode_streams_split_url_extends_timeout_and_continues(
            cx: &mut gpui::TestAppContext,
        ) {
            let mut fixture = TestFixture::new(cx).await;
            let dir = TempDir::new().unwrap();
            let chunk1_ready = dir.path().join("chunk1_ready");
            let chunk2_gate = dir.path().join("chunk2_gate");
            let approve_gate = dir.path().join("approve_gate");
            let socket_path = dir.path().join("ssh.sock");

            let script = format!(
                concat!(
                    "printf '# Tailscale SSH requires an additional check.\\r\\n",
                    "# To authenticate, visit: https://login.' >&2\n",
                    "touch '{}'\n",
                    "while [ ! -f '{}' ]; do sleep 0.01; done\n",
                    "printf 'tailscale.com/a/checktoken42\\r\\n' >&2\n",
                    "while [ ! -f '{}' ]; do sleep 0.01; done\n",
                    "touch '{}'\n",
                    "exec 1>&-\n",
                    "exec sleep 60\n",
                ),
                chunk1_ready.display(),
                chunk2_gate.display(),
                approve_gate.display(),
                socket_path.display(),
            );
            let (mut child, wait_connected) = spawn_shell(&script);
            let delegate = fixture.delegate.clone();
            let mut askpass = fixture.askpass;
            let askpass_opened_rx = fixture.askpass_opened_rx;

            let connect_task = cx.spawn(async move |mut cx| {
                let result = wait_for_master_connection(
                    &mut child,
                    wait_connected,
                    &mut askpass,
                    askpass_opened_rx,
                    Some(&socket_path),
                    true,
                    SSH_CONNECTION_PROMPT_TIMEOUT,
                    CHECK_MODE_APPROVAL_TIMEOUT,
                    &delegate,
                    &mut cx,
                )
                .await;
                (result, child)
            });

            // Chunk 1 alone (partial URL) must not surface even past the idle debounce.
            wait_for_file(&chunk1_ready, cx);
            cx.background_executor
                .advance_clock(APPROVAL_IDLE_FLUSH_DELAY + Duration::from_millis(50));
            cx.background_executor.run_until_parked();
            assert!(fixture.statuses.lock().is_empty());

            // Chunk 2 completes the URL while SSH is still running.
            std::fs::write(&chunk2_gate, b"ok").unwrap();
            assert_eq!(
                fixture.status_rx.next().await.flatten().as_deref(),
                Some("Approve connection in browser: https://login.tailscale.com/a/checktoken42")
            );

            // Stays alive well beyond 17 s while approval is pending.
            cx.background_executor
                .advance_clock(SSH_CONNECTION_PROMPT_TIMEOUT + Duration::from_secs(30));
            cx.background_executor.run_until_parked();

            // Approving completes the connection and clears the approval status.
            std::fs::write(&approve_gate, b"approved").unwrap();
            let (result, mut child) = connect_task.await;
            let drain_task = result.expect("check-mode connection should succeed after approval");
            assert!(child.try_status().unwrap().is_none());
            assert_eq!(
                fixture.statuses.lock().last().and_then(|s| s.as_deref()),
                Some("Connecting")
            );

            drop(drain_task);
            child.kill().ok();
            let _ = child.status().await;
        }

        #[gpui::test]
        async fn check_mode_unterminated_url_surfaces_and_respects_approval_cap(
            cx: &mut gpui::TestAppContext,
        ) {
            let mut fixture = TestFixture::new(cx).await;
            let dir = TempDir::new().unwrap();
            let ready = dir.path().join("ready");
            let script = format!(
                "printf '# To authenticate, visit: https://login.tailscale.com/a/nonewline' >&2\ntouch '{}'\nexec sleep 60\n",
                ready.display()
            );
            let (mut child, wait_connected) = spawn_shell(&script);
            let delegate = fixture.delegate.clone();
            let mut askpass = fixture.askpass;
            let askpass_opened_rx = fixture.askpass_opened_rx;

            let connect_task = cx.spawn(async move |mut cx| {
                let result = wait_for_master_connection(
                    &mut child,
                    wait_connected,
                    &mut askpass,
                    askpass_opened_rx,
                    None,
                    true,
                    SSH_CONNECTION_PROMPT_TIMEOUT,
                    CHECK_MODE_APPROVAL_TIMEOUT,
                    &delegate,
                    &mut cx,
                )
                .await;
                (result, child)
            });

            wait_for_file(&ready, cx);
            // Idle debounce flushes the unterminated approval line.
            cx.background_executor
                .advance_clock(APPROVAL_IDLE_FLUSH_DELAY + Duration::from_millis(50));
            assert_eq!(
                fixture.status_rx.next().await.flatten().as_deref(),
                Some("Approve connection in browser: https://login.tailscale.com/a/nonewline")
            );

            // Exceeding the bounded approval cap times out and kills SSH.
            cx.background_executor
                .advance_clock(CHECK_MODE_APPROVAL_TIMEOUT + Duration::from_secs(1));
            let (result, mut child) = connect_task.await;
            let error = format!("{:#}", result.unwrap_err());
            assert!(error.contains("connecting to host timed out"), "{error}");
            assert!(!child.status().await.unwrap().success());
        }

        #[gpui::test]
        async fn non_tailscale_host_banner_cannot_pause_17s_timeout(cx: &mut gpui::TestAppContext) {
            let fixture = TestFixture::new(cx).await;
            let dir = TempDir::new().unwrap();
            let ready = dir.path().join("ready");
            let script = format!(
                concat!(
                    "printf '# Tailscale SSH requires an additional check.\\n",
                    "# To authenticate, visit: https://login.tailscale.com/a/spoofed\\n' >&2\n",
                    "touch '{}'\n",
                    "exec sleep 60\n",
                ),
                ready.display()
            );
            let (mut child, wait_connected) = spawn_shell(&script);
            let delegate = fixture.delegate.clone();
            let mut askpass = fixture.askpass;
            let askpass_opened_rx = fixture.askpass_opened_rx;

            let connect_task = cx.spawn(async move |mut cx| {
                let result = wait_for_master_connection(
                    &mut child,
                    wait_connected,
                    &mut askpass,
                    askpass_opened_rx,
                    None,
                    false,
                    SSH_CONNECTION_PROMPT_TIMEOUT,
                    CHECK_MODE_APPROVAL_TIMEOUT,
                    &delegate,
                    &mut cx,
                )
                .await;
                (result, child)
            });

            wait_for_file(&ready, cx);
            cx.background_executor
                .advance_clock(SSH_CONNECTION_PROMPT_TIMEOUT - Duration::from_secs(1));
            cx.background_executor.run_until_parked();
            assert!(fixture.statuses.lock().is_empty());

            cx.background_executor.advance_clock(Duration::from_secs(2));
            let (result, mut child) = connect_task.await;
            let error = format!("{:#}", result.unwrap_err());
            assert!(
                error.contains("Failed to connect to host")
                    && error.contains("connecting to host timed out"),
                "{error}"
            );
            assert!(!child.status().await.unwrap().success());
        }

        #[gpui::test]
        async fn password_prompt_pauses_timeout_and_cancellation_kills_process(
            cx: &mut gpui::TestAppContext,
        ) {
            // 1. Password prompt pauses the 17 s timeout and lets connection succeed.
            let mut fixture = TestFixture::new(cx).await;
            let dir = TempDir::new().unwrap();
            let connect_gate = dir.path().join("connect_gate");
            let control_socket = dir.path().join("ssh.sock");
            let script = format!(
                "while [ ! -f '{}' ]; do sleep 0.01; done\ntouch '{}'\nexec 1>&-\nexec sleep 60\n",
                connect_gate.display(),
                control_socket.display(),
            );
            let socket_path = extract_askpass_socket_path(fixture.askpass.script_path().as_ref());
            let (mut child, wait_connected) = spawn_shell(&script);
            let delegate = fixture.delegate.clone();
            let mut askpass = fixture.askpass;
            let askpass_opened_rx = fixture.askpass_opened_rx;

            let connect_task = cx.spawn(async move |mut cx| {
                let result = wait_for_master_connection(
                    &mut child,
                    wait_connected,
                    &mut askpass,
                    askpass_opened_rx,
                    Some(&control_socket),
                    true,
                    SSH_CONNECTION_PROMPT_TIMEOUT,
                    CHECK_MODE_APPROVAL_TIMEOUT,
                    &delegate,
                    &mut cx,
                )
                .await;
                (result, child)
            });

            cx.background_executor.run_until_parked();
            let (done_tx, done_rx) = oneshot::channel();
            let client = std::thread::spawn(move || {
                let res = (|| -> Result<String> {
                    use std::io::{Read as _, Write as _};
                    let mut stream = connect_askpass_socket_with_retry(&socket_path)?;
                    stream.write_all(b"user@host's password:\0")?;
                    let mut response = String::new();
                    stream.read_to_string(&mut response)?;
                    Ok(response)
                })();
                done_tx.send(res).ok();
            });

            let (prompt, response_tx, _cancel) = fixture.password_rx.next().await.unwrap();
            assert_eq!(prompt, "user@host's password:\0");
            cx.background_executor
                .advance_clock(SSH_CONNECTION_PROMPT_TIMEOUT + Duration::from_secs(30));
            cx.background_executor.run_until_parked();

            response_tx
                .send(askpass::EncryptedPassword::try_from("s3cr3t").unwrap())
                .ok();
            assert_eq!(done_rx.await.unwrap().unwrap(), "s3cr3t");
            client.join().unwrap();

            std::fs::write(&connect_gate, b"ok").unwrap();
            let (result, mut child) = connect_task.await;
            assert!(result.is_ok(), "{result:?}");
            child.kill().ok();
            let _ = child.status().await;

            // 2. Cancelling the password prompt kills the master process.
            let mut fixture = TestFixture::new(cx).await;
            let socket_path = extract_askpass_socket_path(fixture.askpass.script_path().as_ref());
            let (mut child, wait_connected) = spawn_shell("exec sleep 60");
            let delegate = fixture.delegate.clone();
            let mut askpass = fixture.askpass;
            let askpass_opened_rx = fixture.askpass_opened_rx;

            let connect_task = cx.spawn(async move |mut cx| {
                let result = wait_for_master_connection(
                    &mut child,
                    wait_connected,
                    &mut askpass,
                    askpass_opened_rx,
                    None,
                    true,
                    SSH_CONNECTION_PROMPT_TIMEOUT,
                    CHECK_MODE_APPROVAL_TIMEOUT,
                    &delegate,
                    &mut cx,
                )
                .await;
                (result, child)
            });

            cx.background_executor.run_until_parked();
            let client = std::thread::spawn(move || {
                use std::io::{Read as _, Write as _};
                if let Ok(mut stream) = connect_askpass_socket_with_retry(&socket_path) {
                    let _ = stream.write_all(b"Password:\0");
                    let mut buf = Vec::new();
                    let _ = stream.read_to_end(&mut buf);
                }
            });

            let (_prompt, response_tx, _cancel) = fixture.password_rx.next().await.unwrap();
            drop(response_tx);
            let (result, mut child) = connect_task.await;
            let error = format!("{:#}", result.unwrap_err());
            assert!(
                error.contains("Failed to connect to host")
                    && error.contains("SSH connection canceled"),
                "{error}"
            );
            assert!(!child.status().await.unwrap().success());
            client.join().ok();
        }

        #[gpui::test]
        async fn dropping_pending_approval_cleans_up_process_and_exit_preserves_stderr(
            cx: &mut gpui::TestAppContext,
        ) {
            // 1. Dropping a pending check-mode connection kills the child process.
            let mut fixture = TestFixture::new(cx).await;
            let script = concat!(
                "printf '# Tailscale SSH requires an additional check.\\n",
                "# To authenticate, visit: https://login.tailscale.com/a/cancelme\\n' >&2\n",
                "exec sleep 60\n",
            );
            let (mut child, wait_connected) = spawn_shell(script);
            let child_pid = child.id();
            let delegate = fixture.delegate.clone();
            let mut askpass = fixture.askpass;
            let askpass_opened_rx = fixture.askpass_opened_rx;

            let connect_task = cx.spawn(async move |mut cx| {
                let _ = wait_for_master_connection(
                    &mut child,
                    wait_connected,
                    &mut askpass,
                    askpass_opened_rx,
                    None,
                    true,
                    SSH_CONNECTION_PROMPT_TIMEOUT,
                    CHECK_MODE_APPROVAL_TIMEOUT,
                    &delegate,
                    &mut cx,
                )
                .await;
            });

            assert_eq!(
                fixture.status_rx.next().await.flatten().as_deref(),
                Some("Approve connection in browser: https://login.tailscale.com/a/cancelme")
            );
            drop(connect_task);
            cx.background_executor.run_until_parked();

            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            let mut exited = false;
            while std::time::Instant::now() < deadline {
                let check = util::command::new_command("kill")
                    .args(["-0", &child_pid.to_string()])
                    .output()
                    .await
                    .unwrap();
                if !check.status.success() {
                    exited = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(exited, "dropped connection must terminate pid {child_pid}");

            // 2. Rapid exit preserves full stderr failure message across stdout/exit races.
            let dir = TempDir::new().unwrap();
            let missing_socket = dir.path().join("never-created.sock");
            for _ in 0..20 {
                let fixture = TestFixture::new(cx).await;
                let (mut child, wait_connected) =
                    spawn_shell("printf 'Permission denied (publickey).\\n' >&2; exit 255");
                let mut async_cx = cx.to_async();
                let mut askpass = fixture.askpass;
                let error = wait_for_master_connection(
                    &mut child,
                    wait_connected,
                    &mut askpass,
                    fixture.askpass_opened_rx,
                    Some(&missing_socket),
                    true,
                    SSH_CONNECTION_PROMPT_TIMEOUT,
                    CHECK_MODE_APPROVAL_TIMEOUT,
                    &fixture.delegate,
                    &mut async_cx,
                )
                .await
                .unwrap_err();
                assert_eq!(
                    error.to_string(),
                    "failed to connect: Permission denied (publickey)."
                );
            }
        }
    }
}
