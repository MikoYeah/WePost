use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};
use tokio::io::AsyncWriteExt;
use tokio::sync::oneshot;

use crate::AppState;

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
    pub field_type: String, // "text" | "number" | "boolean" | "json" | "jar-list" | "textarea"
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub config: HashMap<String, serde_json::Value>,
    pub plugin_dir: String,
    pub installed_at: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutePluginRequestPayload {
    pub request_id: Option<String>,
    pub protocol_id: String,
    pub url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub payload: serde_json::Value,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PluginStdinPayload {
    url: String,
    headers: HashMap<String, String>,
    timeout_ms: u64,
    plugin_config: HashMap<String, serde_json::Value>,
    payload: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginExecutionOutput {
    pub ok: bool,
    #[serde(default)]
    pub status: u16,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub body: serde_json::Value,
    #[serde(default)]
    pub raw_error: Option<String>,
    #[serde(default)]
    pub stderr: Option<String>,
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn validate_plugin_id(id: &str) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("Invalid plugin id: must be 1..64 characters".to_string());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!(
            "Invalid plugin id '{}': only letters, digits, '-' and '_' are allowed",
            trimmed
        ));
    }
    Ok(())
}

fn validate_manifest(m: &PluginManifest) -> Result<(), String> {
    validate_plugin_id(&m.id)?;
    if m.name.trim().is_empty() {
        return Err("plugin.json missing required field 'name'".to_string());
    }
    if m.version.trim().is_empty() {
        return Err("plugin.json missing required field 'version'".to_string());
    }
    validate_plugin_id(&m.protocol_id)?;
    if m.protocol_label.trim().is_empty() {
        return Err("plugin.json missing required field 'protocolLabel'".to_string());
    }
    if m.executor.command.trim().is_empty()
        && m.executor
            .default_command
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty()
    {
        return Err("plugin.json executor.command cannot be empty".to_string());
    }
    Ok(())
}

fn plugins_root_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app data directory: {}", e))?;
    let dir = base.join("plugins");
    fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create plugins directory: {}", e))?;
    Ok(dir)
}

fn registry_path(root: &Path) -> PathBuf {
    root.join("registry.json")
}

fn load_registry(root: &Path) -> PluginRegistry {
    let path = registry_path(root);
    match fs::read_to_string(&path) {
        Ok(content) => serde_json::from_str(&content).unwrap_or_default(),
        Err(_) => PluginRegistry::default(),
    }
}

fn save_registry(root: &Path, reg: &PluginRegistry) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| format!("Failed to create plugins root: {}", e))?;
    let content = serde_json::to_string_pretty(reg)
        .map_err(|e| format!("Failed to serialize plugin registry: {}", e))?;
    fs::write(registry_path(root), content)
        .map_err(|e| format!("Failed to write plugin registry: {}", e))
}

fn default_config_from_manifest(manifest: &PluginManifest) -> HashMap<String, serde_json::Value> {
    let mut cfg = HashMap::new();
    for field in &manifest.config_fields {
        if let Some(def) = &field.default {
            cfg.insert(field.key.clone(), def.clone());
        }
    }
    cfg
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("Failed to create dir '{}': {}", dst.display(), e))?;
    let entries = fs::read_dir(src)
        .map_err(|e| format!("Failed to read dir '{}': {}", src.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed to read dir entry: {}", e))?;
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        if name_str == "__MACOSX" || name_str == ".DS_Store" {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(&file_name);
        let meta = fs::symlink_metadata(&src_path)
            .map_err(|e| format!("Failed to stat '{}': {}", src_path.display(), e))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path).map_err(|e| {
                format!(
                    "Failed to copy '{}' to '{}': {}",
                    src_path.display(),
                    dst_path.display(),
                    e
                )
            })?;
        }
    }
    Ok(())
}

fn find_plugin_manifest_dir(root: &Path) -> Result<PathBuf, String> {
    if root.join("plugin.json").is_file() {
        return Ok(root.to_path_buf());
    }
    let entries = fs::read_dir(root)
        .map_err(|e| format!("Failed to inspect extracted plugin archive: {}", e))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == "__MACOSX" || name_str.starts_with('.') {
            continue;
        }
        if path.is_dir() && path.join("plugin.json").is_file() {
            return Ok(path);
        }
    }
    Err("No plugin.json found in the selected folder or archive".to_string())
}

