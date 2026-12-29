use crate::model::{HttpResponseData, ProxyConfig, TreeNode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

const MAX_PLUGIN_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_EXTRACT_DEPTH: usize = 32;

static REGISTRY_LOCK: Mutex<()> = Mutex::new(());

fn default_executor_mode() -> String {
    "oneshot".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginExecutorConfig {
    pub command: String,
    #[serde(default)]
    pub default_command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    /// Execution mode: `"oneshot"` (spawn per call) or `"daemon"` (persistent stdio NDJSON/JSON-RPC worker pool).
    #[serde(default = "default_executor_mode")]
    pub mode: String,
    /// Optional extra args appended when starting in daemon mode (e.g. `["--daemon"]`).
    #[serde(default)]
    pub daemon_args: Vec<String>,
    /// Health heartbeat interval in seconds for daemon workers (default: 30s).
    #[serde(default)]
    pub heartbeat_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginFieldDef {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    #[serde(default)]
    pub placeholder: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub protocol_id: String,
    pub protocol_label: String,
    #[serde(default)]
    pub protocol_badge: Option<String>,
    /// Declared capability permissions (e.g. `exec`, `network`, `fs:read`, `secret:read`).
    #[serde(default)]
    pub permissions: Vec<String>,
    pub executor: PluginExecutorConfig,
    #[serde(default)]
    pub config_fields: Vec<PluginFieldDef>,
    #[serde(default)]
    pub request_fields: Vec<PluginFieldDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegistryEntry {
    enabled: bool,
    #[serde(default)]
    config: HashMap<String, serde_json::Value>,
    #[serde(default)]
    installed_at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginRegistry {
    #[serde(default)]
    plugins: HashMap<String, RegistryEntry>,
}

#[derive(Debug, Clone)]
pub struct InstalledPlugin {
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub config: HashMap<String, serde_json::Value>,
    pub plugin_dir: PathBuf,
}

struct TempDirGuard(Option<PathBuf>);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

pub fn plugins_root_dir() -> PathBuf {
    let dir = crate::storage::app_data_dir().join("plugins");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn validate_extracted_tree(dir: &Path, canon_root: &Path, depth: usize) -> Result<(), String> {
    if depth > MAX_EXTRACT_DEPTH {
        return Err("插件压缩包目录层级过深".to_string());
    }
    let entries = fs::read_dir(dir).map_err(|e| format!("读取解压目录失败: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("遍历解压目录失败: {e}"))?;
        let path = entry.path();
        let meta =
            fs::symlink_metadata(&path).map_err(|e| format!("检查解压文件元数据失败: {e}"))?;
        if meta.file_type().is_symlink() {
            return Err(format!("拒绝安装包含符号链接的插件包: {}", path.display()));
        }
        let canon = path
            .canonicalize()
            .map_err(|e| format!("校验解压路径失败: {e}"))?;
        if !canon.starts_with(canon_root) {
            return Err(format!(
                "检测到非法路径穿越条目，拒绝安装: {}",
                path.display()
            ));
        }
        if meta.is_dir() {
            validate_extracted_tree(&path, canon_root, depth + 1)?;
        }
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    copy_dir_recursive_depth(src, dst, 0)
}

fn copy_dir_recursive_depth(src: &Path, dst: &Path, depth: usize) -> Result<(), String> {
    if depth > MAX_EXTRACT_DEPTH {
        return Err("directory depth limit exceeded".to_string());
    }
    fs::create_dir_all(dst).map_err(|e| format!("mkdir failed: {e}"))?;
    let entries = fs::read_dir(src).map_err(|e| format!("read_dir failed: {e}"))?;
    for entry in entries.flatten() {
        let s = entry.path();
        let Ok(meta) = fs::symlink_metadata(&s) else {
            continue;
        };
        // Skip symlinks to prevent directory traversal or infinite loops
        if meta.file_type().is_symlink() {
            continue;
        }
        let d = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive_depth(&s, &d, depth + 1)?;
        } else if meta.is_file() {
            fs::copy(&s, &d).map_err(|e| format!("copy failed: {e}"))?;
        }
    }
    Ok(())
}

/// Auto-migrates plugins from WePost v0.1 or Vela once on first run.
/// Never re-imports after the user explicitly uninstalls a plugin.
pub fn sync_legacy_plugins_if_needed() -> usize {
    let dst = plugins_root_dir();
    let marker = dst.join(".legacy_synced");
    if marker.exists() {
        return 0;
    }
    let has_any = fs::read_dir(&dst)
        .ok()
        .map(|rd| {
            rd.flatten()
                .any(|e| e.path().is_dir() && e.path().join("plugin.json").is_file())
        })
        .unwrap_or(false);
    if has_any {
        let _ = fs::write(&marker, "1");
        return 0;
    }

    let Some(data_base) = dirs::data_dir() else {
        return 0;
    };
    let candidates = [
        data_base.join("com.wepost.apiclient/plugins"),
        data_base.join("com.vela.apiclient/plugins"),
    ];

    let mut migrated = 0;
    for src in candidates {
        if !src.is_dir() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&src) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() && p.join("plugin.json").is_file() {
                    let target = dst.join(entry.file_name());
                    if !target.exists() && copy_dir_recursive(&p, &target).is_ok() {
                        migrated += 1;
                    }
                }
            }
        }
        let src_reg = src.join("registry.json");
        let dst_reg = dst.join("registry.json");
        if src_reg.is_file() && !dst_reg.is_file() {
            let _ = fs::copy(&src_reg, &dst_reg);
        }
        if migrated > 0 {
            break;
        }
    }
    let _ = fs::write(&marker, "1");
    migrated
}

fn load_registry_unlocked(root: &Path) -> PluginRegistry {
    let p = root.join("registry.json");
    fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<PluginRegistry>(&s).ok())
        .unwrap_or_default()
}

fn save_registry_atomic_unlocked(root: &Path, reg: &PluginRegistry) -> Result<(), String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(root).map_err(|e| format!("{e}"))?;
    let p = root.join("registry.json");
    let mut encrypted_reg = reg.clone();
    for (pid, entry) in &mut encrypted_reg.plugins {
        let manifest_path = root.join(pid).join("plugin.json");
        let secret_keys: std::collections::HashSet<String> = fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|s| serde_json::from_str::<PluginManifest>(&s).ok())
            .map(|m| {
                m.config_fields
                    .into_iter()
                    .filter(|f| f.field_type.eq_ignore_ascii_case("secret"))
                    .map(|f| f.key)
                    .collect()
            })
            .unwrap_or_default();
        for (k, v) in &mut entry.config {
            if secret_keys.contains(k)
                && let Some(plain) = v.as_str()
                && !plain.is_empty()
                && !crate::vault::is_encrypted_value(plain)
            {
                let aad = format!("plugin:{pid}:config:{k}");
                *v = serde_json::Value::String(crate::vault::encrypt_secret_aad(plain, &aad));
            }
        }
    }
    let raw = serde_json::to_string_pretty(&encrypted_reg).map_err(|e| format!("{e}"))?;
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = root.join(format!("registry.{}.{seq}.tmp", std::process::id()));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp).map_err(|e| format!("{e}"))?;
    if let Err(e) = f.write_all(raw.as_bytes()).and_then(|_| f.sync_all()) {
        drop(f);
        let _ = fs::remove_file(&tmp);
        return Err(format!("{e}"));
    }
    drop(f);
    if let Err(e) = fs::rename(&tmp, &p) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("{e}"));
    }
    Ok(())
}

