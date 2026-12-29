//! Pure-Rust native dynamic gRPC engine built directly on `h2` + `tokio-rustls` + `grpc_proto`.
//! Zero external `grpcurl` or `protoc` binaries required. Supports:
//! - Plaintext HTTP/2 (`h2c`) and TLS (`ALPN: h2`) with certificate verification control
//! - `.proto` local schema parsing (including relative imports, nested messages, maps, enums)
//! - Live gRPC Server Reflection (`grpc.reflection.v1` + automatic `v1alpha` fallback)
//! - Unary, Client Streaming (concatenated JSON objects), and Server Streaming responses
//! - Schemaless raw Protobuf wire decoding fallback when reflection and `.proto` are unavailable

use crate::grpc_proto::{
    MAX_GRPC_FRAME_BYTES, ProtoSchema, decode_grpc_frames, decode_varint, decode_wire_to_json,
    encode_grpc_frame, encode_json_to_wire, encode_string_field, grpc_status_name,
    parse_file_descriptor_proto_with_deps, parse_proto_to_schema, read_length_delimited,
    skip_wire_field,
};
use crate::model::{AuthConfig, HttpResponseData, RequestTimeline};
use crate::realtime::{EventDir, RealtimeEvent, now_hms};
use bytes::{Buf, Bytes};
use http::header::{HeaderName, HeaderValue};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub struct GrpcMethodDef {
    pub service: String,
    pub method: String,
    pub full_name: String, // e.g. "pkg.UserService/GetUser"
    pub request_type: String,
    pub response_type: String,
    pub sample_json: String,
}

/// Pure-Rust `.proto` parser returning discovered RPC methods with sample JSON templates.
pub fn parse_proto_content(content: &str) -> Vec<GrpcMethodDef> {
    let schema = parse_proto_to_schema(content, None);
    schema_to_method_defs(&schema)
}

pub fn schema_to_method_defs(schema: &ProtoSchema) -> Vec<GrpcMethodDef> {
    schema
        .methods
        .iter()
        .map(|m| {
            let sample = if schema.resolve_message(&m.input_type).is_some() {
                schema.build_sample_json(&m.input_type)
            } else {
                "{\n  \n}".to_string()
            };
            GrpcMethodDef {
                service: m.service.clone(),
                method: m.method.clone(),
                full_name: m.full_name.clone(),
                request_type: m.input_type.clone(),
                response_type: m.output_type.clone(),
                sample_json: sample,
            }
        })
        .collect()
}

fn strip_target_path(rest: &str) -> String {
    rest.split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Normalize a gRPC target URL into `(host:port, use_tls)`.
/// Explicit `grpcs://`/`https://` always enables TLS; `grpc://`/`http://` always uses plaintext;
/// `force_plaintext` applies only to schemeless targets. URL paths after `host:port` are stripped.
pub fn normalize_grpc_target(raw_url: &str, force_plaintext: bool) -> (String, bool) {
    let trimmed = raw_url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("grpcs://") || lower.starts_with("https://") {
        (strip_target_path(&trimmed[8..]), true)
    } else if lower.starts_with("grpc://") || lower.starts_with("http://") {
        (strip_target_path(&trimmed[7..]), false)
    } else {
        (strip_target_path(trimmed), !force_plaintext)
    }
}

fn split_host_and_port(target: &str, use_tls: bool) -> (String, u16) {
    if let Some(rest) = target.strip_prefix('[')
        && let Some((host, after)) = rest.split_once(']')
    {
        let port = after
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(if use_tls { 443 } else { 50051 });
        return (host.to_string(), port);
    }
    if let Some((host, port_s)) = target.rsplit_once(':')
        && let Ok(port) = port_s.parse::<u16>()
    {
        return (host.to_string(), port);
    }
    (target.to_string(), if use_tls { 443 } else { 50051 })
}

/// Append gRPC metadata headers derived from `AuthConfig` (Bearer / Basic / API Key),
/// avoiding duplicate `authorization` headers.
pub fn apply_grpc_auth_headers(
    auth: Option<&AuthConfig>,
    vars: &HashMap<String, String>,
    headers: &mut Vec<(String, String)>,
) {
    let Some(auth) = auth else {
        return;
    };
    let has_auth = headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("authorization"));
    let resolve = |s: &str| crate::http_engine::resolve_template(s, vars);

    match auth.auth_type.as_str() {
        "bearer" if !has_auth => {
            let tok = resolve(auth.token.as_deref().unwrap_or(""));
            if !tok.trim().is_empty() {
                headers.push((
                    "authorization".to_string(),
                    format!("Bearer {}", tok.trim()),
                ));
            }
        }
        "basic" if !has_auth => {
            let u = resolve(auth.username.as_deref().unwrap_or(""));
            let p = resolve(auth.password.as_deref().unwrap_or(""));
            let enc = crate::toolbox::base64_encode(format!("{u}:{p}").as_bytes());
            headers.push(("authorization".to_string(), format!("Basic {enc}")));
        }
        "apikey" if auth.api_key_in.as_deref() != Some("query") => {
            let k = resolve(auth.api_key_name.as_deref().unwrap_or("x-api-key"));
            let v = resolve(auth.api_key_value.as_deref().unwrap_or(""));
            if !k.trim().is_empty()
                && !headers
                    .iter()
                    .any(|(hk, _)| hk.eq_ignore_ascii_case(k.trim()))
            {
                headers.push((k.trim().to_string(), v));
            }
        }
        _ => {}
    }
}

/// Pretty-print single JSON or concatenated multi-object streaming JSON.
fn format_grpc_json_output(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return body.to_string();
    }
    let stream = serde_json::Deserializer::from_str(trimmed).into_iter::<serde_json::Value>();
    let mut formatted_items = Vec::new();
    for item in stream {
        match item {
            Ok(v) => {
                if let Ok(pretty) = serde_json::to_string_pretty(&v) {
                    formatted_items.push(pretty);
                } else {
                    return body.to_string();
                }
            }
            Err(_) => {
                return body.to_string();
            }
        }
    }
    if formatted_items.is_empty() {
        body.to_string()
    } else {
        formatted_items.join("\n")
    }
}

// ---------------------------------------------------------------------------
// Native HTTP/2 Connection (h2c + rustls TLS with ALPN `h2`)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct NoVerifyCert;

impl rustls::client::danger::ServerCertVerifier for NoVerifyCert {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls_pki_types::CertificateDer<'_>,
        _intermediates: &[rustls_pki_types::CertificateDer<'_>],
        _server_name: &rustls_pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls_pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls_pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls_pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    #[allow(deprecated)]
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Extract DER byte blocks from a PEM string matching a label suffix (e.g. `"CERTIFICATE"`, `"PRIVATE KEY"`).
fn extract_pem_der_blocks(pem: &str, label_contains: &str) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut in_block = false;
    let mut b64 = String::new();
    for line in pem.lines() {
        let t = line.trim();
        if t.starts_with("-----BEGIN ") && t.contains(label_contains) {
            in_block = true;
            b64.clear();
        } else if t.starts_with("-----END ") && in_block {
            in_block = false;
            if let Ok(der) = crate::toolbox::base64_decode(&b64)
                && !der.is_empty()
            {
                out.push(der);
            }
            b64.clear();
        } else if in_block {
            b64.push_str(t);
        }
    }
    out
}

/// Build a shared `rustls::ClientConfig` honoring `verify_ssl`, optional `WEPOST_CA_CERT_PEM`
/// (custom enterprise root CA bundle), and optional mTLS (`WEPOST_CLIENT_CERT_PEM` + `WEPOST_CLIENT_KEY_PEM`).
#[allow(deprecated)]
pub fn build_tls_client_config_with_alpn(
    verify_ssl: bool,
    alpn: Vec<Vec<u8>>,
) -> rustls::ClientConfig {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut root_store =
        rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Ok(ca_path) = std::env::var("WEPOST_CA_CERT_PEM")
        && !ca_path.trim().is_empty()
        && let Ok(pem) = std::fs::read_to_string(ca_path.trim())
    {
        for der in extract_pem_der_blocks(&pem, "CERTIFICATE") {
            let _ = root_store.add(rustls_pki_types::CertificateDer::from(der));
        }
    }

    let client_auth: Option<(
        Vec<rustls_pki_types::CertificateDer<'static>>,
        rustls_pki_types::PrivateKeyDer<'static>,
    )> = std::env::var("WEPOST_CLIENT_CERT_PEM")
        .ok()
        .filter(|p| !p.trim().is_empty())
        .and_then(|cert_path| {
            let cert_pem = std::fs::read_to_string(cert_path.trim()).ok()?;
            let key_path = std::env::var("WEPOST_CLIENT_KEY_PEM")
                .ok()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or(cert_path);
            let key_pem = std::fs::read_to_string(key_path.trim()).ok()?;
            let certs: Vec<_> = extract_pem_der_blocks(&cert_pem, "CERTIFICATE")
                .into_iter()
                .map(rustls_pki_types::CertificateDer::from)
                .collect();
            if certs.is_empty() {
                return None;
            }
            let key = if let Some(der) = extract_pem_der_blocks(&key_pem, "RSA PRIVATE KEY")
                .into_iter()
                .next()
            {
                rustls_pki_types::PrivateKeyDer::Pkcs1(der.into())
            } else if let Some(der) = extract_pem_der_blocks(&key_pem, "EC PRIVATE KEY")
                .into_iter()
                .next()
            {
                rustls_pki_types::PrivateKeyDer::Sec1(der.into())
            } else if let Some(der) = extract_pem_der_blocks(&key_pem, "PRIVATE KEY")
                .into_iter()
                .next()
            {
                rustls_pki_types::PrivateKeyDer::Pkcs8(der.into())
            } else {
                return None;
            };
            Some((certs, key))
        });

    let base_builder = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring TLS protocol versions");

    let mut cfg = if verify_ssl {
        let with_roots = base_builder.with_root_certificates(root_store);
        if let Some((certs, key)) = client_auth {
            with_roots
                .with_client_auth_cert(certs, key)
                .unwrap_or_else(|_| {
                    let p2 = Arc::new(rustls::crypto::ring::default_provider());
                    let r2 = rustls::RootCertStore::from_iter(
                        webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
                    );
                    rustls::ClientConfig::builder_with_provider(p2)
                        .with_safe_default_protocol_versions()
                        .expect("ring TLS protocol versions")
                        .with_root_certificates(r2)
                        .with_no_client_auth()
                })
        } else {
            with_roots.with_no_client_auth()
        }
    } else {
        let with_no_verify = base_builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerifyCert));
        if let Some((certs, key)) = client_auth {
            with_no_verify
                .with_client_auth_cert(certs, key)
                .unwrap_or_else(|_| {
                    let p2 = Arc::new(rustls::crypto::ring::default_provider());
                    rustls::ClientConfig::builder_with_provider(p2)
                        .with_safe_default_protocol_versions()
                        .expect("ring TLS protocol versions")
                        .dangerous()
                        .with_custom_certificate_verifier(Arc::new(NoVerifyCert))
                        .with_no_client_auth()
                })
        } else {
            with_no_verify.with_no_client_auth()
        }
    };
    cfg.alpn_protocols = alpn;
    cfg
}

