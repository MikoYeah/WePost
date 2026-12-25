use crate::model::{AppData, EnvConfig, TreeNode, WorkspaceRecord};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_GIT_IMPORT_DEPTH: usize = 16;

pub fn app_data_dir() -> PathBuf {
    // Portable mode: if `wepost-portable` marker exists next to executable, store data locally
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
        && parent.join("wepost-portable").exists()
    {
        return parent.join("wepost-data");
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.wepost.gpui")
}

pub fn data_file_path() -> PathBuf {
    app_data_dir().join("data.json")
}

fn write_file_atomic_secure(target: &Path, contents: &[u8]) -> Result<(), String> {
    let dir = target
        .parent()
        .ok_or_else(|| "Target file has no parent directory".to_string())?;
    fs::create_dir_all(dir).map_err(|e| format!("Failed to create directory: {e}"))?;

    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let base_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("data.json");
    let tmp = dir.join(format!("{base_name}.{}.{seq}.tmp", std::process::id()));

    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("Failed to create temp file: {e}"))?;
    if let Err(e) = file.write_all(contents).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed to write temp file: {e}"));
    }
    drop(file);

    if let Err(e) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed to commit {}: {e}", target.display()));
    }
    Ok(())
}

fn backup_sort_key(path: &Path) -> (u64, String) {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string();
    let num = name
        .strip_prefix("data_")
        .and_then(|s| s.strip_suffix(".json"))
        .and_then(|digits| digits.parse::<u64>().ok())
        .unwrap_or(0);
    (num, name)
}