pub fn list_plugins() -> Vec<InstalledPlugin> {
    let _ = sync_legacy_plugins_if_needed();
    let root = plugins_root_dir();
    let reg = {
        let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        load_registry_unlocked(&root)
    };
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(&root) else {
        return out;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let manifest_path = p.join("plugin.json");
        if !p.is_dir() || !manifest_path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<PluginManifest>(&raw) else {
            continue;
        };
        let reg_entry = reg.plugins.get(&manifest.id);
        let enabled = reg_entry.map(|r| r.enabled).unwrap_or(true);
        let mut config = HashMap::new();
        for f in &manifest.config_fields {
            if let Some(def) = &f.default {
                config.insert(f.key.clone(), def.clone());
            }
        }
        if let Some(saved) = reg_entry {
            for (k, v) in &saved.config {
                let is_secret = manifest
                    .config_fields
                    .iter()
                    .any(|f| f.key == *k && f.field_type.eq_ignore_ascii_case("secret"));
                if is_secret
                    && let Some(s) = v.as_str()
                    && crate::vault::is_encrypted_value(s)
                {
                    let aad = format!("plugin:{}:config:{k}", manifest.id);
                    let plain = crate::vault::decrypt_secret_aad(s, &aad);
                    config.insert(k.clone(), serde_json::Value::String(plain));
                } else {
                    config.insert(k.clone(), v.clone());
                }
            }
        }
        out.push(InstalledPlugin {
            manifest,
            enabled,
            config,
            plugin_dir: p,
        });
    }
    out.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    out
}

pub fn toggle_plugin_enabled(plugin_id: &str, enabled: bool) -> Result<(), String> {
    let root = plugins_root_dir();
    let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut reg = load_registry_unlocked(&root);
    let entry = reg
        .plugins
        .entry(plugin_id.to_string())
        .or_insert(RegistryEntry {
            enabled,
            config: HashMap::new(),
            installed_at: 0,
        });
    entry.enabled = enabled;
    save_registry_atomic_unlocked(&root, &reg)
}

fn validate_plugin_dir_inside_root(root: &Path, plugin_dir: &Path) -> Result<PathBuf, String> {
    let canon_root = root
        .canonicalize()
        .map_err(|e| format!("解析插件根目录失败: {e}"))?;
    let canon_dir = plugin_dir
        .canonicalize()
        .map_err(|e| format!("解析插件目录失败: {e}"))?;
    if !canon_dir.starts_with(&canon_root) || canon_dir == canon_root {
        return Err(format!("拒绝删除非插件目录路径: {}", plugin_dir.display()));
    }
    Ok(canon_dir)
}

pub fn uninstall_plugin(plugin_id: &str, plugin_dir: &Path) -> Result<(), String> {
    let root = plugins_root_dir();
    let _ = fs::write(root.join(".legacy_synced"), "1");
    if plugin_dir.exists() {
        let safe_dir = validate_plugin_dir_inside_root(&root, plugin_dir)?;
        std::fs::remove_dir_all(&safe_dir).map_err(|e| format!("删除插件目录失败: {e}"))?;
    }
    let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut reg = load_registry_unlocked(&root);
    reg.plugins.remove(plugin_id);
    save_registry_atomic_unlocked(&root, &reg)?;
    Ok(())
}

pub fn open_plugins_dir() -> Result<(), String> {
    let root = plugins_root_dir();
    let _ = std::fs::create_dir_all(&root);
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&root)
            .spawn()
            .map_err(|e| format!("打开插件目录失败: {e}"))?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&root)
            .spawn()
            .map_err(|e| format!("打开插件目录失败: {e}"))?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&root)
            .spawn()
            .map_err(|e| format!("打开插件目录失败: {e}"))?;
    }
    Ok(())
}