fn build_tls_client_config(verify_ssl: bool) -> rustls::ClientConfig {
    build_tls_client_config_with_alpn(verify_ssl, vec![b"h2".to_vec()])
}

/// Parse a proxy URL (`http://[user:pass@]host:port` or `socks5[h]://[user:pass@]host:port`).
fn parse_proxy_endpoint(
    raw: &str,
) -> Result<(String, String, u16, Option<(String, String)>), String> {
    let trimmed = raw.trim();
    let (scheme, rest) = trimmed
        .split_once("://")
        .map(|(s, r)| (s.to_ascii_lowercase(), r))
        .unwrap_or(("http".to_string(), trimmed));
    let authority = rest.split('/').next().unwrap_or(rest);
    let (auth, hostport) = if let Some((uinfo, hp)) = authority.rsplit_once('@') {
        let (u, p) = uinfo.split_once(':').unwrap_or((uinfo, ""));
        (Some((u.to_string(), p.to_string())), hp)
    } else {
        (None, authority)
    };
    let default_port = if scheme.starts_with("socks") {
        1080
    } else {
        8080
    };
    let (host, port) = if let Some(stripped) = hostport.strip_prefix('[')
        && let Some((h, after)) = stripped.split_once(']')
    {
        let p = after
            .strip_prefix(':')
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(default_port);
        (h.to_string(), p)
    } else if let Some((h, p_s)) = hostport.rsplit_once(':')
        && let Ok(p) = p_s.parse::<u16>()
    {
        (h.to_string(), p)
    } else {
        (hostport.to_string(), default_port)
    };
    if host.is_empty() {
        return Err(format!("无效代理地址: {raw}"));
    }
    Ok((scheme, host, port, auth))
}

/// Establish a TCP connection to `(target_host, target_port)` directly or via an
/// HTTP `CONNECT` / `SOCKS5h` proxy (including local SSH dynamic SOCKS5 tunnels).
pub async fn connect_tcp_via_proxy(
    target_host: &str,
    target_port: u16,
    proxy_url: Option<&str>,
) -> Result<TcpStream, String> {
    let Some(proxy_raw) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) else {
        let addr = format!("{target_host}:{target_port}");
        let tcp = tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(&addr))
            .await
            .map_err(|_| format!("连接服务超时: {addr}"))?
            .map_err(|e| format!("连接服务失败 ({addr}): {e}"))?;
        let _ = tcp.set_nodelay(true);
        return Ok(tcp);
    };

    let (scheme, phost, pport, auth) = parse_proxy_endpoint(proxy_raw)?;
    let paddr = format!("{phost}:{pport}");
    let mut tcp = tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(&paddr))
        .await
        .map_err(|_| format!("连接代理超时: {paddr}"))?
        .map_err(|e| format!("连接代理失败 ({paddr}): {e}"))?;
    let _ = tcp.set_nodelay(true);

    if scheme.starts_with("socks5") {
        // RFC 1928 SOCKS5h handshake (remote DNS resolution via ATYP=0x03)
        let methods: Vec<u8> = if auth.is_some() {
            vec![0x05, 0x02, 0x00, 0x02]
        } else {
            vec![0x05, 0x01, 0x00]
        };
        tcp.write_all(&methods)
            .await
            .map_err(|e| format!("SOCKS5 握手发送失败: {e}"))?;
        let mut greeting_resp = [0u8; 2];
        tcp.read_exact(&mut greeting_resp)
            .await
            .map_err(|e| format!("SOCKS5 握手响应失败: {e}"))?;
        if greeting_resp[0] != 0x05 {
            return Err("SOCKS5 协议版本不匹配".to_string());
        }
        if greeting_resp[1] == 0x02 {
            let (u, p) = auth.ok_or_else(|| "SOCKS5 代理需要用户名/密码认证".to_string())?;
            let ub = u.as_bytes();
            let pb = p.as_bytes();
            if ub.len() > 255 || pb.len() > 255 {
                return Err("SOCKS5 认证凭据过长".to_string());
            }
            let mut auth_req = Vec::with_capacity(3 + ub.len() + pb.len());
            auth_req.push(0x01);
            auth_req.push(ub.len() as u8);
            auth_req.extend_from_slice(ub);
            auth_req.push(pb.len() as u8);
            auth_req.extend_from_slice(pb);
            tcp.write_all(&auth_req)
                .await
                .map_err(|e| format!("SOCKS5 认证发送失败: {e}"))?;
            let mut auth_resp = [0u8; 2];
            tcp.read_exact(&mut auth_resp)
                .await
                .map_err(|e| format!("SOCKS5 认证响应失败: {e}"))?;
            if auth_resp[1] != 0x00 {
                return Err("SOCKS5 代理用户名或密码认证失败".to_string());
            }
        } else if greeting_resp[1] != 0x00 {
            return Err(format!(
                "SOCKS5 不支持的认证方式: 0x{:02x}",
                greeting_resp[1]
            ));
        }

        let hb = target_host.as_bytes();
        if hb.len() > 255 {
            return Err("目标主机名过长".to_string());
        }
        let mut req = Vec::with_capacity(7 + hb.len());
        req.extend_from_slice(&[0x05, 0x01, 0x00, 0x03, hb.len() as u8]);
        req.extend_from_slice(hb);
        req.extend_from_slice(&target_port.to_be_bytes());
        tcp.write_all(&req)
            .await
            .map_err(|e| format!("SOCKS5 CONNECT 发送失败: {e}"))?;
        let mut head = [0u8; 4];
        tcp.read_exact(&mut head)
            .await
            .map_err(|e| format!("SOCKS5 CONNECT 响应失败: {e}"))?;
        if head[1] != 0x00 {
            return Err(format!("SOCKS5 CONNECT 失败 (code=0x{:02x})", head[1]));
        }
        let skip_len = match head[3] {
            0x01 => 4 + 2,
            0x04 => 16 + 2,
            0x03 => {
                let mut l = [0u8; 1];
                tcp.read_exact(&mut l)
                    .await
                    .map_err(|e| format!("SOCKS5 读取绑定域名长度失败: {e}"))?;
                l[0] as usize + 2
            }
            other => return Err(format!("SOCKS5 未知 ATYP: 0x{other:02x}")),
        };
        let mut discard = vec![0u8; skip_len];
        tcp.read_exact(&mut discard)
            .await
            .map_err(|e| format!("SOCKS5 读取绑定地址失败: {e}"))?;
        Ok(tcp)
    } else {
        // HTTP CONNECT tunnel
        let mut req = format!(
            "CONNECT {target_host}:{target_port} HTTP/1.1\r\nHost: {target_host}:{target_port}\r\nProxy-Connection: Keep-Alive\r\n"
        );
        if let Some((u, p)) = auth {
            let b64 = crate::toolbox::base64_encode(format!("{u}:{p}").as_bytes());
            req.push_str(&format!("Proxy-Authorization: Basic {b64}\r\n"));
        }
        req.push_str("\r\n");
        tcp.write_all(req.as_bytes())
            .await
            .map_err(|e| format!("HTTP CONNECT 发送失败: {e}"))?;
        let mut resp_buf = Vec::with_capacity(512);
        let mut byte = [0u8; 1];
        while resp_buf.len() < 8192 {
            tcp.read_exact(&mut byte)
                .await
                .map_err(|e| format!("HTTP CONNECT 读取响应失败: {e}"))?;
            resp_buf.push(byte[0]);
            if resp_buf.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let header_str = String::from_utf8_lossy(&resp_buf);
        let first_line = header_str.lines().next().unwrap_or("");
        if !first_line.contains(" 200") {
            return Err(format!("HTTP CONNECT 隧道建立失败: {first_line}"));
        }
        Ok(tcp)
    }
}

