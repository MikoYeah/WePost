//! Zero-dependency native SSH jumpbox engine:
//! 1. Primary path: persistent `ssh -D` local SOCKS5h tunnel (`127.0.0.1:<port>`).
//! 2. Automatic fallback: when the remote `sshd` disables TCP forwarding
//!    (`AllowTcpForwarding no`, common on hardened enterprise Linux servers),
//!    seamlessly relays the HTTP request via `curl` over SSH on the jumpbox.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::http_engine::{
    build_final_url, format_json_pretty, format_xml_pretty, resolve_template,
};
use crate::model::{EnvConfig, HttpResponseData, ProxyConfig, RequestTimeline, TreeNode};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TunnelKey {
    host: String,
    port: u16,
    username: String,
    password_hash: [u8; 32],
}

struct ActiveTunnel {
    local_port: u16,
    child: Child,
    #[allow(dead_code)]
    stderr_tail: Arc<Mutex<String>>,
}

static TUNNEL_POOL: LazyLock<Mutex<HashMap<TunnelKey, ActiveTunnel>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn hash_secret(s: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"wepost-ssh-key-v2:");
    hasher.update(s.as_bytes());
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Managed TOFU known_hosts file inside WePost's private app data directory.
fn managed_known_hosts_path() -> PathBuf {
    let dir = crate::storage::app_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join("known_hosts")
}

fn find_free_local_port() -> Result<u16, String> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| format!("无法分配本地隧道端口: {e}"))?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| format!("无法读取本地隧道端口: {e}"))
}

fn is_port_accepting(port: u16) -> bool {
    TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(120),
    )
    .is_ok()
}

fn create_askpass_script() -> Result<PathBuf, String> {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base_dir = crate::storage::app_data_dir().join("tmp");
    std::fs::create_dir_all(&base_dir).map_err(|e| format!("创建 SSH 临时目录失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&base_dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(windows)]
    let path = base_dir.join(format!("wepost-askpass-{pid}-{nanos}.cmd"));
    #[cfg(not(windows))]
    let path = base_dir.join(format!("wepost-askpass-{pid}-{nanos}.sh"));

    #[cfg(windows)]
    let body = "@echo off\r\nsetlocal EnableDelayedExpansion\r\necho(!WEPOST_SSH_PASS!\r\n";
    #[cfg(not(windows))]
    let body = "#!/bin/sh\nprintf '%s\\n' \"$WEPOST_SSH_PASS\"\n";

    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o700);
    }
    use std::io::Write;
    let mut file = opts
        .open(&path)
        .map_err(|e| format!("创建 SSH 认证脚本失败: {e}"))?;
    file.write_all(body.as_bytes())
        .map_err(|e| format!("写入 SSH 认证脚本失败: {e}"))?;
    Ok(path)
}

fn apply_askpass_env(cmd: &mut Command, script: &PathBuf, password: &str) {
    cmd.env("SSH_ASKPASS", script)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("DISPLAY", ":0")
        .env("WEPOST_SSH_PASS", password);
}

/// Ensure a local SOCKS5h dynamic tunnel (`127.0.0.1:<port>`) is running via the given SSH jumpbox.
pub fn ensure_ssh_socks5_tunnel(
    host: &str,
    port_str: &str,
    username: &str,
    password: &str,
) -> Result<(u16, ProxyConfig), String> {
    let host = host.trim();
    let username = username.trim();
    if host.is_empty() {
        return Err("请填写 SSH 跳板机 IP 或主机名".to_string());
    }
    if username.is_empty() {
        return Err("请填写 SSH 用户名".to_string());
    }
    let port: u16 = port_str.trim().parse().unwrap_or(22);
    let key = TunnelKey {
        host: host.to_string(),
        port,
        username: username.to_string(),
        password_hash: hash_secret(password),
    };

    if let Ok(mut pool) = TUNNEL_POOL.lock()
        && let Some(existing) = pool.get_mut(&key)
    {
        let still_running = matches!(existing.child.try_wait(), Ok(None));
        if still_running && is_port_accepting(existing.local_port) {
            let lp = existing.local_port;
            return Ok((
                lp,
                ProxyConfig {
                    scheme: "socks5h".to_string(),
                    host: "127.0.0.1".to_string(),
                    port: lp.to_string(),
                    username: String::new(),
                    password: String::new(),
                    no_proxy: String::new(),
                },
            ));
        } else {
            let _ = existing.child.kill();
            let _ = existing.child.wait();
            pool.remove(&key);
        }
    }

    let local_port = find_free_local_port()?;
    let askpass_path = if !password.is_empty() {
        Some(create_askpass_script()?)
    } else {
        None
    };

    let known_hosts = managed_known_hosts_path();
    let known_hosts_opt = format!("UserKnownHostsFile={}", known_hosts.display());
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-N",
        "-D",
        &format!("127.0.0.1:{local_port}"),
        "-p",
        &port.to_string(),
        "-o",
        "StrictHostKeyChecking=accept-new",
        "-o",
        &known_hosts_opt,
        "-o",
        "ExitOnForwardFailure=yes",
        "-o",
        "ServerAliveInterval=30",
        "-o",
        "ServerAliveCountMax=3",
        "-o",
        "ConnectTimeout=10",
        "-o",
        "NumberOfPasswordPrompts=1",
        &format!("{username}@{host}"),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());

    if let Some(ref script) = askpass_path {
        apply_askpass_env(&mut cmd, script, password);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动系统 ssh 客户端失败（请确认已安装 OpenSSH）: {e}"))?;

    let stderr_tail = Arc::new(Mutex::new(String::new()));
    if let Some(mut stderr) = child.stderr.take() {
        let sink = Arc::clone(&stderr_tail);
        std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            while let Ok(n) = stderr.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let chunk = String::from_utf8_lossy(&buf[..n]);
                if let Ok(mut guard) = sink.lock() {
                    guard.push_str(&chunk);
                    if guard.len() > 4096 {
                        let keep_from = guard.len() - 2048;
                        let safe_from = guard
                            .char_indices()
                            .find(|(idx, _)| *idx >= keep_from)
                            .map(|(idx, _)| idx)
                            .unwrap_or(0);
                        guard.drain(..safe_from);
                    }
                }
            }
        });
    }

    let deadline = Instant::now() + Duration::from_secs(9);
    let mut connected = false;
    let mut exit_err: Option<String> = None;

    while Instant::now() < deadline {
        if is_port_accepting(local_port) {
            connected = true;
            break;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                std::thread::sleep(Duration::from_millis(60));
                let raw_err = stderr_tail.lock().map(|g| g.clone()).unwrap_or_default();
                let clean_err = raw_err
                    .lines()
                    .filter(|l| !l.contains("Permanently added") && !l.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join(" | ");
                exit_err = Some(if clean_err.is_empty() {
                    format!("SSH 隧道连接失败（退出码 {:?}）", status.code())
                } else if clean_err.contains("administratively prohibited")
                    || clean_err.contains("Forwarding failed")
                    || clean_err.contains("forwarding is disabled")
                {
                    format!("[SSH_FORWARDING_DISABLED] {clean_err}")
                } else {
                    format!("SSH 隧道连接失败: {clean_err}")
                });
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(80)),
            Err(e) => {
                exit_err = Some(format!("检测 SSH 进程失败: {e}"));
                break;
            }
        }
    }

    if let Some(ref script) = askpass_path {
        let _ = std::fs::remove_file(script);
    }

    if !connected {
        let _ = child.kill();
        let _ = child.wait();
        return Err(exit_err.unwrap_or_else(|| {
            format!("SSH 隧道连接超时（{username}@{host}:{port}），请检查 IP、端口或账号密码")
        }));
    }

    if let Ok(mut pool) = TUNNEL_POOL.lock() {
        pool.insert(
            key,
            ActiveTunnel {
                local_port,
                child,
                stderr_tail,
            },
        );
    }

    Ok((
        local_port,
        ProxyConfig {
            scheme: "socks5h".to_string(),
            host: "127.0.0.1".to_string(),
            port: local_port.to_string(),
            username: String::new(),
            password: String::new(),
            no_proxy: String::new(),
        },
    ))
}