fn extract_zip_to(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed to create temp extract dir: {}", e))?;

    #[cfg(target_os = "windows")]
    let output = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                zip_path.to_string_lossy().replace('\'', "''"),
                dest_dir.to_string_lossy().replace('\'', "''")
            ),
        ])
        .output()
        .map_err(|e| format!("Failed to run PowerShell Expand-Archive: {}", e))?;

    #[cfg(not(target_os = "windows"))]
    let output = std::process::Command::new("unzip")
        .args(["-q", "-o"])
        .arg(zip_path)
        .arg("-d")
        .arg(dest_dir)
        .output()
        .map_err(|e| format!("Failed to run unzip: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Failed to extract plugin archive: {}", stderr.trim()));
    }
    Ok(())
}

fn list_plugins_in_root(root: &Path) -> Result<Vec<InstalledPlugin>, String> {
    let mut reg = load_registry(root);
    let mut dirty = false;
    let mut result = Vec::new();

    if !root.is_dir() {
        return Ok(result);
    }

    let entries =
        fs::read_dir(root).map_err(|e| format!("Failed to read plugins directory: {}", e))?;
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("plugin.json");
        if !manifest_path.is_file() {
            continue;
        }
        let raw = match fs::read_to_string(&manifest_path) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let manifest: PluginManifest = match serde_json::from_str(&raw) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if validate_manifest(&manifest).is_err() {
            continue;
        }

        let reg_entry = reg
            .plugins
            .entry(manifest.id.clone())
            .or_insert_with(|| {
                dirty = true;
                RegistryEntry {
                    enabled: true,
                    config: default_config_from_manifest(&manifest),
                    installed_at: now_epoch_secs(),
                }
            });

        // Merge any newly declared config field defaults
        let mut merged_cfg = default_config_from_manifest(&manifest);
        for (k, v) in &reg_entry.config {
            merged_cfg.insert(k.clone(), v.clone());
        }

        result.push(InstalledPlugin {
            manifest,
            enabled: reg_entry.enabled,
            config: merged_cfg,
            plugin_dir: dir.to_string_lossy().to_string(),
            installed_at: reg_entry.installed_at,
        });
    }

    if dirty {
        let _ = save_registry(root, &reg);
    }

    result.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    Ok(result)
}

fn import_plugin_into_root(root: &Path, source_path: &Path) -> Result<InstalledPlugin, String> {
    if !source_path.exists() {
        return Err(format!("Plugin source not found: {}", source_path.display()));
    }

    let mut temp_extract_dir: Option<PathBuf> = None;
    let plugin_src_dir = if source_path.is_file() {
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext != "zip" {
            return Err("Plugin package must be a folder or a .zip archive".to_string());
        }
        let tmp = std::env::temp_dir().join(format!(
            "wepost_plugin_import_{}_{}",
            std::process::id(),
            now_epoch_secs()
        ));
        extract_zip_to(source_path, &tmp)?;
        let found = find_plugin_manifest_dir(&tmp)?;
        temp_extract_dir = Some(tmp);
        found
    } else if source_path.is_dir() {
        find_plugin_manifest_dir(source_path)?
    } else {
        return Err("Invalid plugin source path".to_string());
    };

    let manifest_raw = fs::read_to_string(plugin_src_dir.join("plugin.json"))
        .map_err(|e| format!("Failed to read plugin.json: {}", e))?;
    let manifest: PluginManifest = serde_json::from_str(&manifest_raw)
        .map_err(|e| format!("Invalid plugin.json format: {}", e))?;
    validate_manifest(&manifest)?;

    let target_dir = root.join(&manifest.id);
    if target_dir.exists() {
        fs::remove_dir_all(&target_dir)
            .map_err(|e| format!("Failed to replace existing plugin directory: {}", e))?;
    }
    copy_dir_recursive(&plugin_src_dir, &target_dir)?;

    if let Some(tmp) = temp_extract_dir {
        let _ = fs::remove_dir_all(tmp);
    }

    let mut reg = load_registry(root);
    let defaults = default_config_from_manifest(&manifest);
    let entry = reg
        .plugins
        .entry(manifest.id.clone())
        .or_insert_with(|| RegistryEntry {
            enabled: true,
            config: defaults.clone(),
            installed_at: now_epoch_secs(),
        });
    entry.enabled = true;
    entry.installed_at = now_epoch_secs();
    for (k, v) in defaults {
        entry.config.entry(k).or_insert(v);
    }
    let installed = InstalledPlugin {
        manifest,
        enabled: entry.enabled,
        config: entry.config.clone(),
        plugin_dir: target_dir.to_string_lossy().to_string(),
        installed_at: entry.installed_at,
    };
    save_registry(root, &reg)?;
    Ok(installed)
}

