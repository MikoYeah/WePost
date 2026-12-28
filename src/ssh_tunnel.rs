//! Zero-dependency native SSH jumpbox engine:
//! 1. Primary path: persistent `ssh -D` local SOCKS5h tunnel (`127.0.0.1:<port>`).
//! 2. Automatic fallback: when the remote `sshd` disables TCP forwarding
//!    (`AllowTcpForwarding no`, common on hardened enterprise Linux servers),
//!    seamlessly relays the HTTP request via `curl` over SSH on the jumpbox.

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
    password_hash: u64,
}

struct ActiveTunnel {
    local_port: u16,
    child: Child,
    stderr_tail: Arc<Mutex<String>>,
}

static TUNNEL_POOL: LazyLock<Mutex<HashMap<TunnelKey, ActiveTunnel>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn hash_secret(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in s.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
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
    #[cfg(windows)]
    let path = std::env::temp_dir().join(format!("wepost-askpass-{pid}-{nanos}.cmd"));
    #[cfg(not(windows))]
    let path = std::env::temp_dir().join(format!("wepost-askpass-{pid}-{nanos}.sh"));

    #[cfg(windows)]
    let body = "@echo off\r\necho %WEPOST_SSH_PASS%\r\n";
    #[cfg(not(windows))]
    let body = "#!/bin/sh\nprintf '%s\\n' \"$WEPOST_SSH_PASS\"\n";

    std::fs::write(&path, body).map_err(|e| format!("创建 SSH 认证脚本失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
    }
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

    let mut cmd = Command::new("ssh");
    cmd.args([
        "-N",
        "-D",
        &format!("127.0.0.1:{local_port}"),
        "-p",
        &port.to_string(),
        "-o",
        "StrictHostKeyChecking=no",
        "-o",
        "UserKnownHostsFile=/dev/null",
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
    for h in &node.headers {
        if !h.enabled || h.key.trim().is_empty() {
            continue;
        }
        let k = resolve_template(h.key.trim(), vars);
        let v = resolve_template(&h.value, vars);
        req_headers_sent.push((k.clone(), v.clone()));
        remote_parts.push("-H".to_string());
        remote_parts.push(sh_single_quote(&format!("{k}: {v}")));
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

    let start = Instant::now();
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-T",
        "-p",
        &port.to_string(),
        "-o",
        "StrictHostKeyChecking=no",
        "-o",
        "UserKnownHostsFile=/dev/null",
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

    Ok(HttpResponseData {
        status,
        status_text,
        headers,
        body,
        formatted_body,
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
        leak_warnings: Vec::new(),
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

/// Disconnect and clean up all managed SSH tunnels.
pub fn disconnect_all_ssh_tunnels() {
    if let Ok(mut pool) = TUNNEL_POOL.lock() {
        for (_, mut t) in pool.drain() {
            let _ = t.child.kill();
            let _ = t.child.wait();
        }
    }
}