fn sh_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Fallback HTTP execution directly on the whitelisted SSH server via remote `curl`,
/// used automatically when `AllowTcpForwarding no` blocks `ssh -D` SOCKS5 tunnels.
#[allow(clippy::too_many_arguments)]
pub fn execute_http_via_ssh_curl(
    node: &TreeNode,
    env: Option<&EnvConfig>,
    host: &str,
    port_str: &str,
    username: &str,
    password: &str,
    timeout_secs: u64,
    verify_ssl: bool,
) -> Result<HttpResponseData, String> {
    execute_http_via_ssh_curl_streaming(
        node,
        env,
        host,
        port_str,
        username,
        password,
        timeout_secs,
        verify_ssl,
        None,
    )
}

/// Streaming-capable remote `curl` fallback over SSH (`curl -N` unbuffered incremental stdout),
/// emitting real-time partial `HttpResponseData` frames over `stream_tx` from the very first
/// thinking/content SSE chunk so AI streaming works identically to direct HTTP.
#[allow(clippy::too_many_arguments)]
pub fn execute_http_via_ssh_curl_streaming(
    node: &TreeNode,
    env: Option<&EnvConfig>,
    host: &str,
    port_str: &str,
    username: &str,
    password: &str,
    timeout_secs: u64,
    verify_ssl: bool,
    stream_tx: Option<tokio::sync::mpsc::UnboundedSender<HttpResponseData>>,
) -> Result<HttpResponseData, String> {
    use std::io::Read;

    let host = host.trim();
    let username = username.trim();
    let port: u16 = port_str.trim().parse().unwrap_or(22);
    let empty_vars = HashMap::new();
    let vars = env.map(|e| &e.vars).unwrap_or(&empty_vars);

    let final_url = build_final_url(node, vars)?;
    if final_url.trim().is_empty() {
        return Err("请求 URL 为空".to_string());
    }
    let method = node.method_str().to_ascii_uppercase();
    let body_raw = node
        .body
        .as_deref()
        .map(|b| resolve_template(b, vars))
        .unwrap_or_default();
    let request_wants_stream = serde_json::from_str::<serde_json::Value>(&body_raw)
        .ok()
        .and_then(|v| v.get("stream").and_then(|s| s.as_bool()))
        == Some(true)
        || body_raw.contains("\"stream\":true")
        || body_raw.contains("\"stream\": true")
        || final_url.contains("streamGenerateContent");
    let is_long_ai_req = request_wants_stream
        || final_url.contains("/v1/messages")
        || final_url.contains("/chat/completions")
        || final_url.contains("/images/")
        || final_url.contains("GenerateContent");
    let effective_timeout = if is_long_ai_req {
        timeout_secs.max(180).clamp(5, 600)
    } else {
        timeout_secs.clamp(5, 600)
    };
    let mut remote_parts = vec![
        "curl".to_string(),
        "-sS".to_string(),
        "-i".to_string(),
        "-N".to_string(),
        "--connect-timeout".to_string(),
        "15".to_string(),
        "--max-time".to_string(),
        effective_timeout.to_string(),
        "-X".to_string(),
        sh_single_quote(&method),
    ];
    if !verify_ssl {
        remote_parts.push("-k".to_string());
    }

    let mut req_headers_sent = Vec::new();
    let mut has_auth_header = false;
    for h in &node.headers {
        if !h.enabled || h.key.trim().is_empty() {
            continue;
        }
        let k = resolve_template(h.key.trim(), vars);
        let v = resolve_template(&h.value, vars);
        if k.eq_ignore_ascii_case("authorization") {
            has_auth_header = true;
        }
        let stored_val = if crate::vault::is_sensitive_header_name(&k) {
            "••••••".to_string()
        } else {
            v.clone()
        };
        req_headers_sent.push((k.clone(), stored_val));
        remote_parts.push("-H".to_string());
        remote_parts.push(sh_single_quote(&format!("{k}: {v}")));
    }

    // Inject node.auth (Bearer / Basic / API Key Header) if not already set manually
    if let Some(auth) = &node.auth {
        match auth.auth_type.as_str() {
            "bearer" if !has_auth_header => {
                if let Some(tok) = auth.token.as_deref() {
                    let resolved = resolve_template(tok.trim(), vars);
                    if !resolved.is_empty() {
                        req_headers_sent
                            .push(("Authorization".to_string(), "Bearer ••••••".to_string()));
                        remote_parts.push("-H".to_string());
                        remote_parts.push(sh_single_quote(&format!(
                            "Authorization: Bearer {resolved}"
                        )));
                    }
                }
            }
            "basic" if !has_auth_header => {
                let u = resolve_template(auth.username.as_deref().unwrap_or(""), vars);
                let p = resolve_template(auth.password.as_deref().unwrap_or(""), vars);
                if !u.is_empty() || !p.is_empty() {
                    let b64 = crate::toolbox::base64_encode(format!("{u}:{p}").as_bytes());
                    req_headers_sent
                        .push(("Authorization".to_string(), "Basic ••••••".to_string()));
                    remote_parts.push("-H".to_string());
                    remote_parts.push(sh_single_quote(&format!("Authorization: Basic {b64}")));
                }
            }
            "apikey" => {
                let k = resolve_template(auth.api_key_name.as_deref().unwrap_or(""), vars);
                let v = resolve_template(auth.api_key_value.as_deref().unwrap_or(""), vars);
                if !k.is_empty() && !v.is_empty() && auth.api_key_in.as_deref() != Some("query") {
                    req_headers_sent.push((k.clone(), "••••••".to_string()));
                    remote_parts.push("-H".to_string());
                    remote_parts.push(sh_single_quote(&format!("{k}: {v}")));
                }
            }
            _ => {}
        }
    }

    let has_body = !body_raw.is_empty()
        && node.body_type.as_deref().unwrap_or("none") != "none"
        && !matches!(method.as_str(), "GET" | "HEAD");
    if has_body {
        remote_parts.push("--data-binary".to_string());
        remote_parts.push("@-".to_string());
    }
    remote_parts.push(sh_single_quote(&final_url));
    let remote_cmd = remote_parts.join(" ");

    let askpass_path = if !password.is_empty() {
        Some(create_askpass_script()?)
    } else {
        None
    };

    let known_hosts = managed_known_hosts_path();
    let known_hosts_opt = format!("UserKnownHostsFile={}", known_hosts.display());
    let start = Instant::now();
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-T",
        "-p",
        &port.to_string(),
        "-o",
        "StrictHostKeyChecking=accept-new",
        "-o",
        &known_hosts_opt,
        "-o",
        "ConnectTimeout=10",
        "-o",
        "ServerAliveInterval=15",
        "-o",
        "NumberOfPasswordPrompts=1",
        &format!("{username}@{host}"),
        &remote_cmd,
    ])
    .stdin(if has_body {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    if let Some(ref script) = askpass_path {
        apply_askpass_env(&mut cmd, script, password);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("SSH 远程转发启动失败: {e}"))?;

    // Write request body on a dedicated thread to avoid stdin/stdout pipe deadlocks on large payloads
    let stdin_handle = if has_body {
        child.stdin.take().map(|mut stdin| {
            let body_bytes_owned = body_raw.as_bytes().to_vec();
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = stdin.write_all(&body_bytes_owned);
            })
        })
    } else {
        None
    };

    // Drain stderr concurrently so SSH banners or curl errors never block stdout streaming
    let stderr_handle = child.stderr.take().map(|mut stderr| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf);
            buf
        })
    });

    let requested_model = crate::ai_stream::extract_requested_model(if body_raw.is_empty() {
        None
    } else {
        Some(body_raw.as_str())
    });
    let proxy_label = format!("SSH 跳板机直发 ({username}@{host}:{port})");
    let mut parser = SshCurlStreamParser::new(
        &final_url,
        &method,
        req_headers_sent,
        body_raw,
        requested_model,
        request_wants_stream,
        &proxy_label,
    );

    let mut last_emit = Instant::now() - Duration::from_millis(100);
    let mut has_unemitted = false;
    let mut emitted_once = false;
    let mut receiver_alive = stream_tx.is_some();
    let mut cancelled_by_ui = false;

    if let Some(mut stdout) = child.stdout.take() {
        let mut chunk = [0u8; 4096];
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let elapsed_now = start.elapsed().as_millis() as u64;
                    let (just_got_ttft, has_stream_update) =
                        parser.push_bytes(&chunk[..n], elapsed_now);
                    if has_stream_update {
                        has_unemitted = true;
                        let should_emit = just_got_ttft
                            || (!emitted_once && parser.is_recognized_ai())
                            || last_emit.elapsed() >= Duration::from_millis(45);
                        if should_emit && receiver_alive {
                            if let Some(ref tx) = stream_tx
                                && let Some(partial) = parser.build_partial_response(elapsed_now)
                            {
                                if tx.send(partial).is_err() {
                                    receiver_alive = false;
                                    cancelled_by_ui = true;
                                    let _ = child.kill();
                                    break;
                                }
                                emitted_once = true;
                                last_emit = Instant::now();
                                has_unemitted = false;
                            }
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }

    if let Some(h) = stdin_handle {
        let _ = h.join();
    }
    let exit_status = child
        .wait()
        .map_err(|e| format!("SSH 远程转发等待失败: {e}"))?;
    let stderr_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if let Some(ref script) = askpass_path {
        let _ = std::fs::remove_file(script);
    }

    if cancelled_by_ui {
        return Err("请求已取消".to_string());
    }

    let elapsed_ms = start.elapsed().as_millis() as u64;
    if !exit_status.success() && !parser.has_received_response() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        let clean = format_ssh_curl_stderr(&stderr, effective_timeout, exit_status.code());
        return Err(clean);
    }

    if receiver_alive
        && has_unemitted
        && let Some(ref tx) = stream_tx
        && let Some(partial) = parser.build_partial_response(elapsed_ms)
    {
        let _ = tx.send(partial);
    }

    parser.finalize(elapsed_ms)
}