fn uninstall_plugin_from_root(root: &Path, plugin_id: &str) -> Result<(), String> {
    validate_plugin_id(plugin_id)?;
    let target_dir = root.join(plugin_id);
    if target_dir.exists() {
        fs::remove_dir_all(&target_dir)
            .map_err(|e| format!("Failed to remove plugin directory: {}", e))?;
    }
    let mut reg = load_registry(root);
    reg.plugins.remove(plugin_id);
    save_registry(root, &reg)?;
    Ok(())
}

fn resolve_template_token(
    input: &str,
    plugin_dir: &str,
    config: &HashMap<String, serde_json::Value>,
) -> String {
    let mut out = input.replace("{{pluginDir}}", plugin_dir);
    for (k, v) in config {
        let val_str = match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(b) => b.to_string(),
            _ => continue,
        };
        out = out.replace(&format!("{{{{config.{}}}}}", k), &val_str);
    }
    out
}

fn resolve_executor_command(
    executor: &PluginExecutorConfig,
    plugin_dir: &str,
    config: &HashMap<String, serde_json::Value>,
) -> (String, Vec<String>) {
    let resolved_cmd = resolve_template_token(&executor.command, plugin_dir, config);
    let trimmed = resolved_cmd.trim();
    let final_cmd = if trimmed.is_empty() || trimmed.contains("{{config.") {
        executor
            .default_command
            .clone()
            .unwrap_or_else(|| "java".to_string())
    } else {
        trimmed.to_string()
    };

    let args = executor
        .args
        .iter()
        .map(|a| resolve_template_token(a, plugin_dir, config))
        .collect();
    (final_cmd, args)
}

#[tauri::command]
pub async fn list_plugins(app: AppHandle) -> Result<Vec<InstalledPlugin>, String> {
    let root = plugins_root_dir(&app)?;
    tokio::task::spawn_blocking(move || list_plugins_in_root(&root))
        .await
        .map_err(|e| format!("Failed to list plugins: {}", e))?
}

#[tauri::command]
pub async fn import_plugin(app: AppHandle, source_path: String) -> Result<InstalledPlugin, String> {
    let root = plugins_root_dir(&app)?;
    let src = PathBuf::from(source_path);
    tokio::task::spawn_blocking(move || import_plugin_into_root(&root, &src))
        .await
        .map_err(|e| format!("Failed to import plugin: {}", e))?
}

#[tauri::command]
pub async fn set_plugin_enabled(
    app: AppHandle,
    plugin_id: String,
    enabled: bool,
) -> Result<Vec<InstalledPlugin>, String> {
    validate_plugin_id(&plugin_id)?;
    let root = plugins_root_dir(&app)?;
    tokio::task::spawn_blocking(move || {
        let mut reg = load_registry(&root);
        let entry = reg.plugins.entry(plugin_id).or_insert(RegistryEntry {
            enabled,
            config: HashMap::new(),
            installed_at: now_epoch_secs(),
        });
        entry.enabled = enabled;
        save_registry(&root, &reg)?;
        list_plugins_in_root(&root)
    })
    .await
    .map_err(|e| format!("Failed to update plugin state: {}", e))?
}