/// Install a WePost plugin from a `.zip` archive, a plugin folder, or a `plugin.json` file.
pub fn install_plugin_from_path(src: &Path) -> Result<String, String> {
    let root = plugins_root_dir();
    let _ = fs::create_dir_all(&root);
    let _ = fs::write(root.join(".legacy_synced"), "1");

    // RAII guard ensures temp extraction directory is ALWAYS cleaned up on any error or return
    let mut _temp_guard = TempDirGuard(None);

    // 1. Determine source directory containing plugin.json (extracting .zip if needed)
    let plugin_src_dir: PathBuf = if src.is_file() {
        let is_zip = src
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if is_zip {
            let tmp = std::env::temp_dir().join(format!("wepost_plg_{}", crate::model::new_id()));
            fs::create_dir_all(&tmp).map_err(|e| format!("创建临时解压目录失败: {e}"))?;
            _temp_guard.0 = Some(tmp.clone());

            #[cfg(target_os = "windows")]
            let status = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                        src.to_string_lossy().replace('\'', "''"),
                        tmp.to_string_lossy().replace('\'', "''")
                    ),
                ])
                .status()
                .map_err(|e| format!("调用 PowerShell 解压失败: {e}"))?;
            #[cfg(not(target_os = "windows"))]
            let status = std::process::Command::new("unzip")
                .arg("-oq")
                .arg("--")
                .arg(src)
                .arg("-d")
                .arg(&tmp)
                .status()
                .map_err(|e| format!("调用 unzip 解压失败: {e}"))?;
            if !status.success() {
                return Err("解压插件 .zip 失败，请确认压缩包有效".to_string());
            }

            // Validate extracted tree: reject symlinks or any path traversal outside tmp
            let canon_tmp = tmp
                .canonicalize()
                .map_err(|e| format!("解析临时目录失败: {e}"))?;
            validate_extracted_tree(&tmp, &canon_tmp, 0)?;

            // Find plugin.json at root or one level down
            if tmp.join("plugin.json").is_file() {
                tmp
            } else {
                let nested = fs::read_dir(&tmp).ok().and_then(|rd| {
                    rd.flatten()
                        .map(|e| e.path())
                        .find(|p| p.is_dir() && p.join("plugin.json").is_file())
                });
                match nested {
                    Some(d) => d,
                    None => {
                        return Err("压缩包中未找到有效的 plugin.json".to_string());
                    }
                }
            }
        } else if src.file_name().and_then(|n| n.to_str()) == Some("plugin.json") {
            src.parent()
                .ok_or_else(|| "无法识别 plugin.json 所在目录".to_string())?
                .to_path_buf()
        } else {
            return Err("请选择插件目录、.zip 压缩包或 plugin.json 文件".to_string());
        }
    } else if src.is_dir() {
        if src.join("plugin.json").is_file() {
            src.to_path_buf()
        } else {
            return Err("所选目录中未找到 plugin.json".to_string());
        }
    } else {
        return Err("所选路径不存在".to_string());
    };

    // 2. Parse & validate plugin.json
    let raw = fs::read_to_string(plugin_src_dir.join("plugin.json"))
        .map_err(|e| format!("读取 plugin.json 失败: {e}"))?;
    let manifest: PluginManifest =
        serde_json::from_str(&raw).map_err(|e| format!("解析 plugin.json 失败: {e}"))?;

    // 3. Copy into WePost plugins directory
    let safe_folder = manifest
        .id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>();
    let target_dir = root.join(if safe_folder.is_empty() {
        "custom-plugin".to_string()
    } else {
        safe_folder
    });
    if target_dir.exists() && target_dir != plugin_src_dir {
        let safe_existing = validate_plugin_dir_inside_root(&root, &target_dir)?;
        let _ = fs::remove_dir_all(&safe_existing);
    }
    if target_dir != plugin_src_dir {
        copy_dir_recursive(&plugin_src_dir, &target_dir)
            .map_err(|e| format!("拷贝插件文件失败: {e}"))?;
    }

    // 4. Enable plugin in registry
    let _ = toggle_plugin_enabled(&manifest.id, true);
    Ok(format!("{} v{}", manifest.name, manifest.version))
}

pub fn update_plugin_config_field(
    plugin_id: &str,
    field_key: &str,
    value: String,
) -> Result<(), String> {
    let root = plugins_root_dir();
    let _guard = REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut reg = load_registry_unlocked(&root);
    let entry = reg
        .plugins
        .entry(plugin_id.to_string())
        .or_insert(RegistryEntry {
            enabled: true,
            config: HashMap::new(),
            installed_at: 0,
        });
    if value.trim().is_empty() {
        entry.config.remove(field_key);
    } else {
        entry
            .config
            .insert(field_key.to_string(), serde_json::Value::String(value));
    }
    save_registry_atomic_unlocked(&root, &reg)
}