const SSH_CURL_MAX_RESP_BYTES: usize = 32 * 1024 * 1024;

/// Incremental parser for `curl -i -N` output over SSH that separates HTTP header blocks
/// (including `100 Continue` / proxy `200 Connection established`), captures true TTFB & TTFT
/// timestamps as bytes arrive, and builds live streaming snapshots for AI SSE responses.
struct SshCurlStreamParser {
    final_url: String,
    method: String,
    req_headers: Vec<(String, String)>,
    req_body: String,
    requested_model: Option<String>,
    request_wants_stream: bool,
    proxy_label: String,
    header_buf: Vec<u8>,
    headers_done: bool,
    header_bytes_len: usize,
    http_version: String,
    status: u16,
    status_text: String,
    headers: Vec<(String, String)>,
    content_type: String,
    ttfb_ms: u64,
    is_streaming_resp: bool,
    body_buf: Vec<u8>,
    sse_fmt: crate::http_engine::IncrementalSseFormatter,
    acc: Option<crate::ai_stream::AiStreamAccumulator>,
}

impl SshCurlStreamParser {
    fn new(
        final_url: &str,
        method: &str,
        req_headers: Vec<(String, String)>,
        req_body: String,
        requested_model: Option<String>,
        request_wants_stream: bool,
        proxy_label: &str,
    ) -> Self {
        Self {
            final_url: final_url.to_string(),
            method: method.to_string(),
            req_headers,
            req_body,
            requested_model,
            request_wants_stream,
            proxy_label: proxy_label.to_string(),
            header_buf: Vec::new(),
            headers_done: false,
            header_bytes_len: 0,
            http_version: "HTTP/1.1".to_string(),
            status: 200,
            status_text: String::new(),
            headers: Vec::new(),
            content_type: String::new(),
            ttfb_ms: 0,
            is_streaming_resp: false,
            body_buf: Vec::new(),
            sse_fmt: crate::http_engine::IncrementalSseFormatter::default(),
            acc: None,
        }
    }

    fn has_received_response(&self) -> bool {
        self.headers_done || !self.body_buf.is_empty()
    }

    fn is_recognized_ai(&self) -> bool {
        self.acc.as_ref().is_some_and(|a| a.is_recognized_ai())
    }

    /// Feed newly read bytes from `curl -i -N` stdout.
    /// Returns `(just_got_ttft, has_stream_update)`.
    fn push_bytes(&mut self, bytes: &[u8], elapsed_ms: u64) -> (bool, bool) {
        if bytes.is_empty() {
            return (false, false);
        }
        if !self.headers_done {
            self.header_buf.extend_from_slice(bytes);
            self.try_parse_headers(elapsed_ms);
            if !self.headers_done {
                return (false, false);
            }
            if !self.header_buf.is_empty() {
                let tail = std::mem::take(&mut self.header_buf);
                return self.push_body_bytes(&tail, elapsed_ms);
            }
            return (false, false);
        }
        self.push_body_bytes(bytes, elapsed_ms)
    }

