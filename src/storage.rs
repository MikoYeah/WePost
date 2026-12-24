use crate::model::{AppData, EnvConfig, TreeNode, WorkspaceRecord};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn app_data_dir() -> PathBuf {
    // Portable mode: if `wepost-portable` marker exists next to executable, store data locally
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
            && parent.join("wepost-portable").exists() {
                return parent.join("wepost-data");
            }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.wepost.gpui")
}

pub fn data_file_path() -> PathBuf {
    app_data_dir().join("data.json")
}

pub fn load_app_data() -> AppData {
    let path = data_file_path();
    if let Ok(raw) = fs::read_to_string(&path)
        && let Ok(mut parsed) = serde_json::from_str::<AppData>(&raw)
        && !parsed.workspaces.is_empty()
    {
        crate::vault::decrypt_app_data_in_place(&mut parsed);
        if backfill_missing_plugin_fields(&mut parsed) {
            let _ = save_app_data(&parsed);
        }
        return parsed;
    }
    AppData::default()
}

/// If an earlier import saved PLUGIN requests before `plugin_payload` / `auth` fields were added
/// to `TreeNode`, seamlessly backfill those fields by node ID from local WePost v0.1 or Vela data.
fn backfill_missing_plugin_fields(data: &mut AppData) -> bool {
    let needs_backfill = data.workspaces.iter().any(|ws| {
        ws.nodes.iter().any(|n| {
            n.method.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("PLUGIN"))
                && n.plugin_payload.as_ref().is_none_or(|p| p.is_empty())
        })
    });
    if !needs_backfill {
        return false;
    }

    let Ok((legacy_ws, _, _)) = import_from_legacy_webview() else {
        return false;
    };

    let mut legacy_by_id: HashMap<String, TreeNode> = HashMap::new();
    for ws in legacy_ws {
        for n in ws.nodes {
            legacy_by_id.insert(n.id.clone(), n);
        }
    }

    let mut updated = false;
    for ws in &mut data.workspaces {
        for node in &mut ws.nodes {
            if let Some(src) = legacy_by_id.get(&node.id) {
                if node.plugin_payload.as_ref().is_none_or(|p| p.is_empty())
                    && src.plugin_payload.as_ref().is_some_and(|p| !p.is_empty())
                {
                    node.plugin_payload = src.plugin_payload.clone();
                    updated = true;
                }
                if node.plugin_protocol.is_none() && src.plugin_protocol.is_some() {
                    node.plugin_protocol = src.plugin_protocol.clone();
                    updated = true;
                }
                if node.auth.is_none() && src.auth.is_some() {
                    node.auth = src.auth.clone();
                    updated = true;
                }
                if node.pre_script.is_none() && src.pre_script.is_some() {
                    node.pre_script = src.pre_script.clone();
                    updated = true;
                }
                if node.post_script.is_none() && src.post_script.is_some() {
                    node.post_script = src.post_script.clone();
                    updated = true;
                }
            }
        }
    }
    updated
}

static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Atomically writes `data.json` via process-unique temp file + rename, and keeps rolling snapshots in `backups/`.
pub fn save_app_data(data: &AppData) -> Result<(), String> {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = app_data_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create data dir: {e}"))?;
    let secured = crate::vault::encrypt_app_data_for_disk(data);
    let json = serde_json::to_string_pretty(&secured)
        .map_err(|e| format!("Failed to serialize data: {e}"))?;
    let target = data_file_path();
    let tmp = dir.join(format!("data.{}.tmp", std::process::id()));
    fs::write(&tmp, &json).map_err(|e| format!("Failed to write temp data: {e}"))?;
    fs::rename(&tmp, &target).map_err(|e| format!("Failed to commit data.json: {e}"))?;

    // Rolling backup (at most once every 5 minutes, keeping latest 10 snapshots)
    let backup_dir = dir.join("backups");
    let _ = fs::create_dir_all(&backup_dir);
    let now_sec = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let bucket = now_sec / 300;
    let snap_path = backup_dir.join(format!("data_{bucket}.json"));
    if !snap_path.exists() {
        let _ = fs::write(&snap_path, &json);
        if let Ok(rd) = fs::read_dir(&backup_dir) {
            let mut snaps: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect();
            snaps.sort();
            while snaps.len() > 10 {
                if let Some(old) = snaps.first().cloned() {
                    let _ = fs::remove_file(old);
                    snaps.remove(0);
                }
            }
        }
    }
    Ok(())
}

/// Non-blocking background persistence so UI rendering never stalls on JSON serialization or disk I/O.
pub fn save_app_data_async(data: AppData) {
    std::thread::spawn(move || {
        let _ = save_app_data(&data);
    });
}

