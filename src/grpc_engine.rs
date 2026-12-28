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
    parse_file_descriptor_proto, parse_proto_to_schema, read_length_delimited, skip_wire_field,
};
use crate::model::{AuthConfig, HttpResponseData, RequestTimeline};
use bytes::{Buf, Bytes};
use http::header::{HeaderName, HeaderValue};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;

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

#[allow(deprecated)]
fn build_tls_client_config(verify_ssl: bool) -> rustls::ClientConfig {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut cfg = if verify_ssl {
        let root_store =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring TLS protocol versions")
            .with_root_certificates(root_store)
            .with_no_client_auth()
    } else {
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring TLS protocol versions")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerifyCert))
            .with_no_client_auth()
    };
    cfg.alpn_protocols = vec![b"h2".to_vec()];
    cfg
}

async fn connect_h2(
    target: &str,
    use_tls: bool,
    verify_ssl: bool,
) -> Result<(h2::client::SendRequest<Bytes>, String), String> {
    let (host, port) = split_host_and_port(target, use_tls);
    if host.is_empty() {
        return Err("gRPC 主机名为空".to_string());
    }
    let addr = format!("{host}:{port}");
    let tcp = tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(&addr))
        .await
        .map_err(|_| format!("连接 gRPC 服务超时: {addr}"))?
        .map_err(|e| format!("连接 gRPC 服务失败 ({addr}): {e}"))?;
    let _ = tcp.set_nodelay(true);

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
    for frame in &resp.frames {
        for fd_bytes in parse_reflection_file_descriptors(frame)? {
            let _ = parse_file_descriptor_proto(&fd_bytes, schema);
        }
    }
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
    mut headers: Vec<(String, String)>,
    body_json: String,
    auth: Option<AuthConfig>,
    vars: HashMap<String, String>,
    verify_ssl: bool,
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
    let (mut client, authority) = connect_h2(&target, use_tls, verify_ssl).await?;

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
            request_headers: headers,
            request_body_preview: Some(payload_trimmed.chars().take(4096).collect()),
            request_body_bytes: payload_trimmed.len(),
            response_headers_bytes: 128,
        }),
        ai_metrics: None,
        cached_pretty_lines: std::sync::Arc::new(Vec::new()),
        cached_raw_lines: std::sync::Arc::new(Vec::new()),
        cached_json: None,
        leak_warnings: Vec::new(),
    }
    .with_caches())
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