    fn try_parse_headers(&mut self, elapsed_ms: u64) {
        loop {
            if self.header_buf.len() < 5 {
                return;
            }
            if !self.header_buf.starts_with(b"HTTP/") {
                self.ttfb_ms = elapsed_ms;
                self.headers_done = true;
                return;
            }
            let split_pos = self
                .header_buf
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map(|p| (p, 4))
                .or_else(|| {
                    self.header_buf
                        .windows(2)
                        .position(|w| w == b"\n\n")
                        .map(|p| (p, 2))
                });
            let Some((pos, sep_len)) = split_pos else {
                return;
            };
            let header_str = String::from_utf8_lossy(&self.header_buf[..pos]).into_owned();
            let mut lines = header_str.lines();
            let status_line = lines.next().unwrap_or("HTTP/1.1 200 OK");
            let mut sl_parts = status_line.splitn(3, ' ');
            let http_version = sl_parts.next().unwrap_or("HTTP/1.1").to_string();
            let status: u16 = sl_parts.next().and_then(|s| s.parse().ok()).unwrap_or(200);
            let status_text = sl_parts.next().unwrap_or("").trim().to_string();

            // Skip intermediate 1xx Continue or proxy CONNECT 200 Connection established blocks
            let is_intermediate = status == 100
                || (status == 200 && status_text.eq_ignore_ascii_case("connection established"));
            if is_intermediate {
                self.header_buf.drain(..pos + sep_len);
                continue;
            }

            let mut headers = Vec::new();
            let mut content_type = String::new();
            for line in lines {
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim().to_string();
                    let val = v.trim().to_string();
                    if key.eq_ignore_ascii_case("content-type") {
                        content_type = val.clone();
                    }
                    headers.push((key, val));
                }
            }
            self.header_bytes_len = pos;
            self.http_version = http_version;
            self.status = status;
            self.status_text = status_text;
            self.headers = headers;
            self.content_type = content_type;
            self.ttfb_ms = elapsed_ms;
            self.headers_done = true;
            self.header_buf.drain(..pos + sep_len);

            let ct_lower = self.content_type.to_ascii_lowercase();
            self.is_streaming_resp = ct_lower.contains("event-stream")
                || ct_lower.contains("x-ndjson")
                || ct_lower.contains("ndjson")
                || ct_lower.contains("jsonl")
                || (self.request_wants_stream
                    && (200..300).contains(&self.status)
                    && !HttpResponseData::is_binary_content_type(&self.content_type));
            if self.is_streaming_resp {
                self.acc = Some(crate::ai_stream::AiStreamAccumulator::with_requested_model(
                    self.ttfb_ms,
                    self.requested_model.clone(),
                ));
            }
            return;
        }
    }

    fn push_body_bytes(&mut self, bytes: &[u8], elapsed_ms: u64) -> (bool, bool) {
        if self.body_buf.len() >= SSH_CURL_MAX_RESP_BYTES {
            return (false, false);
        }
        let remain = SSH_CURL_MAX_RESP_BYTES - self.body_buf.len();
        let slice = &bytes[..bytes.len().min(remain)];
        let was_empty = self.body_buf.is_empty();
        self.body_buf.extend_from_slice(slice);

        // Late-detect SSE even if Content-Type was omitted or text/plain
        if !self.is_streaming_resp && was_empty && (200..300).contains(&self.status) {
            let trimmed = String::from_utf8_lossy(slice);
            let t = trimmed.trim_start();
            if t.starts_with("data:") || t.starts_with("event:") {
                self.is_streaming_resp = true;
                self.acc = Some(crate::ai_stream::AiStreamAccumulator::with_requested_model(
                    self.ttfb_ms,
                    self.requested_model.clone(),
                ));
            }
        }

        if self.is_streaming_resp {
            self.sse_fmt.push_bytes(slice);
            let just_got_ttft = self
                .acc
                .as_mut()
                .is_some_and(|a| a.feed_bytes(slice, elapsed_ms));
            (just_got_ttft, true)
        } else {
            (false, false)
        }
    }

    fn build_partial_response(&mut self, elapsed_ms: u64) -> Option<HttpResponseData> {
        if !self.is_streaming_resp {
            return None;
        }
        let live_ai = self.acc.as_mut().and_then(|a| a.snapshot(elapsed_ms));
        let partial = String::from_utf8_lossy(&self.body_buf).to_string();
        let formatted = self.sse_fmt.formatted_str().to_string();
        Some(HttpResponseData {
            status: self.status,
            status_text: "Streaming...".to_string(),
            duration_ms: elapsed_ms,
            size_bytes: self.body_buf.len(),
            headers: self.headers.clone(),
            body: partial,
            formatted_body: formatted,
            content_type: self.content_type.clone(),
            final_url: self.final_url.clone(),
            timeline: None,
            ai_metrics: live_ai,
            raw_bytes: None,
            cached_pretty_lines: Arc::new(Vec::new()),
            cached_raw_lines: Arc::new(Vec::new()),
            cached_json: None,
            leak_warnings: Vec::new(),
        })
    }

    fn finalize(mut self, elapsed_ms: u64) -> Result<HttpResponseData, String> {
        if !self.headers_done && !self.header_buf.is_empty() {
            let leftover = std::mem::take(&mut self.header_buf);
            self.body_buf.extend_from_slice(&leftover);
            self.ttfb_ms = elapsed_ms;
        }
        let size_bytes = self.body_buf.len();
        let is_binary = HttpResponseData::is_binary_content_type(&self.content_type)
            || (self.content_type.trim().is_empty()
                && HttpResponseData::looks_like_binary_bytes(&self.body_buf));
        let (body, formatted_body, raw_bytes_out, cached_json, ai_metrics) = if is_binary {
            let preview = format!(
                "/* Binary Response ({}) · {} bytes */\n\n{}",
                if self.content_type.trim().is_empty() {
                    "application/octet-stream"
                } else {
                    self.content_type.as_str()
                },
                size_bytes,
                HttpResponseData::format_hex_dump(&self.body_buf, 4096)
            );
            (
                preview.clone(),
                preview,
                Some(Arc::new(self.body_buf)),
                None,
                None,
            )
        } else {
            let body = String::from_utf8_lossy(&self.body_buf).to_string();
            let ct_lower = self.content_type.to_ascii_lowercase();
            let trimmed_body = body.trim_start();
            let looks_like_sse = self.is_streaming_resp
                || ct_lower.contains("event-stream")
                || ct_lower.contains("ndjson")
                || ct_lower.contains("jsonl")
                || trimmed_body.starts_with("data:")
                || trimmed_body.starts_with("event:");
            let mut ai_metrics = if let Some(mut acc) = self.acc.take() {
                acc.finish(elapsed_ms);
                if acc.is_recognized_ai() {
                    acc.snapshot(elapsed_ms)
                } else {
                    crate::ai_stream::parse_non_streaming_ai_json(
                        &body,
                        self.ttfb_ms,
                        elapsed_ms,
                        self.requested_model.clone(),
                    )
                }
            } else if looks_like_sse {
                let mut acc = crate::ai_stream::AiStreamAccumulator::with_requested_model(
                    self.ttfb_ms,
                    self.requested_model.clone(),
                );
                acc.feed_bytes(&self.body_buf, elapsed_ms);
                acc.finish(elapsed_ms);
                if acc.is_recognized_ai() {
                    acc.snapshot(elapsed_ms)
                } else {
                    None
                }
            } else {
                crate::ai_stream::parse_non_streaming_ai_json(
                    &body,
                    self.ttfb_ms,
                    elapsed_ms,
                    self.requested_model.clone(),
                )
            };
            if let Some(ref mut ai) = ai_metrics
                && ai.generated_images.is_empty()
                && ai.content_text.contains("data:image/")
            {
                for (lbl, mime, bytes) in
                    crate::ai_stream::extract_markdown_data_uri_images(&ai.content_text)
                {
                    ai.generated_images.push(crate::model::AiGeneratedImage {
                        label: lbl,
                        mime_type: mime,
                        bytes: Some(Arc::new(bytes)),
                        url: None,
                        revised_prompt: None,
                    });
                }
            }
            let formatted_body = if self.is_streaming_resp {
                self.sse_fmt.flush_tail();
                let f = self.sse_fmt.formatted_str().to_string();
                if f.is_empty() { body.clone() } else { f }
            } else if ct_lower.contains("json")
                || trimmed_body.starts_with('{')
                || trimmed_body.starts_with('[')
            {
                format_json_pretty(&body).unwrap_or_else(|_| body.clone())
            } else if ct_lower.contains("xml") {
                format_xml_pretty(&body).unwrap_or_else(|_| body.clone())
            } else {
                body.clone()
            };
            let cached_json = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .map(Arc::new);
            (body, formatted_body, None, cached_json, ai_metrics)
        };

        let cached_pretty_lines = Arc::new(
            formatted_body
                .lines()
                .map(str::to_string)
                .collect::<Vec<_>>(),
        );
        let cached_raw_lines = Arc::new(body.lines().map(str::to_string).collect::<Vec<_>>());
        let req_body_bytes = self.req_body.len();
        let req_body_preview = if self.req_body.is_empty() {
            None
        } else {
            Some(self.req_body.chars().take(4096).collect())
        };
        let leak_warnings = if raw_bytes_out.is_some() {
            Vec::new()
        } else {
            crate::security::audit_response_leaks(&body)
        };
        let download_ms = elapsed_ms.saturating_sub(self.ttfb_ms);

        Ok(HttpResponseData {
            status: self.status,
            status_text: self.status_text,
            headers: self.headers,
            body,
            formatted_body,
            raw_bytes: raw_bytes_out,
            cached_json,
            cached_pretty_lines,
            cached_raw_lines,
            duration_ms: elapsed_ms,
            size_bytes,
            content_type: self.content_type,
            final_url: self.final_url.clone(),
            timeline: Some(RequestTimeline {
                prepare_ms: 0,
                dns_ms: None,
                ttfb_ms: self.ttfb_ms,
                ttft_ms: ai_metrics.as_ref().and_then(|m| m.ttft_ms),
                generation_ms: ai_metrics
                    .as_ref()
                    .filter(|m| m.ttft_ms.is_some())
                    .map(|m| m.generation_ms),
                download_ms,
                total_ms: elapsed_ms,
                http_version: self.http_version,
                remote_addr: None,
                proxy_used: self.proxy_label,
                tls: self.final_url.starts_with("https://"),
                final_url: self.final_url.clone(),
                redirected: false,
                request_method: self.method,
                request_url: self.final_url,
                request_headers: self.req_headers,
                request_body_preview: req_body_preview,
                request_body_bytes: req_body_bytes,
                response_headers_bytes: self.header_bytes_len,
            }),
            leak_warnings,
            ai_metrics,
        })
    }
}

