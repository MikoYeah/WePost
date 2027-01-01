use crate::model::{
    CookieRecord, EnvConfig, HttpResponseData, KVItem, ProxyConfig, ProxyProfile,
    RequestProxyOverride, SavedProxyPreset, TreeNode,
};
use hmac::{Hmac, Mac};
use md5::{Digest as Md5Digest, Md5};
use redis::AsyncCommands;
use redis::cluster::ClusterClient;
use rhai::{AST, Dynamic, Engine, Scope};
use serde_json::Value;
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

const MAX_SCRIPT_LOGS: usize = 500;
const MAX_SCRIPT_ASSERTIONS: usize = 200;
const MAX_SCRIPT_HEADERS: usize = 100;
const MAX_FFI_INPUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_AST_CACHE_ENTRIES: usize = 128;
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(2);
pub const MAX_CALL_API_DEPTH: usize = 3;
pub const MAX_CALL_API_COUNT: usize = 8;

/// Interactive prompt request raised by a Pre/Post script (`promptInput(title [, imageBase64 [, placeholder]])`)
/// so the human user can view an image (e.g. visual CAPTCHA) or enter an OTP / 2FA code directly in the UI.
#[derive(Debug, Clone)]
pub struct ScriptPromptRequest {
    pub title: String,
    pub placeholder: String,
    pub image_bytes: Option<Vec<u8>>,
}

/// Blocking callback invoked on the script's background thread to ask the UI for human input.
/// Returns `Some(entered_text)` on submit or `None` if the user cancelled.
pub type ScriptPromptHandler = Arc<dyn Fn(ScriptPromptRequest) -> Option<String> + Send + Sync>;

/// Decode a raw Base64 string or `data:image/...;base64,...` URI into raw image bytes.
pub fn decode_base64_image_bytes(raw: &str) -> Option<Vec<u8>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_FFI_INPUT_BYTES {
        return None;
    }
    let payload = if let Some(rest) = trimmed.strip_prefix("data:") {
        rest.split_once(',').map(|(_, b64)| b64).unwrap_or(trimmed)
    } else {
        trimmed
    };
    let bytes = crate::toolbox::base64_decode(payload).ok()?;
    if bytes.is_empty() { None } else { Some(bytes) }
}

/// Execution context allowing Pre-request and Post-response scripts to invoke existing
/// workspace API requests via `callApi("目录/接口名")` / `runRequest(...)`.
#[derive(Clone)]
pub struct ScriptApiContext {
    pub all_nodes: Arc<Vec<TreeNode>>,
    pub request_proxy_overrides: Arc<HashMap<String, RequestProxyOverride>>,
    pub saved_proxy_presets: Arc<Vec<SavedProxyPreset>>,
    pub proxy_profiles: Arc<Vec<ProxyProfile>>,
    pub default_proxy_mode: String,
    pub default_proxy_config: ProxyConfig,
    pub cookies: Arc<Mutex<Vec<CookieRecord>>>,
    pub timeout_secs: u64,
    pub verify_ssl: bool,
    pub auto_trace_header: bool,
    pub rt_handle: Option<tokio::runtime::Handle>,
    pub depth: usize,
    pub call_stack: Vec<String>,
    pub total_calls: Arc<AtomicUsize>,
    pub redis_client: Option<Arc<redis::Client>>,
    pub prompt_handler: Option<ScriptPromptHandler>,
}

impl ScriptApiContext {
    pub fn new(all_nodes: Vec<TreeNode>) -> Self {
        Self {
            all_nodes: Arc::new(all_nodes),
            request_proxy_overrides: Arc::new(HashMap::new()),
            saved_proxy_presets: Arc::new(Vec::new()),
            proxy_profiles: Arc::new(Vec::new()),
            default_proxy_mode: "system".to_string(),
            default_proxy_config: ProxyConfig::default(),
            cookies: Arc::new(Mutex::new(Vec::new())),
            timeout_secs: 30,
            verify_ssl: false,
            auto_trace_header: false,
            rt_handle: tokio::runtime::Handle::try_current().ok(),
            depth: 0,
            call_stack: Vec::new(),
            total_calls: Arc::new(AtomicUsize::new(0)),
            redis_client: None,
            prompt_handler: None,
        }
    }

    pub fn with_caller_id(mut self, caller_id: impl Into<String>) -> Self {
        let cid = caller_id.into();
        if !cid.is_empty() && !self.call_stack.contains(&cid) {
            self.call_stack.push(cid);
        }
        self
    }
}

fn normalize_redis_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("redis://{trimmed}")
    }
}

/// 将裸主机:端口列表补全为完整 Redis URL。
/// - 若 nodes 已包含 `://`，直接返回原字符串（单机或逗号分隔的集群 URL）
/// - 若 nodes 为 `host:port,host:port` 格式，自动补全 `redis://:password@` 前缀
///   密码从 `redisPassword` / `REDIS_PASSWORD` / `redis_password` 环境变量读取
fn build_redis_url_with_password(nodes: &str, password: &str) -> Result<String, String> {
    let trimmed = nodes.trim();
    if trimmed.is_empty() {
        return Err("Redis 节点地址为空".to_string());
    }

    // 已包含 redis:// 前缀，直接返回（单机或逗号分隔集群）
    if trimmed.contains("://") {
        return Ok(trimmed.to_string());
    }

    let auth = if !password.trim().is_empty() {
        format!(":{}@", crate::toolbox::url_encode(password.trim()))
    } else {
        String::new()
    };

    let urls: Vec<String> = trimmed
        .split(',')
        .map(|s| {
            let s = s.trim();
            if s.is_empty() {
                String::new()
            } else {
                format!("redis://{auth}{s}")
            }
        })
        .filter(|s| !s.is_empty())
        .collect();

    if urls.is_empty() {
        return Err("未解析到有效的 Redis 节点地址".to_string());
    }

    Ok(urls.join(","))
}

/// 统一的 Redis 客户端句柄：单机或集群
#[derive(Clone)]
enum RedisClient {
    Single(Arc<redis::Client>),
    Cluster(Arc<ClusterClient>),
}

impl RedisClient {
    /// 根据 URL 字符串创建客户端；URL 中包含逗号时视为集群多节点
    fn open(url: &str) -> Result<Self, String> {
        let trimmed = url.trim();
        if trimmed.contains(',') {
            let addrs: Vec<String> = trimmed
                .split(',')
                .map(|s| normalize_redis_url(s.trim()))
                .filter(|s| !s.is_empty())
                .collect();
            if addrs.is_empty() {
                return Err("Redis 集群地址为空".to_string());
            }
            return ClusterClient::new(addrs)
                .map(|c| Self::Cluster(Arc::new(c)))
                .map_err(|e| format!("无效 Redis Cluster URL: {e}"));
        }
        let norm = normalize_redis_url(trimmed);
        redis::Client::open(norm.as_str())
            .map(|c| Self::Single(Arc::new(c)))
            .map_err(|e| format!("无效 Redis URL: {e}"))
    }
}

/// 统一解析 Redis 客户端（显式 URL > 环境变量 redisUrl+redisPassword > 上下文预置客户端 > WEPOST_REDIS_URL）
fn resolve_redis_client(
    explicit_url: Option<&str>,
    ctx_client: Option<&Arc<redis::Client>>,
    live_env: &Arc<Mutex<HashMap<String, String>>>,
) -> Result<RedisClient, String> {
    let (env_nodes, env_password) = if let Ok(env_map) = live_env.lock() {
        let nodes = env_map
            .get("redisUrl")
            .or_else(|| env_map.get("REDIS_URL"))
            .or_else(|| env_map.get("redis_url"))
            .cloned()
            .unwrap_or_default();
        let password = env_map
            .get("redisPassword")
            .or_else(|| env_map.get("REDIS_PASSWORD"))
            .or_else(|| env_map.get("redis_password"))
            .cloned()
            .unwrap_or_default();
        (nodes, password)
    } else {
        (String::new(), String::new())
    };

    if let Some(u) = explicit_url
        && !u.trim().is_empty()
    {
        let full_url = build_redis_url_with_password(u, &env_password)?;
        return RedisClient::open(&full_url);
    }
    if !env_nodes.trim().is_empty() {
        let full_url = build_redis_url_with_password(&env_nodes, &env_password)?;
        return RedisClient::open(&full_url);
    }
    if let Some(c) = ctx_client {
        return Ok(RedisClient::Single(Arc::clone(c)));
    }
    if let Ok(u) = std::env::var("WEPOST_REDIS_URL")
        && !u.trim().is_empty()
    {
        return RedisClient::open(&u);
    }
    Err(
        "未配置 Redis 地址（请在当前环境中添加变量 redisUrl = host:port,host:port 或 redis://url，密码可选配 redisPassword，或使用 redisGet(url, key)）"
            .to_string(),
    )
}

/// Decode raw Redis value bytes into a clean Rust `String`, transparently unwrapping
/// Java `JdkSerializationRedisSerializer` `TC_STRING` (`AC ED 00 05 74 <u16 len>`) payloads when present.
fn decode_redis_bytes(bytes: Vec<u8>) -> String {
    if bytes.len() >= 7 && bytes[0..5] == [0xAC, 0xED, 0x00, 0x05, 0x74] {
        let str_len = u16::from_be_bytes([bytes[5], bytes[6]]) as usize;
        if 7 + str_len <= bytes.len() {
            return String::from_utf8_lossy(&bytes[7..7 + str_len]).into_owned();
        }
    }
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

fn run_redis_blocking<T, F, Fut>(
    rt_handle: Option<&tokio::runtime::Handle>,
    paused_io_nanos: &Arc<AtomicU64>,
    make_fut: F,
) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<T, String>> + Send + 'static,
{
    let t0 = Instant::now();
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<T, String>>(1);
    let on_current_thread_rt = tokio::runtime::Handle::try_current()
        .is_ok_and(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::CurrentThread);

    if !on_current_thread_rt && let Some(handle) = rt_handle {
        handle.spawn(async move {
            let res = match tokio::time::timeout(Duration::from_secs(5), make_fut()).await {
                Ok(r) => r,
                Err(_) => Err("Redis 操作超时 (5s)".to_string()),
            };
            let _ = tx.send(res);
        });
    } else {
        std::thread::spawn(move || {
            let res = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("创建 Redis 运行时失败: {e}"))
                .and_then(|rt| {
                    rt.block_on(async move {
                        match tokio::time::timeout(Duration::from_secs(5), make_fut()).await {
                            Ok(r) => r,
                            Err(_) => Err("Redis 操作超时 (5s)".to_string()),
                        }
                    })
                });
            let _ = tx.send(res);
        });
    }

    let out = rx
        .recv_timeout(Duration::from_secs(6))
        .map_err(|_| "Redis 操作等待超时 (6s)".to_string())?;
    paused_io_nanos.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
    out
}
/// Format a human-readable, collision-resistant `callApi` reference string for a request node
/// (e.g. `"授权认证/用户登录"` when inside a folder, or `"用户登录"` at root).
pub fn format_api_call_ref(node: &TreeNode, all_nodes: &[TreeNode]) -> String {
    if let Some(pid) = node.parent_id.as_deref()
        && let Some(parent) = all_nodes.iter().find(|n| n.id == pid)
        && !parent.name.trim().is_empty()
    {
        format!("{}/{}", parent.name.trim(), node.name.trim())
    } else {
        node.name.trim().to_string()
    }
}

/// Resolve a request node in `all_nodes` by exact ID, folder/name path suffix
/// (e.g. `"示例项目/授权认证/用户登录"` or `"授权认证/用户登录"`), or request name.
pub fn resolve_workspace_api_node<'a>(
    all_nodes: &'a [TreeNode],
    target: &str,
) -> Option<&'a TreeNode> {
    let q = target.trim();
    if q.is_empty() {
        return None;
    }
    let reqs: Vec<&TreeNode> = all_nodes
        .iter()
        .filter(|n| n.is_request() && n.is_draft != Some(true))
        .collect();

    // 1. Exact ID match
    if let Some(n) = reqs.iter().find(|n| n.id == q) {
        return Some(*n);
    }

    // 2. Multi-level folder path suffix match (`FolderA/FolderB/ReqName` or `FolderB/ReqName`)
    if q.contains('/') {
        let segs: Vec<String> = q
            .split('/')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        if segs.len() >= 2 {
            let build_chain = |req: &TreeNode| -> Vec<String> {
                let mut chain = vec![req.name.trim().to_lowercase()];
                let mut cur = req.parent_id.as_deref();
                let mut seen = std::collections::HashSet::new();
                while let Some(pid) = cur {
                    if !seen.insert(pid) {
                        break;
                    }
                    if let Some(p) = all_nodes.iter().find(|x| x.id == pid) {
                        chain.push(p.name.trim().to_lowercase());
                        cur = p.parent_id.as_deref();
                    } else {
                        break;
                    }
                }
                chain.reverse();
                chain
            };
            if let Some(n) = reqs.iter().find(|n| {
                let chain = build_chain(n);
                chain.len() >= segs.len() && chain[chain.len() - segs.len()..] == segs[..]
            }) {
                return Some(*n);
            }
        }
    }

    // 3. Exact name match, then case-insensitive name match
    if let Some(n) = reqs.iter().find(|n| n.name.trim() == q) {
        return Some(*n);
    }
    let q_low = q.to_lowercase();
    reqs.into_iter()
        .find(|n| n.name.trim().to_lowercase() == q_low)
}