fn resolve_template(
    tpl: &str,
    plugin_dir: &Path,
    config: &HashMap<String, serde_json::Value>,
) -> String {
    let mut out = tpl.replace("{{pluginDir}}", &plugin_dir.to_string_lossy());
    for (k, v) in config {
        let needle = format!("{{{{config.{k}}}}}");
        if out.contains(&needle) {
            let val_str = match v {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            out = out.replace(&needle, &val_str);
        }
    }
    out
}

/// Collect inherited jarPaths from ancestor folders up to the root collection.
/// Never silently widens a missing path to its parent directory.
pub fn resolve_inherited_jar_paths(node: &TreeNode, all_nodes: &[TreeNode]) -> Vec<String> {
    let mut jars: Vec<String> = Vec::new();
    let mut chain = vec![node];
    let mut cur_parent = node.parent_id.as_deref();
    let mut guard = 0;
    while let Some(pid) = cur_parent {
        guard += 1;
        if guard > 12 {
            break;
        }
        if let Some(p) = all_nodes.iter().find(|n| n.id == pid) {
            chain.push(p);
            cur_parent = p.parent_id.as_deref();
        } else {
            break;
        }
    }
    // Walk from outermost ancestor down to request
    for item in chain.into_iter().rev() {
        if let Some(payload) = &item.plugin_payload
            && let Some(arr) = payload.get("jarPaths").and_then(|v| v.as_array())
        {
            for v in arr {
                if let Some(s) = v.as_str() {
                    let t = s.trim().to_string();
                    if t.is_empty() {
                        continue;
                    }
                    if !jars.contains(&t) {
                        jars.push(t);
                    }
                }
            }
        }
    }
    jars
}

fn percent_encode_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn redact_url_userinfo(s: &str) -> String {
    let Some(scheme_idx) = s.find("://") else {
        return s.to_string();
    };
    let after = &s[scheme_idx + 3..];
    let authority_end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let authority = &after[..authority_end];
    if let Some(at_idx) = authority.rfind('@') {
        format!("{}://***@{}", &s[..scheme_idx], &after[at_idx + 1..])
    } else {
        s.to_string()
    }
}

fn is_sensitive_arg_key(key: &str) -> bool {
    let k = key.trim_start_matches('-').to_ascii_lowercase();
    let k = k.strip_prefix('d').unwrap_or(&k);
    k.contains("password")
        || k.contains("passwd")
        || k.contains("secret")
        || k.contains("token")
        || k.contains("apikey")
        || k.contains("api_key")
        || k.contains("api-key")
        || k.contains("auth")
        || k.contains("credential")
        || k == "p"
}

fn redact_command_for_header(cmd_str: &str, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(cmd_str.to_string());
    let mut mask_next = false;
    for arg in args {
        if mask_next {
            parts.push("***".to_string());
            mask_next = false;
            continue;
        }
        if let Some((k, v)) = arg.split_once('=') {
            if is_sensitive_arg_key(k) {
                parts.push(format!("{k}=***"));
            } else {
                parts.push(format!("{k}={}", redact_url_userinfo(v)));
            }
        } else if arg.starts_with('-') && is_sensitive_arg_key(arg) {
            parts.push(arg.clone());
            mask_next = true;
        } else {
            parts.push(redact_url_userinfo(arg));
        }
    }
    parts.join(" ")
}

async fn read_capped<R: AsyncRead + Unpin>(
    mut reader: R,
    limit: usize,
) -> Result<(Vec<u8>, bool), std::io::Error> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        let n = reader.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        if buf.len() < limit {
            let remaining = limit - buf.len();
            let take = n.min(remaining);
            buf.extend_from_slice(&chunk[..take]);
            if n > remaining {
                truncated = true;
            }
        } else {
            truncated = true;
        }
    }
    Ok((buf, truncated))
}

struct DaemonWorker {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    stdout: tokio::io::BufReader<tokio::process::ChildStdout>,
    last_healthy: Instant,
}

static DAEMON_POOL: std::sync::OnceLock<tokio::sync::Mutex<HashMap<String, DaemonWorker>>> =
    std::sync::OnceLock::new();

fn daemon_pool() -> &'static tokio::sync::Mutex<HashMap<String, DaemonWorker>> {
    DAEMON_POOL.get_or_init(|| tokio::sync::Mutex::new(HashMap::new()))
}

/// Gracefully shut down all persistent plugin daemon workers (e.g. on plugin config change or app exit).
pub async fn shutdown_all_plugin_daemons() {
    let mut pool = daemon_pool().lock().await;
    for (_, mut worker) in pool.drain() {
        let _ = worker.child.kill().await;
    }
}

/// Execute a single NDJSON/JSON-RPC request against a persistent plugin daemon worker,
/// with automatic health heartbeat (`__PING__`) and crash respawn.
pub async fn execute_daemon_stdio_request(
    pool_key: &str,
    cmd_str: &str,
    args: &[String],
    env_vars: &[(String, String)],
    payload_line: &str,
    timeout_ms: u64,
    heartbeat_secs: u64,
) -> Result<String, String> {
    use tokio::io::AsyncBufReadExt;
    let mut pool = daemon_pool().lock().await;

    let mut need_spawn = match pool.get_mut(pool_key) {
        None => true,
        Some(worker) => {
            if worker.child.try_wait().ok().flatten().is_some() {
                true
            } else if worker.last_healthy.elapsed() >= Duration::from_secs(heartbeat_secs.max(5)) {
                // Health heartbeat probe
                let ping_ok = tokio::time::timeout(Duration::from_secs(3), async {
                    worker.stdin.write_all(b"__PING__\n").await.ok()?;
                    worker.stdin.flush().await.ok()?;
                    let mut pong = String::new();
                    let n = worker.stdout.read_line(&mut pong).await.ok()?;
                    if n > 0 && (pong.contains("pong") || pong.contains("result")) {
                        Some(())
                    } else {
                        None
                    }
                })
                .await
                .ok()
                .flatten()
                .is_some();
                if ping_ok {
                    worker.last_healthy = Instant::now();
                    false
                } else {
                    true
                }
            } else {
                false
            }
        }
    };

    if need_spawn {
        if let Some(mut old) = pool.remove(pool_key) {
            let _ = old.child.kill().await;
        }
        let mut cmd = tokio::process::Command::new(cmd_str);
        for (k, v) in env_vars {
            cmd.env(k, v);
        }
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动常驻插件进程 `{cmd_str}` 失败: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "无法获取常驻插件 stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "无法获取常驻插件 stdout".to_string())?;
        pool.insert(
            pool_key.to_string(),
            DaemonWorker {
                child,
                stdin,
                stdout: tokio::io::BufReader::new(stdout),
                last_healthy: Instant::now(),
            },
        );
        need_spawn = false;
    }
    let _ = need_spawn;

    let worker = pool
        .get_mut(pool_key)
        .ok_or_else(|| "常驻插件进程池初始化失败".to_string())?;
    let single_line = payload_line.replace(['\r', '\n'], " ");
    let exec_res = tokio::time::timeout(Duration::from_millis(timeout_ms + 5_000), async {
        worker
            .stdin
            .write_all(format!("{single_line}\n").as_bytes())
            .await
            .map_err(|e| format!("写入常驻插件 stdin 失败: {e}"))?;
        worker
            .stdin
            .flush()
            .await
            .map_err(|e| format!("刷新常驻插件 stdin 失败: {e}"))?;
        let mut line = String::new();
        let n = worker
            .stdout
            .read_line(&mut line)
            .await
            .map_err(|e| format!("读取常驻插件响应失败: {e}"))?;
        if n == 0 {
            return Err("常驻插件进程意外关闭 stdout".to_string());
        }
        Ok::<String, String>(line.trim().to_string())
    })
    .await;

    match exec_res {
        Ok(Ok(resp_line)) => {
            worker.last_healthy = Instant::now();
            Ok(resp_line)
        }
        Ok(Err(e)) => {
            if let Some(mut dead) = pool.remove(pool_key) {
                let _ = dead.child.kill().await;
            }
            Err(e)
        }
        Err(_) => {
            if let Some(mut dead) = pool.remove(pool_key) {
                let _ = dead.child.kill().await;
            }
            Err(format!("常驻插件执行超时 ({}ms)", timeout_ms))
        }
    }
}