/// Export a workspace into a Git-friendly directory structure (one readable JSON file per request).
pub fn export_workspace_git_dir(ws: &WorkspaceRecord, out_dir: &Path) -> Result<usize, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("创建导出目录失败: {e}"))?;
    let envs_json = serde_json::to_string_pretty(&ws.envs)
        .map_err(|e| format!("序列化环境失败: {e}"))?;
    fs::write(out_dir.join("environments.json"), envs_json)
        .map_err(|e| format!("写入 environments.json 失败: {e}"))?;

    let mut count = 0usize;
    for node in &ws.nodes {
        if !node.is_request() {
            continue;
        }
        // Build safe folder path from ancestors
        let mut parts = Vec::new();
        let mut cur_parent = node.parent_id.as_deref();
        let mut guard = 0;
        while let Some(pid) = cur_parent {
            guard += 1;
            if guard > 12 {
                break;
            }
            if let Some(p) = ws.nodes.iter().find(|n| n.id == pid) {
                parts.push(sanitize_filename(&p.name));
                cur_parent = p.parent_id.as_deref();
            } else {
                break;
            }
        }
        parts.reverse();
        let mut folder = out_dir.to_path_buf();
        for seg in parts {
            folder = folder.join(seg);
        }
        fs::create_dir_all(&folder).map_err(|e| format!("创建目录失败: {e}"))?;
        let fname = format!("{}_{}.wepost.json", sanitize_filename(&node.name), &node.id[..node.id.len().min(6)]);
        let content = serde_json::to_string_pretty(node)
            .map_err(|e| format!("序列化请求失败: {e}"))?;
        fs::write(folder.join(fname), content).map_err(|e| format!("写入文件失败: {e}"))?;
        count += 1;
    }
    Ok(count)
}

/// List rolling backup snapshots (newest first).
pub fn list_backups() -> Vec<(String, PathBuf)> {
    let backup_dir = app_data_dir().join("backups");
    let Ok(rd) = fs::read_dir(&backup_dir) else {
        return Vec::new();
    };
    let mut snaps: Vec<(String, PathBuf)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| {
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("backup.json")
                .to_string();
            (name, p)
        })
        .collect();
    snaps.sort_by(|a, b| b.0.cmp(&a.0));
    snaps
}

/// Restore `AppData` from a rolling backup file.
pub fn restore_backup(path: &Path) -> Result<AppData, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("读取备份失败: {e}"))?;
    let mut parsed: AppData =
        serde_json::from_str(&raw).map_err(|e| format!("解析备份 JSON 失败: {e}"))?;
    crate::vault::decrypt_app_data_in_place(&mut parsed);
    save_app_data(&parsed)?;
    Ok(parsed)
}

/// Import requests from a Git-friendly exported directory back into a workspace.
pub fn import_workspace_git_dir(root_dir: &Path) -> Result<Vec<TreeNode>, String> {
    if !root_dir.is_dir() {
        return Err(format!("目录不存在: {}", root_dir.display()));
    }
    let mut files = Vec::new();
    fn scan(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    scan(&p, out);
                } else if p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.ends_with(".wepost.json"))
                {
                    out.push(p);
                }
            }
        }
    }
    scan(root_dir, &mut files);
    if files.is_empty() {
        return Err("该目录下未找到任何 `.wepost.json` 文件".to_string());
    }
    let col_id = crate::model::new_id();
    let mut nodes = vec![TreeNode {
        id: col_id.clone(),
        name: format!(
            "Git Import · {}",
            root_dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Workspace")
        ),
        node_type: "collection".to_string(),
        parent_id: None,
        method: None,
        url: None,
        headers: vec![],
        params: vec![],
        body: None,
        body_type: None,
        form_params: vec![],
        auth: None,
        plugin_protocol: None,
        plugin_payload: None,
        pre_script: None,
        post_script: None,
        docs: None,
        saved_example: None,
        response_notes: HashMap::new(),
        is_draft: None,
    }];
    for f in files {
        if let Ok(raw) = fs::read_to_string(&f)
            && let Ok(mut node) = serde_json::from_str::<TreeNode>(&raw) {
                node.id = crate::model::new_id();
                node.parent_id = Some(col_id.clone());
                nodes.push(node);
            }
    }
    Ok(nodes)
}

fn sanitize_filename(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            other => other,
        })
        .collect();
    let trimmed = s.trim();
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

fn find_files_named(root: &Path, target_name: &str, max_depth: usize, out: &mut Vec<PathBuf>) {
    if max_depth == 0 || !root.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(target_name))
            {
                out.push(p);
            }
        } else if p.is_dir() {
            find_files_named(&p, target_name, max_depth - 1, out);
        }
    }
}

fn hex_to_bytes(hex: &str) -> Option<Vec<u8>> {
    let clean = hex.trim();
    if !clean.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    let bytes = clean.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let pair = std::str::from_utf8(&bytes[i..i + 2]).ok()?;
        out.push(u8::from_str_radix(pair, 16).ok()?);
        i += 2;
    }
    Some(out)
}