async fn connect_h2(
    target: &str,
    use_tls: bool,
    verify_ssl: bool,
) -> Result<(h2::client::SendRequest<Bytes>, String), String> {
    connect_h2_with_proxy(target, use_tls, verify_ssl, None).await
}

async fn connect_h2_with_proxy(
    target: &str,
    use_tls: bool,
    verify_ssl: bool,
    proxy_url: Option<&str>,
) -> Result<(h2::client::SendRequest<Bytes>, String), String> {
    let (host, port) = split_host_and_port(target, use_tls);
    if host.is_empty() {
        return Err("gRPC 主机名为空".to_string());
    }
    let tcp = connect_tcp_via_proxy(&host, port, proxy_url).await?;

    let authority = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };

    if use_tls {
        let tls_cfg = Arc::new(build_tls_client_config(verify_ssl));
        let connector = tokio_rustls::TlsConnector::from(tls_cfg);
        let server_name = rustls_pki_types::ServerName::try_from(host.clone())
            .map_err(|_| format!("无效 TLS 主机名: {host}"))?;
        let tls_stream =
            tokio::time::timeout(Duration::from_secs(10), connector.connect(server_name, tcp))
                .await
                .map_err(|_| format!("gRPC TLS 握手超时: {host}"))?
                .map_err(|e| format!("gRPC TLS 握手失败 ({host}): {e}"))?;

        let (send_req, conn) = h2::client::handshake(tls_stream)
            .await
            .map_err(|e| format!("HTTP/2 TLS 握手失败: {e}"))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        Ok((send_req, authority))
    } else {
        let (send_req, conn) = h2::client::handshake(tcp)
            .await
            .map_err(|e| format!("HTTP/2 h2c 握手失败: {e}"))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        Ok((send_req, authority))
    }
}

struct RawGrpcResponse {
    frames: Vec<Vec<u8>>,
    grpc_status: i32,
    grpc_message: String,
    headers: Vec<(String, String)>,
}