/// Filter out SSH legal/MOTD banners (e.g. `Authorized users only...`) and surface the real
/// `curl:` error with an actionable timeout hint when exit code 28 occurs.
fn format_ssh_curl_stderr(stderr: &str, effective_timeout: u64, exit_code: Option<i32>) -> String {
    let is_banner_line = |line: &str| -> bool {
        let t = line.trim();
        let low = t.to_ascii_lowercase();
        t.is_empty()
            || t.contains("Permanently added")
            || low.contains("authorized users only")
            || low.contains("all activities may be monitored")
            || low.starts_with("last login:")
            || t.chars().all(|c| matches!(c, '*' | '=' | '-' | '#' | ' '))
    };
    let curl_lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("curl:") || l.contains("curl: ("))
        .collect();
    let filtered: Vec<&str> = if !curl_lines.is_empty() {
        curl_lines
    } else {
        stderr
            .lines()
            .map(str::trim)
            .filter(|l| !is_banner_line(l))
            .collect()
    };
    let body = filtered.join(" | ");
    if body.is_empty() {
        format!("SSH 远程 curl 执行失败（退出码 {:?}）", exit_code)
    } else if exit_code == Some(28) || body.contains("curl: (28)") {
        format!(
            "SSH 远程转发超时（当前上限 {effective_timeout}s，可在 设置 → 网络 调大请求超时）: {body}"
        )
    } else {
        format!("SSH 远程转发失败: {body}")
    }
}