#[tauri::command]
pub async fn update_plugin_config(
    app: AppHandle,
    plugin_id: String,
    config: HashMap<String, serde_json::Value>,
) -> Result<Vec<InstalledPlugin>, String> {
    validate_plugin_id(&plugin_id)?;
    let root = plugins_root_dir(&app)?;
    tokio::task::spawn_blocking(move || {
        let mut reg = load_registry(&root);
        let entry = reg.plugins.entry(plugin_id).or_insert(RegistryEntry {
            enabled: true,
            config: HashMap::new(),
            installed_at: now_epoch_secs(),
        });
        entry.config = config;
        save_registry(&root, &reg)?;
        list_plugins_in_root(&root)
    })
    .await
    .map_err(|e| format!("Failed to update plugin config: {}", e))?
}

#[tauri::command]
pub async fn uninstall_plugin(
    app: AppHandle,
    plugin_id: String,
) -> Result<Vec<InstalledPlugin>, String> {
    let root = plugins_root_dir(&app)?;
    tokio::task::spawn_blocking(move || {
        uninstall_plugin_from_root(&root, &plugin_id)?;
        list_plugins_in_root(&root)
    })
    .await
    .map_err(|e| format!("Failed to uninstall plugin: {}", e))?
}

#[tauri::command]
pub async fn pick_plugin_zip() -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(|| {
        #[cfg(target_os = "macos")]
        {
            let output = std::process::Command::new("osascript")
                .args([
                    "-e",
                    r#"POSIX path of (choose file of type {"zip"} with prompt "Select WePost Plugin (.zip)")"#,
                ])
                .output()
                .map_err(|e| format!("Failed to open file dialog: {}", e))?;
            if !output.status.success() {
                return Ok(None);
            }
            let p = String::from_utf8_lossy(&output.stdout).trim().to_string();
            return Ok(if p.is_empty() { None } else { Some(p) });
        }
        #[cfg(target_os = "windows")]
        {
            let output = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.OpenFileDialog; $f.Filter = 'Plugin Archive (*.zip)|*.zip'; if ($f.ShowDialog() -eq 'OK') { $f.FileName }",
                ])
                .output()
                .map_err(|e| format!("Failed to open file dialog: {}", e))?;
            let p = String::from_utf8_lossy(&output.stdout).trim().to_string();
            return Ok(if p.is_empty() { None } else { Some(p) });
        }
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            let output = std::process::Command::new("zenity")
                .args(["--file-selection", "--file-filter=*.zip", "--title=Select WePost Plugin (.zip)"])
                .output()
                .map_err(|e| format!("Failed to open file dialog: {}", e))?;
            if !output.status.success() {
                return Ok(None);
            }
            let p = String::from_utf8_lossy(&output.stdout).trim().to_string();
            Ok(if p.is_empty() { None } else { Some(p) })
        }
    })
    .await
    .map_err(|e| format!("File picker task failed: {}", e))?
}

#[tauri::command]
pub async fn pick_jar_files() -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(|| {
        #[cfg(target_os = "macos")]
        {
            let script = r#"set chosen to choose file of type {"jar"} with prompt "Select Contract JAR files" with multiple selections allowed
set out to ""
repeat with f in chosen
  set out to out & (POSIX path of f) & linefeed
end repeat
return out"#;
            let output = std::process::Command::new("osascript")
                .args(["-e", script])
                .output()
                .map_err(|e| format!("Failed to open JAR picker: {}", e))?;
            if !output.status.success() {
                return Ok(Vec::new());
            }
            let paths = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            return Ok(paths);
        }
        #[cfg(target_os = "windows")]
        {
            let output = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.OpenFileDialog; $f.Multiselect = $true; $f.Filter = 'JAR Files (*.jar)|*.jar|All Files (*.*)|*.*'; if ($f.ShowDialog() -eq 'OK') { $f.FileNames -join \"`n\" }",
                ])
                .output()
                .map_err(|e| format!("Failed to open JAR picker: {}", e))?;
            let paths = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            return Ok(paths);
        }
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            let output = std::process::Command::new("zenity")
                .args(["--file-selection", "--multiple", "--separator=\n", "--file-filter=*.jar"])
                .output()
                .map_err(|e| format!("Failed to open JAR picker: {}", e))?;
            if !output.status.success() {
                return Ok(Vec::new());
            }
            let paths = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            Ok(paths)
        }
    })
    .await
    .map_err(|e| format!("JAR picker task failed: {}", e))?
}