fn json_value_to_rhai_dynamic(val: &Value) -> Dynamic {
    match val {
        Value::Null => Dynamic::UNIT,
        Value::Bool(b) => Dynamic::from(*b),
        Value::Number(n) => n
            .as_i64()
            .map(Dynamic::from)
            .or_else(|| n.as_f64().map(Dynamic::from))
            .unwrap_or_else(|| Dynamic::from(n.to_string())),
        Value::String(s) => Dynamic::from(s.clone()),
        Value::Array(arr) => {
            let vec: rhai::Array = arr.iter().map(json_value_to_rhai_dynamic).collect();
            Dynamic::from_array(vec)
        }
        Value::Object(obj) => {
            let mut map = rhai::Map::new();
            for (k, v) in obj {
                map.insert(k.as_str().into(), json_value_to_rhai_dynamic(v));
            }
            Dynamic::from_map(map)
        }
    }
}

fn rhai_dynamic_to_json_value(d: &Dynamic) -> Value {
    if d.is_unit() {
        Value::Null
    } else if let Ok(b) = d.as_bool() {
        Value::Bool(b)
    } else if let Ok(i) = d.as_int() {
        Value::Number(i.into())
    } else if let Ok(f) = d.as_float() {
        serde_json::Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    } else if let Ok(s) = d.clone().into_string() {
        Value::String(s)
    } else if let Some(arr) = d.read_lock::<rhai::Array>() {
        Value::Array(arr.iter().map(rhai_dynamic_to_json_value).collect())
    } else if let Some(map) = d.read_lock::<rhai::Map>() {
        let mut obj = serde_json::Map::new();
        for (k, v) in map.iter() {
            obj.insert(k.to_string(), rhai_dynamic_to_json_value(v));
        }
        Value::Object(obj)
    } else {
        Value::String(d.to_string())
    }
}

static AST_CACHE: OnceLock<Mutex<HashMap<String, AST>>> = OnceLock::new();
static COMPILER_ENGINE: OnceLock<Engine> = OnceLock::new();

fn compile_cached_ast(normalized_script: &str) -> Result<AST, String> {
    let cache = AST_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some(ast) = map.get(normalized_script)
    {
        return Ok(ast.clone());
    }
    let compiler = COMPILER_ENGINE.get_or_init(|| {
        let mut e = Engine::new();
        e.set_max_expr_depths(64, 32);
        e
    });
    let ast = compiler
        .compile(normalized_script)
        .map_err(|e| format!("{e}"))?;
    if let Ok(mut map) = cache.lock() {
        if map.len() >= MAX_AST_CACHE_ENTRIES {
            map.clear();
        }
        map.insert(normalized_script.to_string(), ast.clone());
    }
    Ok(ast)
}

#[derive(Debug, Clone)]
pub struct AssertionResult {
    pub name: String,
    pub passed: bool,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct ScriptExecutionResult {
    pub env_updates: HashMap<String, Option<String>>, // Some(v) = set, None = unset
    pub added_headers: Vec<(String, String)>,
    pub added_params: Vec<(String, String)>,
    pub req_url_override: Option<String>,
    pub req_method_override: Option<String>,
    pub req_body_override: Option<String>,
    pub aborted_reason: Option<String>,
    pub assertions: Vec<AssertionResult>,
    pub logs: Vec<String>,
}

fn push_log(st: &mut ScriptExecutionResult, msg: String) {
    if st.logs.len() < MAX_SCRIPT_LOGS {
        st.logs.push(msg);
    } else if st.logs.len() == MAX_SCRIPT_LOGS {
        st.logs
            .push(format!("[Truncated] Log limit ({MAX_SCRIPT_LOGS}) reached"));
    }
}

fn push_assertion(st: &mut ScriptExecutionResult, assertion: AssertionResult) {
    if st.assertions.len() < MAX_SCRIPT_ASSERTIONS {
        st.assertions.push(assertion);
    }
}

fn sanitize_header_part(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect()
}

/// Evaluate a JSONPath expression via the unified `crate::jsonpath` engine
/// (supporting quoted keys, negative indices, slices, wildcards, `$..key`, and RFC 9535 filters).
pub fn eval_json_path_owned(root: &Value, path: &str) -> Option<String> {
    let trimmed = path.trim();
    let normalized = if trimmed.starts_with('$') {
        trimmed.to_string()
    } else if trimmed.starts_with('[') || trimmed.starts_with('.') {
        format!("${trimmed}")
    } else {
        format!("$.{trimmed}")
    };
    crate::jsonpath::eval_jsonpath_scalar(root, &normalized)
}

/// Evaluate a JSONPath like `$.data.token`, `$.items[0].id`, `$["a.b"]`, `$['a.b'].c`, or `data.token`.
pub fn eval_json_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut s = path.trim();
    if let Some(rest) = s.strip_prefix('$') {
        s = rest;
    }
    if s.is_empty() {
        return Some(root);
    }

    let mut cur = root;
    let bytes = s.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'.' {
            i += 1;
            continue;
        }
        if bytes[i] == b'[' {
            i += 1;
            if i >= bytes.len() {
                return None;
            }
            if bytes[i] == b'"' || bytes[i] == b'\'' {
                let quote = bytes[i];
                i += 1;
                let mut key = String::new();
                let mut closed = false;
                while i < bytes.len() {
                    let b = bytes[i];
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        let next_ch = s[i..].chars().next()?;
                        key.push(next_ch);
                        i += next_ch.len_utf8();
                    } else if b == quote {
                        i += 1;
                        closed = true;
                        break;
                    } else {
                        let ch = s[i..].chars().next()?;
                        key.push(ch);
                        i += ch.len_utf8();
                    }
                }
                if !closed || i >= bytes.len() || bytes[i] != b']' {
                    return None;
                }
                i += 1; // skip ']'
                cur = cur.get(&key)?;
            } else {
                let start = i;
                while i < bytes.len() && bytes[i] != b']' {
                    i += 1;
                }
                if i >= bytes.len() {
                    return None;
                }
                let idx_str = s[start..i].trim();
                i += 1; // skip ']'
                let idx: usize = idx_str.parse().ok()?;
                cur = cur.get(idx)?;
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'[' {
                i += 1;
            }
            let key = &s[start..i];
            if !key.is_empty() {
                cur = cur.get(key)?;
            }
        }
    }
    Some(cur)
}

#[allow(dead_code)]
fn value_to_plain_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