fn list_backups_in_dir(backup_dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = fs::read_dir(backup_dir) else {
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
    snaps.sort_by(|a, b| backup_sort_key(&b.1).cmp(&backup_sort_key(&a.1)));
    snaps
}

fn try_parse_app_data_file(path: &Path) -> Option<AppData> {
    let raw = fs::read_to_string(path).ok()?;
    let mut parsed = serde_json::from_str::<AppData>(&raw).ok()?;
    if parsed.workspaces.is_empty() {
        return None;
    }
    crate::vault::decrypt_app_data_in_place(&mut parsed);
    Some(parsed)
}

fn quarantine_corrupt_data_file(path: &Path) {
    if !path.exists() {
        return;
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut dest = path.with_file_name(format!("data.json.corrupt.{ts}"));
    if dest.exists() {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        dest = path.with_file_name(format!("data.json.corrupt.{ms}"));
    }
    if let Err(e) = fs::rename(path, &dest) {
        eprintln!(
            "[WePost storage] Failed to quarantine corrupt {}: {e}",
            path.display()
        );
    } else {
        eprintln!(
            "[WePost storage] Quarantined corrupt data.json to {}",
            dest.display()
        );
    }
}

fn load_app_data_from_dir(dir: &Path) -> (AppData, bool) {
    let path = dir.join("data.json");
    if path.exists() {
        if let Some(parsed) = try_parse_app_data_file(&path) {
            return (parsed, false);
        }
        // Data file exists but failed to read/parse: quarantine it and recover from newest valid backup.
        quarantine_corrupt_data_file(&path);
        let backup_dir = dir.join("backups");
        for (_, bpath) in list_backups_in_dir(&backup_dir) {
            if let Some(recovered) = try_parse_app_data_file(&bpath) {
                eprintln!(
                    "[WePost storage] Recovered AppData from backup {}",
                    bpath.display()
                );
                return (recovered, true);
            }
        }
    }
    (AppData::default(), false)
}

pub fn load_app_data() -> AppData {
    let dir = app_data_dir();
    let (mut parsed, recovered_from_backup) = load_app_data_from_dir(&dir);
    let backfilled = backfill_missing_plugin_fields(&mut parsed);
    if recovered_from_backup || backfilled {
        let _ = save_app_data(&parsed);
    }
    parsed
}

/// If an earlier import saved PLUGIN requests before `plugin_payload` / `auth` fields were added
/// to `TreeNode`, seamlessly backfill those fields by node ID from local WePost v0.1 or Vela data.
/// Respects `data.legacy_plugin_backfilled` so it never re-runs on every launch.
fn backfill_missing_plugin_fields(data: &mut AppData) -> bool {
    if data.legacy_plugin_backfilled {
        return false;
    }

    let needs_backfill = data.workspaces.iter().any(|ws| {
        ws.nodes.iter().any(|n| {
            n.method
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("PLUGIN"))
                && n.plugin_payload.as_ref().is_none_or(|p| p.is_empty())
        })
    });
    // Mark checked/attempted regardless of outcome so empty PLUGIN nodes never re-trigger crawling.
    data.legacy_plugin_backfilled = true;
    if !needs_backfill {
        return false;
    }

    let Ok((legacy_ws, _, _)) = import_from_legacy_webview() else {
        // Persist `legacy_plugin_backfilled = true` even when legacy data is absent.
        return true;
    };

    let mut legacy_by_id: HashMap<String, TreeNode> = HashMap::new();
    for ws in legacy_ws {
        for n in ws.nodes {
            legacy_by_id.insert(n.id.clone(), n);
        }
    }

    for ws in &mut data.workspaces {
        for node in &mut ws.nodes {
            if let Some(src) = legacy_by_id.get(&node.id) {
                if node.plugin_payload.as_ref().is_none_or(|p| p.is_empty())
                    && src.plugin_payload.as_ref().is_some_and(|p| !p.is_empty())
                {
                    node.plugin_payload = src.plugin_payload.clone();
                }
                if node.plugin_protocol.is_none() && src.plugin_protocol.is_some() {
                    node.plugin_protocol = src.plugin_protocol.clone();
                }
                if node.auth.is_none() && src.auth.is_some() {
                    node.auth = src.auth.clone();
                }
                if node.pre_script.is_none() && src.pre_script.is_some() {
                    node.pre_script = src.pre_script.clone();
                }
                if node.post_script.is_none() && src.post_script.is_some() {
                    node.post_script = src.post_script.clone();
                }
            }
        }
    }
    true
}

static SAVE_LOCK: Mutex<()> = Mutex::new(());

/// Atomically writes `data.json` via secure temp file (0600 on Unix + fsync) + rename,
/// and keeps rolling zero-padded snapshots in `backups/`.
pub fn save_app_data(data: &AppData) -> Result<(), String> {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = app_data_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create data dir: {e}"))?;
    let secured = crate::vault::encrypt_app_data_for_disk(data);
    let json = serde_json::to_string_pretty(&secured)
        .map_err(|e| format!("Failed to serialize data: {e}"))?;
    let target = data_file_path();
    write_file_atomic_secure(&target, json.as_bytes())?;

    // Rolling backup (at most once every 5 minutes, keeping latest 10 snapshots)
    let backup_dir = dir.join("backups");
    let _ = fs::create_dir_all(&backup_dir);
    let now_sec = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let bucket = now_sec / 300;
    let snap_path = backup_dir.join(format!("data_{bucket:012}.json"));
    if !snap_path.exists() {
        let _ = write_file_atomic_secure(&snap_path, json.as_bytes());
        if let Ok(rd) = fs::read_dir(&backup_dir) {
            let mut snaps: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect();
            snaps.sort_by_key(|p| backup_sort_key(p));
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

struct AsyncSaveState {
    pending: Mutex<Option<(u64, AppData)>>,
    condvar: Condvar,
    seq: AtomicU64,
}

static ASYNC_SAVER: OnceLock<Arc<AsyncSaveState>> = OnceLock::new();

fn async_saver() -> &'static Arc<AsyncSaveState> {
    ASYNC_SAVER.get_or_init(|| {
        let state = Arc::new(AsyncSaveState {
            pending: Mutex::new(None),
            condvar: Condvar::new(),
            seq: AtomicU64::new(0),
        });
        let worker_state = Arc::clone(&state);
        let _ = std::thread::Builder::new()
            .name("wepost-storage-writer".to_string())
            .spawn(move || {
                let mut last_written_seq: u64 = 0;
                loop {
                    let item = {
                        let mut guard = worker_state
                            .pending
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        while guard.is_none() {
                            guard = worker_state
                                .condvar
                                .wait(guard)
                                .unwrap_or_else(|e| e.into_inner());
                        }
                        guard.take()
                    };
                    if let Some((seq, data)) = item
                        && seq > last_written_seq
                    {
                        let _ = save_app_data(&data);
                        last_written_seq = seq;
                    }
                }
            });
        state
    })
}

/// Non-blocking background persistence via a single persistent writer thread.
/// Rapid consecutive saves are coalesced and written strictly in monotonic order.
pub fn save_app_data_async(data: AppData) {
    let saver = async_saver();
    let seq = saver.seq.fetch_add(1, Ordering::SeqCst) + 1;
    let mut guard = saver.pending.lock().unwrap_or_else(|e| e.into_inner());
    let should_replace = match guard.as_ref() {
        Some((existing_seq, _)) => seq > *existing_seq,
        None => true,
    };
    if should_replace {
        *guard = Some((seq, data));
    }
    saver.condvar.notify_one();
}

fn is_template_placeholder(v: &str) -> bool {
    let t = v.trim();
    if let Some(inner) = t.strip_prefix("{{").and_then(|s| s.strip_suffix("}}")) {
        !inner.is_empty() && !inner.contains("{{") && !inner.contains("}}")
    } else {
        false
    }
}

fn redact_value_for_export(v: &str) -> String {
    let t = v.trim();
    if t.is_empty() || is_template_placeholder(t) {
        v.to_string()
    } else {
        "{{REDACTED}}".to_string()
    }
}

fn redact_node_for_export(node: &TreeNode) -> TreeNode {
    let mut clean = node.clone();
    if let Some(auth) = clean.auth.as_mut() {
        if let Some(t) = auth.token.as_mut() {
            *t = redact_value_for_export(t);
        }
        if let Some(p) = auth.password.as_mut() {
            *p = redact_value_for_export(p);
        }
        if let Some(v) = auth.api_key_value.as_mut() {
            *v = redact_value_for_export(v);
        }
        if let Some(s) = auth.oauth2_client_secret.as_mut() {
            *s = redact_value_for_export(s);
        }
    }
    for h in &mut clean.headers {
        if crate::vault::is_sensitive_header_name(&h.key) {
            h.value = redact_value_for_export(&h.value);
        }
    }
    clean
}

fn redact_envs_for_export(envs: &[EnvConfig]) -> Vec<EnvConfig> {
    envs.iter()
        .map(|env| {
            let mut cloned = env.clone();
            for (k, v) in cloned.vars.iter_mut() {
                if crate::vault::is_sensitive_env_key(k) {
                    *v = redact_value_for_export(v);
                }
            }
            cloned
        })
        .collect()
}

fn ensure_inside_dir(base_canon: &Path, candidate_dir: &Path) -> Result<(), String> {
    let cand_canon = candidate_dir
        .canonicalize()
        .map_err(|e| format!("校验导出路径失败: {e}"))?;
    if !cand_canon.starts_with(base_canon) {
        return Err(format!(
            "拒绝写入超出导出目录的路径: {}",
            candidate_dir.display()
        ));
    }
    Ok(())
}

/// Export a workspace into a Git-friendly directory structure (one readable JSON file per request).
/// Sensitive environment variables, auth credentials, and sensitive headers are redacted to `{{REDACTED}}`.
pub fn export_workspace_git_dir(ws: &WorkspaceRecord, out_dir: &Path) -> Result<usize, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("创建导出目录失败: {e}"))?;
    let canon_out = out_dir
        .canonicalize()
        .map_err(|e| format!("解析导出目录失败: {e}"))?;

    let safe_envs = redact_envs_for_export(&ws.envs);
    let envs_json =
        serde_json::to_string_pretty(&safe_envs).map_err(|e| format!("序列化环境失败: {e}"))?;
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
        ensure_inside_dir(&canon_out, &folder)?;

        // Safe ASCII slice of node.id (avoids UTF-8 multi-byte boundary panics)
        let id_suffix: String = node
            .id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(6)
            .collect();
        let id_suffix = if id_suffix.is_empty() {
            "id".to_string()
        } else {
            id_suffix
        };
        let fname = format!("{}_{}.wepost.json", sanitize_filename(&node.name), id_suffix);
        let mut comps = Path::new(&fname).components();
        if !matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None)) {
            return Err(format!("非法导出文件名: {fname}"));
        }

        let safe_node = redact_node_for_export(node);
        let content = serde_json::to_string_pretty(&safe_node)
            .map_err(|e| format!("序列化请求失败: {e}"))?;
        fs::write(folder.join(fname), content).map_err(|e| format!("写入文件失败: {e}"))?;
        count += 1;
    }
    Ok(count)
}