pub async fn execute_plugin_node(
    node: TreeNode,
    all_nodes: Vec<TreeNode>,
    env_vars: HashMap<String, String>,
    proxy_mode: String,
    proxy_config: ProxyConfig,
) -> Result<HttpResponseData, String> {
    let plugins = list_plugins();
    let target_proto = node
        .plugin_protocol
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("java-rpc");

    let plugin = plugins
        .into_iter()
        .find(|p| p.enabled && p.manifest.protocol_id == target_proto)
        .ok_or_else(|| {
            format!(
                "未找到已启用的 `{target_proto}` 插件。请打开「设置 → 插件」确认插件已安装并启用。"
            )
        })?;

    let mut cmd_str = resolve_template(
        &plugin.manifest.executor.command,
        &plugin.plugin_dir,
        &plugin.config,
    );
    if cmd_str.trim().is_empty() || cmd_str.contains("{{") {
        cmd_str = plugin
            .manifest
            .executor
            .default_command
            .clone()
            .unwrap_or_else(|| "java".to_string());
    }

    let args: Vec<String> = plugin
        .manifest
        .executor
        .args
        .iter()
        .map(|a| resolve_template(a, &plugin.plugin_dir, &plugin.config))
        .collect();

    let url = crate::http_engine::resolve_template(node.url_str(), &env_vars);
    let mut headers = HashMap::new();
    for h in &node.headers {
        if h.enabled && !h.key.trim().is_empty() {
            headers.insert(
                crate::http_engine::resolve_template(&h.key, &env_vars),
                crate::http_engine::resolve_template(&h.value, &env_vars),
            );
        }
    }

    let mut payload = node.plugin_payload.clone().unwrap_or_default();
    // Resolve {{envVar}} placeholders inside string payload fields (e.g. params, serviceName)
    for val in payload.values_mut() {
        if let serde_json::Value::String(s) = val {
            *s = crate::http_engine::resolve_template(s, &env_vars);
        }
    }
    let inherited_jars = resolve_inherited_jar_paths(&node, &all_nodes);
    if !inherited_jars.is_empty() {
        payload.insert(
            "jarPaths".to_string(),
            serde_json::Value::Array(
                inherited_jars
                    .into_iter()
                    .map(serde_json::Value::String)
                    .collect(),
            ),
        );
    }

    let proxy_stdin = if proxy_mode == "manual" && !proxy_config.host.trim().is_empty() {
        serde_json::json!({
            "mode": proxy_mode,
            "scheme": proxy_config.scheme,
            "host": proxy_config.host,
            "port": proxy_config.port,
            "username": proxy_config.username,
            "password": proxy_config.password,
            "noProxy": proxy_config.no_proxy,
        })
    } else {
        serde_json::json!({
            "mode": proxy_mode,
        })
    };

    let timeout_ms: u64 = plugin
        .config
        .get("defaultTimeoutMs")
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        })
        .unwrap_or(30_000)
        .clamp(3_000, 300_000);

    let stdin_json = serde_json::json!({
        "url": url,
        "headers": headers,
        "timeoutMs": timeout_ms,
        "config": plugin.config,
        "pluginConfig": plugin.config,
        "payload": payload,
        "proxy": proxy_stdin,
    })
    .to_string();

    let started = Instant::now();
    let mut cmd = tokio::process::Command::new(&cmd_str);
    let mut final_args = args.clone();

    if proxy_mode == "manual" && !proxy_config.host.trim().is_empty() {
        let scheme = if proxy_config.scheme.trim().is_empty() {
            "http"
        } else {
            proxy_config.scheme.trim()
        };
        let auth_part = if !proxy_config.username.is_empty() {
            let enc_user = percent_encode_userinfo(&proxy_config.username);
            let enc_pass = percent_encode_userinfo(&proxy_config.password);
            format!("{enc_user}:{enc_pass}@")
        } else {
            String::new()
        };
        let host_port = if proxy_config.port.trim().is_empty() {
            proxy_config.host.trim().to_string()
        } else {
            format!("{}:{}", proxy_config.host.trim(), proxy_config.port.trim())
        };
        let proxy_url = format!("{scheme}://{auth_part}{host_port}");
        cmd.env("HTTP_PROXY", &proxy_url)
            .env("HTTPS_PROXY", &proxy_url)
            .env("http_proxy", &proxy_url)
            .env("https_proxy", &proxy_url);
        if !proxy_config.no_proxy.trim().is_empty() {
            cmd.env("NO_PROXY", proxy_config.no_proxy.trim());
        }
        // Inject non-secret JVM proxy host/port properties only (NEVER pass proxyPassword in argv!)
        let is_java = Path::new(&cmd_str)
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("java") || n.eq_ignore_ascii_case("java.exe"));
        if is_java {
            let mut jvm_props = Vec::new();
            let h = proxy_config.host.trim();
            let p = proxy_config.port.trim();
            if scheme.eq_ignore_ascii_case("socks5") {
                jvm_props.push(format!("-DsocksProxyHost={h}"));
                if !p.is_empty() {
                    jvm_props.push(format!("-DsocksProxyPort={p}"));
                }
            } else {
                jvm_props.push(format!("-Dhttp.proxyHost={h}"));
                jvm_props.push(format!("-Dhttps.proxyHost={h}"));
                if !p.is_empty() {
                    jvm_props.push(format!("-Dhttp.proxyPort={p}"));
                    jvm_props.push(format!("-Dhttps.proxyPort={p}"));
                }
            }
            jvm_props.extend(final_args);
            final_args = jvm_props;
        }
    }

    let is_daemon = plugin.manifest.executor.mode.eq_ignore_ascii_case("daemon");
    let (stdout, stderr, stdout_truncated, exit_ok, exit_desc) = if is_daemon {
        let mut daemon_args = final_args.clone();
        if !plugin.manifest.executor.daemon_args.is_empty() {
            for da in &plugin.manifest.executor.daemon_args {
                daemon_args.push(resolve_template(da, &plugin.plugin_dir, &plugin.config));
            }
        } else if !daemon_args.iter().any(|a| a == "--daemon") {
            daemon_args.push("--daemon".to_string());
        }
        let mut env_pairs = Vec::new();
        if proxy_mode == "manual" && !proxy_config.host.trim().is_empty() {
            let scheme = if proxy_config.scheme.trim().is_empty() {
                "http"
            } else {
                proxy_config.scheme.trim()
            };
            let auth_part = if !proxy_config.username.is_empty() {
                let enc_user = percent_encode_userinfo(&proxy_config.username);
                let enc_pass = percent_encode_userinfo(&proxy_config.password);
                format!("{enc_user}:{enc_pass}@")
            } else {
                String::new()
            };
            let host_port = if proxy_config.port.trim().is_empty() {
                proxy_config.host.trim().to_string()
            } else {
                format!("{}:{}", proxy_config.host.trim(), proxy_config.port.trim())
            };
            let proxy_url = format!("{scheme}://{auth_part}{host_port}");
            env_pairs.push(("HTTP_PROXY".to_string(), proxy_url.clone()));
            env_pairs.push(("HTTPS_PROXY".to_string(), proxy_url));
            if !proxy_config.no_proxy.trim().is_empty() {
                env_pairs.push((
                    "NO_PROXY".to_string(),
                    proxy_config.no_proxy.trim().to_string(),
                ));
            }
        }
        let pool_key = format!(
            "{}:{}:{}:{}",
            plugin.manifest.id,
            cmd_str,
            daemon_args.join("|"),
            proxy_mode
        );
        let hb = plugin.manifest.executor.heartbeat_secs.unwrap_or(30);
        let line = execute_daemon_stdio_request(
            &pool_key,
            &cmd_str,
            &daemon_args,
            &env_pairs,
            &stdin_json,
            timeout_ms,
            hb,
        )
        .await?;
        (line, String::new(), false, true, "daemon".to_string())
    } else {
        cmd.args(&final_args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动插件进程 `{cmd_str}` 失败: {e}"))?;

        let child_stdin = child.stdin.take();
        let child_stdout = child
            .stdout
            .take()
            .ok_or_else(|| "无法获取插件 stdout 管道".to_string())?;
        let child_stderr = child
            .stderr
            .take()
            .ok_or_else(|| "无法获取插件 stderr 管道".to_string())?;

        // Write stdin in a concurrent task to avoid stdin/stdout pipe deadlocks
        let stdin_task = tokio::spawn(async move {
            if let Some(mut stdin) = child_stdin {
                let _ = stdin.write_all(stdin_json.as_bytes()).await;
                let _ = stdin.shutdown().await;
            }
        });

        let run_res = tokio::time::timeout(Duration::from_millis(timeout_ms + 5_000), async {
            let (out_res, err_res, status_res) = tokio::join!(
                read_capped(child_stdout, MAX_PLUGIN_OUTPUT_BYTES),
                read_capped(child_stderr, MAX_PLUGIN_OUTPUT_BYTES),
                child.wait()
            );
            (out_res, err_res, status_res)
        })
        .await;

        stdin_task.abort();

        let (out_res, err_res, status_res) = match run_res {
            Ok(triple) => triple,
            Err(_) => {
                let _ = child.kill().await;
                return Err(format!("插件执行超时 ({}ms)", timeout_ms));
            }
        };

        let status_exit = status_res.map_err(|e| format!("等待插件进程失败: {e}"))?;
        let (stdout_bytes, stdout_truncated) =
            out_res.map_err(|e| format!("读取插件 stdout 失败: {e}"))?;
        let (stderr_bytes, _) = err_res.map_err(|e| format!("读取插件 stderr 失败: {e}"))?;
        (
            String::from_utf8_lossy(&stdout_bytes).trim().to_string(),
            String::from_utf8_lossy(&stderr_bytes).trim().to_string(),
            stdout_truncated,
            status_exit.success(),
            format!("{status_exit}"),
        )
    };

    let duration_ms = started.elapsed().as_millis() as u64;

    if stdout.is_empty() {
        return Err(if stderr.is_empty() {
            format!("插件无输出 (exit={exit_desc})")
        } else {
            format!("插件执行失败:\n{stderr}")
        });
    }

    let safe_command_header = redact_command_for_header(&cmd_str, &args);

    if !stdout_truncated && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&stdout) {
        let ok = parsed
            .get("ok")
            .and_then(|v| v.as_bool())
            .unwrap_or(exit_ok);
        let raw_status = parsed
            .get("status")
            .and_then(|v| v.as_u64())
            .unwrap_or(if ok { 200 } else { 500 }) as u16;
        let status = if !ok && raw_status == 0 {
            500
        } else {
            raw_status
        };
        let body_str = if let Some(body_val) = parsed.get("body") {
            match body_val {
                serde_json::Value::String(s) => s.clone(),
                other => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
            }
        } else if let Some(raw_err) = parsed.get("rawError").and_then(|v| v.as_str()) {
            serde_json::to_string_pretty(&serde_json::json!({
                "error": raw_err,
                "ok": ok,
                "status": raw_status,
            }))
            .unwrap_or_else(|_| raw_err.to_string())
        } else {
            serde_json::to_string_pretty(&parsed).unwrap_or_else(|_| stdout.clone())
        };
        let mut resp_headers = Vec::new();
        if let Some(hobj) = parsed.get("headers").and_then(|v| v.as_object()) {
            for (k, v) in hobj {
                resp_headers.push((
                    k.clone(),
                    v.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| v.to_string()),
                ));
            }
        }
        resp_headers.push(("x-plugin-command".to_string(), safe_command_header));
        if !stderr.is_empty() {
            resp_headers.push(("x-plugin-stderr".to_string(), stderr));
        }
        let formatted_body = crate::http_engine::format_body_pretty(&body_str, "application/json");
        let size_bytes = body_str.len();
        let ttfb_ms = ((duration_ms as f64) * 0.85).round().max(1.0) as u64;
        let download_ms = duration_ms.saturating_sub(ttfb_ms);
        let timeline = crate::model::RequestTimeline {
            prepare_ms: 0,
            dns_ms: None,
            ttfb_ms,
            ttft_ms: None,
            generation_ms: None,
            download_ms,
            total_ms: duration_ms,
            http_version: "Plugin RPC".to_string(),
            remote_addr: None,
            proxy_used: "Plugin Bridge".to_string(),
            tls: url.starts_with("https://"),
            final_url: url.clone(),
            redirected: false,
            request_method: "PLUGIN".to_string(),
            request_url: url.clone(),
            request_headers: vec![],
            request_body_preview: None,
            request_body_bytes: 0,
            response_headers_bytes: 0,
        };
        return Ok(HttpResponseData {
            status,
            status_text: if ok {
                "OK".into()
            } else {
                "Plugin Error".into()
            },
            duration_ms,
            size_bytes,
            headers: resp_headers,
            body: body_str,
            formatted_body,
            content_type: "application/json".to_string(),
            final_url: url,
            timeline: Some(timeline),
            ai_metrics: None,
            raw_bytes: None,
            cached_pretty_lines: std::sync::Arc::new(Vec::new()),
            cached_raw_lines: std::sync::Arc::new(Vec::new()),
            cached_json: None,
            leak_warnings: Vec::new(),
        }
        .with_caches());
    }

    let size_bytes = stdout.len();
    let mut fallback_headers = vec![("x-plugin-command".to_string(), safe_command_header)];
    if stdout_truncated {
        fallback_headers.push((
            "x-plugin-truncated".to_string(),
            format!("true (max {MAX_PLUGIN_OUTPUT_BYTES} bytes)"),
        ));
    }
    if !stderr.is_empty() {
        fallback_headers.push(("x-plugin-stderr".into(), stderr));
    }
    Ok(HttpResponseData {
        status: if exit_ok { 200 } else { 500 },
        status_text: if exit_ok { "OK".into() } else { "Error".into() },
        duration_ms,
        size_bytes,
        headers: fallback_headers,
        formatted_body: crate::http_engine::format_body_pretty(&stdout, "application/json"),
        body: stdout,
        content_type: "application/json".to_string(),
        final_url: url,
        timeline: None,
        ai_metrics: None,
        raw_bytes: None,
        cached_pretty_lines: std::sync::Arc::new(Vec::new()),
        cached_raw_lines: std::sync::Arc::new(Vec::new()),
        cached_json: None,
        leak_warnings: Vec::new(),
    }
    .with_caches())
}