#[cfg(test)]
fn parse_curl_i_response(
    raw_bytes: &[u8],
    final_url: &str,
    method: &str,
    req_headers: Vec<(String, String)>,
    req_body: String,
    elapsed_ms: u64,
    proxy_label: &str,
) -> Result<HttpResponseData, String> {
    // Handle multiple HTTP header blocks (e.g. 100 Continue or proxy CONNECT) by taking the last header block before body
    let mut slice = raw_bytes;
    let mut header_bytes: &[u8] = &[];
    let mut body_bytes: &[u8] = raw_bytes;

    loop {
        if !slice.starts_with(b"HTTP/") {
            break;
        }
        let split_pos = slice
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|p| (p, 4))
            .or_else(|| slice.windows(2).position(|w| w == b"\n\n").map(|p| (p, 2)));
        let Some((pos, sep_len)) = split_pos else {
            break;
        };
        header_bytes = &slice[..pos];
        body_bytes = &slice[pos + sep_len..];
        if body_bytes.starts_with(b"HTTP/") {
            slice = body_bytes;
        } else {
            break;
        }
    }

    let header_str = String::from_utf8_lossy(header_bytes);
    let mut lines = header_str.lines();
    let status_line = lines.next().unwrap_or("HTTP/1.1 200 OK");
    let mut sl_parts = status_line.splitn(3, ' ');
    let http_version = sl_parts.next().unwrap_or("HTTP/1.1").to_string();
    let status: u16 = sl_parts.next().and_then(|s| s.parse().ok()).unwrap_or(200);
    let status_text = sl_parts.next().unwrap_or("").trim().to_string();

    let mut headers = Vec::new();
    let mut content_type = String::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            if key.eq_ignore_ascii_case("content-type") {
                content_type = val.clone();
            }
            headers.push((key, val));
        }
    }

    let size_bytes = body_bytes.len();
    let is_binary = HttpResponseData::is_binary_content_type(&content_type)
        || (content_type.trim().is_empty()
            && HttpResponseData::looks_like_binary_bytes(body_bytes));
    let (body, formatted_body, raw_bytes_out, cached_json, ai_metrics) = if is_binary {
        let preview = format!(
            "/* Binary Response ({}) · {} bytes */\n\n{}",
            if content_type.trim().is_empty() {
                "application/octet-stream"
            } else {
                content_type.as_str()
            },
            size_bytes,
            HttpResponseData::format_hex_dump(body_bytes, 4096)
        );
        (
            preview.clone(),
            preview,
            Some(Arc::new(body_bytes.to_vec())),
            None,
            None,
        )
    } else {
        let body = String::from_utf8_lossy(body_bytes).to_string();
        let requested_model = crate::ai_stream::extract_requested_model(if req_body.is_empty() {
            None
        } else {
            Some(req_body.as_str())
        });
        let ct_lower = content_type.to_ascii_lowercase();
        let trimmed_body = body.trim_start();
        let looks_like_sse = ct_lower.contains("event-stream")
            || ct_lower.contains("ndjson")
            || ct_lower.contains("jsonl")
            || trimmed_body.starts_with("data:")
            || trimmed_body.starts_with("event:");
        let mut ai_metrics = if looks_like_sse {
            let mut acc = crate::ai_stream::AiStreamAccumulator::with_requested_model(
                elapsed_ms,
                requested_model.clone(),
            );
            acc.feed_bytes(body_bytes, elapsed_ms);
            acc.finish(elapsed_ms);
            if acc.is_recognized_ai() {
                acc.snapshot(elapsed_ms)
            } else {
                None
            }
        } else {
            crate::ai_stream::parse_non_streaming_ai_json(
                &body,
                elapsed_ms,
                elapsed_ms,
                requested_model,
            )
        };
        if let Some(ref mut ai) = ai_metrics
            && ai.generated_images.is_empty()
            && ai.content_text.contains("data:image/")
        {
            for (lbl, mime, bytes) in
                crate::ai_stream::extract_markdown_data_uri_images(&ai.content_text)
            {
                ai.generated_images.push(crate::model::AiGeneratedImage {
                    label: lbl,
                    mime_type: mime,
                    bytes: Some(Arc::new(bytes)),
                    url: None,
                    revised_prompt: None,
                });
            }
        }
        let formatted_body = if ct_lower.contains("json")
            || trimmed_body.starts_with('{')
            || trimmed_body.starts_with('[')
        {
            format_json_pretty(&body).unwrap_or_else(|_| body.clone())
        } else if ct_lower.contains("xml") {
            format_xml_pretty(&body).unwrap_or_else(|_| body.clone())
        } else {
            body.clone()
        };
        let cached_json = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .map(Arc::new);
        (body, formatted_body, None, cached_json, ai_metrics)
    };

    let cached_pretty_lines = Arc::new(
        formatted_body
            .lines()
            .map(str::to_string)
            .collect::<Vec<_>>(),
    );
    let cached_raw_lines = Arc::new(body.lines().map(str::to_string).collect::<Vec<_>>());
    let req_body_bytes = req_body.len();
    let req_body_preview = if req_body.is_empty() {
        None
    } else {
        Some(req_body.chars().take(4096).collect())
    };

    let leak_warnings = if raw_bytes_out.is_some() {
        Vec::new()
    } else {
        crate::security::audit_response_leaks(&body)
    };

    Ok(HttpResponseData {
        status,
        status_text,
        headers,
        body,
        formatted_body,
        raw_bytes: raw_bytes_out,
        cached_json,
        cached_pretty_lines,
        cached_raw_lines,
        duration_ms: elapsed_ms,
        size_bytes,
        content_type,
        final_url: final_url.to_string(),
        timeline: Some(RequestTimeline {
            prepare_ms: 0,
            dns_ms: None,
            ttfb_ms: elapsed_ms,
            ttft_ms: ai_metrics.as_ref().and_then(|m| m.ttft_ms),
            generation_ms: ai_metrics
                .as_ref()
                .filter(|m| m.ttft_ms.is_some())
                .map(|m| m.generation_ms),
            download_ms: 0,
            total_ms: elapsed_ms,
            http_version,
            remote_addr: None,
            proxy_used: proxy_label.to_string(),
            tls: final_url.starts_with("https://"),
            final_url: final_url.to_string(),
            redirected: false,
            request_method: method.to_string(),
            request_url: final_url.to_string(),
            request_headers: req_headers,
            request_body_preview: req_body_preview,
            request_body_bytes: req_body_bytes,
            response_headers_bytes: header_bytes.len(),
        }),
        leak_warnings,
        ai_metrics,
    })
}

/// Return active local SOCKS5 port if a tunnel for this jumpbox is currently alive.
pub fn active_ssh_tunnel_port(
    host: &str,
    port_str: &str,
    username: &str,
    password: &str,
) -> Option<u16> {
    let port: u16 = port_str.trim().parse().unwrap_or(22);
    let key = TunnelKey {
        host: host.trim().to_string(),
        port,
        username: username.trim().to_string(),
        password_hash: hash_secret(password),
    };
    let mut pool = TUNNEL_POOL.lock().ok()?;
    let entry = pool.get_mut(&key)?;
    if matches!(entry.child.try_wait(), Ok(None)) {
        Some(entry.local_port)
    } else {
        pool.remove(&key);
        None
    }
}

/// Disconnect and clean up a single managed SSH tunnel.
pub fn disconnect_ssh_tunnel(host: &str, port_str: &str, username: &str, password: &str) -> bool {
    let port: u16 = port_str.trim().parse().unwrap_or(22);
    let key = TunnelKey {
        host: host.trim().to_string(),
        port,
        username: username.trim().to_string(),
        password_hash: hash_secret(password),
    };
    if let Ok(mut pool) = TUNNEL_POOL.lock()
        && let Some(mut t) = pool.remove(&key)
    {
        let _ = t.child.kill();
        let _ = t.child.wait();
        return true;
    }
    false
}

/// Disconnect and clean up all managed SSH tunnels.
pub fn disconnect_all_ssh_tunnels() {
    if let Ok(mut pool) = TUNNEL_POOL.lock() {
        for (_, mut t) in pool.drain() {
            let _ = t.child.kill();
            let _ = t.child.wait();
        }
    }
}

/// Parse `~/.ssh/config` content into reusable `SavedProxyPreset` entries for one-click jumpbox import.
pub fn parse_ssh_config_hosts(raw: &str) -> Vec<crate::model::SavedProxyPreset> {
    let mut out = Vec::new();
    let mut cur_alias: Option<String> = None;
    let mut cur_host = String::new();
    let mut cur_port = "22".to_string();
    let mut cur_user = String::new();

    let flush = |out: &mut Vec<crate::model::SavedProxyPreset>,
                 alias: &mut Option<String>,
                 host: &mut String,
                 port: &mut String,
                 user: &mut String| {
        if let Some(name) = alias.take()
            && !name.contains('*')
            && !name.contains('?')
            && !host.is_empty()
        {
            out.push(crate::model::SavedProxyPreset {
                id: crate::model::new_id(),
                name,
                kind: "ssh".to_string(),
                scheme: "ssh".to_string(),
                host: std::mem::take(host),
                port: std::mem::replace(port, "22".to_string()),
                username: std::mem::take(user),
                password: String::new(),
            });
        } else {
            host.clear();
            *port = "22".to_string();
            user.clear();
        }
    };

    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(val) = parts.next() else { continue };
        if key.eq_ignore_ascii_case("Host") {
            flush(
                &mut out,
                &mut cur_alias,
                &mut cur_host,
                &mut cur_port,
                &mut cur_user,
            );
            cur_alias = Some(val.to_string());
        } else if key.eq_ignore_ascii_case("HostName") {
            cur_host = val.to_string();
        } else if key.eq_ignore_ascii_case("Port") {
            cur_port = val.to_string();
        } else if key.eq_ignore_ascii_case("User") {
            cur_user = val.to_string();
        }
    }
    flush(
        &mut out,
        &mut cur_alias,
        &mut cur_host,
        &mut cur_port,
        &mut cur_user,
    );
    out
}

