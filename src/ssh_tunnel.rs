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
    let mut remote_parts = vec![
        "curl".to_string(),
        "-sS".to_string(),
        "-i".to_string(),
        "--max-time".to_string(),
        timeout_secs.clamp(5, 120).to_string(),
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

    let body_raw = node
        .body
        .as_deref()
        .map(|b| resolve_template(b, vars))
        .unwrap_or_default();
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

    if has_body && let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(body_raw.as_bytes());
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("SSH 远程转发等待失败: {e}"))?;

    if let Some(ref script) = askpass_path {
        let _ = std::fs::remove_file(script);
    }

    let elapsed_ms = start.elapsed().as_millis() as u64;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let clean = stderr
            .lines()
            .filter(|l| !l.contains("Permanently added") && !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(if clean.is_empty() {
            format!(
                "SSH 远程 curl 执行失败（退出码 {:?}）",
                output.status.code()
            )
        } else {
            format!("SSH 远程转发失败: {clean}")
        });
    }

    parse_curl_i_response(
        &output.stdout,
        &final_url,
        &method,
        req_headers_sent,
        body_raw,
        elapsed_ms,
        &format!("SSH 跳板机直发 ({username}@{host}:{port})"),
    )
}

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

    let body = String::from_utf8_lossy(body_bytes).to_string();
    let size_bytes = body_bytes.len();
    let formatted_body = if content_type.contains("json")
        || body.trim_start().starts_with('{')
        || body.trim_start().starts_with('[')
    {
        format_json_pretty(&body).unwrap_or_else(|_| body.clone())
    } else if content_type.contains("xml") {
        format_xml_pretty(&body).unwrap_or_else(|_| body.clone())
    } else {
        body.clone()
    };

    let cached_json = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .map(Arc::new);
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
        Some(req_body.chars().take(400).collect())
    };

    let leak_warnings = crate::security::audit_response_leaks(&body);

    Ok(HttpResponseData {
        status,
        status_text,
        headers,
        body,
        formatted_body,
        raw_bytes: None,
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
            ttft_ms: None,
            generation_ms: None,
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
        ai_metrics: None,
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