/// Pure-Rust ZIP/JAR contract scanner listing fully-qualified Java class names inside JAR files (#041).
pub fn scan_jar_service_classes(jar_paths: &[String], max_classes: usize) -> Vec<String> {
    let mut classes = Vec::new();
    for jp in jar_paths {
        let p = Path::new(jp.trim());
        if !p.is_file() {
            continue;
        }
        let Ok(bytes) = fs::read(p) else {
            continue;
        };
        // Scan ZIP Central Directory entries (PK\x01\x02) for `.class` names without external zip crate
        let mut i = 0usize;
        while i + 46 <= bytes.len() {
            if &bytes[i..i + 4] == b"PK\x01\x02" {
                let name_len = u16::from_le_bytes([bytes[i + 28], bytes[i + 29]]) as usize;
                let extra_len = u16::from_le_bytes([bytes[i + 30], bytes[i + 31]]) as usize;
                let comment_len = u16::from_le_bytes([bytes[i + 32], bytes[i + 33]]) as usize;
                let name_start = i + 46;
                let name_end = name_start + name_len;
                if name_end <= bytes.len() {
                    let entry_name = String::from_utf8_lossy(&bytes[name_start..name_end]);
                    if entry_name.ends_with(".class")
                        && !entry_name.contains('$')
                        && !entry_name.starts_with("META-INF/")
                    {
                        let fqcn = entry_name.trim_end_matches(".class").replace('/', ".");
                        if !classes.contains(&fqcn) {
                            classes.push(fqcn);
                            if classes.len() >= max_classes {
                                return classes;
                            }
                        }
                    }
                }
                i = name_end + extra_len + comment_len;
            } else {
                i += 1;
            }
        }
    }
    classes.sort();
    classes
}