/// Build SSH identity key (`-i`) and `ssh-agent` forwarding (`-A`) arguments (#312).
pub fn build_ssh_key_and_agent_args(
    identity_file: Option<&str>,
    forward_agent: bool,
) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(id_path) = identity_file.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("-i".to_string());
        args.push(id_path.to_string());
        args.push("-o".to_string());
        args.push("IdentitiesOnly=yes".to_string());
    }
    if forward_agent {
        args.push("-A".to_string());
    }
    args
}

/// Build SSH CLI arguments for multi-hop `ProxyJump` (`-J`), `ProxyCommand`, and local port forwarding (`-L`) (#056, #057).
pub fn build_ssh_advanced_args(
    proxy_jump: Option<&str>,
    proxy_command: Option<&str>,
    local_forward: Option<(u16, &str, u16)>,
) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(j) = proxy_jump.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("-J".to_string());
        args.push(j.to_string());
    }
    if let Some(pc) = proxy_command.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("-o".to_string());
        args.push(format!("ProxyCommand={pc}"));
    }
    if let Some((local_port, target_host, target_port)) = local_forward {
        args.push("-L".to_string());
        args.push(format!(
            "127.0.0.1:{local_port}:{target_host}:{target_port}"
        ));
    }
    args
}

/// Safe cross-platform `SSH_ASKPASS` script body (#063):
/// avoids Windows `.cmd` `echo %VAR%` metacharacter corruption (`&|%^`) by using PowerShell `$env:WEPOST_SSH_PASS`.
pub fn generate_safe_askpass_script(is_windows: bool) -> String {
    if is_windows {
        "@echo off\r\npowershell -NoProfile -NonInteractive -Command \"[Console]::Out.Write($env:WEPOST_SSH_PASS)\"\r\n".to_string()
    } else {
        "#!/bin/sh\nprintf '%s\\n' \"$WEPOST_SSH_PASS\"\n".to_string()
    }
}

/// Domain / CIDR proxy routing rule (#059).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyRouteRule {
    pub pattern: String,
    pub target: String,
    #[serde(default = "default_true_rule")]
    pub enabled: bool,
}

fn default_true_rule() -> bool {
    true
}

fn match_ipv4_cidr(ip_str: &str, cidr: &str) -> bool {
    let Some((net_s, prefix_s)) = cidr.split_once('/') else {
        return false;
    };
    let (Ok(ip), Ok(net), Ok(prefix)) = (
        ip_str.parse::<std::net::Ipv4Addr>(),
        net_s.parse::<std::net::Ipv4Addr>(),
        prefix_s.parse::<u32>(),
    ) else {
        return false;
    };
    if prefix > 32 {
        return false;
    }
    let mask = if prefix == 0 {
        0u32
    } else {
        !0u32 << (32 - prefix)
    };
    (u32::from(ip) & mask) == (u32::from(net) & mask)
}

fn match_wildcard_host(host: &str, pattern: &str) -> bool {
    let h = host.to_ascii_lowercase();
    let p = pattern.trim().to_ascii_lowercase();
    if p == "*" {
        return true;
    }
    if let Some(suffix) = p.strip_prefix("*.") {
        return h == suffix || h.ends_with(&format!(".{suffix}"));
    }
    h == p
}

/// Evaluate domain/CIDR routing rules for a target URL (#059).
pub fn match_proxy_route<'a>(url: &str, rules: &'a [ProxyRouteRule]) -> Option<&'a str> {
    let host = reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| url.to_string());
    for rule in rules {
        if !rule.enabled || rule.pattern.trim().is_empty() {
            continue;
        }
        let pat = rule.pattern.trim();
        let hit = if pat.contains('/') {
            match_ipv4_cidr(&host, pat)
        } else {
            match_wildcard_host(&host, pat)
        };
        if hit {
            return Some(rule.target.as_str());
        }
    }
    None
}

/// Resolve a `RequestProxyOverride` dynamically against `saved_proxy_presets` by `profile_id` (#058, #060).
pub fn resolve_live_proxy_override(
    ov: &crate::model::RequestProxyOverride,
    presets: &[crate::model::SavedProxyPreset],
) -> crate::model::RequestProxyOverride {
    let mut resolved = ov.clone();
    if resolved.mode == "inherit" || resolved.mode == "direct" {
        return resolved;
    }
    fn norm_port<'a>(p: &'a str, default_p: &'a str) -> &'a str {
        let t = p.trim();
        if t.is_empty() { default_p } else { t }
    }
    let matched = resolved
        .profile_id
        .as_deref()
        .and_then(|pid| presets.iter().find(|x| x.id == pid))
        .or_else(|| {
            if resolved.mode == "ssh" && !resolved.ssh_host.trim().is_empty() {
                presets.iter().find(|p| {
                    p.kind == "ssh"
                        && p.host.trim() == resolved.ssh_host.trim()
                        && norm_port(&p.port, "22") == norm_port(&resolved.ssh_port, "22")
                        && p.username.trim() == resolved.ssh_username.trim()
                })
            } else if resolved.mode == "proxy" && !resolved.proxy_host.trim().is_empty() {
                presets.iter().find(|p| {
                    p.kind != "ssh"
                        && p.scheme.eq_ignore_ascii_case(resolved.proxy_scheme.trim())
                        && p.host.trim() == resolved.proxy_host.trim()
                        && norm_port(&p.port, "8080") == norm_port(&resolved.proxy_port, "8080")
                })
            } else {
                None
            }
        });
    if let Some(p) = matched {
        resolved.profile_id = Some(p.id.clone());
        if p.kind == "ssh" {
            resolved.mode = "ssh".to_string();
            resolved.ssh_host = p.host.clone();
            resolved.ssh_port = p.port.clone();
            resolved.ssh_username = p.username.clone();
            resolved.ssh_password = p.password.clone();
        } else {
            resolved.mode = "proxy".to_string();
            resolved.proxy_scheme = p.scheme.clone();
            resolved.proxy_host = p.host.clone();
            resolved.proxy_port = p.port.clone();
            resolved.proxy_username = p.username.clone();
            resolved.proxy_password = p.password.clone();
        }
    }
    resolved
}