fn decode_webkit_value(hex: &str) -> Option<String> {
    let bytes = hex_to_bytes(hex)?;
    if bytes.is_empty() {
        return Some(String::new());
    }
    if bytes.len() % 2 == 0 {
        let u16s: Vec<u16> = bytes
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        if let Ok(decoded) = String::from_utf16(&u16s)
            && !decoded.contains('\0') {
                return Some(decoded);
            }
    }
    String::from_utf8(bytes).ok()
}

fn read_sqlite_kv(db_path: &Path, prefix: &str) -> Result<HashMap<String, String>, String> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let tmp_dir = std::env::temp_dir().join(format!(
        "wepost_gpui_import_{}_{}",
        std::process::id(),
        nonce
    ));
    fs::create_dir_all(&tmp_dir).map_err(|e| format!("Failed to create temp dir: {e}"))?;
    let tmp_db = tmp_dir.join("localstorage.sqlite3");
    fs::copy(db_path, &tmp_db).map_err(|e| {
        let _ = fs::remove_dir_all(&tmp_dir);
        format!("Failed to copy sqlite db: {e}")
    })?;
    for suffix in ["-wal", "-shm"] {
        let src = PathBuf::from(format!("{}{}", db_path.to_string_lossy(), suffix));
        if src.is_file() {
            let dst = tmp_dir.join(format!("localstorage.sqlite3{}", suffix));
            let _ = fs::copy(&src, &dst);
        }
    }

    let query = format!(
        "SELECT key, hex(value) FROM ItemTable WHERE key LIKE '{prefix}.%';"
    );
    let output = std::process::Command::new("sqlite3")
        .args(["-separator", "\t", &tmp_db.to_string_lossy(), &query])
        .output();
    let _ = fs::remove_dir_all(&tmp_dir);

    let out = output.map_err(|e| format!("Failed to run sqlite3: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }

    let mut map = HashMap::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Some((k, hex)) = line.split_once('\t') else {
            continue;
        };
        if let Some(val) = decode_webkit_value(hex) {
            map.insert(k.trim().to_string(), val);
        }
    }
    Ok(map)
}

/// Imports workspaces & environments from existing macOS/Linux WePost v0.1 or Vela WebKit storage.
pub fn import_from_legacy_webview() -> Result<(Vec<WorkspaceRecord>, String, &'static str), String> {
    let home = dirs::home_dir().ok_or_else(|| "Cannot resolve home directory".to_string())?;

    let sources: [(&'static str, &'static str, PathBuf); 2] = [
        (
            "WePost v0.1",
            "wepost",
            home.join("Library/WebKit/com.wepost.apiclient"),
        ),
        (
            "Vela",
            "vela",
            home.join("Library/WebKit/com.vela.apiclient"),
        ),
    ];

    for (label, prefix, root) in sources {
        let mut dbs = Vec::new();
        find_files_named(&root, "localstorage.sqlite3", 8, &mut dbs);
        dbs.sort_by_key(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0));
        let Some(db_path) = dbs.pop() else {
            continue;
        };

        let kv = read_sqlite_kv(&db_path, prefix)?;
        let ws_key = format!("{prefix}.v3.workspaces");
        let active_ws_key = format!("{prefix}.v3.activeWorkspace");
        let nodes_key = format!("{prefix}.v2.nodes");
        let envs_key = format!("{prefix}.v2.envs");
        let active_env_key = format!("{prefix}.v2.activeEnv");

        if let Some(ws_raw) = kv.get(&ws_key)
            && let Ok(workspaces) = serde_json::from_str::<Vec<WorkspaceRecord>>(ws_raw)
                && !workspaces.is_empty() {
                    let active_id = kv
                        .get(&active_ws_key)
                        .and_then(|s| serde_json::from_str::<String>(s).ok())
                        .unwrap_or_else(|| workspaces[0].id.clone());
                    return Ok((workspaces, active_id, label));
                }

        if let Some(nodes_raw) = kv.get(&nodes_key)
            && let Ok(nodes) = serde_json::from_str::<Vec<TreeNode>>(nodes_raw) {
                let envs = kv
                    .get(&envs_key)
                    .and_then(|s| serde_json::from_str::<Vec<EnvConfig>>(s).ok())
                    .unwrap_or_default();
                let active_env_id = kv
                    .get(&active_env_key)
                    .and_then(|s| serde_json::from_str::<String>(s).ok())
                    .unwrap_or_else(|| envs.first().map(|e| e.id.clone()).unwrap_or_default());
                let ws = WorkspaceRecord {
                    id: "ws_imported".to_string(),
                    name: format!("Imported from {label}"),
                    disk_path: None,
                    nodes,
                    envs,
                    active_env_id,
                    shared_field_notes: HashMap::new(),
                };
                return Ok((vec![ws], "ws_imported".to_string(), label));
            }
    }

    Err("未在本机检测到 WePost v0.1 或原 Vela 的本地数据".to_string())
}