pub fn compute_md5(input: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn compute_sha256(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn compute_hmac_sha256(secret: &str, message: &str) -> String {
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(message.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Pure-Rust arbitrary-precision RSA/ECB/NoPadding public-key encryption (`M^E mod N`),
/// outputting zero-padded lowercase hex matching the modulus byte length (e.g. 256 chars for 1024-bit).
///
/// When `reverse_bytes` is `true`, encodes `plaintext` bytes in little-endian order (equivalent to
/// reversing the byte sequence), matching legacy frontend `security.js` (`RSAUtils.encryptedString`)
/// paired with Java `RSA/ECB/NoPadding` + `StringUtils.reverse()` (`RSAUtils.decryptStringByJs`).
pub fn compute_rsa_no_padding_hex(
    plaintext: &str,
    modulus_hex: &str,
    exponent_hex: &str,
    reverse_bytes: bool,
) -> String {
    fn decode_hex_trimmed(raw: &str) -> Option<Vec<u8>> {
        let s: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
        let s = s
            .strip_prefix("0x")
            .or_else(|| s.strip_prefix("0X"))
            .unwrap_or(&s);
        if s.is_empty() || s.len() > 2048 {
            return None;
        }
        let even = if s.len() % 2 == 1 {
            format!("0{s}")
        } else {
            s.to_string()
        };
        let bytes = hex::decode(&even).ok()?;
        let first_nz = bytes.iter().position(|&b| b != 0)?;
        Some(bytes[first_nz..].to_vec())
    }

    fn from_be_bytes(bytes: &[u8]) -> Vec<u32> {
        let mut limbs = Vec::with_capacity(bytes.len().div_ceil(4));
        let mut i = bytes.len();
        while i > 0 {
            let start = i.saturating_sub(4);
            let mut v = 0u32;
            for &b in &bytes[start..i] {
                v = (v << 8) | (b as u32);
            }
            limbs.push(v);
            i = start;
        }
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        limbs
    }

    fn to_be_bytes(limbs: &[u32], width: usize) -> Vec<u8> {
        let mut out = vec![0u8; width];
        for (idx, &limb) in limbs.iter().enumerate() {
            let base = idx * 4;
            for b in 0..4 {
                if base + b < width {
                    out[width - 1 - (base + b)] = ((limb >> (b * 8)) & 0xff) as u8;
                }
            }
        }
        out
    }

    fn bit_len(a: &[u32]) -> usize {
        match a.last() {
            None => 0,
            Some(&top) => (a.len() - 1) * 32 + (32 - top.leading_zeros() as usize),
        }
    }

    fn cmp_big(a: &[u32], b: &[u32]) -> std::cmp::Ordering {
        a.len().cmp(&b.len()).then_with(|| {
            for (&x, &y) in a.iter().rev().zip(b.iter().rev()) {
                if x != y {
                    return x.cmp(&y);
                }
            }
            std::cmp::Ordering::Equal
        })
    }

    fn shl_bits(a: &[u32], shift: usize) -> Vec<u32> {
        if a.is_empty() || shift == 0 {
            return a.to_vec();
        }
        let word_shift = shift / 32;
        let bit_shift = shift % 32;
        let mut out = vec![0u32; a.len() + word_shift + usize::from(bit_shift > 0)];
        if bit_shift == 0 {
            out[word_shift..word_shift + a.len()].copy_from_slice(a);
        } else {
            let mut carry = 0u32;
            for (i, &w) in a.iter().enumerate() {
                out[i + word_shift] = (w << bit_shift) | carry;
                carry = w >> (32 - bit_shift);
            }
            out[a.len() + word_shift] = carry;
        }
        while out.last() == Some(&0) {
            out.pop();
        }
        out
    }

    fn sub_in_place(a: &mut Vec<u32>, b: &[u32]) {
        let mut borrow = 0i64;
        for i in 0..a.len() {
            let bv = b.get(i).copied().unwrap_or(0) as i64;
            let diff = (a[i] as i64) - bv - borrow;
            if diff < 0 {
                a[i] = (diff + (1i64 << 32)) as u32;
                borrow = 1;
            } else {
                a[i] = diff as u32;
                borrow = 0;
            }
        }
        while a.last() == Some(&0) {
            a.pop();
        }
    }

    fn rem_big(mut a: Vec<u32>, m: &[u32]) -> Vec<u32> {
        let mb = bit_len(m);
        if mb == 0 {
            return Vec::new();
        }
        while cmp_big(&a, m) != std::cmp::Ordering::Less {
            let ab = bit_len(&a);
            let mut shift = ab.saturating_sub(mb);
            let mut shifted = shl_bits(m, shift);
            if cmp_big(&shifted, &a) == std::cmp::Ordering::Greater {
                if shift == 0 {
                    break;
                }
                shift -= 1;
                shifted = shl_bits(m, shift);
            }
            sub_in_place(&mut a, &shifted);
        }
        a
    }

    fn mul_mod(a: &[u32], b: &[u32], m: &[u32]) -> Vec<u32> {
        if a.is_empty() || b.is_empty() {
            return Vec::new();
        }
        let mut prod = vec![0u32; a.len() + b.len()];
        for (i, &ai) in a.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &bj) in b.iter().enumerate() {
                let v = (prod[i + j] as u64) + (ai as u64) * (bj as u64) + carry;
                prod[i + j] = v as u32;
                carry = v >> 32;
            }
            prod[i + b.len()] = carry as u32;
        }
        while prod.last() == Some(&0) {
            prod.pop();
        }
        rem_big(prod, m)
    }

    let Some(mod_bytes) = decode_hex_trimmed(modulus_hex) else {
        return String::new();
    };
    let Some(exp_bytes) = decode_hex_trimmed(exponent_hex) else {
        return String::new();
    };
    // Cap at 4096-bit modulus and 512-bit public exponent to prevent script CPU DoS
    if mod_bytes.len() > 512 || exp_bytes.len() > 64 {
        return String::new();
    }
    if mod_bytes.len() == 1 && mod_bytes[0] < 2 {
        return String::new();
    }
    if plaintext.len() > mod_bytes.len() {
        return String::new();
    }

    let modulus = from_be_bytes(&mod_bytes);
    let msg_bytes: Vec<u8> = if reverse_bytes {
        plaintext.as_bytes().iter().rev().copied().collect()
    } else {
        plaintext.as_bytes().to_vec()
    };
    let msg = from_be_bytes(&msg_bytes);
    if cmp_big(&msg, &modulus) != std::cmp::Ordering::Less {
        return String::new();
    }

    let mut result = vec![1u32];
    let mut base = msg;
    for &byte in exp_bytes.iter().rev() {
        for bit in 0..8 {
            if ((byte >> bit) & 1) == 1 {
                result = mul_mod(&result, &base, &modulus);
            }
            base = mul_mod(&base, &base, &modulus);
        }
    }

    hex::encode(to_be_bytes(&result, mod_bytes.len()))
}

fn replace_aliases_in_code_segment(segment: &str) -> String {
    segment
        .replace("pm.environment.set(", "setEnv(")
        .replace("pm.variables.set(", "setEnv(")
        .replace("pm.environment.get(", "getEnv(")
        .replace("pm.variables.get(", "getEnv(")
        .replace("pm.environment.unset(", "unsetEnv(")
        .replace("pm.request.headers.add(", "setHeader(")
        .replace("pm.request.headers.upsert(", "setHeader(")
        .replace("pm.jsonPath(", "jsonPath(")
        .replace("pm.sendRequest(", "callApi(")
        .replace("JSON.parse(", "parseJson(")
        .replace("console.log(", "log(")
        .replace("Date.now()", "timestamp_ms()")
        .replace("pm.response.code", "resp_status")
        .replace("pm.response.time", "resp_time")
        .replace("pm.response.text()", "resp_body")
        .replace("pm.response.json()", "resp_body")
        .replace("pm.test(", "assertTest(")
        .replace("pm.request.url", "req_url")
        .replace("pm.request.method", "req_method")
        .replace("pm.request.body", "req_body")
}

/// Normalize JS/Postman-style aliases into Rhai-compatible syntax while preserving
/// string literals and comments untouched.
fn normalize_script_for_rhai(script: &str) -> String {
    let mut out = String::with_capacity(script.len() + 64);
    for raw_line in script.lines() {
        // Translate `const x = ...` / `var x = ...` at statement start to `let x = ...`
        let trimmed = raw_line.trim_start();
        let indent_len = raw_line.len() - trimmed.len();
        let indent = &raw_line[..indent_len];
        let line = if let Some(rest) = trimmed.strip_prefix("const ") {
            format!("{indent}let {rest}")
        } else if let Some(rest) = trimmed.strip_prefix("var ") {
            format!("{indent}let {rest}")
        } else {
            raw_line.to_string()
        };

        // Split line into code vs quoted string literals / line comments so literals are never corrupted.
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        let mut idx = 0;
        let mut code_start = 0;
        while idx < chars.len() {
            let (byte_pos, ch) = chars[idx];
            if ch == '/' && idx + 1 < chars.len() && chars[idx + 1].1 == '/' {
                // Flush preceding code segment, then keep the line comment verbatim
                out.push_str(&replace_aliases_in_code_segment(
                    &line[code_start..byte_pos],
                ));
                out.push_str(&line[byte_pos..]);
                code_start = line.len();
                break;
            }
            if ch == '"' || ch == '\'' || ch == '`' {
                // Flush preceding code segment
                out.push_str(&replace_aliases_in_code_segment(
                    &line[code_start..byte_pos],
                ));
                let quote = ch;
                let str_start = byte_pos;
                idx += 1;
                while idx < chars.len() {
                    let (_, c) = chars[idx];
                    if c == '\\' && idx + 1 < chars.len() {
                        idx += 2;
                        continue;
                    }
                    idx += 1;
                    if c == quote {
                        break;
                    }
                }
                let str_end = if idx < chars.len() {
                    chars[idx].0
                } else {
                    line.len()
                };
                out.push_str(&line[str_start..str_end]);
                code_start = str_end;
                continue;
            }
            idx += 1;
        }
        if code_start < line.len() {
            out.push_str(&replace_aliases_in_code_segment(&line[code_start..]));
        }
        out.push('\n');
    }
    out
}

/// Execute a Pre-request or Post-response script using the embedded Rhai engine
/// with full control flow (`if/else`, `for/while`, variables, functions) and built-in
/// API helpers (`callApi`, `jsonPathOf`, `parseJson`, `setEnv`, `getEnv`, `setHeader`, `extract`,
/// `assertStatus`, `assertJson`, `md5`, `sha256`, `hmacSha256`, `rsaEncryptNoPadding`, `rsaEncryptJs`,
/// `sm4EncryptEcb`, `oaSm4Encrypt`, `base64Encode`, `base64Decode`, `timestamp`, `timestamp_ms`, `uuid`, `log`).
pub fn run_script(
    script: &str,
    env: &HashMap<String, String>,
    resp: Option<&HttpResponseData>,
) -> ScriptExecutionResult {
    run_script_with_context(script, env, resp, None)
}

pub fn run_script_with_context(
    script: &str,
    env: &HashMap<String, String>,
    resp: Option<&HttpResponseData>,
    api_ctx: Option<Arc<ScriptApiContext>>,
) -> ScriptExecutionResult {
    let mut result = ScriptExecutionResult::default();
    if script.trim().is_empty() {
        return result;
    }

    let resp_json: Option<Arc<Value>> = resp.and_then(|r| {
        r.cached_json.clone().or_else(|| {
            serde_json::from_str::<Value>(r.body.trim())
                .ok()
                .map(Arc::new)
        })
    });
    let resp_status: i64 = resp.map(|r| r.status as i64).unwrap_or(0);
    let resp_time: i64 = resp.map(|r| r.duration_ms as i64).unwrap_or(0);
    let resp_body: String = resp.map(|r| r.body.clone()).unwrap_or_default();

    let live_env = Arc::new(Mutex::new(env.clone()));
    let state = Arc::new(Mutex::new(ScriptExecutionResult::default()));

    let mut engine = Engine::new();
    engine.set_max_operations(100_000);
    engine.set_max_string_size(2 * 1024 * 1024);
    engine.set_max_array_size(10_000);
    engine.set_max_map_size(256);
    engine.set_max_call_levels(32);
    engine.set_max_expr_depths(64, 32);

    let start_instant = Instant::now();
    let paused_io_nanos = Arc::new(AtomicU64::new(0));
    {
        let paused_ref = Arc::clone(&paused_io_nanos);
        engine.on_progress(move |_ops| {
            let io_wait = Duration::from_nanos(paused_ref.load(Ordering::Relaxed));
            let cpu_elapsed = start_instant.elapsed().saturating_sub(io_wait);
            if cpu_elapsed >= SCRIPT_TIMEOUT {
                Some(Dynamic::from("Script execution timed out (2s limit)"))
            } else {
                None
            }
        });
    }

    // Environment helpers
    {
        let e_ref = Arc::clone(&live_env);
        engine.register_fn("getEnv", move |k: &str| -> String {
            e_ref
                .lock()
                .ok()
                .and_then(|m| m.get(k).cloned())
                .unwrap_or_default()
        });
    }
    {
        let e_ref = Arc::clone(&live_env);
        let s_ref = Arc::clone(&state);
        engine.register_fn("setEnv", move |k: &str, v: Dynamic| {
            let val = v.to_string();
            if let Ok(mut m) = e_ref.lock() {
                m.insert(k.to_string(), val.clone());
            }
            if let Ok(mut st) = s_ref.lock() {
                st.env_updates.insert(k.to_string(), Some(val.clone()));
                let logged_val = if crate::vault::is_sensitive_env_key(k) {
                    "••••••".to_string()
                } else {
                    val
                };
                push_log(&mut st, format!("env.{k} = {logged_val}"));
            }
        });
    }
    {
        let e_ref = Arc::clone(&live_env);
        let s_ref = Arc::clone(&state);
        engine.register_fn("unsetEnv", move |k: &str| {
            if let Ok(mut m) = e_ref.lock() {
                m.remove(k);
            }
            if let Ok(mut st) = s_ref.lock() {
                st.env_updates.insert(k.to_string(), None);
                push_log(&mut st, format!("unset env.{k}"));
            }
        });
    }

    // Request header helper (strips CRLF control chars & masks sensitive headers in logs)
    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("setHeader", move |k: &str, v: Dynamic| {
            let clean_k = sanitize_header_part(k);
            let clean_v = sanitize_header_part(&v.to_string());
            if clean_k.trim().is_empty() {
                return;
            }
            if let Ok(mut st) = s_ref.lock() {
                if st.added_headers.len() < MAX_SCRIPT_HEADERS {
                    st.added_headers.push((clean_k.clone(), clean_v.clone()));
                }
                let logged_v = if crate::vault::is_sensitive_header_name(&clean_k) {
                    "••••••".to_string()
                } else {
                    clean_v
                };
                push_log(&mut st, format!("header[{clean_k}] = {logged_v}"));
            }
        });
    }

    // JSONPath & extract (unified onto crate::jsonpath with full wildcard/slice/recursive/filter support)
    {
        let j_ref = resp_json.clone();
        engine.register_fn("jsonPath", move |path: &str| -> String {
            j_ref
                .as_deref()
                .and_then(|root| eval_json_path_owned(root, path))
                .unwrap_or_default()
        });
    }
    engine.register_fn("jsonPathOf", |raw_json: &str, path: &str| -> String {
        if raw_json.len() > MAX_FFI_INPUT_BYTES {
            return String::new();
        }
        serde_json::from_str::<Value>(raw_json.trim())
            .ok()
            .and_then(|root| eval_json_path_owned(&root, path))
            .unwrap_or_default()
    });
    engine.register_fn("jsonPathOf", |resp_map: rhai::Map, path: &str| -> String {
        if let Some(body_dyn) = resp_map.get("body")
            && let Ok(raw_json) = body_dyn.clone().into_string()
        {
            if raw_json.len() > MAX_FFI_INPUT_BYTES {
                return String::new();
            }
            if let Ok(root) = serde_json::from_str::<Value>(raw_json.trim()) {
                return eval_json_path_owned(&root, path).unwrap_or_default();
            }
        }
        let val = rhai_dynamic_to_json_value(&Dynamic::from_map(resp_map));
        eval_json_path_owned(&val, path).unwrap_or_default()
    });
    engine.register_fn("parseJson", |raw_json: &str| -> Dynamic {
        if raw_json.len() > MAX_FFI_INPUT_BYTES {
            return Dynamic::UNIT;
        }
        serde_json::from_str::<Value>(raw_json.trim())
            .ok()
            .map(|v| json_value_to_rhai_dynamic(&v))
            .unwrap_or(Dynamic::UNIT)
    });

    // Cross-request invocation (`callApi("目录/接口名")` / `runRequest(...)`)
    {
        let ctx_opt = api_ctx.clone();
        let e_ref = Arc::clone(&live_env);
        let s_ref = Arc::clone(&state);
        let paused_ref = Arc::clone(&paused_io_nanos);
        let invoke = Arc::new(move |target: &str, opts: Option<rhai::Map>| -> rhai::Map {
            let io_t0 = Instant::now();
            let out = execute_call_api_sync(target, opts, ctx_opt.as_ref(), &e_ref, &s_ref);
            paused_ref.fetch_add(io_t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
            out
        });
        {
            let inv = Arc::clone(&invoke);
            engine.register_fn("callApi", move |target: &str| -> rhai::Map {
                inv(target, None)
            });
        }
        {
            let inv = Arc::clone(&invoke);
            engine.register_fn(
                "callApi",
                move |target: &str, opts: rhai::Map| -> rhai::Map { inv(target, Some(opts)) },
            );
        }
        {
            let inv = Arc::clone(&invoke);
            engine.register_fn("runRequest", move |target: &str| -> rhai::Map {
                inv(target, None)
            });
        }
        {
            let inv = Arc::clone(&invoke);
            engine.register_fn(
                "runRequest",
                move |target: &str, opts: rhai::Map| -> rhai::Map { inv(target, Some(opts)) },
            );
        }
    }
    {
        let j_ref = resp_json.clone();
        let e_ref = Arc::clone(&live_env);
        let s_ref = Arc::clone(&state);
        engine.register_fn("extract", move |var_name: &str, path: &str| -> String {
            let extracted = j_ref
                .as_deref()
                .and_then(|root| eval_json_path_owned(root, path));
            match extracted {
                Some(val) => {
                    if let Ok(mut m) = e_ref.lock() {
                        m.insert(var_name.to_string(), val.clone());
                    }
                    if let Ok(mut st) = s_ref.lock() {
                        st.env_updates
                            .insert(var_name.to_string(), Some(val.clone()));
                        let logged_val = if crate::vault::is_sensitive_env_key(var_name) {
                            "••••••".to_string()
                        } else {
                            val.clone()
                        };
                        push_log(
                            &mut st,
                            format!("提取 {path} → env.{var_name} = {logged_val}"),
                        );
                    }
                    val
                }
                None => {
                    if let Ok(mut st) = s_ref.lock() {
                        push_log(&mut st, format!("⚠ 未找到路径 {path}，跳过提取 {var_name}"));
                    }
                    String::new()
                }
            }
        });
    }
    // Response header lookup helper
    {
        let hdrs: Vec<(String, String)> = resp.map(|r| r.headers.clone()).unwrap_or_default();
        engine.register_fn("getHeader", move |name: &str| -> String {
            hdrs.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name.trim()))
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        });
    }

    // Assertions
    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertStatus", move |expected: i64| {
            let passed = resp_status == expected;
            if let Ok(mut st) = s_ref.lock() {
                push_assertion(
                    &mut st,
                    AssertionResult {
                        name: format!("状态码 == {expected}"),
                        passed,
                        message: if passed {
                            format!("实际 {resp_status}")
                        } else {
                            format!("期望 {expected}，实际 {resp_status}")
                        },
                    },
                );
            }
        });
    }
    {
        let j_ref = resp_json.clone();
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertJson", move |path: &str, expected: Dynamic| {
            let exp_str = expected.to_string();
            let actual = j_ref
                .as_deref()
                .and_then(|root| eval_json_path_owned(root, path));
            let passed = actual.as_deref() == Some(exp_str.as_str());
            if let Ok(mut st) = s_ref.lock() {
                push_assertion(
                    &mut st,
                    AssertionResult {
                        name: format!("{path} == {exp_str}"),
                        passed,
                        message: match actual {
                            Some(a) if passed => format!("匹配 ({a})"),
                            Some(a) => format!("期望 {exp_str}，实际 {a}"),
                            None => format!("字段 {path} 不存在"),
                        },
                    },
                );
            }
        });
    }
    {
        let body_ref = resp_body.clone();
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertContains", move |needle: &str| {
            let passed = body_ref.contains(needle);
            if let Ok(mut st) = s_ref.lock() {
                push_assertion(
                    &mut st,
                    AssertionResult {
                        name: format!("响应包含 \"{needle}\""),
                        passed,
                        message: if passed {
                            "匹配".to_string()
                        } else {
                            format!("响应体中未找到 \"{needle}\"")
                        },
                    },
                );
            }
        });
    }
    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("assertTrue", move |name: &str, cond: bool| {
            if let Ok(mut st) = s_ref.lock() {
                push_assertion(
                    &mut st,
                    AssertionResult {
                        name: name.to_string(),
                        passed: cond,
                        message: if cond {
                            "通过".to_string()
                        } else {
                            "断言条件为 false".to_string()
                        },
                    },
                );
            }
        });
    }

    // Crypto, encoding, and utilities (bounded against >4 MiB host-FFI amplification DoS)
    engine.register_fn("md5", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            compute_md5(s)
        }
    });
    engine.register_fn("sha256", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            compute_sha256(s)
        }
    });
    engine.register_fn("hmacSha256", |secret: &str, msg: &str| {
        if secret.len() > MAX_FFI_INPUT_BYTES || msg.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            compute_hmac_sha256(secret, msg)
        }
    });
    engine.register_fn("sha512", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::sha512_hex(s)
        }
    });
    engine.register_fn("hmacSha512", |secret: &str, msg: &str| {
        if secret.len() > MAX_FFI_INPUT_BYTES || msg.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::hmac_sha512_hex(secret, msg)
        }
    });
    engine.register_fn(
        "rsaEncryptNoPadding",
        |plain: &str, modulus_hex: &str, exponent_hex: &str| {
            compute_rsa_no_padding_hex(plain, modulus_hex, exponent_hex, false)
        },
    );
    engine.register_fn(
        "rsaEncryptNoPadding",
        |plain: &str, modulus_hex: &str, exponent_hex: &str, reverse_bytes: bool| {
            compute_rsa_no_padding_hex(plain, modulus_hex, exponent_hex, reverse_bytes)
        },
    );
    engine.register_fn(
        "rsaEncryptJs",
        |plain: &str, modulus_hex: &str, exponent_hex: &str| {
            compute_rsa_no_padding_hex(plain, modulus_hex, exponent_hex, true)
        },
    );
    engine.register_fn("sm4EncryptEcb", |plain: &str, key_hex: &str| {
        if plain.len() > MAX_FFI_INPUT_BYTES || key_hex.len() > 128 {
            String::new()
        } else {
            crate::toolbox::sm4_encrypt_ecb_hex(plain, key_hex)
        }
    });
    engine.register_fn(
        "oaSm4Encrypt",
        |plain: &str, ott_id: &str, ott_token: &str| {
            if plain.len() > MAX_FFI_INPUT_BYTES || ott_id.len() > 256 || ott_token.len() > 1024 {
                String::new()
            } else {
                crate::toolbox::oa_sm4_encrypt(plain, ott_id, ott_token)
            }
        },
    );
    engine.register_fn("urlEncode", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::url_encode(s)
        }
    });
    engine.register_fn("urlDecode", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::url_decode(s).unwrap_or_else(|_| s.to_string())
        }
    });
    {
        let st = Arc::clone(&state);
        engine.register_fn("assertTest", move |name: &str, passed: bool| {
            if let Ok(mut s) = st.lock() {
                push_assertion(
                    &mut s,
                    AssertionResult {
                        name: name.to_string(),
                        passed,
                        message: if passed {
                            "通过".to_string()
                        } else {
                            "断言条件为 false".to_string()
                        },
                    },
                );
            }
        });
    }
    {
        let st = Arc::clone(&state);
        engine.register_fn("setUrl", move |url: &str| {
            if url.len() <= 8192
                && let Ok(mut s) = st.lock()
            {
                s.req_url_override = Some(url.to_string());
            }
        });
    }
    {
        let st = Arc::clone(&state);
        engine.register_fn("setMethod", move |method: &str| {
            if method.len() <= 16
                && let Ok(mut s) = st.lock()
            {
                s.req_method_override = Some(method.trim().to_ascii_uppercase());
            }
        });
    }
    {
        let st = Arc::clone(&state);
        engine.register_fn("setBody", move |body: &str| {
            if body.len() <= MAX_FFI_INPUT_BYTES
                && let Ok(mut s) = st.lock()
            {
                s.req_body_override = Some(body.to_string());
            }
        });
    }
    {
        let st = Arc::clone(&state);
        engine.register_fn("setParam", move |k: &str, v: &str| {
            if !k.trim().is_empty()
                && let Ok(mut s) = st.lock()
                && s.added_params.len() < MAX_SCRIPT_HEADERS
            {
                s.added_params.push((k.trim().to_string(), v.to_string()));
            }
        });
    }
    engine.register_fn("base64Encode", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::base64_encode(s.as_bytes())
        }
    });
    engine.register_fn("base64Decode", |s: &str| {
        if s.len() > MAX_FFI_INPUT_BYTES {
            String::new()
        } else {
            crate::toolbox::base64_decode(s)
                .map(|b| String::from_utf8_lossy(&b).to_string())
                .unwrap_or_default()
        }
    });
    engine.register_fn("timestamp", || -> String {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
            .to_string()
    });
    engine.register_fn("timestamp_ms", || -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    });
    engine.register_fn("timestampSec", || -> String {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
            .to_string()
    });
    engine.register_fn("uuid", || Uuid::new_v4().to_string());

    // Redis 内置支持：redisGet([url,] key) / redisSet([url,] key, val) / redisDel([url,] key)
    // 内部统一异步执行（直接复用 run_redis_blocking 的 Tokio 运行时，避免嵌套 block_on panic）
    async fn redis_client_get(client: RedisClient, key: String) -> Result<Option<Vec<u8>>, String> {
        match client {
            RedisClient::Single(c) => {
                let mut con = c
                    .get_multiplexed_async_connection()
                    .await
                    .map_err(|e| format!("连接失败: {e}"))?;
                con.get::<_, Option<Vec<u8>>>(&key)
                    .await
                    .map_err(|e| e.to_string())
            }
            RedisClient::Cluster(c) => {
                let mut con = c
                    .get_async_connection()
                    .await
                    .map_err(|e| format!("集群连接失败: {e}"))?;
                con.get::<_, Option<Vec<u8>>>(&key)
                    .await
                    .map_err(|e| e.to_string())
            }
        }
    }

    async fn redis_client_set(client: RedisClient, key: String, val: String) -> Result<(), String> {
        match client {
            RedisClient::Single(c) => {
                let mut con = c
                    .get_multiplexed_async_connection()
                    .await
                    .map_err(|e| format!("连接失败: {e}"))?;
                con.set::<_, _, ()>(&key, &val)
                    .await
                    .map_err(|e| e.to_string())
            }
            RedisClient::Cluster(c) => {
                let mut con = c
                    .get_async_connection()
                    .await
                    .map_err(|e| format!("集群连接失败: {e}"))?;
                con.set::<_, _, ()>(&key, &val)
                    .await
                    .map_err(|e| e.to_string())
            }
        }
    }

    async fn redis_client_del(client: RedisClient, key: String) -> Result<i64, String> {
        match client {
            RedisClient::Single(c) => {
                let mut con = c
                    .get_multiplexed_async_connection()
                    .await
                    .map_err(|e| format!("连接失败: {e}"))?;
                con.del::<_, i64>(&key).await.map_err(|e| e.to_string())
            }
            RedisClient::Cluster(c) => {
                let mut con = c
                    .get_async_connection()
                    .await
                    .map_err(|e| format!("集群连接失败: {e}"))?;
                con.del::<_, i64>(&key).await.map_err(|e| e.to_string())
            }
        }
    }

    {
        let ctx_client = api_ctx.as_ref().and_then(|c| c.redis_client.clone());
        let rt_handle = api_ctx.as_ref().and_then(|c| c.rt_handle.clone());
        let e_ref = Arc::clone(&live_env);
        let s_ref = Arc::clone(&state);
        let paused_ref = Arc::clone(&paused_io_nanos);

        let do_get = Arc::new({
            let ctx_client = ctx_client.clone();
            let rt_handle = rt_handle.clone();
            let e_ref = Arc::clone(&e_ref);
            let s_ref = Arc::clone(&s_ref);
            let paused_ref = Arc::clone(&paused_ref);
            move |url_opt: Option<&str>, key: &str| -> String {
                let client = match resolve_redis_client(url_opt, ctx_client.as_ref(), &e_ref) {
                    Ok(c) => c,
                    Err(e) => {
                        if let Ok(mut st) = s_ref.lock() {
                            push_log(&mut st, format!("⚠ redis.get[{key}] {e}"));
                        }
                        return String::new();
                    }
                };
                let key_owned = key.to_string();
                let res = run_redis_blocking(rt_handle.as_ref(), &paused_ref, move || {
                    redis_client_get(client, key_owned)
                });
                match res {
                    Ok(Some(bytes)) => decode_redis_bytes(bytes),
                    Ok(None) => String::new(),
                    Err(e) => {
                        if let Ok(mut st) = s_ref.lock() {
                            push_log(&mut st, format!("⚠ redis.get[{key}] 失败: {e}"));
                        }
                        String::new()
                    }
                }
            }
        });
        {
            let g = Arc::clone(&do_get);
            engine.register_fn("redisGet", move |key: &str| -> String { g(None, key) });
        }
        {
            let g = Arc::clone(&do_get);
            engine.register_fn("redisGet", move |url: &str, key: &str| -> String {
                g(Some(url), key)
            });
        }

        let do_set = Arc::new({
            let ctx_client = ctx_client.clone();
            let rt_handle = rt_handle.clone();
            let e_ref = Arc::clone(&e_ref);
            let s_ref = Arc::clone(&s_ref);
            let paused_ref = Arc::clone(&paused_ref);
            move |url_opt: Option<&str>, key: &str, val: &str| -> bool {
                let client = match resolve_redis_client(url_opt, ctx_client.as_ref(), &e_ref) {
                    Ok(c) => c,
                    Err(e) => {
                        if let Ok(mut st) = s_ref.lock() {
                            push_log(&mut st, format!("⚠ redis.set[{key}] {e}"));
                        }
                        return false;
                    }
                };
                let key_owned = key.to_string();
                let val_owned = val.to_string();
                let key_for_log = key_owned.clone();
                let val_for_log = val_owned.clone();
                let res = run_redis_blocking(rt_handle.as_ref(), &paused_ref, move || {
                    redis_client_set(client, key_owned, val_owned)
                });
                match res {
                    Ok(()) => {
                        if let Ok(mut st) = s_ref.lock() {
                            let logged = if crate::vault::is_sensitive_env_key(&key_for_log) {
                                "••••••"
                            } else {
                                &val_for_log
                            };
                            push_log(&mut st, format!("redis.set[{key_for_log}] = {logged}"));
                        }
                        true
                    }
                    Err(e) => {
                        if let Ok(mut st) = s_ref.lock() {
                            push_log(&mut st, format!("⚠ redis.set[{key_for_log}] 失败: {e}"));
                        }
                        false
                    }
                }
            }
        });
        {
            let s = Arc::clone(&do_set);
            engine.register_fn("redisSet", move |key: &str, val: &str| -> bool {
                s(None, key, val)
            });
        }
        {
            let s = Arc::clone(&do_set);
            engine.register_fn("redisSet", move |url: &str, key: &str, val: &str| -> bool {
                s(Some(url), key, val)
            });
        }

        let do_del = Arc::new({
            move |url_opt: Option<&str>, key: &str| -> bool {
                let client = match resolve_redis_client(url_opt, ctx_client.as_ref(), &e_ref) {
                    Ok(c) => c,
                    Err(e) => {
                        if let Ok(mut st) = s_ref.lock() {
                            push_log(&mut st, format!("⚠ redis.del[{key}] {e}"));
                        }
                        return false;
                    }
                };
                let key_owned = key.to_string();
                let res = run_redis_blocking(rt_handle.as_ref(), &paused_ref, move || {
                    redis_client_del(client, key_owned)
                });
                match res {
                    Ok(n) => n > 0,
                    Err(e) => {
                        if let Ok(mut st) = s_ref.lock() {
                            push_log(&mut st, format!("⚠ redis.del[{key}] 失败: {e}"));
                        }
                        false
                    }
                }
            }
        });
        {
            let d = Arc::clone(&do_del);
            engine.register_fn("redisDel", move |key: &str| -> bool { d(None, key) });
        }
        {
            let d = Arc::clone(&do_del);
            engine.register_fn("redisDel", move |url: &str, key: &str| -> bool {
                d(Some(url), key)
            });
        }
    }

    // Interactive human-in-the-loop prompt (`promptInput(title [, imageBase64 [, placeholder]])`)
    // and request abort helper (`abortRequest(reason)`).
    {
        let handler_opt = api_ctx.as_ref().and_then(|c| c.prompt_handler.clone());
        let s_ref = Arc::clone(&state);
        let paused_ref = Arc::clone(&paused_io_nanos);
        let do_prompt = Arc::new(
            move |title: &str, image_b64: Option<&str>, placeholder: Option<&str>| -> String {
                let Some(handler) = handler_opt.as_ref() else {
                    if let Ok(mut st) = s_ref.lock() {
                        push_log(
                            &mut st,
                            format!("⚠ promptInput(\"{title}\") 在非交互模式下不可用"),
                        );
                    }
                    return String::new();
                };
                let image_bytes = image_b64.and_then(decode_base64_image_bytes);
                let req = ScriptPromptRequest {
                    title: if title.trim().is_empty() {
                        "请输入内容".to_string()
                    } else {
                        title.trim().to_string()
                    },
                    placeholder: placeholder
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("输入内容后按 Enter 确认，Esc 取消…")
                        .to_string(),
                    image_bytes,
                };
                let t0 = Instant::now();
                let answer = handler(req);
                paused_ref.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
                match answer {
                    Some(val) => val,
                    None => {
                        if let Ok(mut st) = s_ref.lock() {
                            push_log(&mut st, format!("已取消输入: {title}"));
                        }
                        String::new()
                    }
                }
            },
        );
        for name in ["promptInput", "prompt"] {
            {
                let p = Arc::clone(&do_prompt);
                engine.register_fn(name, move |title: &str| -> String { p(title, None, None) });
            }
            {
                let p = Arc::clone(&do_prompt);
                engine.register_fn(name, move |title: &str, image_b64: &str| -> String {
                    p(title, Some(image_b64), None)
                });
            }
            {
                let p = Arc::clone(&do_prompt);
                engine.register_fn(
                    name,
                    move |title: &str, image_b64: &str, placeholder: &str| -> String {
                        p(title, Some(image_b64), Some(placeholder))
                    },
                );
            }
        }
        let s_abort = Arc::clone(&state);
        engine.register_fn("abortRequest", move |reason: &str| {
            if let Ok(mut st) = s_abort.lock() {
                let r = if reason.trim().is_empty() {
                    "请求已在前置脚本中取消".to_string()
                } else {
                    reason.trim().to_string()
                };
                push_log(&mut st, format!("⏹ {r}"));
                st.aborted_reason = Some(r);
            }
        });
    }

    {
        let s_ref = Arc::clone(&state);
        engine.register_fn("log", move |v: Dynamic| {
            if let Ok(mut st) = s_ref.lock() {
                push_log(&mut st, v.to_string());
            }
        });
    }

    let mut scope = Scope::new();
    scope.push("resp_status", resp_status);
    scope.push("resp_time", resp_time);
    scope.push("resp_body", resp_body);
    scope.push("status", resp_status);
    scope.push("duration", resp_time);

    let normalized = normalize_script_for_rhai(script);
    let exec_res = match compile_cached_ast(&normalized) {
        Ok(ast) => engine
            .eval_ast_with_scope::<Dynamic>(&mut scope, &ast)
            .map_err(|e| format!("{e}")),
        Err(compile_err) => Err(compile_err),
    };
    if let Err(err) = exec_res
        && let Ok(mut st) = state.lock()
    {
        let msg = format!("[Error] 脚本执行错误: {err}");
        st.logs.push(msg.clone());
        st.assertions.push(AssertionResult {
            name: "Script Execution".to_string(),
            passed: false,
            message: msg,
        });
    }

    if let Ok(st) = state.lock() {
        result = st.clone();
    }
    result
}