/// Pure-Rust PAC (`FindProxyForURL`) subset evaluator (#065).
pub fn evaluate_pac_script(pac_script: &str, url: &str, host: &str) -> String {
    let host_l = host.to_ascii_lowercase();
    for line in pac_script.lines() {
        let t = line.trim();
        if t.starts_with("//") || t.is_empty() {
            continue;
        }
        let cond_hit = if let Some(rest) = t.split("dnsDomainIs(").nth(1)
            && let Some(arg_block) = rest.split(')').next()
            && let Some((_, dom_raw)) = arg_block.split_once(',')
        {
            let dom = dom_raw
                .trim()
                .trim_matches(['"', '\''])
                .to_ascii_lowercase();
            host_l == dom.trim_start_matches('.') || host_l.ends_with(&dom)
        } else if let Some(rest) = t.split("shExpMatch(").nth(1)
            && let Some(arg_block) = rest.split(')').next()
            && let Some((_, pat_raw)) = arg_block.split_once(',')
        {
            let pat = pat_raw.trim().trim_matches(['"', '\'']);
            match_wildcard_host(&host_l, pat) || url.contains(pat.trim_matches('*'))
        } else if t.contains("isPlainHostName(") {
            !host_l.contains('.')
        } else {
            false
        };
        if cond_hit && let Some(ret_idx) = t.find("return ") {
            let ret_val = t[ret_idx + 7..]
                .trim()
                .trim_end_matches(';')
                .trim()
                .trim_matches(['"', '\'']);
            if !ret_val.is_empty() {
                return ret_val.to_string();
            }
        }
    }
    for line in pac_script.lines().rev() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("return ") {
            let ret_val = rest
                .trim()
                .trim_end_matches(';')
                .trim()
                .trim_matches(['"', '\'']);
            if !ret_val.is_empty() {
                return ret_val.to_string();
            }
        }
    }
    "DIRECT".to_string()
}

/// Redact passwords from `SavedProxyPreset` list for safe team Git template export (#073).
pub fn redact_presets_for_team_export(
    presets: &[crate::model::SavedProxyPreset],
) -> Vec<crate::model::SavedProxyPreset> {
    presets
        .iter()
        .map(|p| {
            let mut c = p.clone();
            c.password.clear();
            c
        })
        .collect()
}

/// Fallback remote HTTP command builder using `python3` when `curl` is missing on a bastion host (#071).
pub fn build_remote_python_http_fallback(method: &str, url: &str) -> String {
    let m = method.replace('\'', "");
    let u = url.replace('\'', "");
    format!(
        "python3 -c \"import urllib.request; r=urllib.request.urlopen(urllib.request.Request('{u}', method='{m}')); print(r.status); print(r.read().decode('utf-8','replace'))\""
    )
}

/// Async non-blocking wrapper for `ensure_ssh_socks5_tunnel` (#062, #064, #066).
pub async fn ensure_ssh_socks5_tunnel_async(
    host: String,
    port_str: String,
    username: String,
    password: String,
) -> Result<(u16, crate::model::ProxyConfig), String> {
    tokio::task::spawn_blocking(move || {
        ensure_ssh_socks5_tunnel(&host, &port_str, &username, &password)
    })
    .await
    .map_err(|e| format!("异步建立 SSH 隧道任务失败: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_ssh_curl_stderr_strips_banner_and_adds_timeout_hint() {
        let stderr = "Authorized users only. All activities may be monitored and reported.\ncurl: (28) Operation timed out after 30000 milliseconds with 27473 bytes received\n";
        let msg = format_ssh_curl_stderr(stderr, 180, Some(28));
        assert!(!msg.contains("Authorized users only"));
        assert!(msg.contains("180s"));
        assert!(msg.contains("curl: (28)"));
    }

    #[test]
    fn parse_curl_i_response_populates_ai_metrics_and_binary_image_bytes() {
        let sse_raw = concat!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\n",
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"model\":\"gemini-4\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Done\"}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let resp = parse_curl_i_response(
            sse_raw.as_bytes(),
            "https://example.test/v1/messages",
            "POST",
            vec![],
            r#"{"model":"claude-opus-5","stream":true}"#.into(),
            1500,
            "SSH",
        )
        .expect("SSE over SSH curl should parse");
        let ai = resp.ai_metrics.expect("ai_metrics must be populated");
        assert_eq!(ai.provider, "Anthropic");
        assert_eq!(ai.requested_model.as_deref(), Some("claude-opus-5"));
        assert_eq!(ai.model.as_deref(), Some("gemini-4"));
        assert_eq!(ai.content_text, "Done");

        let mut png_raw = b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n\r\n".to_vec();
        let png_bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
        png_raw.extend_from_slice(&png_bytes);
        let img_resp = parse_curl_i_response(
            &png_raw,
            "https://example.test/pic.png",
            "GET",
            vec![],
            String::new(),
            80,
            "SSH",
        )
        .expect("Binary PNG over SSH curl should parse");
        assert_eq!(img_resp.raw_bytes.as_deref(), Some(&png_bytes));
    }

    #[test]
    fn ssh_curl_stream_parser_streams_thinking_and_records_real_ttft() {
        let mut p = SshCurlStreamParser::new(
            "https://example.test/v1/messages",
            "POST",
            vec![],
            r#"{"model":"claude-opus-5","stream":true}"#.into(),
            Some("claude-opus-5".to_string()),
            true,
            "SSH",
        );

        // Chunk 1 (t = 250ms): 100 Continue + 200 OK headers (no standard event-stream CT) + message_start
        let c1 = concat!(
            "HTTP/1.1 100 Continue\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\n",
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"model\":\"gemini-4-neon\",\"usage\":{\"input_tokens\":100}}}\n\n"
        );
        let (ttft1, upd1) = p.push_bytes(c1.as_bytes(), 250);
        assert!(!ttft1);
        assert!(upd1);
        assert!(p.is_recognized_ai());

        // Chunk 2 (t = 900ms): first thinking_delta arrives -> MUST trigger TTFT=900 and live streaming reasoning!
        let c2 = concat!(
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Step 1 reasoning...\"}}\n\n"
        );
        let (ttft2, upd2) = p.push_bytes(c2.as_bytes(), 900);
        assert!(ttft2, "first thinking_delta must trigger TTFT immediately");
        assert!(upd2);
        let partial = p
            .build_partial_response(900)
            .expect("partial live response should be emitted");
        let live_ai = partial.ai_metrics.expect("live ai_metrics present");
        assert!(live_ai.is_streaming);
        assert_eq!(live_ai.ttfb_ms, 250);
        assert_eq!(live_ai.ttft_ms, Some(900));
        assert_eq!(live_ai.reasoning_text, "Step 1 reasoning...");

        // Chunk 3 (t = 4000ms): answer text_delta + message_delta + message_stop
        let c3 = concat!(
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello!\"}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":250}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let (ttft3, _) = p.push_bytes(c3.as_bytes(), 4000);
        assert!(!ttft3);

        let final_resp = p.finalize(6000).expect("finalize should succeed");
        let ai = final_resp.ai_metrics.expect("final ai_metrics present");
        assert!(!ai.is_streaming);
        assert_eq!(ai.ttfb_ms, 250);
        assert_eq!(ai.ttft_ms, Some(900));
        assert_eq!(ai.ttfc_ms, Some(4000));
        assert_eq!(ai.finish_reason.as_deref(), Some("end_turn"));
        assert_eq!(ai.reasoning_text, "Step 1 reasoning...");
        assert_eq!(ai.content_text, "Hello!");
        assert!(ai.tokens_per_sec.is_some());
        assert_eq!(final_resp.timeline.as_ref().unwrap().ttfb_ms, 250);
        assert_eq!(final_resp.timeline.as_ref().unwrap().ttft_ms, Some(900));
    }
}