/// List rolling backup snapshots (newest first, sorted numerically).
pub fn list_backups() -> Vec<(String, PathBuf)> {
    let backup_dir = app_data_dir().join("backups");
    list_backups_in_dir(&backup_dir)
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

/// Import requests, nested folders, and environments (`environments.json` if present)
/// from a Git-friendly exported directory.
pub fn import_workspace_git_dir_with_envs(
    root_dir: &Path,
) -> Result<(Vec<TreeNode>, Vec<EnvConfig>), String> {
    if !root_dir.is_dir() {
        return Err(format!("目录不存在: {}", root_dir.display()));
    }
    let mut files: Vec<PathBuf> = Vec::new();
    fn scan(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > MAX_GIT_IMPORT_DEPTH {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else {
                continue;
            };
            // Never follow symlinks during directory recursion (prevents cycles & escapes)
            if ft.is_symlink() {
                continue;
            }
            let p = e.path();
            if ft.is_dir() {
                scan(&p, depth + 1, out);
            } else if ft.is_file()
                && p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.ends_with(".wepost.json"))
            {
                out.push(p);
            }
        }
    }
    scan(root_dir, 0, &mut files);
    files.sort();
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

    // Preserve nested subdirectories as `folder` nodes
    let mut folder_ids: HashMap<PathBuf, String> = HashMap::new();
    for f in files {
        let Ok(raw) = fs::read_to_string(&f) else {
            continue;
        };
        let Ok(mut node) = serde_json::from_str::<TreeNode>(&raw) else {
            continue;
        };

        let mut parent_id = col_id.clone();
        if let Ok(rel) = f.strip_prefix(root_dir)
            && let Some(rel_dir) = rel.parent()
        {
            let mut accum = PathBuf::new();
            for comp in rel_dir.components() {
                let Component::Normal(seg) = comp else {
                    continue;
                };
                accum.push(seg);
                let fid = if let Some(existing) = folder_ids.get(&accum) {
                    existing.clone()
                } else {
                    let new_fid = crate::model::new_id();
                    nodes.push(TreeNode {
                        id: new_fid.clone(),
                        name: seg.to_string_lossy().to_string(),
                        node_type: "folder".to_string(),
                        parent_id: Some(parent_id.clone()),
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
                    });
                    folder_ids.insert(accum.clone(), new_fid.clone());
                    new_fid
                };
                parent_id = fid;
            }
        }

        node.id = crate::model::new_id();
        node.parent_id = Some(parent_id);
        nodes.push(node);
    }

    // Load environments.json if present (and not a symlink)
    let mut envs = Vec::new();
    let envs_path = root_dir.join("environments.json");
    if let Ok(meta) = fs::symlink_metadata(&envs_path)
        && !meta.file_type().is_symlink()
        && meta.is_file()
        && let Ok(raw) = fs::read_to_string(&envs_path)
        && let Ok(parsed_envs) = serde_json::from_str::<Vec<EnvConfig>>(&raw)
    {
        envs = parsed_envs;
    }

    Ok((nodes, envs))
}

