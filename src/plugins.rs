use crate::model::{HttpResponseData, ProxyConfig, TreeNode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginExecutorConfig {
    pub command: String,
    #[serde(default)]
    pub default_command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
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

pub fn plugins_root_dir() -> PathBuf {
    let dir = crate::storage::app_data_dir().join("plugins");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("mkdir failed: {e}"))?;
    let entries = fs::read_dir(src).map_err(|e| format!("read_dir failed: {e}"))?;
    for entry in entries.flatten() {
        let s = entry.path();
        let d = dst.join(entry.file_name());
        if s.is_dir() {
            copy_dir_recursive(&s, &d)?;
        } else if s.is_file() {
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

fn load_registry(root: &Path) -> PluginRegistry {
    let p = root.join("registry.json");
    fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<PluginRegistry>(&s).ok())
        .unwrap_or_default()
}

fn save_registry(root: &Path, reg: &PluginRegistry) -> Result<(), String> {
    let p = root.join("registry.json");
    let raw = serde_json::to_string_pretty(reg).map_err(|e| format!("{e}"))?;
    fs::write(&p, raw).map_err(|e| format!("{e}"))
}

pub fn list_plugins() -> Vec<InstalledPlugin> {
    let _ = sync_legacy_plugins_if_needed();
    let root = plugins_root_dir();
    let reg = load_registry(&root);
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
                config.insert(k.clone(), v.clone());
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
    let mut reg = load_registry(&root);
    let entry = reg.plugins.entry(plugin_id.to_string()).or_insert(RegistryEntry {
        enabled,
        config: HashMap::new(),
        installed_at: 0,
    });
    entry.enabled = enabled;
    save_registry(&root, &reg)
}

pub fn uninstall_plugin(plugin_id: &str, plugin_dir: &Path) -> Result<(), String> {
    let root = plugins_root_dir();
    let _ = fs::write(root.join(".legacy_synced"), "1");
    if plugin_dir.exists() {
        std::fs::remove_dir_all(plugin_dir)
            .map_err(|e| format!("删除插件目录失败: {e}"))?;
    }
    let mut reg = load_registry(&root);
    reg.plugins.remove(plugin_id);
    let _ = save_registry(&root, &reg);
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

    // 1. Determine source directory containing plugin.json (extracting .zip if needed)
    let mut temp_dir_to_clean: Option<PathBuf> = None;
    let plugin_src_dir: PathBuf = if src.is_file() {
        let is_zip = src
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if is_zip {
            let tmp = std::env::temp_dir().join(format!("wepost_plg_{}", crate::model::new_id()));
            fs::create_dir_all(&tmp).map_err(|e| format!("创建临时解压目录失败: {e}"))?;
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
                .args(["-oq", &src.to_string_lossy(), "-d", &tmp.to_string_lossy()])
                .status()
                .map_err(|e| format!("调用 unzip 解压失败: {e}"))?;
            if !status.success() {
                let _ = fs::remove_dir_all(&tmp);
                return Err("解压插件 .zip 失败，请确认压缩包有效".to_string());
            }
            temp_dir_to_clean = Some(tmp.clone());
            // Find plugin.json at root or one level down
            if tmp.join("plugin.json").is_file() {
                tmp
            } else {
                let nested = fs::read_dir(&tmp)
                    .ok()
                    .and_then(|rd| {
                        rd.flatten()
                            .map(|e| e.path())
                            .find(|p| p.is_dir() && p.join("plugin.json").is_file())
                    });
                match nested {
                    Some(d) => d,
                    None => {
                        let _ = fs::remove_dir_all(&tmp);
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
    let manifest: PluginManifest = serde_json::from_str(&raw).map_err(|e| {
        if let Some(t) = &temp_dir_to_clean {
            let _ = fs::remove_dir_all(t);
        }
        format!("解析 plugin.json 失败: {e}")
    })?;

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
        let _ = fs::remove_dir_all(&target_dir);
    }
    if target_dir != plugin_src_dir {
        copy_dir_recursive(&plugin_src_dir, &target_dir).map_err(|e| format!("拷贝插件文件失败: {e}"))?;
    }

    if let Some(t) = temp_dir_to_clean {
        let _ = fs::remove_dir_all(t);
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
    let mut reg = load_registry(&root);
    let entry = reg.plugins.entry(plugin_id.to_string()).or_insert(RegistryEntry {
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
    save_registry(&root, &reg)
}

fn resolve_template(tpl: &str, plugin_dir: &Path, config: &HashMap<String, serde_json::Value>) -> String {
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
fn dir_has_jar(p: &Path) -> bool {
    if p.is_file() {
        return p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("jar"));
    }
    if p.is_dir()
        && let Ok(rd) = fs::read_dir(p) {
            return rd.flatten().any(|e| {
                e.path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
            });
        }
    false
}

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
            && let Some(arr) = payload.get("jarPaths").and_then(|v| v.as_array()) {
                for v in arr {
                    if let Some(s) = v.as_str() {
                        let t = s.trim().to_string();
                        if t.is_empty() {
                            continue;
                        }
                        let path = Path::new(&t);
                        let effective = if dir_has_jar(path) {
                            t
                        } else if let Some(parent) = path.parent().filter(|p| dir_has_jar(p)) {
                            parent.to_string_lossy().to_string()
                        } else {
                            t
                        };
                        if !jars.contains(&effective) {
                            jars.push(effective);
                        }
                    }
                }
            }
    }
    jars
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

    let stdin_json = serde_json::json!({
        "url": url,
        "headers": headers,
        "timeoutMs": 30000,
        "config": plugin.config,
        "payload": payload,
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
            format!("{}:{}@", proxy_config.username, proxy_config.password)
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
        // Inject JVM proxy properties when executor is `java`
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
            if !proxy_config.username.is_empty() {
                jvm_props.push(format!("-Dhttp.proxyUser={}", proxy_config.username));
                jvm_props.push(format!("-Dhttp.proxyPassword={}", proxy_config.password));
                jvm_props.push(format!("-Dhttps.proxyUser={}", proxy_config.username));
                jvm_props.push(format!("-Dhttps.proxyPassword={}", proxy_config.password));
            }
            jvm_props.extend(final_args);
            final_args = jvm_props;
        }
    }

    cmd.args(&final_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动插件进程 `{cmd_str}` 失败: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_json.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    let output = tokio::time::timeout(Duration::from_secs(35), child.wait_with_output())
        .await
        .map_err(|_| "插件执行超时 (35s)".to_string())?
        .map_err(|e| format!("等待插件输出失败: {e}"))?;

    let duration_ms = started.elapsed().as_millis() as u64;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if stdout.is_empty() {
        return Err(if stderr.is_empty() {
            format!("插件无输出 (exit={})", output.status)
        } else {
            format!("插件执行失败:\n{stderr}")
        });
    }

    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&stdout) {
        let ok = parsed
            .get("ok")
            .and_then(|v| v.as_bool())
            .unwrap_or(output.status.success());
        let raw_status = parsed
            .get("status")
            .and_then(|v| v.as_u64())
            .unwrap_or(if ok { 200 } else { 500 }) as u16;
        let status = if !ok && raw_status == 0 { 500 } else { raw_status };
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
                    v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()),
                ));
            }
        }
        resp_headers.push((
            "x-plugin-command".to_string(),
            format!("{} {}", cmd_str, args.join(" ")),
        ));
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
            status_text: if ok { "OK".into() } else { "Plugin Error".into() },
            duration_ms,
            size_bytes,
            headers: resp_headers,
            body: body_str,
            formatted_body,
            content_type: "application/json".to_string(),
            final_url: url,
            timeline: Some(timeline),
            cached_pretty_lines: std::sync::Arc::new(Vec::new()),
            cached_raw_lines: std::sync::Arc::new(Vec::new()),
            cached_json: None,
            leak_warnings: Vec::new(),
        }
        .with_caches());
    }

    let size_bytes = stdout.len();
    Ok(HttpResponseData {
        status: if output.status.success() { 200 } else { 500 },
        status_text: if output.status.success() {
            "OK".into()
        } else {
            "Error".into()
        },
        duration_ms,
        size_bytes,
        headers: if stderr.is_empty() {
            vec![]
        } else {
            vec![("x-plugin-stderr".into(), stderr)]
        },
        formatted_body: crate::http_engine::format_body_pretty(&stdout, "application/json"),
        body: stdout,
        content_type: "application/json".to_string(),
        final_url: url,
        timeline: None,
        cached_pretty_lines: std::sync::Arc::new(Vec::new()),
        cached_raw_lines: std::sync::Arc::new(Vec::new()),
        cached_json: None,
        leak_warnings: Vec::new(),
    }
    .with_caches())
}