/// Compile-check a Rhai script offline and return `(line, col, message)` on syntax errors (#092).
pub fn check_rhai_syntax_with_position(script: &str) -> Result<(), (usize, usize, String)> {
    let engine = Engine::new();
    engine.compile(script).map(|_| ()).map_err(|e| {
        let pos = e.position();
        (
            pos.line().unwrap_or(1),
            pos.position().unwrap_or(1),
            e.to_string(),
        )
    })
}

/// Collect inherited pre/post scripts in onion order (#081):
/// - `pre_scripts`: Collection -> Folder -> ... -> Request
/// - `post_scripts`: Request -> ... -> Folder -> Collection
pub fn collect_inherited_scripts(
    node: &crate::model::TreeNode,
    all_nodes: &[crate::model::TreeNode],
) -> (Vec<String>, Vec<String>) {
    let mut chain = Vec::new();
    let mut visited = std::collections::HashSet::new();
    chain.push(node);
    visited.insert(node.id.as_str());
    let mut cur_parent = node.parent_id.as_deref();
    while let Some(pid) = cur_parent {
        if !visited.insert(pid) {
            break;
        }
        if let Some(parent) = all_nodes.iter().find(|n| n.id == pid) {
            chain.push(parent);
            cur_parent = parent.parent_id.as_deref();
        } else {
            break;
        }
    }
    let pre: Vec<String> = chain
        .iter()
        .rev()
        .filter_map(|n| n.pre_script.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let post: Vec<String> = chain
        .iter()
        .filter_map(|n| n.post_script.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    (pre, post)
}

/// Bounded HTTP sub-request descriptor callable from pre/post scripts (`sendRequest`) (#082).
#[derive(Debug, Clone)]
pub struct ScriptSubRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

/// Execute up to `max_calls` bounded HTTP sub-requests asynchronously on Tokio (#082).
pub async fn execute_script_subrequest(
    sub: &ScriptSubRequest,
    timeout_secs: u64,
    verify_ssl: bool,
) -> Result<(u16, String), String> {
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(!verify_ssl)
        .timeout(std::time::Duration::from_secs(timeout_secs.clamp(1, 30)))
        .build()
        .map_err(|e| format!("构造子请求客户端失败: {e}"))?;
    let method = reqwest::Method::from_bytes(sub.method.trim().to_uppercase().as_bytes())
        .map_err(|e| format!("无效子请求方法: {e}"))?;
    let mut rb = client.request(method, sub.url.trim());
    for (k, v) in &sub.headers {
        rb = rb.header(k.as_str(), v.as_str());
    }
    if let Some(ref b) = sub.body {
        rb = rb.body(b.clone());
    }
    let resp = rb
        .send()
        .await
        .map_err(|e| format!("脚本子请求失败: {e}"))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    Ok((status, text))
}

/// Apply added headers from a pre-request script onto a cloned node's header list.
/// Strips CR/LF control characters to prevent HTTP header injection.
pub fn apply_added_headers(headers: &mut Vec<KVItem>, added: &[(String, String)]) {
    for (k, v) in added {
        let clean_k = sanitize_header_part(k);
        let clean_v = sanitize_header_part(v);
        if clean_k.trim().is_empty() {
            continue;
        }
        if let Some(existing) = headers
            .iter_mut()
            .find(|h| h.key.eq_ignore_ascii_case(&clean_k))
        {
            existing.value = clean_v;
            existing.enabled = true;
        } else {
            headers.push(KVItem {
                id: crate::model::new_id(),
                key: clean_k,
                value: clean_v,
                enabled: true,
                description: None,
            });
        }
    }
}

/// Apply all mutations from a pre-request script (`added_headers`, `added_params`, URL/method/body overrides)
/// onto a cloned request `TreeNode`.
pub fn apply_pre_script_mutations(node: &mut crate::model::TreeNode, res: &ScriptExecutionResult) {
    apply_added_headers(&mut node.headers, &res.added_headers);
    for (k, v) in &res.added_params {
        if let Some(existing) = node.params.iter_mut().find(|p| p.key == *k) {
            existing.value = v.clone();
            existing.enabled = true;
        } else {
            node.params.push(KVItem {
                id: crate::model::new_id(),
                key: k.clone(),
                value: v.clone(),
                enabled: true,
                description: None,
            });
        }
    }
    if let Some(url) = &res.req_url_override {
        node.url = Some(url.clone());
    }
    if let Some(method) = &res.req_method_override {
        node.method = Some(method.clone());
    }
    if let Some(body) = &res.req_body_override {
        node.body = Some(body.clone());
    }
}

fn build_call_api_error_map(err: String) -> rhai::Map {
    let mut m = rhai::Map::new();
    m.insert("ok".into(), Dynamic::from(false));
    m.insert("status".into(), Dynamic::from(0_i64));
    m.insert("status_text".into(), Dynamic::from(String::new()));
    m.insert("duration_ms".into(), Dynamic::from(0_i64));
    m.insert("content_type".into(), Dynamic::from(String::new()));
    m.insert("contentType".into(), Dynamic::from(String::new()));
    m.insert("body".into(), Dynamic::from(String::new()));
    m.insert("body_base64".into(), Dynamic::from(String::new()));
    m.insert("bodyBase64".into(), Dynamic::from(String::new()));
    m.insert("headers".into(), Dynamic::from_map(rhai::Map::new()));
    m.insert("json".into(), Dynamic::UNIT);
    m.insert("error".into(), Dynamic::from(err));
    m
}

async fn execute_sub_node_network(
    node: TreeNode,
    all_nodes: Vec<TreeNode>,
    env: EnvConfig,
    req_proxy_ov: Option<RequestProxyOverride>,
    mut proxy_mode: String,
    mut proxy_config: ProxyConfig,
    cookies: Vec<CookieRecord>,
    timeout_secs: u64,
    verify_ssl: bool,
) -> Result<HttpResponseData, String> {
    let is_ssh_mode = req_proxy_ov.as_ref().is_some_and(|ov| ov.mode == "ssh");
    if let Some(ref ov) = req_proxy_ov
        && ov.mode == "ssh"
    {
        let h = ov.ssh_host.clone();
        let p = ov.ssh_port.clone();
        let u = ov.ssh_username.clone();
        let pw = ov.ssh_password.clone();
        match tokio::task::spawn_blocking(move || {
            crate::ssh_tunnel::ensure_ssh_socks5_tunnel(&h, &p, &u, &pw)
        })
        .await
        {
            Ok(Ok((_lp, cfg))) => {
                proxy_mode = "manual".to_string();
                proxy_config = cfg;
            }
            Ok(Err(e)) => return Err(e),
            Err(e) => return Err(format!("SSH 隧道任务异常: {e}")),
        }
    }

    let method_up = node.method_str().to_ascii_uppercase();
    if method_up == "PLUGIN" {
        crate::plugins::execute_plugin_node(node, all_nodes, env.vars, proxy_mode, proxy_config)
            .await
    } else if method_up == "GRPC" {
        let raw_url = crate::http_engine::resolve_template(node.url_str(), &env.vars);
        let svc_method = node
            .params
            .iter()
            .find(|p| p.key == "grpc_method" || p.key == "method")
            .map(|p| crate::http_engine::resolve_template(&p.value, &env.vars))
            .unwrap_or_default();
        let proto_path = node
            .params
            .iter()
            .find(|p| p.key == "grpc_proto")
            .map(|p| crate::http_engine::resolve_template(&p.value, &env.vars))
            .filter(|s| !s.trim().is_empty());
        let plaintext = raw_url.starts_with("http://");
        let hdrs: Vec<(String, String)> = node
            .headers
            .iter()
            .filter(|h| h.enabled && !h.key.trim().is_empty())
            .map(|h| {
                (
                    crate::http_engine::resolve_template(&h.key, &env.vars),
                    crate::http_engine::resolve_template(&h.value, &env.vars),
                )
            })
            .collect();
        let body = crate::http_engine::resolve_template(node.body_str(), &env.vars);
        crate::grpc_engine::execute_grpc_request_with_options(
            raw_url,
            svc_method,
            proto_path,
            plaintext,
            hdrs,
            body,
            node.auth.clone(),
            env.vars,
            verify_ssl,
        )
        .await
    } else {
        let res = crate::http_engine::execute_request_with_options(
            node.clone(),
            Some(env.clone()),
            proxy_mode,
            proxy_config,
            &cookies,
            timeout_secs,
            verify_ssl,
            None,
        )
        .await;
        if let Err(ref err_msg) = res
            && is_ssh_mode
            && (err_msg.contains("SOCKS") || err_msg.contains("socks"))
            && let Some(ref ov) = req_proxy_ov
        {
            let h = ov.ssh_host.clone();
            let p = ov.ssh_port.clone();
            let u = ov.ssh_username.clone();
            let pw = ov.ssh_password.clone();
            return match tokio::task::spawn_blocking(move || {
                crate::ssh_tunnel::execute_http_via_ssh_curl(
                    &node,
                    Some(&env),
                    &h,
                    &p,
                    &u,
                    &pw,
                    timeout_secs,
                    verify_ssl,
                )
            })
            .await
            {
                Ok(r) => r,
                Err(e) => Err(format!("SSH 远程转发异常: {e}")),
            };
        }
        res
    }
}

fn execute_call_api_sync(
    target: &str,
    opts: Option<rhai::Map>,
    ctx_opt: Option<&Arc<ScriptApiContext>>,
    live_env: &Arc<Mutex<HashMap<String, String>>>,
    parent_state: &Arc<Mutex<ScriptExecutionResult>>,
) -> rhai::Map {
    let log_err = |msg: String| -> rhai::Map {
        if let Ok(mut st) = parent_state.lock() {
            push_log(&mut st, format!("⚠ {msg}"));
        }
        build_call_api_error_map(msg)
    };

    let Some(ctx) = ctx_opt else {
        return log_err("callApi 不可用: 当前执行上下文未关联工作区接口集合".to_string());
    };
    let Some(found) = resolve_workspace_api_node(&ctx.all_nodes, target) else {
        return log_err(format!("callApi 未找到接口: \"{target}\""));
    };
    if ctx.call_stack.contains(&found.id) {
        let mut names: Vec<String> = ctx
            .call_stack
            .iter()
            .map(|id| {
                ctx.all_nodes
                    .iter()
                    .find(|n| &n.id == id)
                    .map(|n| n.name.clone())
                    .unwrap_or_else(|| id.clone())
            })
            .collect();
        names.push(found.name.clone());
        return log_err(format!("callApi 检测到循环调用: {}", names.join(" → ")));
    }
    if ctx.depth >= MAX_CALL_API_DEPTH {
        return log_err(format!(
            "callApi 超过最大嵌套深度 ({MAX_CALL_API_DEPTH}): \"{}\"",
            found.name
        ));
    }
    let call_idx = ctx.total_calls.fetch_add(1, Ordering::Relaxed);
    if call_idx >= MAX_CALL_API_COUNT {
        return log_err(format!(
            "callApi 单次脚本调用总数超过上限 ({MAX_CALL_API_COUNT})"
        ));
    }

    let method_up = found.method_str().to_ascii_uppercase();
    if matches!(method_up.as_str(), "WS" | "SSE") {
        return log_err(format!(
            "callApi 暂不支持长连接流式接口 ({method_up}): \"{}\"",
            found.name
        ));
    }

    let mut sub_node = found.clone();
    if let Some((eff_auth, _)) =
        crate::http_engine::resolve_effective_auth(&sub_node, &ctx.all_nodes)
    {
        sub_node.auth = Some(eff_auth);
    }

    let mut sub_env_vars = live_env.lock().map(|m| m.clone()).unwrap_or_default();

    // Apply optional call-site overrides (`method`, `url`, `body`, `headers`, `params`, `vars`)
    if let Some(opt_map) = opts {
        if let Some(m) = opt_map
            .get("method")
            .and_then(|v| v.clone().into_string().ok())
            && !m.trim().is_empty()
        {
            sub_node.method = Some(m.trim().to_ascii_uppercase());
        }
        if let Some(u) = opt_map
            .get("url")
            .and_then(|v| v.clone().into_string().ok())
            && !u.trim().is_empty()
        {
            sub_node.url = Some(u);
        }
        if let Some(b_dyn) = opt_map.get("body") {
            let body_str = if let Ok(s) = b_dyn.clone().into_string() {
                s
            } else {
                serde_json::to_string(&rhai_dynamic_to_json_value(b_dyn)).unwrap_or_default()
            };
            sub_node.body = Some(body_str);
        }
        if let Some(h_dyn) = opt_map.get("headers")
            && let Some(h_map) = h_dyn.read_lock::<rhai::Map>()
        {
            let pairs: Vec<(String, String)> = h_map
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            apply_added_headers(&mut sub_node.headers, &pairs);
        }
        if let Some(p_dyn) = opt_map.get("params")
            && let Some(p_map) = p_dyn.read_lock::<rhai::Map>()
        {
            for (k, v) in p_map.iter() {
                let ks = k.to_string();
                let vs = v.to_string();
                if let Some(ex) = sub_node.params.iter_mut().find(|p| p.key == ks) {
                    ex.value = vs;
                    ex.enabled = true;
                } else {
                    sub_node.params.push(KVItem {
                        id: crate::model::new_id(),
                        key: ks,
                        value: vs,
                        enabled: true,
                        description: None,
                    });
                }
            }
        }
        if let Some(v_dyn) = opt_map.get("vars")
            && let Some(v_map) = v_dyn.read_lock::<rhai::Map>()
        {
            for (k, v) in v_map.iter() {
                sub_env_vars.insert(k.to_string(), v.to_string());
            }
        }
    }

    if ctx.auto_trace_header
        && !sub_node
            .headers
            .iter()
            .any(|h| h.enabled && h.key.eq_ignore_ascii_case("traceparent"))
    {
        sub_node.headers.push(KVItem {
            id: crate::model::new_id(),
            key: "traceparent".to_string(),
            value: crate::security::generate_traceparent(),
            enabled: true,
            description: Some("W3C Auto TraceId".to_string()),
        });
    }

    let mut child_ctx_raw = (**ctx).clone();
    child_ctx_raw.depth += 1;
    child_ctx_raw.call_stack.push(sub_node.id.clone());
    let child_ctx = Arc::new(child_ctx_raw);
    let sub_label = format!("{} {}", sub_node.method_str().to_uppercase(), sub_node.name);

    // 1. Sub-request Pre-script
    if let Some(pre) = sub_node.pre_script.clone()
        && !pre.trim().is_empty()
    {
        let pre_res = run_pre_script_with_context(
            &pre,
            &sub_env_vars,
            &sub_node,
            Some(Arc::clone(&child_ctx)),
        );
        for (k, v) in &pre_res.env_updates {
            match v {
                Some(val) => {
                    sub_env_vars.insert(k.clone(), val.clone());
                    if let Ok(mut le) = live_env.lock() {
                        le.insert(k.clone(), val.clone());
                    }
                }
                None => {
                    sub_env_vars.remove(k);
                    if let Ok(mut le) = live_env.lock() {
                        le.remove(k);
                    }
                }
            }
        }
        if let Ok(mut st) = parent_state.lock() {
            for (k, v) in pre_res.env_updates.clone() {
                st.env_updates.insert(k, v);
            }
            for l in &pre_res.logs {
                push_log(&mut st, format!("  [{sub_label}] {l}"));
            }
        }
        apply_pre_script_mutations(&mut sub_node, &pre_res);
    }

    // 2. Resolve sub-request proxy / SSH jumpbox override
    let req_proxy_ov = ctx
        .request_proxy_overrides
        .get(&sub_node.id)
        .map(|ov| crate::ssh_tunnel::resolve_live_proxy_override(ov, &ctx.saved_proxy_presets));
    let (proxy_mode, proxy_config) = req_proxy_ov
        .as_ref()
        .map(|ov| {
            ov.resolve(
                &ctx.default_proxy_mode,
                &ctx.default_proxy_config,
                &ctx.proxy_profiles,
            )
        })
        .unwrap_or_else(|| {
            (
                ctx.default_proxy_mode.clone(),
                ctx.default_proxy_config.clone(),
            )
        });

    let snap_cookies = ctx.cookies.lock().map(|c| c.clone()).unwrap_or_default();
    let sub_env_cfg = EnvConfig {
        id: "script_call_env".to_string(),
        name: "ScriptCall".to_string(),
        vars: sub_env_vars.clone(),
    };
    let all_nodes_vec = (*ctx.all_nodes).clone();
    let timeout_secs = ctx.timeout_secs.clamp(2, 120);
    let verify_ssl = ctx.verify_ssl;
    let node_for_net = sub_node.clone();

    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<HttpResponseData, String>>(1);
    let on_current_thread_rt = tokio::runtime::Handle::try_current()
        .is_ok_and(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::CurrentThread);

    if !on_current_thread_rt && let Some(ref handle) = ctx.rt_handle {
        handle.spawn(async move {
            let r = execute_sub_node_network(
                node_for_net,
                all_nodes_vec,
                sub_env_cfg,
                req_proxy_ov,
                proxy_mode,
                proxy_config,
                snap_cookies,
                timeout_secs,
                verify_ssl,
            )
            .await;
            let _ = tx.send(r);
        });
    } else {
        std::thread::spawn(move || {
            let r = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("创建脚本请求运行时失败: {e}"))
                .and_then(|rt| {
                    rt.block_on(execute_sub_node_network(
                        node_for_net,
                        all_nodes_vec,
                        sub_env_cfg,
                        req_proxy_ov,
                        proxy_mode,
                        proxy_config,
                        snap_cookies,
                        timeout_secs,
                        verify_ssl,
                    ))
                });
            let _ = tx.send(r);
        });
    }

    let net_res = match rx.recv_timeout(Duration::from_secs(timeout_secs + 5)) {
        Ok(r) => r,
        Err(_) => Err(format!("callApi 请求超时 ({}s)", timeout_secs)),
    };

    match net_res {
        Ok(resp) => {
            // Capture Set-Cookie headers into shared cookie jar
            let new_cookies =
                crate::http_engine::extract_set_cookies(&resp.final_url, &resp.headers);
            if !new_cookies.is_empty()
                && let Ok(mut jar) = ctx.cookies.lock()
            {
                for nc in new_cookies {
                    if let Some(ex) = jar
                        .iter_mut()
                        .find(|c| c.domain == nc.domain && c.name == nc.name)
                    {
                        ex.value = nc.value;
                    } else {
                        jar.push(nc);
                    }
                }
            }

            // 3. Sub-request Post-script (propagates `extract` / `setEnv` immediately!)
            if let Some(post) = sub_node.post_script.as_deref()
                && !post.trim().is_empty()
            {
                let post_res =
                    run_script_with_context(post, &sub_env_vars, Some(&resp), Some(child_ctx));
                for (k, v) in &post_res.env_updates {
                    match v {
                        Some(val) => {
                            if let Ok(mut le) = live_env.lock() {
                                le.insert(k.clone(), val.clone());
                            }
                        }
                        None => {
                            if let Ok(mut le) = live_env.lock() {
                                le.remove(k);
                            }
                        }
                    }
                }
                if let Ok(mut st) = parent_state.lock() {
                    for (k, v) in post_res.env_updates {
                        st.env_updates.insert(k, v);
                    }
                    for l in &post_res.logs {
                        push_log(&mut st, format!("  [{sub_label}] {l}"));
                    }
                }
            }

            if let Ok(mut st) = parent_state.lock() {
                push_log(
                    &mut st,
                    format!(
                        "↪ callApi [{sub_label}] → {} {} ({}ms)",
                        resp.status, resp.status_text, resp.duration_ms
                    ),
                );
            }

            let mut hdr_map = rhai::Map::new();
            for (k, v) in &resp.headers {
                hdr_map.insert(k.as_str().into(), Dynamic::from(v.clone()));
                let low = k.to_ascii_lowercase();
                if low != *k {
                    hdr_map.insert(low.into(), Dynamic::from(v.clone()));
                }
            }
            let parsed_json = serde_json::from_str::<Value>(resp.body.trim())
                .ok()
                .map(|v| json_value_to_rhai_dynamic(&v))
                .unwrap_or(Dynamic::UNIT);
            let ok = (200..300).contains(&resp.status);

            let body_base64 = if let Some(ref raw) = resp.raw_bytes {
                if raw.len() <= MAX_FFI_INPUT_BYTES {
                    crate::toolbox::base64_encode(raw)
                } else {
                    String::new()
                }
            } else if resp.body.len() <= MAX_FFI_INPUT_BYTES {
                crate::toolbox::base64_encode(resp.body.as_bytes())
            } else {
                String::new()
            };

            let mut out = rhai::Map::new();
            out.insert("ok".into(), Dynamic::from(ok));
            out.insert("status".into(), Dynamic::from(resp.status as i64));
            out.insert("status_text".into(), Dynamic::from(resp.status_text));
            out.insert("duration_ms".into(), Dynamic::from(resp.duration_ms as i64));
            out.insert(
                "content_type".into(),
                Dynamic::from(resp.content_type.clone()),
            );
            out.insert("contentType".into(), Dynamic::from(resp.content_type));
            out.insert("body".into(), Dynamic::from(resp.body));
            out.insert("body_base64".into(), Dynamic::from(body_base64.clone()));
            out.insert("bodyBase64".into(), Dynamic::from(body_base64));
            out.insert("headers".into(), Dynamic::from_map(hdr_map));
            out.insert("json".into(), parsed_json);
            out.insert("error".into(), Dynamic::from(String::new()));
            out
        }
        Err(err) => log_err(format!("callApi [{sub_label}] 请求失败: {err}")),
    }
}

/// Execute a pre-request script with full read access to `req_method`, `req_url`, `req_body`.
pub fn run_pre_script_with_request(
    script: &str,
    env: &HashMap<String, String>,
    node: &crate::model::TreeNode,
) -> ScriptExecutionResult {
    run_pre_script_with_context(script, env, node, None)
}

/// Execute a pre-request script with full read access to `req_method`, `req_url`, `req_body`
/// AND optional workspace API invocation context (`callApi`).
pub fn run_pre_script_with_context(
    script: &str,
    env: &HashMap<String, String>,
    node: &crate::model::TreeNode,
    api_ctx: Option<Arc<ScriptApiContext>>,
) -> ScriptExecutionResult {
    if script.trim().is_empty() {
        return ScriptExecutionResult::default();
    }
    let prefix = format!(
        "let req_method = {};\nlet req_url = {};\nlet req_body = {};\n",
        serde_json::to_string(node.method_str()).unwrap_or_else(|_| "\"GET\"".to_string()),
        serde_json::to_string(node.url_str()).unwrap_or_else(|_| "\"\"".to_string()),
        serde_json::to_string(node.body_str()).unwrap_or_else(|_| "\"\"".to_string()),
    );
    let combined = format!("{prefix}{script}");
    run_script_with_context(&combined, env, None, api_ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_pre_and_post_scripts_with_assertions_and_extract() {
        let env = HashMap::new();
        let pre = r#"
            pm.environment.set("traceId", "tr-001");
            setHeader("X-Trace", pm.environment.get("traceId"));
        "#;
        let pre_res = run_script(pre, &env, None);
        assert_eq!(
            pre_res.env_updates.get("traceId"),
            Some(&Some("tr-001".to_string()))
        );
        assert_eq!(
            pre_res.added_headers,
            vec![("X-Trace".into(), "tr-001".into())]
        );

        let resp = HttpResponseData {
            status: 200,
            status_text: "OK".into(),
            duration_ms: 42,
            size_bytes: 50,
            headers: vec![],
            body: r#"{"code":"0000","data":{"hxToken":"tok_xyz"}}"#.into(),
            formatted_body: String::new(),
            content_type: "application/json".into(),
            final_url: "https://api.test".into(),
            timeline: None,
            ai_metrics: None,
            raw_bytes: None,
            cached_pretty_lines: std::sync::Arc::new(Vec::new()),
            cached_raw_lines: std::sync::Arc::new(Vec::new()),
            cached_json: None,
            leak_warnings: Vec::new(),
        };
        let post = r#"
            assertStatus(200);
            assertJson("$.code", "0000");
            extract("hxToken", "$.data.hxToken");
        "#;
        let post_res = run_script(post, &env, Some(&resp));
        assert_eq!(post_res.assertions.len(), 2);
        assert!(post_res.assertions.iter().all(|a| a.passed));
        assert_eq!(
            post_res.env_updates.get("hxToken"),
            Some(&Some("tok_xyz".to_string()))
        );
        // Sensitive env key `hxToken` must be masked in logs
        assert!(post_res.logs.iter().all(|l| !l.contains("tok_xyz")));
    }

    #[test]
    fn rhai_crypto_signing_and_control_flow() {
        let mut env = HashMap::new();
        env.insert("appSecret".into(), "secret123".into());
        let script = r#"
            let ts = "1700000000";
            let secret = getEnv("appSecret");
            let sig = hmacSha256(secret, "GET:/api/orders:" + ts);
            let h = sha256("hello");
            let m = md5("hello");
            if sig.len() == 64 {
                setHeader("X-Signature", sig);
                setEnv("lastHash", h);
                setEnv("lastMd5", m);
            }
            assertTrue("sha256 length", h.len() == 64);
        "#;
        let res = run_script(script, &env, None);
        assert_eq!(res.added_headers.len(), 1);
        assert_eq!(res.added_headers[0].0, "X-Signature");
        assert_eq!(res.added_headers[0].1.len(), 64);
        assert_eq!(
            res.env_updates.get("lastMd5"),
            Some(&Some("5d41402abc4b2a76b9719d911017c592".to_string()))
        );
        assert!(res.assertions.iter().all(|a| a.passed));
    }

    #[test]
    fn normalizer_preserves_string_literals_and_date_now_is_numeric() {
        let env = HashMap::new();
        let script = r#"
            let literal = "keep console.log(Date.now()) and pm.response.code intact";
            let now = Date.now();
            assertTrue("numeric epoch ms", now > 1_000_000_000_000);
            setEnv("literalOut", literal);
        "#;
        let res = run_script(script, &env, None);
        assert!(res.assertions.iter().all(|a| a.passed));
        assert_eq!(
            res.env_updates.get("literalOut"),
            Some(&Some(
                "keep console.log(Date.now()) and pm.response.code intact".to_string()
            ))
        );
    }

    #[test]
    fn strips_crlf_masks_sensitive_logs_and_records_errors_as_failed_assertion() {
        let env = HashMap::new();
        let script = r#"
            setHeader("Authorization\r\n", "Bearer super-secret\r\nX-Injected: 1");
            setEnv("api_password", "pw12345");
        "#;
        let res = run_script(script, &env, None);
        assert_eq!(
            res.added_headers,
            vec![(
                "Authorization".into(),
                "Bearer super-secretX-Injected: 1".into()
            )]
        );
        assert!(res.logs.iter().all(|l| !l.contains("super-secret")));
        assert!(res.logs.iter().all(|l| !l.contains("pw12345")));

        let err_res = run_script("let x = ;", &env, None);
        assert!(err_res.assertions.iter().any(|a| !a.passed));
        assert!(err_res.logs.iter().any(|l| l.contains("[Error]")));
    }

    #[test]
    fn eval_json_path_supports_quoted_bracket_keys() {
        let v: Value = serde_json::json!({
            "a.b": { "c": [{"d.e": "ok"}] }
        });
        assert_eq!(
            eval_json_path(&v, r#"$["a.b"].c[0]['d.e']"#),
            Some(&Value::String("ok".into()))
        );
    }

    #[test]
    fn pre_script_reads_req_body_and_applies_set_body_mutation() {
        let mut node = crate::model::TreeNode::new_request("req-1".into(), "Login", None);
        node.method = Some("POST".into());
        node.url = Some("https://example.test/api/login".into());
        node.body = Some(r#"{"username":"demo","password":"secret123","loginType":"3"}"#.into());
        let pre = r#"
let key = "\"password\"";
let k_idx = req_body.index_of(key);
if k_idx >= 0 {
    let p1 = k_idx + key.len();
    let after_key = req_body.sub_string(p1, req_body.len() - p1);
    let colon = after_key.index_of(":");
    if colon >= 0 {
        let p2 = colon + 1;
        let after_colon = after_key.sub_string(p2, after_key.len() - p2);
        let q1 = after_colon.index_of("\"");
        if q1 >= 0 {
            let p3 = q1 + 1;
            let val_rest = after_colon.sub_string(p3, after_colon.len() - p3);
            let q2 = val_rest.index_of("\"");
            if q2 > 0 {
                let raw_pwd = val_rest.sub_string(0, q2);
                if raw_pwd.len() != 64 {
                    let hashed = sha256(raw_pwd);
                    let prefix_len = p1 + p2 + p3;
                    let new_body = req_body.sub_string(0, prefix_len)
                        + hashed
                        + val_rest.sub_string(q2, val_rest.len() - q2);
                    setBody(new_body);
                }
            }
        }
    }
}
"#;
        let res = run_pre_script_with_request(pre, &HashMap::new(), &node);
        assert!(
            res.logs.iter().all(|l| !l.contains("[Error]")),
            "unexpected script error: {:?}",
            res.logs
        );
        apply_pre_script_mutations(&mut node, &res);
        let expected_hash = compute_sha256("secret123");
        assert_eq!(
            node.body.as_deref(),
            Some(
                format!(r#"{{"username":"demo","password":"{expected_hash}","loginType":"3"}}"#)
                    .as_str()
            )
        );
    }

    #[test]
    fn call_api_invokes_workspace_request_propagates_env_and_prevents_cycles() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let addr = listener.local_addr().unwrap();
        let server_thread = std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");
                let has_pre_hdr = req_str
                    .lines()
                    .any(|l| l.to_ascii_lowercase().starts_with("x-sub-pre: applied"));
                let has_override_hdr = req_str
                    .lines()
                    .any(|l| l.to_ascii_lowercase().starts_with("x-caller-override: 1"));
                let resp_body = format!(
                    r#"{{"code":0,"data":{{"token":"tok_live_99","line":"{}","subPre":{},"override":{}}}}}"#,
                    first_line, has_pre_hdr, has_override_hdr
                );
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Server-Trace: tr-777\r\nSet-Cookie: sid=s_abc; Path=/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                let _ = stream.write_all(http_resp.as_bytes());
            }
        });

        let root_folder = crate::model::TreeNode::new_folder("fld-root".into(), "模块A", None);
        let auth_folder = crate::model::TreeNode::new_folder(
            "fld-auth".into(),
            "授权认证",
            Some("fld-root".into()),
        );

        let mut login_req = crate::model::TreeNode::new_request(
            "req-login".into(),
            "账号登录",
            Some("fld-auth".into()),
        );
        login_req.method = Some("POST".into());
        login_req.url = Some(format!("http://{addr}/api/login"));
        login_req.pre_script = Some(r#"setHeader("X-Sub-Pre", "applied");"#.into());
        login_req.post_script = Some(r#"extract("extractedToken", "$.data.token");"#.into());

        let mut cycle_a = crate::model::TreeNode::new_request("req-ca".into(), "CycleA", None);
        cycle_a.method = Some("GET".into());
        cycle_a.url = Some(format!("http://{addr}/ca"));
        cycle_a.pre_script = Some(
            r#"
            let r = callApi("CycleB");
            setEnv("cycleErr", r.error);
            "#
            .into(),
        );

        let mut cycle_b = crate::model::TreeNode::new_request("req-cb".into(), "CycleB", None);
        cycle_b.method = Some("GET".into());
        cycle_b.url = Some(format!("http://{addr}/cb"));
        cycle_b.pre_script = Some(
            r#"
            let r2 = callApi("CycleA");
            if !r2.ok {
                setEnv("innerCycleDetected", "yes");
            }
            "#
            .into(),
        );

        let mut order_req =
            crate::model::TreeNode::new_request("req-order".into(), "创建订单", None);
        order_req.method = Some("POST".into());
        order_req.url = Some(format!("http://{addr}/api/orders"));

        let all_nodes = vec![
            root_folder,
            auth_folder,
            login_req.clone(),
            cycle_a.clone(),
            cycle_b,
            order_req.clone(),
        ];

        // Verify path resolution & formatting
        assert_eq!(
            format_api_call_ref(&login_req, &all_nodes),
            "授权认证/账号登录"
        );
        assert_eq!(
            resolve_workspace_api_node(&all_nodes, "模块A/授权认证/账号登录")
                .map(|n| n.id.as_str()),
            Some("req-login")
        );
        assert_eq!(
            resolve_workspace_api_node(&all_nodes, "授权认证/账号登录").map(|n| n.id.as_str()),
            Some("req-login")
        );

        // 1. Pre-script calling `callApi` with & without overrides, reading JSON & propagated env
        let mut ctx = ScriptApiContext::new(all_nodes.clone()).with_caller_id("req-order");
        ctx.default_proxy_mode = "direct".to_string();
        let shared_ctx = Arc::new(ctx);

        let caller_pre = r#"
            let res = callApi("授权认证/账号登录", #{
                headers: #{ "X-Caller-Override": "1" },
                params: #{ "channel": "h5" }
            });
            assertTrue("callApi ok", res.ok && res.status == 200);
            assertTrue("sub pre_script ran", res.json.data.subPre == true);
            assertTrue("override header & param applied", res.json.data.override == true && res.json.data.line.contains("channel=h5"));
            assertTrue("response header accessible", res.headers["x-server-trace"] == "tr-777");
            assertTrue("bodyBase64 populated", res.bodyBase64.len() > 0 && res.body_base64 == res.bodyBase64);
            assertTrue("contentType populated", res.contentType.contains("json") && res.content_type == res.contentType);
            let tok_by_path = jsonPathOf(res, "$.data.token");
            let tok_by_env = getEnv("extractedToken");
            assertTrue("jsonPathOf & sub post_script extract match", tok_by_path == "tok_live_99" && tok_by_env == "tok_live_99");
            setHeader("Authorization", "Bearer " + tok_by_path);
        "#;

        let res = run_pre_script_with_context(
            caller_pre,
            &HashMap::new(),
            &order_req,
            Some(Arc::clone(&shared_ctx)),
        );
        assert!(
            res.logs.iter().all(|l| !l.contains("[Error]")),
            "unexpected script error: {:?}",
            res.logs
        );
        assert!(
            res.assertions.iter().all(|a| a.passed),
            "failed assertions: {:?}",
            res.assertions
        );
        assert_eq!(
            res.added_headers,
            vec![("Authorization".into(), "Bearer tok_live_99".into())]
        );
        assert_eq!(
            res.env_updates.get("extractedToken"),
            Some(&Some("tok_live_99".into()))
        );
        // Cookie from sub-request should be captured in shared cookie jar
        assert!(
            shared_ctx
                .cookies
                .lock()
                .unwrap()
                .iter()
                .any(|c| c.name == "sid" && c.value == "s_abc")
        );

        // 2. Mutual recursion A -> B -> A must detect cycle cleanly without hanging
        let mut cyc_ctx = ScriptApiContext::new(all_nodes).with_caller_id("req-ca");
        cyc_ctx.default_proxy_mode = "direct".to_string();
        let cyc_res = run_pre_script_with_context(
            cycle_a.pre_script.as_deref().unwrap(),
            &HashMap::new(),
            &cycle_a,
            Some(Arc::new(cyc_ctx)),
        );
        assert_eq!(
            cyc_res.env_updates.get("innerCycleDetected"),
            Some(&Some("yes".into()))
        );

        let _ = server_thread.join();
    }

    #[test]
    fn conditional_token_fetch_and_template_password_hash_compile_and_execute() {
        let mut node = crate::model::TreeNode::new_request("req-seat".into(), "SeatLogin", None);
        node.method = Some("POST".into());
        node.url = Some("https://example.test/api/seat".into());
        node.body = Some(
            r#"{"username":"demo","password":"{{seatPwd}}","validateToken":"{{validateToken}}"}"#
                .into(),
        );
        let mut env = HashMap::new();
        env.insert("seatPwd".into(), "plain_pw_1".into());
        env.insert("validateToken".into(), "tok_pre_fetched".into());

        let script = r#"
let cur_vtoken = getEnv("validateToken");
if cur_vtoken == "" {
    let cap_res = callApi("Auth/GetToken");
    if cap_res.ok {
        let fresh_tok = jsonPathOf(cap_res, "$.validateToken");
        if fresh_tok != "" {
            setEnv("validateToken", fresh_tok);
        }
    }
}
let key = "\"password\"";
let k_idx = req_body.index_of(key);
if k_idx >= 0 {
    let p1 = k_idx + key.len();
    let after_key = req_body.sub_string(p1, req_body.len() - p1);
    let colon = after_key.index_of(":");
    if colon >= 0 {
        let p2 = colon + 1;
        let after_colon = after_key.sub_string(p2, after_key.len() - p2);
        let q1 = after_colon.index_of("\"");
        if q1 >= 0 {
            let p3 = q1 + 1;
            let val_rest = after_colon.sub_string(p3, after_colon.len() - p3);
            let q2 = val_rest.index_of("\"");
            if q2 > 0 {
                let raw_pwd = val_rest.sub_string(0, q2);
                if raw_pwd.starts_with("{{") && raw_pwd.ends_with("}}") {
                    let var_key = raw_pwd.sub_string(2, raw_pwd.len() - 4);
                    var_key.trim();
                    raw_pwd = getEnv(var_key);
                }
                if raw_pwd != "" && raw_pwd.len() != 64 {
                    let hashed = sha256(raw_pwd);
                    let prefix_len = p1 + p2 + p3;
                    let new_body = req_body.sub_string(0, prefix_len)
                        + hashed
                        + val_rest.sub_string(q2, val_rest.len() - q2);
                    setBody(new_body);
                }
            }
        }
    }
}
"#;
        let res = run_pre_script_with_request(script, &env, &node);
        assert!(
            res.logs.iter().all(|l| !l.contains("[Error]")),
            "script error: {:?}",
            res.logs
        );
        apply_pre_script_mutations(&mut node, &res);
        let expected = compute_sha256("plain_pw_1");
        assert!(node.body_str().contains(&expected));
        assert!(node.body_str().contains("{{validateToken}}"));
    }

    #[test]
    fn redis_helpers_and_java_tc_string_decoding_work() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;

        // 1. Java JdkSerializationRedisSerializer TC_STRING unwrap
        let java_bytes = vec![
            0xAC, 0xED, 0x00, 0x05, 0x74, 0x00, 0x05, b'h', b'e', b'l', b'l', b'o',
        ];
        assert_eq!(decode_redis_bytes(java_bytes.clone()), "hello");
        assert_eq!(decode_redis_bytes(b"plain_utf8".to_vec()), "plain_utf8");

        // 2. Minimal local RESP2 mock server for `redisSet` / `redisGet` / `redisDel`
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new({
            let mut m = HashMap::new();
            m.insert("java:key".to_string(), java_bytes);
            m
        }));
        let store_srv = Arc::clone(&store);
        std::thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                let store_conn = Arc::clone(&store_srv);
                std::thread::spawn(move || {
                    let Ok(mut writer) = stream.try_clone() else {
                        return;
                    };
                    let mut reader = BufReader::new(stream);
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            break;
                        }
                        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
                        let Some(rest) = trimmed.strip_prefix('*') else {
                            continue;
                        };
                        let Ok(argc) = rest.parse::<usize>() else {
                            break;
                        };
                        let mut args: Vec<Vec<u8>> = Vec::with_capacity(argc);
                        for _ in 0..argc {
                            let mut bline = String::new();
                            if reader.read_line(&mut bline).unwrap_or(0) == 0 {
                                return;
                            }
                            let blen: usize = bline
                                .trim_end_matches(&['\r', '\n'][..])
                                .strip_prefix('$')
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0);
                            let mut buf = vec![0u8; blen + 2];
                            if reader.read_exact(&mut buf).is_err() {
                                return;
                            }
                            buf.truncate(blen);
                            args.push(buf);
                        }
                        let cmd = args
                            .first()
                            .map(|a| String::from_utf8_lossy(a).to_ascii_uppercase())
                            .unwrap_or_default();
                        let resp: Vec<u8> = match cmd.as_str() {
                            "SET" if args.len() >= 3 => {
                                let k = String::from_utf8_lossy(&args[1]).into_owned();
                                store_conn.lock().unwrap().insert(k, args[2].clone());
                                b"+OK\r\n".to_vec()
                            }
                            "GET" if args.len() >= 2 => {
                                let k = String::from_utf8_lossy(&args[1]);
                                match store_conn.lock().unwrap().get(k.as_ref()) {
                                    Some(v) => {
                                        let mut r = format!("${}\r\n", v.len()).into_bytes();
                                        r.extend_from_slice(v);
                                        r.extend_from_slice(b"\r\n");
                                        r
                                    }
                                    None => b"$-1\r\n".to_vec(),
                                }
                            }
                            "DEL" if args.len() >= 2 => {
                                let k = String::from_utf8_lossy(&args[1]);
                                let existed =
                                    store_conn.lock().unwrap().remove(k.as_ref()).is_some();
                                format!(":{}\r\n", if existed { 1 } else { 0 }).into_bytes()
                            }
                            "CLIENT" | "SELECT" | "PING" => b"+OK\r\n".to_vec(),
                            _ => b"-ERR unknown command\r\n".to_vec(),
                        };
                        if writer.write_all(&resp).is_err() || writer.flush().is_err() {
                            break;
                        }
                    }
                });
            }
        });

        let mut env = HashMap::new();
        env.insert("redisUrl".into(), format!("{addr}")); // bare host:port auto-normalized to redis://
        let script = format!(
            r#"
            let ok_set = redisSet("demo:greeting", "world");
            let v1 = redisGet("demo:greeting");
            let v_java = redisGet("redis://{addr}", "java:key");
            let ok_del = redisDel("demo:greeting");
            let v_after = redisGet("demo:greeting");
            assertTrue("set/get/java/del", ok_set && v1 == "world" && v_java == "hello" && ok_del && v_after == "");
            setEnv("fromRedis", v_java);
            "#
        );
        let res = run_script(&script, &env, None);
        assert!(
            res.assertions.iter().all(|a| a.passed),
            "assertions: {:?}, logs: {:?}",
            res.assertions,
            res.logs
        );
        assert_eq!(
            res.env_updates.get("fromRedis"),
            Some(&Some("hello".to_string()))
        );
    }

    #[test]
    fn prompt_input_invokes_handler_decodes_image_and_supports_abort() {
        let png_header: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let b64 = crate::toolbox::base64_encode(png_header);
        let data_uri = format!("data:image/png;base64,{b64}");
        assert_eq!(decode_base64_image_bytes(&b64).as_deref(), Some(png_header));
        assert_eq!(
            decode_base64_image_bytes(&data_uri).as_deref(),
            Some(png_header)
        );

        let seen_title = Arc::new(Mutex::new(String::new()));
        let seen_img_len = Arc::new(Mutex::new(0usize));
        let st_c = Arc::clone(&seen_title);
        let si_c = Arc::clone(&seen_img_len);

        let mut ctx = ScriptApiContext::new(Vec::new());
        ctx.prompt_handler = Some(Arc::new(move |req| {
            *st_c.lock().unwrap() = req.title;
            *si_c.lock().unwrap() = req.image_bytes.as_ref().map(|b| b.len()).unwrap_or(0);
            Some("4829".to_string())
        }));

        let script = format!(
            r#"
            let code = promptInput("请输入图形验证码", "{data_uri}");
            assertTrue("got user input", code == "4829");
            setEnv("userCode", code);
            "#
        );
        let res = run_script_with_context(&script, &HashMap::new(), None, Some(Arc::new(ctx)));
        assert!(res.assertions.iter().all(|a| a.passed));
        assert_eq!(*seen_title.lock().unwrap(), "请输入图形验证码");
        assert_eq!(*seen_img_len.lock().unwrap(), png_header.len());
        assert_eq!(
            res.env_updates.get("userCode"),
            Some(&Some("4829".to_string()))
        );
        assert!(res.aborted_reason.is_none());

        // Cancel flow -> abortRequest
        let mut cancel_ctx = ScriptApiContext::new(Vec::new());
        cancel_ctx.prompt_handler = Some(Arc::new(|_req| None));
        let cancel_script = r#"
            let code = promptInput("请输入图形验证码");
            if code == "" {
                abortRequest("用户取消了验证码输入");
            }
        "#;
        let cancel_res = run_script_with_context(
            cancel_script,
            &HashMap::new(),
            None,
            Some(Arc::new(cancel_ctx)),
        );
        assert_eq!(
            cancel_res.aborted_reason.as_deref(),
            Some("用户取消了验证码输入")
        );
    }

    #[test]
    fn rsa_encrypt_no_padding_and_js_match_security_js() {
        // Synthetic 1024-bit odd test modulus (deterministic textbook M^e mod N check)
        let mod_hex = "0040000000000000000000000000000000000000000000000000000000000000008888888888888880888888888888888088888888888888808888888888888884121fa00ad77d742247acc9140513b7447d39f21d32a9fa66b2c71b2660403d8a42601bfe9059e3080cd2f2f562c39fe5d745c9ec352d5cc3a1b8a0e3079719a7";
        let exp_hex = "010001";

        let expected_sample = "01434ceee9627dea2cb54cb7fcc1a5665906d295ec7f03732a2cf53fcc18a844ac8c0b2701912a0a25384ec5f32f8be5ac4d73ed8bea83d2141338b3032c7d24e9b2091b34626f4ab4f0688465034f3b6268fb3ddcdb168ad299687270da656f3c8349a1db6ec9eaa7f7b0a0fca7804238e1272adb1607f69c79b6b8e86e9fff";
        let expected_test = "2f97ce972345d232d58e790913e301dd913da5f18cd788c244a55107bb24c286ae160cd258e449738b3d66efbb42dd420cd23016699ff7138c2ea92e72c10489e49e75315b552fbfa03f0fd9bd2ee9280741d6e5f443d12930c12b862c27429deba945e8df1cf0df48b8d0927c383e77bedd1a4dae9c743d572acdc96c8a038c";

        assert_eq!(
            compute_rsa_no_padding_hex("SamplePass!42", mod_hex, exp_hex, true),
            expected_sample
        );
        assert_eq!(
            compute_rsa_no_padding_hex("TestPwd@123", mod_hex, exp_hex, true),
            expected_test
        );
        // Big-endian mode on reversed string equals JS little-endian mode on original string
        assert_eq!(
            compute_rsa_no_padding_hex("321@dwPtseT", mod_hex, exp_hex, false),
            expected_test
        );
        // Invalid inputs safely return empty string
        assert_eq!(compute_rsa_no_padding_hex("abc", "", exp_hex, true), "");
        assert_eq!(compute_rsa_no_padding_hex("abc", "zzzz", exp_hex, true), "");
        assert_eq!(compute_rsa_no_padding_hex("abc", "01", exp_hex, true), "");

        // End-to-end inside Rhai engine (runs in 1 op, well under 100k limit)
        let script = format!(
            r#"
            let c1 = rsaEncryptJs("SamplePass!42", "{mod_hex}", "{exp_hex}");
            let c2 = rsaEncryptNoPadding("TestPwd@123", "{mod_hex}", "{exp_hex}", true);
            let c3 = rsaEncryptNoPadding("321@dwPtseT", "{mod_hex}", "{exp_hex}");
            assertTrue("c1 matches", c1 == "{expected_sample}");
            assertTrue("c2 matches", c2 == "{expected_test}");
            assertTrue("c3 matches", c3 == "{expected_test}");
            "#
        );
        let res = run_script(&script, &HashMap::new(), None);
        assert_eq!(res.assertions.len(), 3, "logs: {:?}", res.logs);
        assert!(
            res.assertions.iter().all(|a| a.passed),
            "assertions: {:?}, logs: {:?}",
            res.assertions,
            res.logs
        );
    }

    #[test]
    fn sm4_ecb_and_oa_sm4_encrypt_match_standard_vectors() {
        // GM/T 0002-2012 official single-block test vector:
        // key = 0123456789abcdeffedcba9876543210, plain = 0123456789abcdeffedcba9876543210
        // first encrypted block = 681edf34d206965e86b3e94f536e4246
        let key: [u8; 16] = hex::decode("0123456789abcdeffedcba9876543210")
            .unwrap()
            .try_into()
            .unwrap();
        let plain: [u8; 16] = key;
        let out = crate::toolbox::sm4_encrypt_ecb_pkcs7(&plain, &key);
        assert_eq!(out.len(), 32);
        assert_eq!(hex::encode(&out[..16]), "681edf34d206965e86b3e94f536e4246");

        // Deterministic OTT + EvpKDF + SM4-ECB OpenSSL Salted__ envelope verification
        let fixed_salt = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let enc =
            crate::toolbox::oa_sm4_encrypt_with_salt("Test1234", "10001", "demoToken", fixed_salt);
        let enc2 =
            crate::toolbox::oa_sm4_encrypt_with_salt("Test1234", "10001", "demoToken", fixed_salt);
        assert_eq!(enc, enc2);
        let (b64_part, id_part) = enc.rsplit_once('*').expect("contains *ottId");
        assert_eq!(id_part, "10001");
        let decoded = crate::toolbox::base64_decode(b64_part).expect("valid base64");
        assert_eq!(&decoded[..8], b"Salted__");
        assert_eq!(&decoded[8..16], &fixed_salt);
        assert_eq!(decoded.len(), 64); // 8 prefix + 8 salt + 48 SM4-ECB-PKCS7(32-byte md5 hex)
        // Cross-check derived ciphertext directly from EvpKDF(md5(token) || salt) + SM4-ECB-PKCS7(md5(plain))
        use md5::{Digest, Md5};
        let mut h = Md5::new();
        h.update(crate::toolbox::hash_md5_hex("demoToken").as_bytes());
        h.update(fixed_salt);
        let derived: [u8; 16] = h.finalize().into();
        let expected_ct = crate::toolbox::sm4_encrypt_ecb_pkcs7(
            crate::toolbox::hash_md5_hex("Test1234").as_bytes(),
            &derived,
        );
        assert_eq!(&decoded[16..], expected_ct.as_slice());

        // End-to-end inside Rhai script engine
        let script = r#"
            let h = sm4EncryptEcb("hello", "0123456789abcdeffedcba9876543210");
            let o = oaSm4Encrypt("Test1234", "10001", "demoToken");
            let bad = sm4EncryptEcb("hello", "invalid");
            assertTrue("sm4 hex len 32", h.len() == 32);
            assertTrue("oa ends with *10001", o.ends_with("*10001") && o.len() > 80);
            assertTrue("bad key returns empty", bad == "");
        "#;
        let res = run_script(script, &HashMap::new(), None);
        assert_eq!(res.assertions.len(), 3, "logs: {:?}", res.logs);
        assert!(
            res.assertions.iter().all(|a| a.passed),
            "assertions: {:?}, logs: {:?}",
            res.assertions,
            res.logs
        );
    }
}