/// Plugin Manifest v2 compatibility & validation helper (#456, #457, #461, #462, #463).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRegistryItem {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub download_url: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub extension_points: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginRegistryIndex {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub plugins: Vec<PluginRegistryItem>,
}

/// Parse a decentralized Plugin Registry JSON index (#464).
pub fn parse_plugin_registry_json(raw: &str) -> Result<PluginRegistryIndex, String> {
    serde_json::from_str(raw).map_err(|e| format!("解析插件市场索引 JSON 失败: {e}"))
}

/// Validate a `PluginManifest` against v2 security & schema rules (#456, #460).
pub fn validate_plugin_manifest(manifest: &PluginManifest) -> Vec<String> {
    let mut errs = Vec::new();
    if manifest.id.trim().is_empty()
        || !manifest
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        errs.push("manifest.id 只能包含字母、数字、连字符或下划线".to_string());
    }
    if manifest.name.trim().is_empty() {
        errs.push("manifest.name 不能为空".to_string());
    }
    if manifest.version.trim().is_empty() {
        errs.push("manifest.version 不能为空".to_string());
    }
    if manifest.protocol_id.trim().is_empty() {
        errs.push("manifest.protocolId 不能为空".to_string());
    }
    if manifest.executor.command.trim().is_empty() && manifest.executor.default_command.is_none() {
        errs.push("manifest.executor.command 与 defaultCommand 不能同时为空".to_string());
    }
    errs
}