#[tauri::command]
pub async fn execute_plugin_request(
    app: AppHandle,
    state: State<'_, AppState>,
    payload: ExecutePluginRequestPayload,
) -> Result<PluginExecutionOutput, String> {
    let started = Instant::now();
    let root = plugins_root_dir(&app)?;
    let protocol_id = payload.protocol_id.clone();

    let installed_list = tokio::task::spawn_blocking(move || list_plugins_in_root(&root))
        .await
        .map_err(|e| format!("Failed to read installed plugins: {}", e))??;

    let plugin = installed_list
        .into_iter()
        .find(|p| p.manifest.protocol_id == protocol_id)
        .ok_or_else(|| format!("Plugin protocol '{}' is not installed", protocol_id))?;

    if !plugin.enabled {
        return Err(format!(
            "Plugin '{}' ({}) is disabled",
            plugin.manifest.name, plugin.manifest.protocol_id
        ));
    }

    let default_timeout = plugin
        .config
        .get("defaultTimeoutMs")
        .and_then(|v| v.as_u64())
        .unwrap_or(30_000);
    let effective_timeout_ms = payload.timeout_ms.unwrap_or(default_timeout);

    let (cmd_bin, cmd_args) =
        resolve_executor_command(&plugin.manifest.executor, &plugin.plugin_dir, &plugin.config);

    let stdin_payload = PluginStdinPayload {
        url: payload.url,
        headers: payload.headers,
        timeout_ms: effective_timeout_ms,
        plugin_config: plugin.config.clone(),
        payload: payload.payload,
    };
    let stdin_json = serde_json::to_string(&stdin_payload)
        .map_err(|e| format!("Failed to serialize plugin request: {}", e))?;

    let mut cmd = tokio::process::Command::new(&cmd_bin);
    cmd.args(&cmd_args)
        .current_dir(&plugin.plugin_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| {
        format!(
            "Failed to launch plugin executor '{}': {} (check plugin configuration)",
            cmd_bin, e
        )
    })?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_json.as_bytes())
            .await
            .map_err(|e| format!("Failed to write request to plugin stdin: {}", e))?;
        let _ = stdin.shutdown().await;
    }

    let req_key = payload
        .request_id
        .unwrap_or_else(|| format!("plugin_{}", started.elapsed().as_nanos()));
    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    {
        let mut inflight = state.inflight.lock().await;
        if let Some(prev) = inflight.insert(req_key.clone(), cancel_tx) {
            let _ = prev.send(());
        }
    }

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let stdout_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(ref mut s) = stdout_pipe {
            let _ = tokio::io::AsyncReadExt::read_to_end(s, &mut buf).await;
        }
        buf
    });
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(ref mut s) = stderr_pipe {
            let _ = tokio::io::AsyncReadExt::read_to_end(s, &mut buf).await;
        }
        buf
    });

    let wait_res = if effective_timeout_ms > 0 {
        let dur = Duration::from_millis(effective_timeout_ms + 2_000);
        tokio::select! {
            _ = &mut cancel_rx => {
                let _ = child.kill().await;
                Err("Request cancelled".to_string())
            }
            _ = tokio::time::sleep(dur) => {
                let _ = child.kill().await;
                Err(format!("Plugin execution timed out after {}ms", effective_timeout_ms))
            }
            status = child.wait() => {
                status.map_err(|e| format!("Plugin process wait failed: {}", e))
            }
        }
    } else {
        tokio::select! {
            _ = &mut cancel_rx => {
                let _ = child.kill().await;
                Err("Request cancelled".to_string())
            }
            status = child.wait() => {
                status.map_err(|e| format!("Plugin process wait failed: {}", e))
            }
        }
    };

    {
        let mut inflight = state.inflight.lock().await;
        inflight.remove(&req_key);
    }

    let exit_status = wait_res?;
    let stdout_bytes = stdout_task.await.unwrap_or_default();
    let stderr_bytes = stderr_task.await.unwrap_or_default();

    let stdout_str = String::from_utf8_lossy(&stdout_bytes).trim().to_string();
    let stderr_str = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
    let elapsed = started.elapsed().as_millis() as u64;

    if stdout_str.is_empty() {
        return Ok(PluginExecutionOutput {
            ok: false,
            status: 0,
            duration_ms: elapsed,
            headers: HashMap::new(),
            body: serde_json::Value::Null,
            raw_error: Some(if !stderr_str.is_empty() {
                format!(
                    "Plugin executor exited ({}) without output: {}",
                    exit_status, stderr_str
                )
            } else {
                format!("Plugin executor exited ({}) with empty output", exit_status)
            }),
            stderr: if stderr_str.is_empty() {
                None
            } else {
                Some(stderr_str)
            },
        });
    }

    // Parse last valid JSON line from stdout in case anything unexpected leaked before it
    let parsed: Result<PluginExecutionOutput, _> = serde_json::from_str(&stdout_str).or_else(|_| {
        stdout_str
            .lines()
            .rev()
            .find(|l| l.trim_start().starts_with('{'))
            .map(serde_json::from_str)
            .unwrap_or_else(|| serde_json::from_str(&stdout_str))
    });

    match parsed {
        Ok(mut out) => {
            if out.duration_ms == 0 {
                out.duration_ms = elapsed;
            }
            if out.stderr.is_none() && !stderr_str.is_empty() {
                out.stderr = Some(stderr_str);
            }
            Ok(out)
        }
        Err(e) => Ok(PluginExecutionOutput {
            ok: false,
            status: 0,
            duration_ms: elapsed,
            headers: HashMap::new(),
            body: serde_json::Value::Null,
            raw_error: Some(format!(
                "Invalid JSON output from plugin executor: {} | stdout: {}",
                e,
                stdout_str.chars().take(400).collect::<String>()
            )),
            stderr: if stderr_str.is_empty() {
                None
            } else {
                Some(stderr_str)
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_plugin_executor_templates() {
        let exec = PluginExecutorConfig {
            command: "{{config.javaPath}}".into(),
            default_command: Some("java".into()),
            args: vec!["-jar".into(), "{{pluginDir}}/runner.jar".into()],
        };
        let mut cfg = HashMap::new();
        cfg.insert(
            "javaPath".into(),
            serde_json::Value::String("/usr/bin/java".into()),
        );
        let (cmd, args) = resolve_executor_command(&exec, "/tmp/plugins/java-rpc", &cfg);
        assert_eq!(cmd, "/usr/bin/java");
        assert_eq!(args, vec!["-jar", "/tmp/plugins/java-rpc/runner.jar"]);

        // Empty config falls back to default_command
        let (cmd2, _) = resolve_executor_command(&exec, "/tmp/plugins/java-rpc", &HashMap::new());
        assert_eq!(cmd2, "java");
    }

    #[test]
    fn imports_lists_and_uninstalls_plugin_from_directory() {
        let tmp_root = std::env::temp_dir().join(format!(
            "wepost_plugins_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let src = tmp_root.join("src_plugin");
        let plugins_dir = tmp_root.join("installed");
        fs::create_dir_all(&src).unwrap();
        fs::write(
            src.join("plugin.json"),
            r#"{
              "id": "demo-rpc",
              "name": "Demo RPC",
              "version": "1.0.0",
              "description": "Test plugin",
              "protocolId": "demo-rpc",
              "protocolLabel": "Demo RPC",
              "executor": { "command": "echo", "args": ["{}"] }
            }"#,
        )
        .unwrap();

        let installed = import_plugin_into_root(&plugins_dir, &src).expect("import plugin");
        assert_eq!(installed.manifest.id, "demo-rpc");
        assert!(installed.enabled);

        let listed = list_plugins_in_root(&plugins_dir).expect("list plugins");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].manifest.protocol_id, "demo-rpc");

        uninstall_plugin_from_root(&plugins_dir, "demo-rpc").expect("uninstall plugin");
        let listed_after = list_plugins_in_root(&plugins_dir).expect("list after uninstall");
        assert!(listed_after.is_empty());

        let _ = fs::remove_dir_all(&tmp_root);
    }
}