fn percent_decode_grpc_msg(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex_b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(hex_b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

async fn send_h2_grpc_call(
    client: &mut h2::client::SendRequest<Bytes>,
    scheme: &str,
    authority: &str,
    path: &str,
    custom_headers: &[(String, String)],
    req_frames: Vec<Bytes>,
) -> Result<RawGrpcResponse, String> {
    let mut ready_client = client
        .clone()
        .ready()
        .await
        .map_err(|e| format!("HTTP/2 连接不可用: {e}"))?;
    let uri = format!("{scheme}://{authority}{path}");
    let mut req_builder = http::Request::builder()
        .method("POST")
        .uri(&uri)
        .header("content-type", "application/grpc")
        .header("te", "trailers")
        .header("grpc-accept-encoding", "identity,gzip")
        .header(
            "user-agent",
            concat!("WePost-gRPC/", env!("CARGO_PKG_VERSION")),
        );

    for (k, v) in custom_headers {
        let kl = k.trim().to_ascii_lowercase();
        if matches!(
            kl.as_str(),
            "host" | "content-type" | "content-length" | "te" | "connection" | ":method" | ":path"
        ) || kl.is_empty()
        {
            continue;
        }
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(kl.as_bytes()),
            HeaderValue::from_str(v.trim()),
        ) {
            req_builder = req_builder.header(hn, hv);
        }
    }

    let request = req_builder
        .body(())
        .map_err(|e| format!("构造 gRPC HTTP/2 请求失败: {e}"))?;
    let (resp_fut, mut send_stream) = ready_client
        .send_request(request, req_frames.is_empty())
        .map_err(|e| format!("发送 gRPC 请求失败: {e}"))?;

    let total_frames = req_frames.len();
    for (idx, frame) in req_frames.into_iter().enumerate() {
        let is_last = idx + 1 == total_frames;
        send_stream
            .send_data(frame, is_last)
            .map_err(|e| format!("发送 gRPC 请求帧失败: {e}"))?;
    }

    let response = tokio::time::timeout(Duration::from_secs(30), resp_fut)
        .await
        .map_err(|_| "等待 gRPC 响应超时 (30s)".to_string())?
        .map_err(|e| format!("接收 gRPC 响应头失败: {e}"))?;

    let mut resp_headers: Vec<(String, String)> = Vec::new();
    let mut grpc_status: Option<i32> = None;
    let mut grpc_message = String::new();
    for (k, v) in response.headers() {
        let val_s = String::from_utf8_lossy(v.as_bytes()).to_string();
        if k.as_str() == "grpc-status" {
            grpc_status = val_s.trim().parse::<i32>().ok();
        } else if k.as_str() == "grpc-message" {
            grpc_message = percent_decode_grpc_msg(&val_s);
        }
        resp_headers.push((k.as_str().to_string(), val_s));
    }

    let mut body_stream = response.into_body();
    let mut raw_buf: Vec<u8> = Vec::new();
    while let Some(chunk_res) = tokio::time::timeout(Duration::from_secs(30), body_stream.data())
        .await
        .map_err(|_| "读取 gRPC 响应流超时 (30s)".to_string())?
    {
        let chunk = chunk_res.map_err(|e| format!("读取 gRPC 响应帧失败: {e}"))?;
        let chunk_len = chunk.len();
        if raw_buf.len().saturating_add(chunk_len) > MAX_GRPC_FRAME_BYTES {
            return Err("gRPC 响应总大小超过 16MB 安全上限".to_string());
        }
        raw_buf.extend_from_slice(chunk.chunk());
        let _ = body_stream.flow_control().release_capacity(chunk_len);
    }

    if let Ok(Some(trailers)) = body_stream.trailers().await {
        for (k, v) in trailers.iter() {
            let val_s = String::from_utf8_lossy(v.as_bytes()).to_string();
            if k.as_str() == "grpc-status" {
                grpc_status = val_s.trim().parse::<i32>().ok();
            } else if k.as_str() == "grpc-message" {
                grpc_message = percent_decode_grpc_msg(&val_s);
            }
            resp_headers.push((format!("trailer:{k}"), val_s));
        }
    }

    let frames = decode_grpc_frames(&raw_buf, MAX_GRPC_FRAME_BYTES)?;
    Ok(RawGrpcResponse {
        frames,
        grpc_status: grpc_status.unwrap_or(0),
        grpc_message,
        headers: resp_headers,
    })
}

// ---------------------------------------------------------------------------
// Native gRPC Server Reflection (`v1` + automatic `v1alpha` fallback)
// ---------------------------------------------------------------------------

const REFLECTION_V1_PATH: &str = "/grpc.reflection.v1.ServerReflection/ServerReflectionInfo";
const REFLECTION_V1ALPHA_PATH: &str =
    "/grpc.reflection.v1alpha.ServerReflection/ServerReflectionInfo";

fn encode_reflection_list_services() -> Bytes {
    // ServerReflectionRequest.list_services = field 7 (string)
    let mut msg = Vec::new();
    encode_string_field(7, "*", &mut msg);
    Bytes::from(encode_grpc_frame(&msg))
}

fn encode_reflection_file_by_filename(filename: &str) -> Bytes {
    // ServerReflectionRequest.file_by_filename = field 3 (string)
    let mut msg = Vec::new();
    encode_string_field(3, filename, &mut msg);
    Bytes::from(encode_grpc_frame(&msg))
}

fn encode_reflection_file_containing_symbol(symbol: &str) -> Bytes {
    // ServerReflectionRequest.file_containing_symbol = field 4 (string)
    let mut msg = Vec::new();
    encode_string_field(4, symbol, &mut msg);
    Bytes::from(encode_grpc_frame(&msg))
}

fn parse_reflection_services(frame: &[u8]) -> Result<Vec<String>, String> {
    let mut services = Vec::new();
    let mut pos = 0usize;
    while pos < frame.len() {
        let tag = decode_varint(frame, &mut pos)?;
        match (tag >> 3, tag & 0x7) {
            (6, 2) => {
                // list_services_response = field 6
                let lb = read_length_delimited(frame, &mut pos)?;
                let mut lp = 0usize;
                while lp < lb.len() {
                    let lt = decode_varint(lb, &mut lp)?;
                    match (lt >> 3, lt & 0x7) {
                        (1, 2) => {
                            // service = field 1 (ServiceResponse { name = 1 })
                            let sb = read_length_delimited(lb, &mut lp)?;
                            let mut sp = 0usize;
                            while sp < sb.len() {
                                let st = decode_varint(sb, &mut sp)?;
                                match (st >> 3, st & 0x7) {
                                    (1, 2) => {
                                        let name = String::from_utf8_lossy(read_length_delimited(
                                            sb, &mut sp,
                                        )?)
                                        .to_string();
                                        if !name.is_empty() && !name.starts_with("grpc.reflection.")
                                        {
                                            services.push(name);
                                        }
                                    }
                                    _ => skip_wire_field(sb, &mut sp, st & 0x7)?,
                                }
                            }
                        }
                        _ => skip_wire_field(lb, &mut lp, lt & 0x7)?,
                    }
                }
            }
            _ => skip_wire_field(frame, &mut pos, tag & 0x7)?,
        }
    }
    Ok(services)
}

fn parse_reflection_file_descriptors(frame: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut fds = Vec::new();
    let mut pos = 0usize;
    while pos < frame.len() {
        let tag = decode_varint(frame, &mut pos)?;
        match (tag >> 3, tag & 0x7) {
            (4, 2) => {
                // file_descriptor_response = field 4
                let rb = read_length_delimited(frame, &mut pos)?;
                let mut rp = 0usize;
                while rp < rb.len() {
                    let rt = decode_varint(rb, &mut rp)?;
                    match (rt >> 3, rt & 0x7) {
                        (1, 2) => fds.push(read_length_delimited(rb, &mut rp)?.to_vec()),
                        _ => skip_wire_field(rb, &mut rp, rt & 0x7)?,
                    }
                }
            }
            _ => skip_wire_field(frame, &mut pos, tag & 0x7)?,
        }
    }
    Ok(fds)
}

async fn reflection_call_with_fallback(
    client: &mut h2::client::SendRequest<Bytes>,
    scheme: &str,
    authority: &str,
    frame: Bytes,
) -> Result<RawGrpcResponse, String> {
    let resp = send_h2_grpc_call(
        client,
        scheme,
        authority,
        REFLECTION_V1_PATH,
        &[],
        vec![frame.clone()],
    )
    .await?;
    if resp.grpc_status == 12 {
        return send_h2_grpc_call(
            client,
            scheme,
            authority,
            REFLECTION_V1ALPHA_PATH,
            &[],
            vec![frame],
        )
        .await;
    }
    Ok(resp)
}

async fn fetch_schema_for_symbol(
    client: &mut h2::client::SendRequest<Bytes>,
    scheme: &str,
    authority: &str,
    symbol: &str,
    schema: &mut ProtoSchema,
) -> Result<(), String> {
    let resp = reflection_call_with_fallback(
        client,
        scheme,
        authority,
        encode_reflection_file_containing_symbol(symbol),
    )
    .await?;
    if resp.grpc_status != 0 {
        return Err(format!(
            "gRPC 反射获取 Descriptor 失败: {} ({})",
            grpc_status_name(resp.grpc_status),
            resp.grpc_message
        ));
    }
    let mut visited: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    for frame in &resp.frames {
        for fd_bytes in parse_reflection_file_descriptors(frame)? {
            if let Ok(deps) = parse_file_descriptor_proto_with_deps(&fd_bytes, schema) {
                for dep in deps {
                    if visited.insert(dep.clone()) {
                        queue.push_back(dep);
                    }
                }
            }
        }
    }
    // Recursively fetch all imported `.proto` dependencies via `file_by_filename` (field 3)
    let mut fetched = 0usize;
    while let Some(dep_file) = queue.pop_front() {
        if fetched >= 64 {
            break;
        }
        fetched += 1;
        if let Ok(dep_resp) = reflection_call_with_fallback(
            client,
            scheme,
            authority,
            encode_reflection_file_by_filename(&dep_file),
        )
        .await
            && dep_resp.grpc_status == 0
        {
            for frame in &dep_resp.frames {
                if let Ok(fds) = parse_reflection_file_descriptors(frame) {
                    for fd_bytes in fds {
                        if let Ok(sub_deps) =
                            parse_file_descriptor_proto_with_deps(&fd_bytes, schema)
                        {
                            for sd in sub_deps {
                                if visited.insert(sd.clone()) {
                                    queue.push_back(sd);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    schema.finalize();
    Ok(())
}

/// Pure-Rust native Server Reflection discovering services, methods, and sample JSON payloads.
pub async fn reflect_grpc_services_async(
    raw_url: &str,
    plaintext: bool,
    verify_ssl: bool,
) -> Result<Vec<GrpcMethodDef>, String> {
    let (target, use_tls) = normalize_grpc_target(raw_url, plaintext);
    if target.is_empty() {
        return Err("请先输入 gRPC 服务地址（例如 localhost:50051）".to_string());
    }
    let scheme = if use_tls { "https" } else { "http" };
    let (mut client, authority) = connect_h2(&target, use_tls, verify_ssl).await?;

    let list_resp = reflection_call_with_fallback(
        &mut client,
        scheme,
        &authority,
        encode_reflection_list_services(),
    )
    .await?;
    if list_resp.grpc_status != 0 {
        return Err(format!(
            "gRPC Server Reflection 失败 [{}]: {}",
            grpc_status_name(list_resp.grpc_status),
            list_resp.grpc_message
        ));
    }

    let mut services = Vec::new();
    for frame in &list_resp.frames {
        services.extend(parse_reflection_services(frame)?);
    }
    let mut schema = ProtoSchema::default();
    for svc in &services {
        let _ = fetch_schema_for_symbol(&mut client, scheme, &authority, svc, &mut schema).await;
    }

    let methods = schema_to_method_defs(&schema);
    if !methods.is_empty() {
        Ok(methods)
    } else {
        Ok(services
            .into_iter()
            .map(|svc| GrpcMethodDef {
                full_name: svc.clone(),
                service: svc,
                method: String::new(),
                request_type: String::new(),
                response_type: String::new(),
                sample_json: "{\n  \n}".to_string(),
            })
            .collect())
    }
}

/// Sync wrapper kept for backwards compatibility (uses pure-Rust native HTTP/2, zero `grpcurl`).
pub fn reflect_grpc_services(raw_url: &str, plaintext: bool) -> Result<Vec<String>, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("初始化 Tokio 运行时失败: {e}"))?;
    let defs = rt.block_on(reflect_grpc_services_async(raw_url, plaintext, true))?;
    Ok(defs.into_iter().map(|d| d.full_name).collect())
}

// ---------------------------------------------------------------------------
// Native gRPC Call Execution (Unary, Client/Server Streaming)
// ---------------------------------------------------------------------------

pub async fn execute_grpc_request(
    raw_url: String,
    service_method: String,
    proto_path: Option<String>,
    plaintext: bool,
    headers: Vec<(String, String)>,
    body_json: String,
) -> Result<HttpResponseData, String> {
    execute_grpc_request_with_options(
        raw_url,
        service_method,
        proto_path,
        plaintext,
        headers,
        body_json,
        None,
        HashMap::new(),
        true,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn execute_grpc_request_with_auth(
    raw_url: String,
    service_method: String,
    proto_path: Option<String>,
    plaintext: bool,
    headers: Vec<(String, String)>,
    body_json: String,
    auth: Option<AuthConfig>,
    vars: HashMap<String, String>,
) -> Result<HttpResponseData, String> {
    execute_grpc_request_with_options(
        raw_url,
        service_method,
        proto_path,
        plaintext,
        headers,
        body_json,
        auth,
        vars,
        true,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn execute_grpc_request_with_options(
    raw_url: String,
    service_method: String,
    proto_path: Option<String>,
    plaintext: bool,
    headers: Vec<(String, String)>,
    body_json: String,
    auth: Option<AuthConfig>,
    vars: HashMap<String, String>,
    verify_ssl: bool,
) -> Result<HttpResponseData, String> {
    execute_grpc_request_with_proxy(
        raw_url,
        service_method,
        proto_path,
        plaintext,
        headers,
        body_json,
        auth,
        vars,
        verify_ssl,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn execute_grpc_request_with_proxy(
    raw_url: String,
    service_method: String,
    proto_path: Option<String>,
    plaintext: bool,
    mut headers: Vec<(String, String)>,
    body_json: String,
    auth: Option<AuthConfig>,
    vars: HashMap<String, String>,
    verify_ssl: bool,
    proxy_url: Option<String>,
) -> Result<HttpResponseData, String> {
    let start = Instant::now();
    let (target, use_tls) = normalize_grpc_target(&raw_url, plaintext);
    if target.is_empty() {
        return Err("请填写 gRPC 服务地址（如 localhost:50051）".to_string());
    }
    let method_clean = service_method.trim().trim_start_matches('/').to_string();
    let Some((svc_name, _)) = method_clean.split_once('/') else {
        return Err("请填写完整 gRPC 服务方法（如 pkg.UserService/GetUser）".to_string());
    };

    apply_grpc_auth_headers(auth.as_ref(), &vars, &mut headers);

    let scheme = if use_tls { "https" } else { "http" };
    let (mut client, authority) =
        connect_h2_with_proxy(&target, use_tls, verify_ssl, proxy_url.as_deref()).await?;

    // 1. Load ProtoSchema from local `.proto` OR via live Server Reflection (best-effort)
    let mut schema = ProtoSchema::default();
    let mut schema_source = "schemaless";
    if let Some(pp) = proto_path.as_deref()
        && !pp.trim().is_empty()
    {
        let p = Path::new(pp.trim());
        let content = std::fs::read_to_string(p)
            .map_err(|e| format!("读取 .proto 文件失败 ({}): {e}", p.display()))?;
        schema = parse_proto_to_schema(&content, p.parent());
        schema_source = "local .proto";
    } else if fetch_schema_for_symbol(&mut client, scheme, &authority, svc_name, &mut schema)
        .await
        .is_ok()
    {
        schema_source = "Server Reflection";
    }

    let method_def = schema.find_method(&method_clean).cloned();

    // 2. Parse request JSON payload (supports single object or concatenated streaming objects)
    let payload_trimmed = if body_json.trim().is_empty() {
        "{}".to_string()
    } else {
        body_json.trim().to_string()
    };
    let json_items: Vec<serde_json::Value> = {
        let mut items = Vec::new();
        let stream =
            serde_json::Deserializer::from_str(&payload_trimmed).into_iter::<serde_json::Value>();
        for item in stream {
            items.push(item.map_err(|e| format!("gRPC 请求体不是合法 JSON: {e}"))?);
        }
        if items.is_empty() {
            vec![serde_json::json!({})]
        } else if items.len() == 1
            && method_def.as_ref().is_some_and(|m| m.client_streaming)
            && let Some(arr) = items[0].as_array()
        {
            arr.clone()
        } else {
            items
        }
    };

    let mut req_frames = Vec::with_capacity(json_items.len());
    for item in &json_items {
        let wire = if let Some(ref md) = method_def {
            encode_json_to_wire(item, &md.input_type, &schema)?
        } else {
            Vec::new()
        };
        req_frames.push(Bytes::from(encode_grpc_frame(&wire)));
    }

    let path = format!("/{method_clean}");
    let raw_resp =
        send_h2_grpc_call(&mut client, scheme, &authority, &path, &headers, req_frames).await?;
    let elapsed_ms = start.elapsed().as_millis() as u64;

    // 3. Decode Unary or Server-Streaming response frames
    let out_type = method_def.as_ref().map(|m| m.output_type.as_str());
    let mut decoded_msgs: Vec<serde_json::Value> = Vec::with_capacity(raw_resp.frames.len());
    for frame in &raw_resp.frames {
        decoded_msgs.push(decode_wire_to_json(frame, out_type, &schema)?);
    }

    let (status, status_text, body) = if raw_resp.grpc_status == 0 {
        let txt = match decoded_msgs.len() {
            0 => "{}".to_string(),
            1 => serde_json::to_string_pretty(&decoded_msgs[0]).unwrap_or_default(),
            _ => decoded_msgs
                .iter()
                .filter_map(|v| serde_json::to_string_pretty(v).ok())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        (200u16, "gRPC OK".to_string(), txt)
    } else {
        let sname = grpc_status_name(raw_resp.grpc_status);
        let err_json = serde_json::json!({
            "grpc_status": raw_resp.grpc_status,
            "grpc_code": sname,
            "message": raw_resp.grpc_message,
        });
        (
            500u16,
            format!("gRPC {sname} ({})", raw_resp.grpc_status),
            serde_json::to_string_pretty(&err_json).unwrap_or_default(),
        )
    };

    let formatted_body = format_grpc_json_output(&body);
    let size_bytes = body.len();
    let final_url = format!(
        "{}://{}/{}",
        if use_tls { "grpcs" } else { "grpc" },
        target,
        method_clean
    );

    let mut resp_headers = vec![
        (
            "x-grpc-engine".to_string(),
            "WePost Native HTTP/2 (Pure Rust)".to_string(),
        ),
        ("x-grpc-schema".to_string(), schema_source.to_string()),
        ("x-grpc-target".to_string(), target.clone()),
        ("x-grpc-method".to_string(), method_clean.clone()),
        ("x-grpc-frames".to_string(), decoded_msgs.len().to_string()),
        (
            "x-grpc-tls".to_string(),
            if use_tls {
                "TLS (ALPN h2)"
            } else {
                "Plaintext (h2c)"
            }
            .to_string(),
        ),
    ];
    resp_headers.extend(raw_resp.headers);

    Ok(HttpResponseData {
        status,
        status_text,
        duration_ms: elapsed_ms,
        size_bytes,
        headers: resp_headers,
        body,
        formatted_body,
        content_type: "application/json".to_string(),
        final_url: final_url.clone(),
        timeline: Some(RequestTimeline {
            prepare_ms: 0,
            dns_ms: None,
            ttfb_ms: elapsed_ms,
            ttft_ms: None,
            generation_ms: None,
            download_ms: 0,
            total_ms: elapsed_ms,
            http_version: "HTTP/2 (Native gRPC)".to_string(),
            remote_addr: Some(target),
            proxy_used: "Direct (Native h2)".to_string(),
            tls: use_tls,
            final_url: final_url.clone(),
            redirected: false,
            request_method: "GRPC".to_string(),
            request_url: final_url,
            request_headers: headers
                .into_iter()
                .map(|(k, v)| {
                    if crate::vault::is_sensitive_header_name(&k) {
                        (k, "••••••".to_string())
                    } else {
                        (k, v)
                    }
                })
                .collect(),
            request_body_preview: Some(payload_trimmed.chars().take(4096).collect()),
            request_body_bytes: payload_trimmed.len(),
            response_headers_bytes: 128,
        }),
        ai_metrics: None,
        raw_bytes: None,
        cached_pretty_lines: std::sync::Arc::new(Vec::new()),
        cached_raw_lines: std::sync::Arc::new(Vec::new()),
        cached_json: None,
        leak_warnings: Vec::new(),
    }
    .with_caches())
}

// ---------------------------------------------------------------------------
// Interactive gRPC Streaming Session (Server / Client / Bidirectional Streaming)
// ---------------------------------------------------------------------------

enum GrpcStreamCmd {
    SendJson(String),
    HalfClose,
    Cancel,
}

/// Interactive streaming gRPC session mirroring `RealtimeSession`, supporting:
/// - Real-time frame-by-frame Server Streaming push to UI
/// - Interactive Client/Bidi Streaming (`send_json_frame`)
/// - Explicit Client Half-Close (`half_close`, sending HTTP/2 `END_STREAM`)
pub struct GrpcStreamSession {
    pub service_method: String,
    pub connected: Arc<AtomicBool>,
    pub half_closed: Arc<AtomicBool>,
    pub events: Arc<Mutex<Vec<RealtimeEvent>>>,
    pub version: Arc<AtomicU64>,
    pub wake_rx: Option<async_channel::Receiver<()>>,
    tx: Option<mpsc::UnboundedSender<GrpcStreamCmd>>,
    pub abort_handle: tokio::task::AbortHandle,
}

impl Drop for GrpcStreamSession {
    fn drop(&mut self) {
        self.connected.store(false, Ordering::Relaxed);
        if let Some(tx) = &self.tx {
            let _ = tx.send(GrpcStreamCmd::Cancel);
        }
        self.abort_handle.abort();
    }
}

impl GrpcStreamSession {
    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }

    pub fn is_half_closed(&self) -> bool {
        self.half_closed.load(Ordering::Relaxed)
    }

    pub fn send_json_frame(&self, json: String) -> Result<(), String> {
        if !self.is_connected() {
            return Err("gRPC 流式会话未连接".to_string());
        }
        if self.is_half_closed() {
            return Err("客户端已 Half-Close，无法继续发送帧".to_string());
        }
        let Some(tx) = &self.tx else {
            return Err("当前会话不支持发送".to_string());
        };
        tx.send(GrpcStreamCmd::SendJson(json))
            .map_err(|e| format!("发送 gRPC 帧失败: {e}"))
    }

    pub fn half_close(&self) -> Result<(), String> {
        if !self.is_connected() {
            return Err("gRPC 流式会话未连接".to_string());
        }
        self.half_closed.store(true, Ordering::Relaxed);
        if let Some(tx) = &self.tx {
            let _ = tx.send(GrpcStreamCmd::HalfClose);
        }
        Ok(())
    }

    pub fn disconnect(&self) {
        self.connected.store(false, Ordering::Relaxed);
        if let Some(tx) = &self.tx {
            let _ = tx.send(GrpcStreamCmd::Cancel);
        }
        self.abort_handle.abort();
    }

    pub fn snapshot_events(&self) -> Vec<RealtimeEvent> {
        self.events.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

fn push_grpc_event(
    events: &Arc<Mutex<Vec<RealtimeEvent>>>,
    version: &Arc<AtomicU64>,
    wake_tx: &async_channel::Sender<()>,
    direction: EventDir,
    event_type: Option<String>,
    payload: String,
) {
    let size_bytes = payload.len();
    if let Ok(mut list) = events.lock() {
        list.push(RealtimeEvent {
            timestamp: now_hms(),
            direction,
            event_type,
            payload,
            size_bytes,
        });
        if list.len() > 2000 {
            let excess = list.len() - 2000;
            list.drain(0..excess);
        }
    }
    version.fetch_add(1, Ordering::Relaxed);
    let _ = wake_tx.try_send(());
}

#[allow(clippy::too_many_arguments)]
pub fn connect_grpc_stream(
    rt: &tokio::runtime::Runtime,
    raw_url: String,
    service_method: String,
    proto_path: Option<String>,
    plaintext: bool,
    mut headers: Vec<(String, String)>,
    initial_json: Option<String>,
    auto_half_close: bool,
    auth: Option<AuthConfig>,
    vars: HashMap<String, String>,
    verify_ssl: bool,
    proxy_url: Option<String>,
) -> GrpcStreamSession {
    let connected = Arc::new(AtomicBool::new(false));
    let half_closed = Arc::new(AtomicBool::new(false));
    let version = Arc::new(AtomicU64::new(1));
    let events = Arc::new(Mutex::new(vec![RealtimeEvent {
        timestamp: now_hms(),
        direction: EventDir::System,
        event_type: Some("connecting".to_string()),
        payload: format!("正在建立 gRPC 流式会话: {raw_url} ({service_method}) ..."),
        size_bytes: 0,
    }]));
    let (tx, mut rx) = mpsc::unbounded_channel::<GrpcStreamCmd>();
    let (wake_tx, wake_rx) = async_channel::bounded::<()>(8);

    let connected_bg = connected.clone();
    let half_closed_bg = half_closed.clone();
    let events_bg = events.clone();
    let version_bg = version.clone();
    let sm_clone = service_method.clone();

    let handle = rt.spawn(async move {
        let (target, use_tls) = normalize_grpc_target(&raw_url, plaintext);
        let method_clean = sm_clone.trim().trim_start_matches('/').to_string();
        let Some((svc_name, _)) = method_clean.split_once('/') else {
            push_grpc_event(
                &events_bg,
                &version_bg,
                &wake_tx,
                EventDir::Error,
                None,
                "无效 gRPC 方法名（需为 pkg.Service/Method）".to_string(),
            );
            return;
        };
        apply_grpc_auth_headers(auth.as_ref(), &vars, &mut headers);
        let scheme = if use_tls { "https" } else { "http" };
        let (mut client, authority) =
            match connect_h2_with_proxy(&target, use_tls, verify_ssl, proxy_url.as_deref()).await {
                Ok(c) => c,
                Err(e) => {
                    push_grpc_event(&events_bg, &version_bg, &wake_tx, EventDir::Error, None, e);
                    return;
                }
            };

        let mut schema = ProtoSchema::default();
        if let Some(pp) = proto_path.as_deref()
            && !pp.trim().is_empty()
            && let Ok(content) = std::fs::read_to_string(pp.trim())
        {
            schema = parse_proto_to_schema(&content, Path::new(pp.trim()).parent());
        } else {
            let _ = fetch_schema_for_symbol(&mut client, scheme, &authority, svc_name, &mut schema)
                .await;
        }
        let method_def = schema.find_method(&method_clean).cloned();

        let mut ready = match client.ready().await {
            Ok(r) => r,
            Err(e) => {
                push_grpc_event(
                    &events_bg,
                    &version_bg,
                    &wake_tx,
                    EventDir::Error,
                    None,
                    format!("HTTP/2 就绪失败: {e}"),
                );
                return;
            }
        };
        let uri = format!("{scheme}://{authority}/{method_clean}");
        let mut req_builder = http::Request::builder()
            .method("POST")
            .uri(&uri)
            .header("content-type", "application/grpc")
            .header("te", "trailers")
            .header("grpc-accept-encoding", "identity,gzip");
        for (k, v) in &headers {
            if let (Ok(hn), Ok(hv)) = (
                HeaderName::from_bytes(k.trim().as_bytes()),
                HeaderValue::from_str(v.trim()),
            ) {
                req_builder = req_builder.header(hn, hv);
            }
        }
        let req = match req_builder.body(()) {
            Ok(r) => r,
            Err(e) => {
                push_grpc_event(
                    &events_bg,
                    &version_bg,
                    &wake_tx,
                    EventDir::Error,
                    None,
                    format!("构造 gRPC 请求失败: {e}"),
                );
                return;
            }
        };
        let (resp_fut, mut send_stream) = match ready.send_request(req, false) {
            Ok(pair) => pair,
            Err(e) => {
                push_grpc_event(
                    &events_bg,
                    &version_bg,
                    &wake_tx,
                    EventDir::Error,
                    None,
                    format!("开启 gRPC 流失败: {e}"),
                );
                return;
            }
        };

        connected_bg.store(true, Ordering::Relaxed);
        push_grpc_event(
            &events_bg,
            &version_bg,
            &wake_tx,
            EventDir::System,
            Some("open".to_string()),
            format!("gRPC 流已建立: /{method_clean}"),
        );

        let encode_and_send = |json_str: &str,
                               send_stream: &mut h2::SendStream<Bytes>,
                               end_stream: bool|
         -> Result<(), String> {
            let val: serde_json::Value = serde_json::from_str(json_str.trim())
                .map_err(|e| format!("无效 JSON 帧: {e}"))?;
            let wire = if let Some(md) = &method_def {
                encode_json_to_wire(&val, &md.input_type, &schema)?
            } else {
                Vec::new()
            };
            let frame = Bytes::from(encode_grpc_frame(&wire));
            send_stream
                .send_data(frame, end_stream)
                .map_err(|e| format!("写入 gRPC 帧失败: {e}"))
        };

        if let Some(init) = initial_json
            && !init.trim().is_empty()
        {
            match encode_and_send(&init, &mut send_stream, auto_half_close) {
                Ok(()) => {
                    push_grpc_event(
                        &events_bg,
                        &version_bg,
                        &wake_tx,
                        EventDir::Sent,
                        Some("frame".to_string()),
                        init,
                    );
                    if auto_half_close {
                        half_closed_bg.store(true, Ordering::Relaxed);
                    }
                }
                Err(e) => {
                    push_grpc_event(&events_bg, &version_bg, &wake_tx, EventDir::Error, None, e);
                }
            }
        } else if auto_half_close {
            let _ = send_stream.send_data(Bytes::new(), true);
            half_closed_bg.store(true, Ordering::Relaxed);
        }

        // Wait for response headers while still accepting outbound commands
        let mut resp_body = match resp_fut.await {
            Ok(resp) => resp.into_body(),
            Err(e) => {
                push_grpc_event(
                    &events_bg,
                    &version_bg,
                    &wake_tx,
                    EventDir::Error,
                    None,
                    format!("等待 gRPC 响应头失败: {e}"),
                );
                connected_bg.store(false, Ordering::Relaxed);
                return;
            }
        };

        let mut recv_buf: Vec<u8> = Vec::new();
        loop {
            tokio::select! {
                cmd = rx.recv() => {
                    match cmd {
                        Some(GrpcStreamCmd::SendJson(j)) => {
                            match encode_and_send(&j, &mut send_stream, false) {
                                Ok(()) => push_grpc_event(&events_bg, &version_bg, &wake_tx, EventDir::Sent, Some("frame".to_string()), j),
                                Err(e) => push_grpc_event(&events_bg, &version_bg, &wake_tx, EventDir::Error, None, e),
                            }
                        }
                        Some(GrpcStreamCmd::HalfClose) => {
                            let _ = send_stream.send_data(Bytes::new(), true);
                            half_closed_bg.store(true, Ordering::Relaxed);
                            push_grpc_event(&events_bg, &version_bg, &wake_tx, EventDir::System, Some("half-close".to_string()), "客户端已发送 END_STREAM (Half-Close)".to_string());
                        }
                        Some(GrpcStreamCmd::Cancel) | None => {
                            send_stream.send_reset(h2::Reason::CANCEL);
                            break;
                        }
                    }
                }
                chunk = resp_body.data() => {
                    match chunk {
                        Some(Ok(bytes)) => {
                            let _ = resp_body.flow_control().release_capacity(bytes.len());
                            recv_buf.extend_from_slice(&bytes);
                            // Extract complete 5-byte-prefixed gRPC frames incrementally
                            while recv_buf.len() >= 5 {
                                let flen = u32::from_be_bytes([recv_buf[1], recv_buf[2], recv_buf[3], recv_buf[4]]) as usize;
                                if flen > MAX_GRPC_FRAME_BYTES || recv_buf.len() < 5 + flen {
                                    break;
                                }
                                let one_frame: Vec<u8> = recv_buf.drain(..5 + flen).collect();
                                if let Ok(decoded_frames) = decode_grpc_frames(&one_frame, MAX_GRPC_FRAME_BYTES) {
                                    for payload in decoded_frames {
                                        let out_type = method_def.as_ref().map(|m| m.output_type.as_str());
                                        let json_text = match decode_wire_to_json(&payload, out_type, &schema) {
                                            Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string()),
                                            Err(e) => format!("{{\"decode_error\": \"{e}\"}}"),
                                        };
                                        push_grpc_event(&events_bg, &version_bg, &wake_tx, EventDir::Received, Some("frame".to_string()), json_text);
                                    }
                                }
                            }
                        }
                        Some(Err(e)) => {
                            push_grpc_event(&events_bg, &version_bg, &wake_tx, EventDir::Error, None, format!("gRPC 流读取错误: {e}"));
                            break;
                        }
                        None => {
                            if let Ok(Some(trailers)) = resp_body.trailers().await {
                                let status_code = trailers.get("grpc-status").and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
                                let msg = trailers.get("grpc-message").and_then(|v| v.to_str().ok()).map(percent_decode_grpc_msg).unwrap_or_default();
                                let dir = if status_code == 0 { EventDir::System } else { EventDir::Error };
                                push_grpc_event(
                                    &events_bg,
                                    &version_bg,
                                    &wake_tx,
                                    dir,
                                    Some(format!("status:{status_code}")),
                                    format!("流结束 [{}]{}", grpc_status_name(status_code), if msg.is_empty() { String::new() } else { format!(": {msg}") }),
                                );
                            }
                            break;
                        }
                    }
                }
            }
        }
        connected_bg.store(false, Ordering::Relaxed);
        let _ = wake_tx.try_send(());
    });

    GrpcStreamSession {
        service_method,
        connected,
        half_closed,
        events,
        version,
        wake_rx: Some(wake_rx),
        tx: Some(tx),
        abort_handle: handle.abort_handle(),
    }
}

/// Global HTTP/2 client pool keyed by `(target, use_tls, verify_ssl, proxy)` for gRPC multiplexing (#031).
type H2PoolKey = (String, bool, bool, String);
static H2_CLIENT_POOL: std::sync::OnceLock<
    tokio::sync::Mutex<HashMap<H2PoolKey, (h2::client::SendRequest<Bytes>, String)>>,
> = std::sync::OnceLock::new();

fn h2_client_pool()
-> &'static tokio::sync::Mutex<HashMap<H2PoolKey, (h2::client::SendRequest<Bytes>, String)>> {
    H2_CLIENT_POOL.get_or_init(|| tokio::sync::Mutex::new(HashMap::new()))
}

/// Acquire a multiplexed HTTP/2 client from the pool or open a fresh connection (#031).
pub async fn get_or_connect_h2_pooled(
    target: &str,
    use_tls: bool,
    verify_ssl: bool,
    proxy_url: Option<&str>,
) -> Result<(h2::client::SendRequest<Bytes>, String), String> {
    let key: H2PoolKey = (
        target.to_string(),
        use_tls,
        verify_ssl,
        proxy_url.unwrap_or("").to_string(),
    );
    {
        let mut pool = h2_client_pool().lock().await;
        if let Some((client, authority)) = pool.get(&key) {
            if let Ok(ready_clone) = client.clone().ready().await {
                return Ok((ready_clone, authority.clone()));
            }
            pool.remove(&key);
        }
    }
    let (client, authority) = connect_h2_with_proxy(target, use_tls, verify_ssl, proxy_url).await?;
    let mut pool = h2_client_pool().lock().await;
    if pool.len() >= 32 {
        pool.clear();
    }
    pool.insert(key, (client.clone(), authority.clone()));
    Ok((client, authority))
}

/// Encode/decode `application/grpc-web-text` Base64-wrapped frames (#042).
pub fn encode_grpc_web_text_frame(payload: &[u8]) -> String {
    let raw = encode_grpc_frame(payload);
    crate::toolbox::base64_encode(&raw)
}

pub fn decode_grpc_web_text_frame(b64: &str) -> Result<Vec<Vec<u8>>, String> {
    let raw = crate::toolbox::base64_decode(b64.trim())?;
    decode_grpc_frames(&raw, MAX_GRPC_FRAME_BYTES)
}

/// Resolve a Maven coordinate (`groupId:artifactId:version`) to its local `~/.m2/repository` JAR path (#049).
pub fn resolve_maven_local_jar(coord: &str, m2_root: &Path) -> Option<std::path::PathBuf> {
    let parts: Vec<&str> = coord.trim().split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group_path = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    Some(
        m2_root
            .join(group_path)
            .join(artifact)
            .join(version)
            .join(format!("{artifact}-{version}.jar")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grpc_proto::{encode_bytes_field, encode_varint};

    fn build_demo_file_descriptor_proto() -> Vec<u8> {
        // Minimal google.protobuf.FileDescriptorProto for:
        // package demo.v1;
        // message EchoReq { string text = 1; int32 count = 2; }
        // service EchoService {
        //   rpc Echo (EchoReq) returns (EchoReq);
        //   rpc Stream (EchoReq) returns (stream EchoReq);
        // }
        let mut f_text = Vec::new();
        encode_string_field(1, "text", &mut f_text);
        encode_varint(3 << 3, &mut f_text);
        encode_varint(1, &mut f_text);
        encode_varint(4 << 3, &mut f_text);
        encode_varint(1, &mut f_text);
        encode_varint(5 << 3, &mut f_text);
        encode_varint(9, &mut f_text); // TYPE_STRING

        let mut f_count = Vec::new();
        encode_string_field(1, "count", &mut f_count);
        encode_varint(3 << 3, &mut f_count);
        encode_varint(2, &mut f_count);
        encode_varint(4 << 3, &mut f_count);
        encode_varint(1, &mut f_count);
        encode_varint(5 << 3, &mut f_count);
        encode_varint(5, &mut f_count); // TYPE_INT32

        let mut msg = Vec::new();
        encode_string_field(1, "EchoReq", &mut msg);
        encode_bytes_field(2, &f_text, &mut msg);
        encode_bytes_field(2, &f_count, &mut msg);

        let mut m_echo = Vec::new();
        encode_string_field(1, "Echo", &mut m_echo);
        encode_string_field(2, ".demo.v1.EchoReq", &mut m_echo);
        encode_string_field(3, ".demo.v1.EchoReq", &mut m_echo);

        let mut m_stream = Vec::new();
        encode_string_field(1, "Stream", &mut m_stream);
        encode_string_field(2, ".demo.v1.EchoReq", &mut m_stream);
        encode_string_field(3, ".demo.v1.EchoReq", &mut m_stream);
        encode_varint(6 << 3, &mut m_stream);
        encode_varint(1, &mut m_stream); // server_streaming = true

        let mut svc = Vec::new();
        encode_string_field(1, "EchoService", &mut svc);
        encode_bytes_field(2, &m_echo, &mut svc);
        encode_bytes_field(2, &m_stream, &mut svc);

        let mut fd = Vec::new();
        encode_string_field(2, "demo.v1", &mut fd);
        encode_bytes_field(4, &msg, &mut fd);
        encode_bytes_field(6, &svc, &mut fd);
        fd
    }

    #[test]
    fn parses_proto_services_nested_maps_repeated_and_block_comments() {
        let proto = r#"
            syntax = "proto3";
            package acme.order.v1;

            /* Block comment with fake rpc
               service FakeService {
                   rpc Ignored (Foo) returns (Bar);
               }
            */
            message GetOrderRequest {
                message Filter {
                    string status = 1;
                }
                string order_id = 1;
                int32 page_size = 2;
                bool include_items = 3;
                repeated string tags = 4;
                map<string, int32> weights = 5;
                Filter filter = 6;
            }

            service OrderService {
                rpc GetOrder (GetOrderRequest) returns (GetOrderResponse);
            }
        "#;
        let methods = parse_proto_content(proto);
        assert_eq!(methods.len(), 1);
        assert_eq!(methods[0].full_name, "acme.order.v1.OrderService/GetOrder");
        let v: serde_json::Value = serde_json::from_str(&methods[0].sample_json).unwrap();
        assert_eq!(v["order_id"], "");
        assert_eq!(v["page_size"], 0);
        assert_eq!(v["include_items"], false);
        assert_eq!(v["tags"], serde_json::json!([""]));
        assert_eq!(v["weights"], serde_json::json!({"key": 0}));
        assert_eq!(v["filter"]["status"], "");
        assert!(v.get("status").is_none());
    }

    #[test]
    fn proto_wire_codec_roundtrips_complex_types() {
        let proto = r#"
            syntax = "proto3";
            package test.v1;
            enum Role {
                USER = 0;
                ADMIN = 2;
            }
            message Profile {
                string bio = 1;
            }
            message User {
                int32 id = 1;
                sint64 delta = 2;
                string name = 3;
                bool active = 4;
                Role role = 5;
                Profile profile = 6;
                repeated string tags = 7;
                map<string, int32> scores = 8;
                bytes raw = 9;
            }
        "#;
        let schema = parse_proto_to_schema(proto, None);
        let input = serde_json::json!({
            "id": 42,
            "delta": -98765,
            "name": "WePost 中文",
            "active": true,
            "role": "ADMIN",
            "profile": { "bio": "Native Rust gRPC" },
            "tags": ["fast", "native"],
            "scores": { "math": 100, "rust": 99 },
            "raw": "aGVsbG8="
        });
        let wire = encode_json_to_wire(&input, "test.v1.User", &schema).unwrap();
        let decoded = decode_wire_to_json(&wire, Some("test.v1.User"), &schema).unwrap();
        assert_eq!(decoded, input);
    }

    #[test]
    fn normalizes_grpc_targets_properly() {
        assert_eq!(
            normalize_grpc_target("grpc://127.0.0.1:50051/pkg.Svc/Method", false),
            ("127.0.0.1:50051".to_string(), false)
        );
        assert_eq!(
            normalize_grpc_target("grpcs://api.example.com:443/v1", true),
            ("api.example.com:443".to_string(), true)
        );
        assert_eq!(
            normalize_grpc_target("https://api.example.com:443/", true),
            ("api.example.com:443".to_string(), true)
        );
        assert_eq!(
            normalize_grpc_target("localhost:50051/foo", true),
            ("localhost:50051".to_string(), false)
        );
        assert_eq!(
            normalize_grpc_target("localhost:50051", false),
            ("localhost:50051".to_string(), true)
        );
    }

    #[test]
    fn formats_concatenated_streaming_json_objects() {
        let raw = r#"{"id":1,"msg":"a"}{"id":2,"msg":"b"}"#;
        let out = format_grpc_json_output(raw);
        assert!(out.contains("\"id\": 1"));
        assert!(out.contains("\"id\": 2"));
        assert!(out.contains("}\n{"));
    }

    #[test]
    fn applies_grpc_auth_headers_without_duplicates() {
        let auth = AuthConfig {
            auth_type: "bearer".into(),
            token: Some("{{tok}}".into()),
            ..Default::default()
        };
        let mut vars = HashMap::new();
        vars.insert("tok".into(), "secret123".into());
        let mut hdrs = Vec::new();
        apply_grpc_auth_headers(Some(&auth), &vars, &mut hdrs);
        assert_eq!(hdrs.len(), 1);
        assert_eq!(hdrs[0], ("authorization".into(), "Bearer secret123".into()));
        apply_grpc_auth_headers(Some(&auth), &vars, &mut hdrs);
        assert_eq!(hdrs.len(), 1);
    }

    #[tokio::test]
    async fn native_h2c_reflection_unary_and_server_streaming_roundtrip() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let fd_bytes = build_demo_file_descriptor_proto();

        let server_task = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let fd_clone = fd_bytes.clone();
                tokio::spawn(async move {
                    let Ok(mut conn) = h2::server::handshake(socket).await else {
                        return;
                    };
                    while let Some(Ok((req, mut respond))) = conn.accept().await {
                        let path = req.uri().path().to_string();
                        let auth_hdr = req
                            .headers()
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        let mut body = req.into_body();
                        let mut req_bytes = Vec::new();
                        while let Some(Ok(chunk)) = body.data().await {
                            let len = chunk.len();
                            req_bytes.extend_from_slice(&chunk);
                            let _ = body.flow_control().release_capacity(len);
                        }
                        let frames =
                            decode_grpc_frames(&req_bytes, 1024 * 1024).unwrap_or_default();
                        let first_msg = frames.first().cloned().unwrap_or_default();

                        let resp = http::Response::builder()
                            .status(200)
                            .header("content-type", "application/grpc")
                            .body(())
                            .unwrap();
                        let mut send = respond.send_response(resp, false).unwrap();

                        match path.as_str() {
                            REFLECTION_V1_PATH => {
                                // Distinguish list_services (field 7) vs file_containing_symbol (field 4)
                                let mut p = 0usize;
                                let tag = decode_varint(&first_msg, &mut p).unwrap_or(0);
                                let mut out = Vec::new();
                                if (tag >> 3) == 7 {
                                    let mut sr = Vec::new();
                                    encode_string_field(1, "demo.v1.EchoService", &mut sr);
                                    let mut lr = Vec::new();
                                    encode_bytes_field(1, &sr, &mut lr);
                                    encode_bytes_field(6, &lr, &mut out);
                                } else {
                                    let mut fdr = Vec::new();
                                    encode_bytes_field(1, &fd_clone, &mut fdr);
                                    encode_bytes_field(4, &fdr, &mut out);
                                }
                                let _ = send.send_data(Bytes::from(encode_grpc_frame(&out)), false);
                            }
                            "/demo.v1.EchoService/Echo" => {
                                assert_eq!(auth_hdr, "Bearer tok-native");
                                let _ = send
                                    .send_data(Bytes::from(encode_grpc_frame(&first_msg)), false);
                            }
                            "/demo.v1.EchoService/Stream" => {
                                let _ = send
                                    .send_data(Bytes::from(encode_grpc_frame(&first_msg)), false);
                                let _ = send
                                    .send_data(Bytes::from(encode_grpc_frame(&first_msg)), false);
                            }
                            _ => {}
                        }
                        let mut trailers = http::HeaderMap::new();
                        trailers.insert("grpc-status", "0".parse().unwrap());
                        let _ = send.send_trailers(trailers);
                    }
                });
            }
        });

        let url = format!("grpc://{addr}");
        // 1. Live native Server Reflection discovers methods & generates sample JSON
        let discovered = reflect_grpc_services_async(&url, true, false)
            .await
            .unwrap();
        assert_eq!(discovered.len(), 2);
        assert!(
            discovered
                .iter()
                .any(|m| m.full_name == "demo.v1.EchoService/Echo")
        );

        // 2. Unary typed call WITHOUT local `.proto` file (auto-fetched via Reflection)
        let auth = AuthConfig {
            auth_type: "bearer".into(),
            token: Some("tok-native".into()),
            ..Default::default()
        };
        let unary_resp = execute_grpc_request_with_options(
            url.clone(),
            "demo.v1.EchoService/Echo".into(),
            None,
            true,
            Vec::new(),
            r#"{"text":"hello h2","count":7}"#.into(),
            Some(auth),
            HashMap::new(),
            false,
        )
        .await
        .unwrap();
        assert_eq!(unary_resp.status, 200);
        let uv: serde_json::Value = serde_json::from_str(&unary_resp.body).unwrap();
        assert_eq!(uv["text"], "hello h2");
        assert_eq!(uv["count"], 7);

        // 3. Server Streaming returns 2 decoded JSON frames
        let stream_resp = execute_grpc_request_with_options(
            url,
            "demo.v1.EchoService/Stream".into(),
            None,
            true,
            Vec::new(),
            r#"{"text":"chunk","count":2}"#.into(),
            None,
            HashMap::new(),
            false,
        )
        .await
        .unwrap();
        assert_eq!(stream_resp.status, 200);
        assert!(
            stream_resp
                .headers
                .iter()
                .any(|(k, v)| k == "x-grpc-frames" && v == "2")
        );

        server_task.abort();
    }
}