/// Streaming NDJSON event parsed from long-running plugin stdout (#458).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginStreamEvent {
    Chunk(String),
    Progress(u8, String),
    Done(String),
}

pub fn parse_plugin_stream_line(line: &str) -> Option<PluginStreamEvent> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let ev = v.get("event").and_then(|x| x.as_str())?;
    match ev {
        "chunk" => Some(PluginStreamEvent::Chunk(
            v.get("data")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
        )),
        "progress" => Some(PluginStreamEvent::Progress(
            v.get("percent")
                .and_then(|x| x.as_u64())
                .unwrap_or(0)
                .min(100) as u8,
            v.get("message")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
        )),
        "done" => Some(PluginStreamEvent::Done(
            v.get("body")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
        )),
        _ => None,
    }
}

/// Scaffold a starter `plugin.json` manifest for `wepost-cli plugin init` (#459, #460).
pub fn scaffold_plugin_manifest_json(id: &str, lang: &str) -> String {
    let (cmd, args) = match lang.to_ascii_lowercase().as_str() {
        "python" | "py" => ("python3", vec!["{{pluginDir}}/main.py"]),
        "node" | "ts" | "js" => ("node", vec!["{{pluginDir}}/index.mjs"]),
        _ => ("{{pluginDir}}/plugin-bin", vec![]),
    };
    serde_json::to_string_pretty(&serde_json::json!({
        "id": id,
        "name": format!("WePost Plugin · {id}"),
        "version": "0.1.0",
        "description": "Custom protocol / auth / viewer plugin for WePost",
        "protocolId": id,
        "protocolLabel": id.to_uppercase(),
        "permissions": ["exec", "network"],
        "executor": {
            "command": cmd,
            "mode": "oneshot",
            "args": args
        },
        "configFields": [],
        "requestFields": []
    }))
    .unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encodes_proxy_userinfo_and_redacts_command_header() {
        assert_eq!(percent_encode_userinfo("u:s@e/r#1"), "u%3As%40e%2Fr%231");
        let redacted = redact_command_for_header(
            "java",
            &[
                "-Dhttp.proxyPassword=topsecret".into(),
                "--api-token".into(),
                "tok_12345".into(),
                "https://alice:hunter2@proxy.local:8080/path".into(),
                "-jar".into(),
                "plugin.jar".into(),
            ],
        );
        assert!(!redacted.contains("topsecret"));
        assert!(!redacted.contains("tok_12345"));
        assert!(!redacted.contains("hunter2"));
        assert!(redacted.contains("plugin.jar"));
    }

    #[test]
    fn uninstall_validation_rejects_root_and_outside_paths() {
        let base = std::env::temp_dir().join(format!("wepost_plg_root_{}", uuid::Uuid::new_v4()));
        let child = base.join("my-plugin");
        let outside = std::env::temp_dir().join(format!("wepost_plg_out_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&child).unwrap();
        fs::create_dir_all(&outside).unwrap();

        assert!(validate_plugin_dir_inside_root(&base, &child).is_ok());
        assert!(validate_plugin_dir_inside_root(&base, &base).is_err());
        assert!(validate_plugin_dir_inside_root(&base, &outside).is_err());

        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn inherited_jar_paths_never_widens_missing_path_to_parent() {
        let base = std::env::temp_dir().join(format!("wepost_jar_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("other.jar"), b"fake").unwrap();
        let missing = base.join("missing.jar").to_string_lossy().to_string();

        let mut payload = HashMap::new();
        payload.insert("jarPaths".to_string(), serde_json::json!([missing.clone()]));
        let node = TreeNode {
            id: "n1".into(),
            name: "RPC".into(),
            node_type: "request".into(),
            parent_id: None,
            method: Some("PLUGIN".into()),
            url: None,
            headers: vec![],
            params: vec![],
            body: None,
            body_type: None,
            form_params: vec![],
            auth: None,
            plugin_protocol: Some("java-rpc".into()),
            plugin_payload: Some(payload),
            pre_script: None,
            post_script: None,
            docs: None,
            saved_example: None,
            response_notes: HashMap::new(),
            is_draft: None,
        };

        let jars = resolve_inherited_jar_paths(&node, std::slice::from_ref(&node));
        assert_eq!(jars, vec![missing]);

        let _ = fs::remove_dir_all(&base);
    }
}