/// Import requests (and nested folders) from a Git-friendly exported directory back into a workspace.
pub fn import_workspace_git_dir(root_dir: &Path) -> Result<Vec<TreeNode>, String> {
    import_workspace_git_dir_with_envs(root_dir).map(|(nodes, _)| nodes)
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn sanitize_filename(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = s.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.chars().all(|c| c == '.')
        || is_windows_reserved_name(trimmed)
    {
        "_item".to_string()
    } else {
        let truncated: String = trimmed.chars().take(48).collect();
        let final_clean = truncated.trim().trim_end_matches(['.', ' ']);
        if final_clean.is_empty() || is_windows_reserved_name(final_clean) {
            "_item".to_string()
        } else {
            final_clean.to_string()
        }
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
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_file() {
            if p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(target_name))
            {
                out.push(p);
            }
        } else if ft.is_dir() {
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
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        if let Ok(decoded) = String::from_utf16(&u16s)
            && !decoded.contains('\0')
        {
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

    let query = format!("SELECT key, hex(value) FROM ItemTable WHERE key LIKE '{prefix}.%';");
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
            && !workspaces.is_empty()
        {
            let active_id = kv
                .get(&active_ws_key)
                .and_then(|s| serde_json::from_str::<String>(s).ok())
                .unwrap_or_else(|| workspaces[0].id.clone());
            return Ok((workspaces, active_id, label));
        }

        if let Some(nodes_raw) = kv.get(&nodes_key)
            && let Ok(nodes) = serde_json::from_str::<Vec<TreeNode>>(nodes_raw)
        {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AuthConfig, KVItem};

    #[test]
    fn sanitize_filename_handles_reserved_traversal_and_control_chars() {
        assert_eq!(sanitize_filename("."), "_item");
        assert_eq!(sanitize_filename(".."), "_item");
        assert_eq!(sanitize_filename(""), "_item");
        assert_eq!(sanitize_filename("CON"), "_item");
        assert_eq!(sanitize_filename("nul.txt"), "_item");
        assert_eq!(sanitize_filename("COM1"), "_item");
        assert_eq!(sanitize_filename("lpt9"), "_item");
        assert_eq!(sanitize_filename("hello\x00world\n"), "hello_world_");
        assert_eq!(sanitize_filename("valid-name"), "valid-name");
    }

    #[test]
    fn git_export_redacts_secrets_handles_utf8_id_and_roundtrips_folders_and_envs() {
        let dir = std::env::temp_dir().join(format!("wepost_git_test_{}", uuid::Uuid::new_v4()));
        let mut vars = HashMap::new();
        vars.insert("baseUrl".into(), "https://api.example.com".into());
        vars.insert("api_token".into(), "super-secret-env-token".into());

        let ws = WorkspaceRecord {
            id: "ws1".into(),
            name: "Demo".into(),
            disk_path: None,
            nodes: vec![
                TreeNode {
                    id: "col_1".into(),
                    name: "Orders".into(),
                    node_type: "collection".into(),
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
                },
                TreeNode {
                    id: "中文节点ID_12345".into(),
                    name: "Get Order".into(),
                    node_type: "request".into(),
                    parent_id: Some("col_1".into()),
                    method: Some("GET".into()),
                    url: Some("{{baseUrl}}/orders".into()),
                    headers: vec![KVItem {
                        id: "h1".into(),
                        key: "Authorization".into(),
                        value: "Bearer live-secret-jwt".into(),
                        enabled: true,
                        description: None,
                    }],
                    params: vec![],
                    body: None,
                    body_type: None,
                    form_params: vec![],
                    auth: Some(AuthConfig {
                        auth_type: "bearer".into(),
                        token: Some("live-bearer-token".into()),
                        password: Some("live-pw".into()),
                        ..Default::default()
                    }),
                    plugin_protocol: None,
                    plugin_payload: None,
                    pre_script: None,
                    post_script: None,
                    docs: None,
                    saved_example: None,
                    response_notes: HashMap::new(),
                    is_draft: None,
                },
            ],
            envs: vec![EnvConfig {
                id: "e1".into(),
                name: "Prod".into(),
                vars,
            }],
            active_env_id: "e1".into(),
            shared_field_notes: HashMap::new(),
        };

        let count = export_workspace_git_dir(&ws, &dir).unwrap();
        assert_eq!(count, 1);

        let envs_raw = fs::read_to_string(dir.join("environments.json")).unwrap();
        assert!(!envs_raw.contains("super-secret-env-token"));
        assert!(envs_raw.contains("{{REDACTED}}"));

        let (imported_nodes, imported_envs) = import_workspace_git_dir_with_envs(&dir).unwrap();
        assert_eq!(imported_envs.len(), 1);
        assert!(imported_nodes.iter().any(|n| n.node_type == "folder" && n.name == "Orders"));
        let req = imported_nodes.iter().find(|n| n.is_request()).unwrap();
        assert_eq!(
            req.auth.as_ref().and_then(|a| a.token.as_deref()),
            Some("{{REDACTED}}")
        );
        assert_eq!(req.headers[0].value, "{{REDACTED}}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_data_json_quarantines_and_recovers_from_newest_backup() {
        let dir =
            std::env::temp_dir().join(format!("wepost_recover_test_{}", uuid::Uuid::new_v4()));
        let backup_dir = dir.join("backups");
        fs::create_dir_all(&backup_dir).unwrap();

        fs::write(dir.join("data.json"), "{ invalid json !!!").unwrap();

        let mut old_data = AppData::default();
        old_data.workspaces[0].name = "Old Backup".into();
        fs::write(
            backup_dir.join("data_000000000009.json"),
            serde_json::to_string(&old_data).unwrap(),
        )
        .unwrap();

        let mut new_data = AppData::default();
        new_data.workspaces[0].name = "New Backup".into();
        fs::write(
            backup_dir.join("data_000000000010.json"),
            serde_json::to_string(&new_data).unwrap(),
        )
        .unwrap();

        let (loaded, recovered) = load_app_data_from_dir(&dir);
        assert!(recovered);
        assert_eq!(loaded.workspaces[0].name, "New Backup");

        let has_quarantined = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("data.json.corrupt."));
        assert!(has_quarantined);

        let _ = fs::remove_dir_all(&dir);
    }
}
